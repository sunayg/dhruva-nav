// SPDX-License-Identifier: GPL-3.0-or-later

//! `dhruvad serve`. Where calls are made, the server runs here on a listener
//! of the test's own, on loopback, and is told that a caller at 127.0.0.N is
//! the device 100.64.0.N. The rest runs the built program.

#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;
mod support;

use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use dhruva_ai_tools::desk::{DeskConfig, DeskHooks};
use dhruva_ai_tools::gate::{Allow, Grants};
use dhruva_ai_tools::reader::ReaderConfig;
use dhruva_ai_tools::vpn::{Switch, VpnKey, VpnState, read_status, save_switch};
use dhruva_engine::{Engine, EngineConfig};
use dhruvad::serve::{Hooks, ServeConfig, run_with};
use s57_writer::{CellSpec, write_cell};
use serde_json::{Value, json};
use support::http::*;
use support::*;

const NONE: Allow = Allow {
    routes: false,
    position: false,
};

fn device(n: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(127, 0, 0, n))
}

/// A server in this process.
struct Running {
    at: SocketAddr,
    /// Told when `run` has returned.
    ended: Mutex<Receiver<()>>,
}

impl Running {
    fn connect(&self) -> TcpStream {
        connect_from(device(2), self.at).unwrap()
    }

    fn post(&self, key: &str, version: Option<&str>, message: &Value) -> Option<(u16, String)> {
        let mut stream = self.connect();
        send(&mut stream, self.at, Some(key), version, message).unwrap();
        answer(&mut stream)
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < WAIT, "{what}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn start(w: &World, desk: DeskHooks) -> Running {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let cfg = ServeConfig {
        desk: DeskConfig {
            name: None,
            dhruva_data: w.theirs(),
            reader: ReaderConfig {
                own_dir: w.own(),
                dhruva_data: Some(w.theirs()),
                charts: vec![w.charts()],
                tides: Vec::new(),
                plugin_host: None,
            },
        },
        device: None,
        port: at.port(),
        usual: None,
    };
    let hooks = Hooks {
        listener,
        caller: Arc::new(|from| match from {
            IpAddr::V4(a) => IpAddr::V4(Ipv4Addr::new(100, 64, 0, a.octets()[3])),
            other => other,
        }),
        desk,
    };
    let (tell, ended) = channel();
    thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _ = runtime.block_on(run_with(cfg, Some(hooks)));
        runtime.shutdown_background();
        let _ = tell.send(());
    });
    let own = w.own();
    until("the server does not listen", || {
        matches!(
            read_status(&own).map(|s| s.state),
            Some(VpnState::On { .. })
        )
    });
    Running {
        at,
        ended: Mutex::new(ended),
    }
}

/// Let in an app on another device, on the list in `folder`. Its key.
fn phone(folder: &Path) -> (String, String) {
    let key = VpnKey::make().unwrap();
    Grants::at(folder)
        .add_vpn("Phone", &key.sha256(), NONE)
        .unwrap();
    (key.shown(), key.sha256())
}

fn times_call() -> Value {
    let p = json!({"lat_deg": 40.0, "lon_deg": -73.95});
    let q = json!({"lat_deg": 40.1, "lon_deg": -73.95});
    call(
        7,
        "route_times",
        json!({"route": {"points": [p, q]}, "speed_kn": 5.0}),
    )
}

#[test]
fn old_handshake_and_new_form_both_answer() {
    let w = World::new();
    let (key, _) = phone(&w.own());
    let server = start(&w, DeskHooks::default());

    let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25",
        "capabilities": {},
        "clientInfo": {"name": "t", "version": "1"},
    }});
    let hello = json_of(server.post(&key, None, &hello));
    assert_eq!(hello["result"]["serverInfo"]["name"], "dhruva");
    assert_eq!(hello["result"]["protocolVersion"], "2025-11-25");
    let old = Some("2025-11-25");
    let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    assert_eq!(server.post(&key, old, &ready).unwrap().0, 202);
    let ask = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"});
    let tools = json_of(server.post(&key, old, &ask));
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 19);

    let new = Some("2026-07-28");
    let tools = json_of(server.post(&key, new, &list()));
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 19);
    let (text, is_error) = said(&json_of(server.post(&key, new, &times_call())));
    assert!(!is_error, "{text}");
    assert!(text.contains("Not for primary navigation."), "{text}");
}

#[test]
fn tool_list_is_the_same_as_over_stdio() {
    let w = World::new();
    let (key, _) = phone(&w.own());
    let server = start(&w, DeskHooks::default());
    let over_stdio = w.server().ask(&list());
    let over_http = json_of(server.post(&key, Some("2026-07-28"), &list()));
    assert_eq!(over_http["result"]["tools"], over_stdio["result"]["tools"]);
}

/// Read until the server closes, and how long that took.
fn closed(mut stream: TcpStream, since: Instant) -> Duration {
    let mut rest = Vec::new();
    // A reset is a close too.
    if let Err(e) = stream.read_to_end(&mut rest) {
        assert_eq!(e.kind(), std::io::ErrorKind::ConnectionReset, "{e}");
    }
    since.elapsed()
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

#[test]
fn big_slow_and_silent_callers_are_cut_off() {
    let w = World::new();
    let (key, _) = phone(&w.own());
    let server = Arc::new(start(&w, DeskHooks::default()));
    let at = server.at;
    let bearer = format!("Bearer {key}");
    let too_big = 65 * 1024;

    // A body of 65 KiB, told or not told in advance. Only just over the limit
    // is sent: bytes the server never reads could reset the connection and
    // lose its answer.
    let mut stream = server.connect();
    let length = too_big.to_string();
    let told = [
        ("Authorization", bearer.as_str()),
        ("Content-Length", &length),
    ];
    stream.write_all(head(at, &told).as_bytes()).unwrap();
    stream.write_all(&vec![b' '; 64 * 1024 + 1]).unwrap();
    let refused = answer(&mut stream).expect("closed with no 413");
    assert_eq!(refused, (413, "Refused.".to_string()));
    let mut stream = server.connect();
    let chunked = [
        ("Authorization", bearer.as_str()),
        ("Transfer-Encoding", "chunked"),
    ];
    stream.write_all(head(at, &chunked).as_bytes()).unwrap();
    let chunk = format!("400\r\n{}\r\n", " ".repeat(1024));
    for _ in 0..64 {
        stream.write_all(chunk.as_bytes()).unwrap();
    }
    stream.write_all(b"1\r\n \r\n").unwrap();
    let refused = answer(&mut stream).expect("closed with no 413");
    assert_eq!(refused, (413, "Refused.".to_string()));

    // A head of over 16 KiB gets nothing done.
    let mut stream = server.connect();
    let long = "x".repeat(20 * 1024);
    let headers = [("Authorization", bearer.as_str()), ("X-Long", &long)];
    let _ = stream.write_all(head(at, &headers).as_bytes());
    let (status, _) = answer(&mut stream).expect("closed with no 431");
    assert_eq!(status, 431);

    // Nothing at all: 5 seconds.
    let silent = thread::spawn({
        let server = server.clone();
        move || closed(server.connect(), Instant::now())
    });
    // One byte a second: still 5 seconds for the whole head.
    let slow = thread::spawn({
        let server = server.clone();
        move || {
            let start = Instant::now();
            let mut stream = server.connect();
            let mut writer = stream.try_clone().unwrap();
            thread::spawn(move || {
                for byte in b"POST /mcp HTTP/1.1\r\nHost" {
                    if writer.write_all(&[*byte]).is_err() {
                        return;
                    }
                    thread::sleep(secs(1));
                }
            });
            assert!(answer(&mut stream).is_none());
            start.elapsed()
        }
    });
    // A head, then no body: 10 seconds.
    let stalled = thread::spawn({
        let server = server.clone();
        let headers = head(at, &[("Authorization", &bearer), ("Content-Length", "100")]);
        move || {
            let start = Instant::now();
            let mut stream = server.connect();
            stream.write_all(headers.as_bytes()).unwrap();
            closed(stream, start)
        }
    });
    for (thread, about) in [(silent, 5), (slow, 5), (stalled, 10)] {
        let took = thread.join().unwrap();
        assert!(took > secs(about - 1), "{about}: {took:?}");
        assert!(took < secs(about + 3), "{about}: {took:?}");
    }

    // After an answer, an idle connection stays 30 seconds.
    let mut stream = server.connect();
    send(&mut stream, at, Some(&key), Some("2026-07-28"), &list()).unwrap();
    json_of(answer(&mut stream));
    let took = closed(stream, Instant::now());
    assert!(took > secs(29) && took < secs(34), "{took:?}");
}

/// Whether the connection is closed by the server soon.
fn turned_away(mut stream: TcpStream) -> bool {
    stream.set_read_timeout(Some(secs(1))).unwrap();
    matches!(stream.read(&mut [0]), Ok(0))
}

#[test]
fn five_connections_from_one_device_leave_room_for_others() {
    let w = World::new();
    let (key, _) = phone(&w.own());
    let server = start(&w, DeskHooks::default());
    let from = |n| connect_from(device(n), server.at).unwrap();
    let mut held: Vec<TcpStream> = (0..4).map(|_| from(2)).collect();
    assert!(turned_away(from(2)));
    let mut other = from(3);
    send(
        &mut other,
        server.at,
        Some(&key),
        Some("2026-07-28"),
        &list(),
    )
    .unwrap();
    json_of(answer(&mut other));

    // And 16 in all: `other` is still open.
    held.extend((0..3).map(|_| from(3)));
    held.extend((0..4).map(|_| from(4)));
    held.extend((0..4).map(|_| from(5)));
    assert_eq!(held.len() + 1, 16);
    assert!(turned_away(from(6)));
}

/// Dhruva is set up, the switch is on and one app on another device is in.
fn set_up(w: &World) -> String {
    fs::create_dir_all(w.theirs()).unwrap();
    fs::write(w.theirs().join("dhruva.sqlite"), "").unwrap();
    let on = Switch {
        on: true,
        device: None,
    };
    save_switch(&w.theirs(), &on).unwrap();
    phone(&w.theirs()).0
}

fn switch_off(w: &World) {
    save_switch(&w.theirs(), &Switch::default()).unwrap();
}

/// `dhruvad serve` for a device that is not there, so that it never listens
/// whatever this computer has.
fn program(w: &World) -> Child {
    let charts = w.charts();
    w.command(&[
        "serve",
        "--device",
        "nosuchvpn0",
        "--charts",
        charts.to_str().unwrap(),
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap()
}

struct Stop(Child);

impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn looked(own: PathBuf) -> impl FnMut() -> bool {
    move || matches!(read_status(&own).map(|s| s.state), Some(VpnState::NoVpn))
}

/// What the program wrote, once it has ended.
fn output(child: &mut Child) -> (String, String) {
    let (mut out, mut err) = (String::new(), String::new());
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    (out, err)
}

#[test]
fn off_ends_the_process_in_a_second() {
    // The program: switched off while it looks for the VPN.
    let w = World::new();
    set_up(&w);
    let mut server = Stop(program(&w));
    until("no status", looked(w.own()));
    switch_off(&w);
    assert!(ended(&mut server.0, secs(1)).success());
    assert_eq!(read_status(&w.own()), None);
    assert_eq!(output(&mut server.0), (String::new(), String::new()));
    // Started while off: it says what to do.
    let mut again = Stop(program(&w));
    assert!(ended(&mut again.0, secs(5)).success());
    let (out, err) = output(&mut again.0);
    let how = "Turn on Allow over a VPN in Dhruva, Settings › Connected apps.\n";
    assert_eq!((out.as_str(), err.as_str()), (how, ""));

    // With a call at work: the connection closes and no answer comes.
    let w = World::new();
    let key = set_up(&w);
    let (at_work, working) = channel();
    let server = start(
        &w,
        DeskHooks {
            before_work: Some(Arc::new(move || {
                let _ = at_work.send(());
                thread::sleep(secs(10));
            })),
            ..DeskHooks::default()
        },
    );
    let mut stream = server.connect();
    send(
        &mut stream,
        server.at,
        Some(&key),
        Some("2026-07-28"),
        &times_call(),
    )
    .unwrap();
    working.recv_timeout(WAIT).unwrap();
    let start = Instant::now();
    switch_off(&w);
    assert!(answer(&mut stream).is_none());
    server.ended.lock().unwrap().recv_timeout(WAIT).unwrap();
    assert!(start.elapsed() < secs(1), "{:?}", start.elapsed());
    assert!(TcpStream::connect(server.at).is_err());
}

#[test]
fn second_server_leaves_the_first_alone() {
    let w = World::new();
    let mut first = Stop(program(&w));
    until("no status", looked(w.own()));
    let mut second = Stop(program(&w));
    assert!(ended(&mut second.0, secs(10)).success());
    assert_eq!(output(&mut second.0), (String::new(), String::new()));
    assert!(first.0.try_wait().unwrap().is_none());
    assert!(looked(w.own())());
}

#[test]
fn killed_server_leaves_no_status_behind() {
    let w = World::new();
    let mut server = Stop(program(&w));
    until("no status", looked(w.own()));
    server.0.kill().unwrap();
    server.0.wait().unwrap();
    assert_eq!(read_status(&w.own()), None);
    // And the next one starts.
    let _next = Stop(program(&w));
    until("no status", looked(w.own()));
}

/// Every file below `folder`, with its bytes.
fn files(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut all = Vec::new();
    for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
        let path = entry.path();
        if path.is_dir() {
            all.extend(files(&path));
        } else if entry.file_type().unwrap().is_file() {
            all.push((path.clone(), fs::read(path).unwrap()));
        }
    }
    all
}

#[test]
fn no_key_in_output_status_or_look_ups() {
    let w = World::new();
    let (key, hash) = phone(&w.own());
    let server = start(&w, DeskHooks::default());
    let new = Some("2026-07-28");
    said(&json_of(server.post(&key, new, &times_call())));
    let wrong = VpnKey::make().unwrap().shown();
    let (status, body) = server.post(&wrong, new, &times_call()).unwrap();
    assert_eq!((status, body.as_str()), (401, "Refused."));

    let secrets: HashSet<String> = [&key, &wrong]
        .into_iter()
        .flat_map(|k| [k.clone(), k.replace('-', "")])
        .chain([hash, VpnKey::parse(&wrong).unwrap().sha256()])
        .collect();
    let mut seen = HashSet::new();
    for (path, bytes) in files(&w.own()) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        // The list holds the hash: that is what it is for.
        if name == "connected_apps.json" {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        for secret in &secrets {
            assert!(!text.contains(secret.as_str()), "{}", path.display());
        }
        seen.insert(path);
    }
    // The status and the look-ups were among them.
    assert!(
        seen.iter().any(|p| p.ends_with("vpn-status.json")),
        "{seen:?}"
    );
    assert!(
        seen.iter()
            .any(|p| p.to_string_lossy().contains("look-ups")),
        "{seen:?}"
    );
}

#[test]
fn without_a_vpn_nothing_listens() {
    let w = World::new();
    let server = Stop(program(&w));
    until("no status", looked(w.own()));
    let pid = server.0.id();
    let sockets: HashSet<String> = fs::read_dir(format!("/proc/{pid}/fd"))
        .unwrap()
        .filter_map(|f| fs::read_link(f.unwrap().path()).ok())
        .filter_map(|l| {
            let l = l.to_string_lossy().into_owned();
            Some(l.strip_prefix("socket:[")?.strip_suffix(']')?.to_string())
        })
        .collect();
    for table in ["tcp", "tcp6"] {
        let text = match fs::read_to_string(format!("/proc/{pid}/net/{table}")) {
            Ok(text) => text,
            // A computer may have IPv6 switched off.
            Err(_) if table == "tcp6" => continue,
            Err(e) => panic!("{table}: {e}"),
        };
        for line in text.lines().skip(1) {
            let inode = line.split_whitespace().nth(9).unwrap();
            assert!(!sockets.contains(inode), "{table}: {line}");
        }
    }
}

#[test]
fn a_device_never_holds_more_than_four_checks() {
    let w = World::new();
    set_up(&w);
    // Dhruva's gate hears the question and says nothing: each check waits.
    let gate = UnixListener::bind(w.theirs().join("ai.sock")).unwrap();
    let server = start(&w, DeskHooks::default());
    let held: Vec<TcpStream> = (0..4)
        .map(|_| {
            let mut stream = server.connect();
            let unknown = VpnKey::make().unwrap().shown();
            send(&mut stream, server.at, Some(&unknown), None, &list()).unwrap();
            stream
        })
        .collect();
    let question = gate.accept().unwrap();
    // The callers go; their checks go on, and keep their places.
    drop(held);
    thread::sleep(Duration::from_millis(300));
    assert!(turned_away(server.connect()));
    drop(question);
}

#[test]
fn an_ignored_device_is_closed_as_it_connects() {
    let w = World::new();
    phone(&w.own());
    let server = start(&w, DeskHooks::default());
    for _ in 0..20 {
        let wrong = VpnKey::make().unwrap().shown();
        server.post(&wrong, None, &list()).unwrap();
    }
    // Before it has sent anything.
    assert!(turned_away(server.connect()));
}

#[test]
fn another_folder_does_not_get_round_the_switch() {
    let w = World::new();
    set_up(&w);
    switch_off(&w);
    let elsewhere = w.tmp.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let mut server = Stop(
        w.command(&[
            "serve",
            "--device",
            "nosuchvpn0",
            "--dhruva-data",
            elsewhere.to_str().unwrap(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap(),
    );
    assert!(ended(&mut server.0, secs(5)).success());
    let (out, err) = output(&mut server.0);
    let how = "Turn on Allow over a VPN in Dhruva, Settings › Connected apps.\n";
    assert_eq!((out.as_str(), err.as_str()), (how, ""));
}

#[test]
fn off_ends_in_a_second_with_a_chart_engine_open() {
    let w = World::new();
    // Dhruva's data file, as Dhruva makes it.
    let mut cfg = EngineConfig::new(w.theirs(), Vec::new());
    cfg.no_tick_thread = true;
    cfg.plugins_disabled = true;
    let engine = Engine::open(cfg).unwrap();
    assert!(engine.wait_for_data_open(WAIT));
    drop(engine);
    let on = Switch {
        on: true,
        device: None,
    };
    save_switch(&w.theirs(), &on).unwrap();
    let key = phone(&w.theirs()).0;
    let cell = CellSpec {
        name: "DH5TEST1".into(),
        depare_m: (10.0, 20.0),
        ..CellSpec::default()
    };
    write_cell(&w.charts().join("DH5TEST1.000"), cell);
    let server = start(&w, DeskHooks::default());
    let args = json!({"point": {"lat_deg": 40.02, "lon_deg": -73.95}});
    let ask = call(3, "chart_at", args);
    let (text, is_error) = said(&json_of(server.post(&key, Some("2026-07-28"), &ask)));
    assert!(!is_error && text.contains("DH5TEST1"), "{text}");
    let start = Instant::now();
    switch_off(&w);
    server.ended.lock().unwrap().recv_timeout(WAIT).unwrap();
    assert!(start.elapsed() < secs(1), "{:?}", start.elapsed());
}
