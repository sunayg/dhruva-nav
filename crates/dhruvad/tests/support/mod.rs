// SPDX-License-Identifier: GPL-3.0-or-later

//! A computer in a temporary folder, and the built program run on it.

#![allow(dead_code)]

pub mod http;

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dhruva_ai_tools::gate::{Allow, AppGrant, AppKey, Grants};
use serde_json::{Value, json};
use tempfile::TempDir;

pub const NAME: &str = "Test app";
pub const FIXED: &str = "Not connected. In Dhruva, open Settings › Connected apps.";
pub const WAIT: Duration = Duration::from_secs(30);

pub struct World {
    pub tmp: TempDir,
}

impl World {
    pub fn new() -> World {
        let tmp = TempDir::new().unwrap();
        for d in ["home", "data", "charts"] {
            fs::create_dir(tmp.path().join(d)).unwrap();
        }
        World { tmp }
    }

    /// Dhruva's data folder. Made only by the tests that need it.
    pub fn theirs(&self) -> PathBuf {
        self.tmp.path().join("data/org.dhruvanav.dhruva")
    }

    pub fn own(&self) -> PathBuf {
        self.tmp.path().join("data/dhruvad")
    }

    pub fn charts(&self) -> PathBuf {
        self.tmp.path().join("charts")
    }

    pub fn let_in(&self, allow: Allow) -> AppGrant {
        let key = AppKey::load_or_make(&self.own(), NAME).unwrap();
        Grants::at(&self.own())
            .add(NAME, &key.sha256(), allow)
            .unwrap()
    }

    /// The program, on this computer only.
    pub fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_dhruvad"));
        c.args(args)
            .env("XDG_DATA_HOME", self.tmp.path().join("data"))
            .env("HOME", self.tmp.path().join("home"))
            .env_remove("DHRUVA_CHART_DIRS")
            .env_remove("DHRUVAD_TEST_PANIC");
        c
    }

    pub fn server(&self) -> Server {
        let charts = self.charts();
        Server::start(self.command(&["mcp", "--name", NAME, "--charts", charts.to_str().unwrap()]))
    }
}

/// A running `dhruvad mcp`.
pub struct Server {
    pub child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    errors: Option<JoinHandle<String>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The `_meta` of a request in the form without `initialize`.
fn meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "t", "version": "1"},
        "io.modelcontextprotocol/clientCapabilities": {},
    })
}

pub fn request(id: u64, method: &str, mut params: Value) -> Value {
    params["_meta"] = meta();
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

pub fn call(id: u64, tool: &str, arguments: Value) -> Value {
    request(
        id,
        "tools/call",
        json!({"name": tool, "arguments": arguments}),
    )
}

/// The first text of a tool's result, and whether it is marked as an error.
pub fn said(response: &Value) -> (String, bool) {
    let result = &response["result"];
    let content = result["content"].as_array();
    let text = content
        .and_then(|c| c.iter().find_map(|c| c["text"].as_str()))
        .unwrap_or_else(|| panic!("no text in {response}"));
    (text.to_string(), result["isError"] == json!(true))
}

impl Server {
    pub fn start(mut command: Command) -> Server {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let out = child.stdout.take().unwrap();
        let mut err = child.stderr.take().unwrap();
        let (tx, lines) = channel();
        thread::spawn(move || {
            for line in BufReader::new(out).lines() {
                let Ok(line) = line else { return };
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        let errors = thread::spawn(move || {
            let mut text = String::new();
            let _ = err.read_to_string(&mut text);
            text
        });
        Server {
            stdin: child.stdin.take(),
            child,
            lines,
            errors: Some(errors),
        }
    }

    pub fn send(&mut self, message: &Value) {
        self.send_line(&message.to_string());
    }

    pub fn send_line(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{line}").unwrap();
        stdin.flush().unwrap();
    }

    /// The next line of standard output: always one JSON-RPC message.
    pub fn next(&mut self) -> Value {
        let line = self.lines.recv_timeout(WAIT).expect("no answer");
        let value: Value = serde_json::from_str(&line).expect(&line);
        assert_eq!(value["jsonrpc"], "2.0", "{line}");
        value
    }

    pub fn ask(&mut self, message: &Value) -> Value {
        self.send(message);
        let response = self.next();
        assert_eq!(response["id"], message["id"], "{response}");
        response
    }

    /// Close standard input and wait for the program to end by itself.
    /// Returns its status and what it wrote on standard error.
    pub fn close(mut self, within: Duration) -> (ExitStatus, String) {
        drop(self.stdin.take());
        let status = ended(&mut self.child, within);
        let errors = self.errors.take().unwrap().join().unwrap();
        (status, errors)
    }

    /// [`Server::close`], and the answers that were not read yet.
    pub fn finish(mut self, within: Duration) -> (ExitStatus, String, Vec<Value>) {
        drop(self.stdin.take());
        let status = ended(&mut self.child, within);
        let errors = self.errors.take().unwrap().join().unwrap();
        let answers = self
            .lines
            .iter()
            .map(|line| serde_json::from_str(&line).expect(&line))
            .collect();
        (status, errors, answers)
    }
}

pub fn ended(child: &mut Child, within: Duration) -> ExitStatus {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        assert!(start.elapsed() < within, "still running after {within:?}");
        thread::sleep(Duration::from_millis(20));
    }
}
