// SPDX-License-Identifier: GPL-3.0-or-later
//! Android spike (throwaway): the engine's side of the plugin protocol.
//!
//! One C function, `spike_rpc(json) -> json`, called from Dart (`dart:ffi`)
//! inside `Isolate.run`, so a blocking call never blocks the UI isolate. The
//! state is process-wide: `connect` takes one end of the socket pair that
//! Kotlin made, and the other calls use it. A reader thread decodes every
//! frame the host sends (the real bounded decoder) and keeps what a test
//! waits for; frames of the flood are counted and dropped.

use dhruva_plugin_protocol::{
    Call, CallId, CallOutput, FdIndex, FromHost, Limits, MAX_FRAME_BYTES, Permission, PluginId,
    Reply, Request, ToHost, Value, read_frame, write_frame, write_frame_with_fds,
};
use serde_json::{Value as J, json};
use std::ffi::{CStr, CString, c_char};
use std::io::{Read, Write};
use std::os::fd::{BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct Events {
    seen: Mutex<Vec<(Instant, FromHost)>>,
    cv: Condvar,
}

impl Events {
    /// Wait for a message `f` accepts, looking at the ones already seen
    /// first. The accepted message is removed.
    fn wait<T>(
        &self,
        timeout: Duration,
        mut f: impl FnMut(&FromHost) -> Option<T>,
    ) -> Option<(T, Instant)> {
        let end = Instant::now() + timeout;
        let mut g = lock(&self.seen);
        loop {
            if let Some(i) = g.iter().position(|(_, m)| f(m).is_some()) {
                let (t, m) = g.remove(i);
                return f(&m).map(|v| (v, t));
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            g = self
                .cv
                .wait_timeout(g, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

struct Client {
    write: Mutex<UnixStream>,
    ev: Arc<Events>,
    frames: Arc<AtomicU64>,
    bytes: Arc<AtomicU64>,
    next_call: AtomicU64,
    /// Sent calls: id -> (plugin, start).
    calls: Mutex<Vec<(u64, String, Instant)>>,
}

static CLIENT: Mutex<Option<Arc<Client>>> = Mutex::new(None);

fn client() -> Result<Arc<Client>, String> {
    lock(&CLIENT).clone().ok_or_else(|| "not connected".into())
}

fn pid(s: &str) -> PluginId {
    PluginId(s.to_string())
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn s<'a>(v: &'a J, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

fn n(v: &J, k: &str, default: u64) -> u64 {
    v[k].as_u64().unwrap_or(default)
}

fn connect(req: &J) -> Result<J, String> {
    let fd = i32::try_from(n(req, "fd", u64::MAX)).map_err(|_| "no fd".to_string())?;
    // SAFETY: Kotlin detached this descriptor for us; nothing else uses it.
    let sock = UnixStream::from(unsafe { OwnedFd::from_raw_fd(fd) });
    let mode = s(req, "mode").to_string();
    let reader = sock.try_clone().map_err(|e| e.to_string())?;
    let c = Arc::new(Client {
        write: Mutex::new(sock),
        ev: Arc::new(Events::default()),
        frames: Arc::new(AtomicU64::new(0)),
        bytes: Arc::new(AtomicU64::new(0)),
        next_call: AtomicU64::new(1),
        calls: Mutex::new(Vec::new()),
    });
    if mode != "echo" {
        let c2 = c.clone();
        std::thread::Builder::new()
            .name("spike-reader".into())
            .spawn(move || reader_loop(reader, c2))
            .map_err(|e| e.to_string())?;
    }
    if let Some(old) = lock(&CLIENT).replace(c) {
        let _ = lock(&old.write).shutdown(std::net::Shutdown::Both);
    }
    Ok(json!({}))
}

/// What the engine answers a plugin's request: nothing exciting.
fn answer(r: &Request) -> Result<Reply, dhruva_plugin_protocol::HostError> {
    Ok(match r {
        Request::ReadFix => Reply::Fix(None),
        Request::ReadRoutes => Reply::Routes(vec![]),
        _ => Reply::Done,
    })
}

fn reader_loop(mut sock: UnixStream, c: Arc<Client>) {
    loop {
        match read_frame::<_, FromHost>(&mut sock) {
            Ok(FromHost::Loaded {
                plugin, compiled, ..
            }) if plugin.0 == "flood" => {
                c.frames.fetch_add(1, Ordering::Relaxed);
                c.bytes
                    .fetch_add(compiled.map_or(0, |b| b.len() as u64), Ordering::Relaxed);
            }
            Ok(m) => {
                if let FromHost::Request { req, request, .. } = &m {
                    let result = answer(request);
                    let _ = write_frame(&mut *lock(&c.write), &ToHost::Reply { req: *req, result });
                }
                let mut g = lock(&c.ev.seen);
                g.push((Instant::now(), m));
                if g.len() > 5000 {
                    g.drain(..2500);
                }
                drop(g);
                c.ev.cv.notify_all();
            }
            Err(_) => {
                // The host is gone (or sent garbage). Tell any waiter.
                c.ev.cv.notify_all();
                return;
            }
        }
    }
}

fn send(c: &Client, m: &ToHost) -> Result<(), String> {
    write_frame(&mut *lock(&c.write), m).map_err(|e| e.to_string())
}

fn ping(c: &Client, req: &J) -> Result<J, String> {
    let k = n(req, "n", 1);
    let wait = Duration::from_millis(n(req, "wait_ms", 2000));
    let t = Instant::now();
    send(c, &ToHost::Ping { n: k })?;
    match c.ev.wait(wait, |m| match m {
        FromHost::Pong { n } if *n == k => Some(()),
        _ => None,
    }) {
        Some(_) => Ok(json!({"ok": true, "rtt_ms": ms(t.elapsed())})),
        None => Ok(json!({"ok": false, "waited_ms": ms(t.elapsed())})),
    }
}

fn hello(c: &Client, req: &J) -> Result<J, String> {
    let wait = Duration::from_millis(n(req, "wait_ms", 5000));
    let t = Instant::now();
    send(
        c,
        &ToHost::Hello {
            version: dhruva_plugin_protocol::PROTOCOL_VERSION,
        },
    )?;
    match c.ev.wait(wait, |m| match m {
        FromHost::Hello { version } => Some(*version),
        _ => None,
    }) {
        Some((v, _)) => Ok(json!({"ok": true, "version": v, "rtt_ms": ms(t.elapsed())})),
        None => Ok(json!({"ok": false, "waited_ms": ms(t.elapsed())})),
    }
}

fn load(c: &Client, req: &J) -> Result<J, String> {
    let id = s(req, "id").to_string();
    let wasm = std::fs::read(s(req, "path")).map_err(|e| format!("{}: {e}", s(req, "path")))?;
    let wasm_len = wasm.len();
    let data_fd = req["data_fd"].as_i64();
    let msg = ToHost::Load {
        plugin: pid(&id),
        wasm,
        compiled: None,
        limits: Limits {
            memory_bytes: n(req, "mem_mib", 128) * 1024 * 1024,
            init_ms: u32::try_from(n(req, "init_ms", 20_000)).unwrap_or(20_000),
            quick_ms: u32::try_from(n(req, "quick_ms", 2000)).unwrap_or(2000),
        },
        first_run: false,
        settings_json: "{}".into(),
        permissions: vec![Permission::Position],
        data_dir: data_fd.map(|_| FdIndex(0)),
    };
    let t = Instant::now();
    match data_fd {
        Some(fd) => {
            let fd = i32::try_from(fd).map_err(|_| "bad data_fd".to_string())?;
            // SAFETY: the descriptor stays open for the length of this call;
            // Kotlin closes it later.
            let b = unsafe { BorrowedFd::borrow_raw(fd) };
            let g = lock(&c.write);
            write_frame_with_fds(&g, &msg, &[b]).map_err(|e| e.to_string())?;
        }
        None => send(c, &msg)?,
    }
    let wait = Duration::from_millis(n(req, "wait_ms", 120_000));
    let me = pid(&id);
    let got = c.ev.wait(wait, |m| match m {
        FromHost::Loaded {
            plugin,
            offers,
            compiled,
        } if *plugin == me => Some(Ok((offers.commands.len(), compiled.as_ref().map(Vec::len)))),
        FromHost::LoadFailed { plugin, text } if *plugin == me => Some(Err(text.clone())),
        _ => None,
    });
    let took = ms(t.elapsed());
    Ok(match got {
        Some((Ok((cmds, compiled)), _)) => json!({
            "ok": true, "took_ms": took, "wasm_bytes": wasm_len,
            "commands": cmds, "compiled_bytes": compiled,
        }),
        Some((Err(text), _)) => json!({"ok": false, "took_ms": took, "text": text}),
        None => json!({"ok": false, "took_ms": took, "text": "no answer"}),
    })
}

fn value_of(v: &J) -> Option<Value> {
    if let Some(i) = v.get("int").and_then(J::as_i64) {
        Some(Value::Int(i))
    } else if let Some(f) = v.get("float").and_then(J::as_f64) {
        Some(Value::Float(f))
    } else {
        v.get("text")
            .and_then(J::as_str)
            .map(|t| Value::Text(t.to_string()))
    }
}

fn value_json(v: &Value) -> J {
    match v {
        Value::Bool(b) => json!(b),
        Value::Int(i) => json!(i),
        Value::Float(f) => json!(f),
        Value::Text(t) => json!(t),
        Value::Position(_) => json!("position"),
    }
}

/// Send a call; give back its id.
fn call_send(c: &Client, req: &J) -> Result<u64, String> {
    let id = c.next_call.fetch_add(1, Ordering::SeqCst);
    let plugin = s(req, "id").to_string();
    let args: Vec<(String, Value)> = req["args"]
        .as_object()
        .map(|o| {
            o.iter()
                .filter_map(|(k, v)| value_of(v).map(|v| (k.clone(), v)))
                .collect()
        })
        .unwrap_or_default();
    let call = if req["job"].as_bool().unwrap_or(false) {
        Call::Job {
            job: id,
            name: s(req, "cmd").into(),
            args,
        }
    } else {
        Call::Command {
            name: s(req, "cmd").into(),
            args,
        }
    };
    lock(&c.calls).push((id, plugin.clone(), Instant::now()));
    send(
        c,
        &ToHost::Call {
            id: CallId(id),
            plugin: pid(&plugin),
            call,
        },
    )?;
    Ok(id)
}

/// Wait for the end of call `id`: a `CallDone`, or a `Fault` of its plugin.
fn call_wait(c: &Client, id: u64, wait: Duration) -> J {
    let (plugin, start) = lock(&c.calls)
        .iter()
        .find(|(i, _, _)| *i == id)
        .map(|(_, p, t)| (p.clone(), *t))
        .unwrap_or_else(|| (String::new(), Instant::now()));
    let me = pid(&plugin);
    // A fault comes first, then the CallDone; take whichever is first and
    // drop the other so it cannot match a later call.
    let got = c.ev.wait(wait, |m| match m {
        FromHost::CallDone { id: i, result } if i.0 == id => Some(match result {
            Ok(CallOutput::Done) => json!({"kind": "done"}),
            Ok(CallOutput::Value(v)) => json!({"kind": "done", "value": value_json(v)}),
            Err(t) => json!({"kind": "error", "text": t}),
        }),
        FromHost::Fault { plugin, kind, text } if *plugin == me => {
            Some(json!({"kind": "fault", "fault": format!("{kind:?}"), "text": text}))
        }
        _ => None,
    });
    match got {
        Some((mut j, at)) => {
            j["took_ms"] = json!(ms(at.saturating_duration_since(start)));
            j["call"] = json!(id);
            j
        }
        None => json!({"kind": "timeout", "call": id, "took_ms": ms(start.elapsed())}),
    }
}

fn echo(c: &Client, req: &J) -> Result<J, String> {
    let size = usize::try_from(n(req, "bytes", 1_000_000)).unwrap_or(1_000_000);
    let wasm: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
    let msg = ToHost::Load {
        plugin: pid("echo"),
        wasm,
        compiled: None,
        limits: Limits {
            memory_bytes: 1,
            init_ms: 1,
            quick_ms: 1,
        },
        first_run: false,
        settings_json: String::new(),
        permissions: vec![],
        data_dir: None,
    };
    let mut sock = lock(&c.write);
    let t0 = Instant::now();
    write_frame(&mut *sock, &msg).map_err(|e| e.to_string())?;
    let sent = t0.elapsed();
    // The host wrote the same frame back: read and decode it.
    let back: ToHost = read_frame(&mut *sock).map_err(|e| e.to_string())?;
    let total = t0.elapsed();
    let same = back == msg;
    Ok(json!({
        "ok": same, "bytes": size, "frame_cap": MAX_FRAME_BYTES,
        "send_ms": ms(sent), "back_ms": ms(total - sent), "total_ms": ms(total),
    }))
}

/// Raw, undecoded echo of `bytes` bytes: separates the cost of the wire from
/// the cost of the codec.
fn echo_raw(c: &Client, req: &J) -> Result<J, String> {
    let size = usize::try_from(n(req, "bytes", 1_000_000)).unwrap_or(1_000_000);
    let body: Vec<u8> = (0..size).map(|i| (i % 253) as u8).collect();
    let mut sock = lock(&c.write);
    let t0 = Instant::now();
    sock.write_all(&(size as u32).to_le_bytes())
        .map_err(|e| e.to_string())?;
    sock.write_all(&body).map_err(|e| e.to_string())?;
    let sent = t0.elapsed();
    let mut head = [0u8; 4];
    sock.read_exact(&mut head).map_err(|e| e.to_string())?;
    let mut back = vec![0u8; u32::from_le_bytes(head) as usize];
    sock.read_exact(&mut back).map_err(|e| e.to_string())?;
    let total = t0.elapsed();
    Ok(json!({
        "ok": back == body, "bytes": size,
        "send_ms": ms(sent), "back_ms": ms(total - sent), "total_ms": ms(total),
    }))
}

fn dispatch(req: &J) -> Result<J, String> {
    let op = s(req, "op");
    if op == "connect" {
        return connect(req);
    }
    if op == "close" {
        if let Some(c) = lock(&CLIENT).take() {
            let _ = lock(&c.write).shutdown(std::net::Shutdown::Both);
        }
        return Ok(json!({}));
    }
    let c = client()?;
    match op {
        "hello" => hello(&c, req),
        "ping" => ping(&c, req),
        "load" => load(&c, req),
        "unload" => {
            send(
                &c,
                &ToHost::Unload {
                    plugin: pid(s(req, "id")),
                },
            )?;
            Ok(json!({}))
        }
        "call" => {
            let id = call_send(&c, req)?;
            let wait = Duration::from_millis(n(req, "wait_ms", 10_000));
            Ok(call_wait(&c, id, wait))
        }
        "call_start" => Ok(json!({"call": call_send(&c, req)?})),
        "call_wait" => Ok(call_wait(
            &c,
            n(req, "call", 0),
            Duration::from_millis(n(req, "wait_ms", 10_000)),
        )),
        "cancel" => {
            send(
                &c,
                &ToHost::Cancel {
                    plugin: pid(s(req, "id")),
                    job: n(req, "job", 0),
                },
            )?;
            Ok(json!({}))
        }
        "echo" => echo(&c, req),
        "echo_raw" => echo_raw(&c, req),
        "flood_stats" => Ok(json!({
            "frames": c.frames.load(Ordering::Relaxed),
            "bytes": c.bytes.load(Ordering::Relaxed),
        })),
        _ => Err(format!("unknown op {op}")),
    }
}

/// Run one request and give back the answer as JSON. Free it with
/// [`spike_free`].
///
/// # Safety
/// `req` must be a valid NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spike_rpc(req: *const c_char) -> *mut c_char {
    // SAFETY: the caller promises a valid C string.
    let text = unsafe { CStr::from_ptr(req) }
        .to_string_lossy()
        .into_owned();
    let out = match serde_json::from_str::<J>(&text) {
        Ok(v) => match dispatch(&v) {
            Ok(j) => j,
            Err(e) => json!({"error": e}),
        },
        Err(e) => json!({"error": format!("bad request: {e}")}),
    };
    CString::new(out.to_string()).unwrap_or_default().into_raw()
}

/// Free a string from [`spike_rpc`].
///
/// # Safety
/// `p` must come from `spike_rpc` and not be used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spike_free(p: *mut c_char) {
    if !p.is_null() {
        // SAFETY: it came from `CString::into_raw`.
        drop(unsafe { CString::from_raw(p) });
    }
}
