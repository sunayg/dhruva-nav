// SPDX-License-Identifier: GPL-3.0-or-later
//! A tiny HTTP/1.1 file server on 127.0.0.1 for tests. Std only.
//!
//! Serves HEAD and GET, `Range`, `If-Range` and `ETag`. Every response
//! closes the connection. Knobs: [`Server::drop_after_bytes`],
//! [`Server::replace_file`], [`Server::status`].

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

struct File {
    bytes: Vec<u8>,
    etag: String,
    last_modified: String,
}

#[derive(Default)]
struct State {
    files: HashMap<String, File>,
    status: HashMap<String, u16>,
    drop_after: Option<u64>,
    bad_range: Vec<String>,
    version: u64,
}

pub struct Server {
    addr: String,
    state: Arc<Mutex<State>>,
    served: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    /// Start serving `files` (path such as `"/a.bin"`, content).
    pub fn start(files: Vec<(&str, Vec<u8>)>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let mut state = State::default();
        for (path, bytes) in files {
            state.version += 1;
            let (etag, last_modified) = validators(state.version);
            state.files.insert(
                path.to_string(),
                File {
                    bytes,
                    etag,
                    last_modified,
                },
            );
        }
        let state = Arc::new(Mutex::new(state));
        let served = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (state, served, stop) = (state.clone(), served.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((conn, _)) => {
                            let (state, served) = (state.clone(), served.clone());
                            std::thread::spawn(move || {
                                let _ = handle(conn, &state, &served);
                            });
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(5)),
                    }
                }
            })
        };
        Server {
            addr,
            state,
            served,
            stop,
            thread: Some(thread),
        }
    }

    /// Full URL for a path such as `"/a.bin"`.
    pub fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    /// The next GET response sends `n` body bytes and then the connection
    /// is cut. One-shot: later responses are normal.
    pub fn drop_after_bytes(&self, n: u64) {
        self.state.lock().unwrap().drop_after = Some(n);
    }

    /// Replace a file's content. It gets a new ETag and Last-Modified.
    pub fn replace_file(&self, path: &str, bytes: Vec<u8>) {
        let mut s = self.state.lock().unwrap();
        s.version += 1;
        let (etag, last_modified) = validators(s.version);
        s.files.insert(
            path.to_string(),
            File {
                bytes,
                etag,
                last_modified,
            },
        );
    }

    /// Answer every request for `path` with this status and no body.
    pub fn status(&self, path: &str, code: u16) {
        self.state
            .lock()
            .unwrap()
            .status
            .insert(path.to_string(), code);
    }

    /// Answer ranged GETs for `path` with a `Content-Range` that starts
    /// one byte later than asked (a faulty server or proxy).
    pub fn bad_content_range(&self, path: &str) {
        self.state.lock().unwrap().bad_range.push(path.to_string());
    }

    /// Body bytes sent so far, across all requests.
    pub fn bytes_served(&self) -> u64 {
        self.served.load(Ordering::SeqCst)
    }

    /// Stop the server (also done on drop).
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn validators(version: u64) -> (String, String) {
    (
        format!("\"v{version}\""),
        format!(
            "Wed, 01 Jan 2025 00:{:02}:{:02} GMT",
            version / 60 % 60,
            version % 60
        ),
    )
}

fn handle(conn: TcpStream, state: &Mutex<State>, served: &AtomicU64) -> std::io::Result<()> {
    conn.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(conn.try_clone()?);
    let mut out = conn;
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let mut headers: HashMap<String, String> = HashMap::new();
    loop {
        let mut h = String::new();
        reader.read_line(&mut h)?;
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let (forced, file, drop_after, bad_range) = {
        let mut s = state.lock().unwrap();
        let forced = s.status.get(&path).copied();
        let file = s
            .files
            .get(&path)
            .map(|f| (f.bytes.clone(), f.etag.clone(), f.last_modified.clone()));
        let bad_range = s.bad_range.contains(&path);
        let drop_after = if method == "GET" && forced.is_none() && file.is_some() {
            s.drop_after.take()
        } else {
            None
        };
        (forced, file, drop_after, bad_range)
    };

    if let Some(code) = forced {
        write!(
            out,
            "HTTP/1.1 {code} Test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )?;
        return Ok(());
    }
    let Some((bytes, etag, last_modified)) = file else {
        write!(
            out,
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )?;
        return Ok(());
    };
    let total = bytes.len() as u64;
    let common = format!(
        "ETag: {etag}\r\nLast-Modified: {last_modified}\r\n\
         Accept-Ranges: bytes\r\nConnection: close\r\n"
    );
    if method == "HEAD" {
        write!(
            out,
            "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\n{common}\r\n"
        )?;
        return Ok(());
    }

    let if_range_ok = match headers.get("if-range") {
        None => true,
        Some(v) => v == &etag || v == &last_modified,
    };
    let range = headers
        .get("range")
        .filter(|_| if_range_ok)
        .and_then(|r| r.strip_prefix("bytes="))
        .and_then(|r| r.split_once('-'));
    let start = range.and_then(|(a, _)| a.parse::<u64>().ok());
    let end = range
        .and_then(|(_, b)| b.parse::<u64>().ok())
        .map_or(total.saturating_sub(1), |e| e.min(total.saturating_sub(1)));
    let body: &[u8] = match start {
        Some(s) if s < total => {
            let shown = if bad_range { s + 1 } else { s };
            write!(
                out,
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\n\
                 Content-Range: bytes {shown}-{end}/{total}\r\n{common}\r\n",
                end - s + 1
            )?;
            &bytes[s as usize..=end as usize]
        }
        Some(_) => {
            write!(
                out,
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\n\
                 Content-Range: bytes */{total}\r\n{common}\r\n"
            )?;
            return Ok(());
        }
        None => {
            write!(
                out,
                "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\n{common}\r\n"
            )?;
            &bytes
        }
    };
    let limit = drop_after.map_or(body.len(), |n| (n as usize).min(body.len()));
    for chunk in body[..limit].chunks(16 * 1024) {
        out.write_all(chunk)?;
        served.fetch_add(chunk.len() as u64, Ordering::SeqCst);
    }
    out.flush()?;
    if drop_after.is_some() {
        let _ = out.shutdown(Shutdown::Both);
    }
    Ok(())
}
