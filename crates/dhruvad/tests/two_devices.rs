// SPDX-License-Identifier: GPL-3.0-or-later

//! The built program on one "device" and an AI app on another: two network
//! namespaces, joined by `support/two_devices.py`. Needs root and
//! `/dev/net/tun`, so these run only with `DHRUVA_TEST_NETNS=1`.

mod support;

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::fd::AsFd;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use dhruva_ai_tools::gate::{Allow, code};
use dhruva_ai_tools::pairing::{PairingEvent, Window};
use dhruva_ai_tools::vpn::{Found, Switch, VpnKey, VpnState, read_status, save_switch};
use dhruva_engine::{Engine, EngineConfig};
use rustix::process::{Pid, Signal, kill_process};
use rustix::thread::{LinkNameSpaceType, move_into_link_name_space};
use serde_json::{Value, json};
use socket2::{Domain, Socket, Type};
use support::http::*;
use support::*;

const SERVER: &str = "100.64.0.1:8725";
const PHONE: &str = "100.64.0.2";

/// The two devices.
struct Net {
    control: Child,
    say: ChildStdin,
    hear: BufReader<ChildStdout>,
    a: String,
    b: String,
}

impl Drop for Net {
    fn drop(&mut self) {
        // The namespaces go with it.
        let _ = self.control.kill();
        let _ = self.control.wait();
    }
}

impl Net {
    /// `None` without `DHRUVA_TEST_NETNS=1`. With it, anything missing fails.
    fn new(test: &str) -> Option<Net> {
        if std::env::var("DHRUVA_TEST_NETNS").as_deref() != Ok("1") {
            // Not `eprintln!`: the test runner would keep that to itself.
            let _ = writeln!(
                io::stderr(),
                "SKIPPED {test}: set DHRUVA_TEST_NETNS=1 and run as root."
            );
            return None;
        }
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/two_devices.py");
        let mut control = Command::new("python3")
            .args(["-I", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let say = control.stdin.take().unwrap();
        let mut hear = BufReader::new(control.stdout.take().unwrap());
        let mut line = String::new();
        hear.read_line(&mut line).unwrap();
        let (a, b) = line
            .trim()
            .split_once(' ')
            .expect("the two devices could not be made: is this root, with /dev/net/tun?");
        let (a, b) = (a.to_string(), b.to_string());
        Some(Net {
            control,
            say,
            hear,
            a,
            b,
        })
    }

    /// Change a device of the server's.
    fn change(&mut self, what: &str) {
        writeln!(self.say, "{what}").unwrap();
        let mut line = String::new();
        self.hear.read_line(&mut line).unwrap();
        assert_eq!(line.trim(), "done", "{what}");
    }
}

/// Run `f` on a thread that is in the namespace at `path`. Sockets it makes
/// stay there.
fn inside<T: Send>(path: &str, f: impl FnOnce() -> T + Send) -> T {
    thread::scope(|scope| {
        scope
            .spawn(|| {
                let namespace = File::open(path).unwrap();
                move_into_link_name_space(namespace.as_fd(), Some(LinkNameSpaceType::Network))
                    .unwrap();
                f()
            })
            .join()
            .unwrap()
    })
}

fn at(text: &str) -> SocketAddr {
    text.parse().unwrap()
}

/// A connection made in the namespace at `path`, through `device` if given.
fn connect(path: &str, to: &str, device: Option<&str>) -> io::Result<TcpStream> {
    inside(path, || {
        let socket = Socket::new(Domain::IPV4, Type::STREAM, None)?;
        if let Some(device) = device {
            socket.bind_device(Some(device.as_bytes()))?;
        }
        socket.connect_timeout(&at(to).into(), Duration::from_secs(2))?;
        let stream = TcpStream::from(socket);
        stream.set_read_timeout(Some(WAIT))?;
        Ok(stream)
    })
}

/// One call from the other device to `to`. `None`: nobody answers.
fn post(net: &Net, to: &str, key: Option<&str>, message: &Value) -> Option<(u16, String)> {
    let mut stream = connect(&net.b, to, None).ok()?;
    send(&mut stream, at(to), key, Some("2026-07-28"), message).ok()?;
    answer(&mut stream)
}

/// Whether the server answers the other device at `to`: without a key that is
/// "Refused.", which needs nothing set up.
fn answers(net: &Net, to: &str) -> bool {
    let got = post(net, to, None, &list());
    if let Some(got) = &got {
        assert_eq!(got, &(401, "Refused.".to_string()));
    }
    got.is_some()
}

struct Server {
    child: Child,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    /// `dhruvad serve --device ts0` on the first device.
    fn start(net: &Net, w: &World) -> Server {
        Server::with(net, w, &["--device", "ts0"])
    }

    /// `dhruvad serve` with `more` on the first device.
    fn with(net: &Net, w: &World, more: &[&str]) -> Server {
        let charts = w.charts();
        let tides = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../dhruva-tides/tests/fixtures/idx"
        );
        let child = Command::new("nsenter")
            .arg(format!("--net={}", net.a))
            .arg(env!("CARGO_BIN_EXE_dhruvad"))
            .arg("serve")
            .args(more)
            .args(["--charts", charts.to_str().unwrap(), "--tides", tides])
            .env("XDG_DATA_HOME", w.tmp.path().join("data"))
            .env("HOME", w.tmp.path().join("home"))
            .env_remove("DHRUVA_CHART_DIRS")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        Server { child }
    }

    fn signal(&self, signal: Signal) {
        kill_process(Pid::from_child(&self.child), signal).unwrap();
    }

    /// End it, and give all it wrote.
    fn output(mut self) -> String {
        let _ = self.child.kill();
        let mut all = String::new();
        let out = self.child.stdout.take().unwrap();
        let err = self.child.stderr.take().unwrap();
        out.chain(err).read_to_string(&mut all).unwrap();
        all
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < WAIT, "{what}");
        thread::sleep(Duration::from_millis(50));
    }
}

fn state(w: &World) -> Option<VpnState> {
    read_status(&w.own()).map(|s| s.state)
}

fn on(address: &str) -> VpnState {
    VpnState::On {
        url: format!("http://{address}/mcp"),
        device: "ts0".into(),
    }
}

/// Dhruva is set up on the first device, with the switch on.
fn set_up_dhruva(w: &World) {
    let mut cfg = EngineConfig::new(w.theirs(), Vec::new());
    cfg.no_tick_thread = true;
    cfg.plugins_disabled = true;
    let engine = Engine::open(cfg).unwrap();
    assert!(engine.wait_for_data_open(WAIT));
    drop(engine);
    let switch = Switch {
        on: true,
        device: None,
    };
    save_switch(&w.theirs(), &switch).unwrap();
}

/// A server that listens on the first device, on a computer without Dhruva.
fn listening(net: &Net) -> (World, Server) {
    let w = World::new();
    let server = Server::start(net, &w);
    until("not listening", || state(&w) == Some(on(SERVER)));
    (w, server)
}

#[test]
fn the_other_device_connects_after_a_yes() {
    let Some(net) = Net::new("the_other_device_connects_after_a_yes") else {
        return;
    };
    let w = World::new();
    set_up_dhruva(&w);
    let server = Server::start(&net, &w);
    until("not listening", || state(&w) == Some(on(SERVER)));

    // Dhruva: the person asks for a key and waits for the app.
    let (tell, events) = channel();
    let window = Window::open(&w.theirs(), tell).unwrap();
    let key = VpnKey::make().unwrap();
    window.expect("Phone", &key).unwrap();
    let key_shown = key.shown();

    let args = json!({"point": {"lat_deg": -12.25, "lon_deg": -61.5}});
    let tides = call(1, "tides", args);
    let ask = || said(&json_of(post(&net, SERVER, Some(&key_shown), &tides)));
    // Before the yes: the tool list, and the code.
    let tools = json_of(post(&net, SERVER, Some(&key_shown), &list()));
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 19);
    let shown = code(&key.sha256());
    let (text, is_error) = ask();
    assert!(is_error && text.contains(&shown), "{text}");
    let PairingEvent::Request { id, device, .. } = events.recv_timeout(WAIT).unwrap() else {
        panic!("shut");
    };
    assert_eq!(device, Some(PHONE.parse().unwrap()));
    let none = Allow {
        routes: false,
        position: false,
    };
    window.answer(id, Some(none)).unwrap();
    drop(window);

    let mut answer = ask();
    until("the charts are not ready", || {
        answer = ask();
        !answer.0.starts_with("Still")
    });
    assert!(!answer.1, "{}", answer.0);
    assert!(answer.0.contains("Testport"), "{}", answer.0);

    let written = server.output();
    assert!(!written.contains(&key_shown), "{written}");
    assert!(!written.contains(&key_shown.replace('-', "")), "{written}");
    assert!(!written.contains(&key.sha256()), "{written}");
}

#[test]
fn the_other_network_gets_no_answer() {
    let Some(net) = Net::new("the_other_network_gets_no_answer") else {
        return;
    };
    let (_w, _server) = listening(&net);
    assert!(answers(&net, SERVER));
    // The way there is open: a socket tied to no device is reached.
    let open = inside(&net.a, || TcpListener::bind("0.0.0.0:9999").unwrap());
    let through = connect(&net.b, "100.64.0.1:9999", Some("other0"));
    let (_, from) = open.accept().unwrap();
    assert_eq!(from.ip().to_string(), "192.168.9.2");
    drop(through.unwrap());
    // The server's is not.
    let got = connect(&net.b, SERVER, Some("other0"));
    assert!(got.is_err(), "{got:?}");
    // Nor on the other network's own address.
    let got = connect(&net.b, "192.168.9.1:8725", Some("other0"));
    assert!(got.is_err(), "{got:?}");
}

#[test]
fn this_computer_itself_is_refused_and_noted() {
    let Some(net) = Net::new("this_computer_itself_is_refused_and_noted") else {
        return;
    };
    let (w, _server) = listening(&net);
    assert!(!read_status(&w.own()).unwrap().forwarded);
    let key = VpnKey::make().unwrap().shown();
    let mut stream = connect(&net.a, SERVER, None).unwrap();
    send(&mut stream, at(SERVER), Some(&key), None, &list()).unwrap();
    assert!(answer(&mut stream).is_none());
    until("not noted", || {
        read_status(&w.own()).is_some_and(|s| s.forwarded)
    });
}

#[test]
fn vpn_down_closes_and_up_listens_again() {
    let Some(mut net) = Net::new("vpn_down_closes_and_up_listens_again") else {
        return;
    };
    let (w, _server) = listening(&net);
    let mut held = connect(&net.b, SERVER, None).unwrap();
    net.change("down ts0");
    until("still on", || state(&w) == Some(VpnState::NoVpn));
    assert!(connect(&net.b, SERVER, None).is_err());
    net.change("up ts0");
    until("not back", || state(&w) == Some(on(SERVER)));
    assert!(answers(&net, SERVER));
    // The connection from before was closed, though the packet may have been
    // lost while the device was down.
    let _ = held.write_all(b"x");
    let mut rest = Vec::new();
    match held.read_to_end(&mut rest) {
        Ok(_) => assert!(rest.is_empty()),
        Err(e) => assert_eq!(e.kind(), io::ErrorKind::ConnectionReset, "{e}"),
    }
}

#[test]
fn a_new_device_of_the_same_name_is_noticed() {
    let Some(mut net) = Net::new("a_new_device_of_the_same_name_is_noticed") else {
        return;
    };
    let (_w, server) = listening(&net);
    assert!(answers(&net, SERVER));
    // Stopped meanwhile, the server never sees the device gone: all that
    // differs is its number.
    server.signal(Signal::STOP);
    net.change("again ts0 100.64.0.1");
    server.signal(Signal::CONT);
    until("the old socket was kept", || answers(&net, SERVER));
}

#[test]
fn a_changed_address_moves_the_server() {
    let Some(mut net) = Net::new("a_changed_address_moves_the_server") else {
        return;
    };
    let (w, _server) = listening(&net);
    net.change("address ts0 100.64.0.7");
    until("not moved", || state(&w) == Some(on("100.64.0.7:8725")));
    assert!(answers(&net, "100.64.0.7:8725"));
    assert!(!answers(&net, SERVER));
}

/// A VPN that is not Tailscale waits until the person picks it in Dhruva.
#[test]
fn a_vpn_picked_in_dhruva_is_used() {
    let Some(net) = Net::new("a_vpn_picked_in_dhruva_is_used") else {
        return;
    };
    let w = World::new();
    set_up_dhruva(&w);
    let _server = Server::with(&net, &w, &[]);
    let ts = Found {
        device: "ts0".into(),
        address: "100.64.0.1".parse().unwrap(),
    };
    until("no choice", || {
        state(&w) == Some(VpnState::Choose(vec![ts.clone()]))
    });
    assert!(connect(&net.b, SERVER, None).is_err());
    let picked = Switch {
        on: true,
        device: Some(ts),
    };
    save_switch(&w.theirs(), &picked).unwrap();
    until("not listening", || state(&w) == Some(on(SERVER)));
    assert!(answers(&net, SERVER));
}

#[test]
fn a_taken_port_is_said_and_tried_again() {
    let Some(net) = Net::new("a_taken_port_is_said_and_tried_again") else {
        return;
    };
    let other = inside(&net.a, || TcpListener::bind(SERVER).unwrap());
    let w = World::new();
    let _server = Server::start(&net, &w);
    until("not told", || state(&w) == Some(VpnState::PortInUse));
    drop(other);
    until("not tried again", || state(&w) == Some(on(SERVER)));
    assert!(answers(&net, SERVER));
}
