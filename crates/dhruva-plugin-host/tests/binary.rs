// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The real `dhruva-plugin-host` program: what only `main.rs` does (the
//! network filter, the JIT probe) and a normal start over `--fd`.

use dhruva_plugin_protocol::*;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_dhruva-plugin-host");

/// Run the program with these arguments; its output and exit code. A hang
/// fails the test.
fn run_with(args: &[&str]) -> (String, Option<i32>) {
    let child = Command::new(BIN)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("starts");
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    let out = rx
        .recv_timeout(Duration::from_secs(60))
        .expect("the program ended")
        .expect("output");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        out.status.code(),
    )
}

#[test]
fn ip_sockets_are_denied_and_unix_sockets_are_not() {
    let (out, code) = run_with(&["--self-test-socket"]);
    assert_eq!(code, Some(0), "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        &lines[..3],
        ["inet=EACCES", "inet6=EACCES", "unix=ok"],
        "{out}"
    );
    // io_uring could make network calls without socket(): refused too. (A
    // kernel without io_uring says ENOSYS before the filter is asked; this
    // one is checked with the line printed below.)
    eprintln!("{}", lines.get(3).unwrap_or(&"(no io_uring line)"));
    assert_eq!(lines.get(3).copied(), Some("io_uring=EPERM"), "{out}");
}

#[test]
fn the_filter_reaches_threads_that_existed_before_it() {
    let (out, code) = run_with(&["--self-test-socket-threads"]);
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "old_thread_inet=EACCES",
            "old_thread_inet6=EACCES",
            "unix=ok"
        ],
        "{out}"
    );
}

#[test]
fn probe_jit_says_ok() {
    let (out, code) = run_with(&["--probe-jit"]);
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(out.trim(), "ok");
}

#[test]
fn normal_start_over_fd_still_works() {
    let (mut engine, host) = UnixStream::pair().unwrap();
    let hfd = host.as_raw_fd();
    let mut cmd = Command::new(BIN);
    cmd.args(["--fd", "3"]);
    // SAFETY: only async-signal-safe calls (dup2) between fork and exec.
    unsafe {
        cmd.pre_exec(move || {
            if libc::dup2(hfd, 3) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn().expect("starts");
    drop(host);
    engine
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    write_frame(
        &mut engine,
        &ToHost::Hello {
            version: PROTOCOL_VERSION,
        },
    )
    .unwrap();
    match read_frame::<_, FromHost>(&mut engine).expect("an answer") {
        FromHost::Hello { version } => assert_eq!(version, PROTOCOL_VERSION),
        other => panic!("{other:?}"),
    }
    write_frame(&mut engine, &ToHost::Ping { n: 5 }).unwrap();
    match read_frame::<_, FromHost>(&mut engine).expect("a pong") {
        FromHost::Pong { n } => assert_eq!(n, 5),
        other => panic!("{other:?}"),
    }
    write_frame(&mut engine, &ToHost::Shutdown).unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait());
    });
    let status = rx
        .recv_timeout(Duration::from_secs(30))
        .expect("the program ended")
        .unwrap();
    assert!(status.success(), "{status:?}");
}
