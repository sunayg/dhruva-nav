// SPDX-License-Identifier: GPL-3.0-or-later
//! A tiny HTTP/1.1 file server on 127.0.0.1 for tests. Std only.
//!
//! Serves HEAD and GET, `Range`, `If-Range` and `ETag`. Every response
//! closes the connection. Knobs: [`Server::drop_after_bytes`],
//! [`Server::cut_plain_get_after`], [`Server::hold_plain_get_after`],
//! [`Server::stall_next`], [`Server::weak_etag`],
//! [`Server::no_length_with_extra`], [`Server::replace_file`],
//! [`Server::status`].

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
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
    /// Like `drop_after`, for the next GET without a `Range` header only.
    cut_plain_after: Option<u64>,
    /// The next GET without a `Range` header stops after this many bytes
    /// until [`Server::release`].
    hold_plain_after: Option<u64>,
    bad_range: Vec<String>,
    /// The next request of any kind stalls until [`Server::release`]:
    /// `Some(None)` before the status line, `Some(Some(n))` after the
    /// headers and `n` body bytes.
    stall: Option<Option<u64>>,
    /// Paths whose ETag is sent weak (`W/"..."`).
    weak: Vec<String>,
    /// Paths whose plain GET has no Content-Length and this many extra
    /// bytes after the file, the end marked by closing the connection.
    extra: HashMap<String, u64>,
    /// The `If-Range` header of the last request that had one.
    if_range: Option<String>,
    version: u64,
}

pub struct Server {
    addr: String,
    state: Arc<Mutex<State>>,
    served: Arc<AtomicU64>,
    /// Requests whose headers were read.
    requests: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    /// True once a held response may go on.
    gate: Arc<(Mutex<bool>, Condvar)>,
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
        let requests = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let gate = Arc::new((Mutex::new(true), Condvar::new()));
        let thread = {
            let (state, served, requests, stop, gate) = (
                state.clone(),
                served.clone(),
                requests.clone(),
                stop.clone(),
                gate.clone(),
            );
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((conn, _)) => {
                            let (state, served, requests, gate) = (
                                state.clone(),
                                served.clone(),
                                requests.clone(),
                                gate.clone(),
                            );
                            std::thread::spawn(move || {
                                let _ = handle(conn, &state, &served, &requests, &gate);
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
            requests,
            stop,
            gate,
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

    /// The next GET without a `Range` header (a download from the start,
    /// not a header read) sends `n` body bytes and then the connection is
    /// cut. One-shot.
    pub fn cut_plain_get_after(&self, n: u64) {
        self.state.lock().unwrap().cut_plain_after = Some(n);
    }

    /// The next GET without a `Range` header sends `n` body bytes, then
    /// waits until [`Server::release`] before it sends the rest. One-shot.
    pub fn hold_plain_get_after(&self, n: u64) {
        *self.gate.0.lock().unwrap() = false;
        self.state.lock().unwrap().hold_plain_after = Some(n);
    }

    /// Stall until [`Server::release`]. `None`: the next request (HEAD or
    /// GET) waits before anything is sent. `Some(n)`: the next GET sends
    /// its headers and `n` body bytes, then waits. One-shot.
    pub fn stall_next(&self, after_body_bytes: Option<u64>) {
        *self.gate.0.lock().unwrap() = false;
        self.state.lock().unwrap().stall = Some(after_body_bytes);
    }

    /// Send the ETag of `path` as a weak one (`W/"..."`).
    pub fn weak_etag(&self, path: &str) {
        self.state.lock().unwrap().weak.push(path.to_string());
    }

    /// A GET of `path` without a `Range` header gets no Content-Length,
    /// and `extra` bytes after the file; the connection is closed to end
    /// the body. HEAD still says the file's real length.
    pub fn no_length_with_extra(&self, path: &str, extra: u64) {
        self.state
            .lock()
            .unwrap()
            .extra
            .insert(path.to_string(), extra);
    }

    /// The `If-Range` header of the last request that sent one.
    pub fn last_if_range(&self) -> Option<String> {
        self.state.lock().unwrap().if_range.clone()
    }

    /// Requests that reached the server (their headers were read).
    pub fn requests(&self) -> u64 {
        self.requests.load(Ordering::SeqCst)
    }

    /// Let a held response go on.
    pub fn release(&self) {
        *self.gate.0.lock().unwrap() = true;
        self.gate.1.notify_all();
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

    /// Serve `path` as usual again after [`Server::status`].
    pub fn clear_status(&self, path: &str) {
        self.state.lock().unwrap().status.remove(path);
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
        self.release();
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

fn handle(
    conn: TcpStream,
    state: &Mutex<State>,
    served: &AtomicU64,
    requests: &AtomicU64,
    gate: &(Mutex<bool>, Condvar),
) -> std::io::Result<()> {
    let wait_gate = || {
        let (open, cv) = gate;
        let g = open.lock().unwrap();
        drop(cv.wait_while(g, |open| !*open).unwrap());
    };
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

    requests.fetch_add(1, Ordering::SeqCst);
    let (forced, file, drop_after, hold_after, bad_range, stall, extra) = {
        let mut s = state.lock().unwrap();
        if let Some(v) = headers.get("if-range") {
            s.if_range = Some(v.clone());
        }
        let stall = match s.stall {
            Some(Some(_)) if method != "GET" => None,
            _ => s.stall.take(),
        };
        let forced = s.status.get(&path).copied();
        let weak = s.weak.contains(&path);
        let file = s.files.get(&path).map(|f| {
            let etag = if weak {
                format!("W/{}", f.etag)
            } else {
                f.etag.clone()
            };
            (f.bytes.clone(), etag, f.last_modified.clone())
        });
        let bad_range = s.bad_range.contains(&path);
        let get = method == "GET" && forced.is_none() && file.is_some();
        let plain = get && !headers.contains_key("range");
        let mut drop_after = if get { s.drop_after.take() } else { None };
        if plain && drop_after.is_none() {
            drop_after = s.cut_plain_after.take();
        }
        let hold_after = if plain {
            s.hold_plain_after.take()
        } else {
            None
        };
        let extra = if plain {
            s.extra.get(&path).copied()
        } else {
            None
        };
        (
            forced, file, drop_after, hold_after, bad_range, stall, extra,
        )
    };
    if stall == Some(None) {
        wait_gate();
    }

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
    let mut with_extra = bytes.clone();
    if let Some(n) = extra {
        with_extra.extend(std::iter::repeat_n(0x5a_u8, n as usize));
    }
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
        None if extra.is_some() => {
            write!(out, "HTTP/1.1 200 OK\r\n{common}\r\n")?;
            &with_extra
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
    let held = match (hold_after, stall) {
        (Some(n), _) | (None, Some(Some(n))) => (n as usize).min(limit),
        _ => limit,
    };
    let mut send = |part: &[u8]| -> std::io::Result<()> {
        for chunk in part.chunks(16 * 1024) {
            // Counted before it goes: the client can read a chunk, and a
            // test read the count, before this thread runs again.
            served.fetch_add(chunk.len() as u64, Ordering::SeqCst);
            out.write_all(chunk)?;
        }
        out.flush()
    };
    send(&body[..held])?;
    if hold_after.is_some() || matches!(stall, Some(Some(_))) {
        wait_gate();
    }
    send(&body[held..limit])?;
    if drop_after.is_some() || extra.is_some() {
        let _ = out.shutdown(Shutdown::Both);
    }
    Ok(())
}
