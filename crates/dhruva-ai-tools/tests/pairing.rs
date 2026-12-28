// SPDX-License-Identifier: GPL-3.0-or-later

//! The socket: nothing happens with the gate shut, and no caller can get in
//! without a person's yes.

use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::net::IpAddr;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use dhruva_ai_tools::gate::{Allow, AppKey, GateError, Grants, Via, code};
use dhruva_ai_tools::pairing::{Asked, PairingEvent, Window, ask, ask_vpn};
use dhruva_ai_tools::vpn::VpnKey;
use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
use uuid::Uuid;

const WAIT: Duration = Duration::from_secs(5);

fn key(n: u8) -> AppKey {
    AppKey::from_bytes([n; 32])
}

fn me() -> u32 {
    rustix::process::getuid().as_raw()
}

fn sock(folder: &Path) -> PathBuf {
    folder.join("ai.sock")
}

fn open(folder: &Path) -> (Window, Receiver<PairingEvent>) {
    let (tx, rx) = channel();
    (Window::open(folder, tx).unwrap(), rx)
}

/// The next event, which must be a request: its id, name and code.
fn request(events: &Receiver<PairingEvent>) -> (Uuid, String, String) {
    match events.recv_timeout(WAIT).unwrap() {
        PairingEvent::Request { id, name, code, .. } => (id, name, code),
        PairingEvent::Closed => panic!("closed"),
    }
}

fn waiting(key: &AppKey) -> Asked {
    Asked::Waiting {
        code: code(&key.sha256()),
    }
}

fn line(name: &str, hash: &str) -> String {
    format!("{{\"v\":1,\"name\":\"{name}\",\"key_sha256\":\"{hash}\"}}\n")
}

/// Send raw text and read what comes back until the gate closes the line.
fn send(folder: &Path, text: &[u8]) -> String {
    let mut stream = UnixStream::connect(sock(folder)).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    let _ = stream.write_all(text);
    let mut reply = Vec::new();
    // A reset counts as closed too; a time-out does not.
    if let Err(e) = stream.read_to_end(&mut reply) {
        assert_eq!(e.kind(), std::io::ErrorKind::ConnectionReset, "{e}");
    }
    String::from_utf8(reply).unwrap()
}

#[test]
fn shut_gate_has_no_socket_and_says_shut() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(ask(dir.path(), "A", &key(1)), Asked::Shut);
    assert!(!sock(dir.path()).exists());
    assert_eq!(ask(&dir.path().join("none"), "A", &key(1)), Asked::Shut);

    let (window, events) = open(dir.path());
    let meta = fs::symlink_metadata(sock(dir.path())).unwrap();
    assert!(meta.file_type().is_socket());
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    drop(window);
    assert!(!sock(dir.path()).exists());
    assert_eq!(events.recv_timeout(WAIT).unwrap(), PairingEvent::Closed);
    assert_eq!(ask(dir.path(), "A", &key(1)), Asked::Shut);
}

#[test]
fn allow_then_find_works_after_the_window_closes() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let (window, events) = open(dir.path());
    assert_eq!(
        ask(dir.path(), " My\u{202e} AI app ", &key(1)),
        waiting(&key(1))
    );
    let (id, name, shown) = request(&events);
    assert_eq!(name, "My AI app");
    assert_eq!(shown, code(&key(1).sha256()));
    assert!(grants.find(&key(1)).is_none(), "asking gives nothing");

    assert!(matches!(
        window.answer(Uuid::new_v4(), Some(Allow::default())),
        Err(GateError::NoRequest)
    ));
    assert!(grants.find(&key(1)).is_none());

    let allow = Allow {
        routes: true,
        position: false,
    };
    window.answer(id, Some(allow)).unwrap();
    assert!(matches!(
        window.answer(id, Some(allow)),
        Err(GateError::NoRequest)
    ));
    drop(window);
    let app = grants.find(&key(1)).unwrap();
    assert_eq!((app.name.as_str(), app.allow), ("My AI app", allow));
}

#[test]
fn a_yes_that_cannot_be_saved_lets_nobody_in() {
    let dir = tempfile::tempdir().unwrap();
    let (window, events) = open(dir.path());
    ask(dir.path(), "A", &key(1));
    let (id, ..) = request(&events);
    // The list can't be replaced: its temporary file is in the way.
    fs::create_dir(dir.path().join("connected_apps.json.tmp")).unwrap();
    assert!(window.answer(id, Some(Allow::default())).is_err());
    assert!(Grants::at(dir.path()).find(&key(1)).is_none());
}

#[test]
fn refused_stays_refused_until_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let (window, events) = open(dir.path());
    ask(dir.path(), "A", &key(1));
    let (id, ..) = request(&events);
    window.answer(id, None).unwrap();
    assert_eq!(ask(dir.path(), "A", &key(1)), Asked::Refused);
    assert_eq!(ask(dir.path(), "new name", &key(1)), Asked::Refused);
    assert!(events.try_recv().is_err(), "no new request");
    assert!(Grants::at(dir.path()).find(&key(1)).is_none());
    drop(window);

    let (_window, events) = open(dir.path());
    assert_eq!(ask(dir.path(), "A", &key(1)), waiting(&key(1)));
    request(&events);
}

#[test]
fn a_second_request_is_busy_and_does_not_replace_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let (window, events) = open(dir.path());
    assert_eq!(ask(dir.path(), "First", &key(1)), waiting(&key(1)));
    let (id, ..) = request(&events);
    assert_eq!(ask(dir.path(), "Second", &key(2)), Asked::Busy);
    // The first app asking again is the same request.
    assert_eq!(ask(dir.path(), "First", &key(1)), waiting(&key(1)));
    assert!(events.try_recv().is_err());

    window.answer(id, Some(Allow::default())).unwrap();
    let grants = Grants::at(dir.path());
    assert!(grants.find(&key(1)).is_some());
    assert!(grants.find(&key(2)).is_none());

    assert_eq!(ask(dir.path(), "Second", &key(2)), waiting(&key(2)));
    let (_, name, _) = request(&events);
    assert_eq!(name, "Second");
}

#[test]
fn closes_by_itself_after_ten_minutes() {
    let dir = tempfile::tempdir().unwrap();
    let secs = Arc::new(AtomicU64::new(1000));
    let clock = secs.clone();
    let (tx, events) = channel();
    let window = Window::open_with_clock(dir.path(), tx, me(), move || {
        Duration::from_secs(clock.load(Ordering::SeqCst))
    })
    .unwrap();

    secs.store(1000 + 599, Ordering::SeqCst);
    assert_eq!(ask(dir.path(), "A", &key(1)), waiting(&key(1)));
    let (id, ..) = request(&events);

    secs.store(1000 + 600, Ordering::SeqCst);
    // A yes that comes too late counts for nothing.
    assert!(matches!(
        window.answer(id, Some(Allow::default())),
        Err(GateError::Shut)
    ));
    assert!(Grants::at(dir.path()).find(&key(1)).is_none());
    assert_eq!(events.recv_timeout(WAIT).unwrap(), PairingEvent::Closed);
    assert!(!sock(dir.path()).exists());
    assert_eq!(ask(dir.path(), "A", &key(1)), Asked::Shut);

    // Another window can open while the old one is still held.
    let (_next, _events) = open(dir.path());
    assert_eq!(ask(dir.path(), "B", &key(2)), waiting(&key(2)));
    drop(window);
    assert!(sock(dir.path()).exists(), "not the old window's socket");
}

#[test]
fn a_late_caller_gets_nothing_even_before_the_window_notices() {
    let dir = tempfile::tempdir().unwrap();
    let secs = Arc::new(AtomicU64::new(0));
    let clock = secs.clone();
    let (tx, events) = channel();
    let _window = Window::open_with_clock(dir.path(), tx, me(), move || {
        Duration::from_secs(clock.load(Ordering::SeqCst))
    })
    .unwrap();
    secs.store(10_000, Ordering::SeqCst);
    assert_ne!(ask(dir.path(), "A", &key(1)), waiting(&key(1)));
    assert_eq!(events.recv_timeout(WAIT).unwrap(), PairingEvent::Closed);
}

#[test]
fn flood_nonsense_and_a_silent_caller_do_not_block_an_honest_one() {
    let dir = tempfile::tempdir().unwrap();
    let (_window, events) = open(dir.path());
    let good = key(9).sha256();
    let long = line(&"x".repeat(5000), &good);
    let nonsense: [&[u8]; 8] = [
        b"hello\n",
        b"{\"v\":2,\"name\":\"a\",\"key_sha256\":\"00\"}\n",
        b"{\"v\":1,\"name\":\"a\",\"key_sha256\":\"00\"}\n",
        b"{\"v\":1,\"name\":\"a\"}\n",
        b"\xff\xfe\n",
        b"\n",
        b"[1,2,3]\n",
        long.as_bytes(),
    ];
    let mut held = Vec::new();
    for i in 0..1000 {
        let mut stream = UnixStream::connect(sock(dir.path())).unwrap();
        match i % 10 {
            // Silent, and kept open.
            0 => held.push(stream),
            // Half a line, then nothing.
            1 => {
                let _ = stream.write_all(b"{\"v\":1,");
                held.push(stream);
            }
            n => {
                let _ = stream.write_all(nonsense[n - 2]);
            }
        }
    }
    let start = Instant::now();
    assert_eq!(ask(dir.path(), "Honest", &key(1)), waiting(&key(1)));
    assert!(start.elapsed() < Duration::from_secs(3));
    let (_, name, _) = request(&events);
    assert_eq!(name, "Honest", "nothing else became a request");
    assert!(events.try_recv().is_err());
}

#[test]
fn an_honest_app_is_answered_while_the_flood_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let (_window, events) = open(dir.path());
    let stop = AtomicBool::new(false);
    let sent = AtomicU64::new(0);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                // Some are kept open and silent, the others send nonsense.
                let mut held = VecDeque::new();
                let address = SocketAddrUnix::new(sock(dir.path())).unwrap();
                while !stop.load(Ordering::SeqCst) {
                    // Never waits, so it takes each place as it comes free.
                    let socket = rustix::net::socket_with(
                        AddressFamily::UNIX,
                        SocketType::STREAM,
                        SocketFlags::NONBLOCK,
                        None,
                    )
                    .unwrap();
                    if rustix::net::connect(&socket, &address).is_err() {
                        continue;
                    }
                    let mut stream = UnixStream::from(socket);
                    if sent.fetch_add(1, Ordering::SeqCst) % 2 == 0 {
                        let _ = stream.write_all(b"hello\n");
                    }
                    held.push_back(stream);
                    if held.len() > 40 {
                        held.pop_front();
                    }
                }
            });
        }
        while sent.load(Ordering::SeqCst) < 200 {
            std::thread::yield_now();
        }
        let start = Instant::now();
        let asked = ask(dir.path(), "Honest", &key(1));
        let took = start.elapsed();
        let before = sent.load(Ordering::SeqCst);
        // The flood was still going when the answer came.
        while sent.load(Ordering::SeqCst) < before + 20 {
            std::thread::yield_now();
        }
        stop.store(true, Ordering::SeqCst);
        assert_eq!(asked, waiting(&key(1)));
        assert!(took < Duration::from_secs(3), "{took:?}");
    });
    let (_, name, _) = request(&events);
    assert_eq!(name, "Honest");
}

#[test]
fn a_gate_nobody_is_watching_shuts() {
    let dir = tempfile::tempdir().unwrap();
    let (window, events) = open(dir.path());
    drop(events);
    assert_ne!(ask(dir.path(), "A", &key(1)), waiting(&key(1)));
    let start = Instant::now();
    while sock(dir.path()).exists() {
        assert!(start.elapsed() < WAIT, "the socket is still there");
        std::thread::yield_now();
    }
    assert_eq!(ask(dir.path(), "A", &key(1)), Asked::Shut);
    assert!(matches!(
        window.answer(Uuid::new_v4(), Some(Allow::default())),
        Err(GateError::Shut)
    ));
}

#[test]
fn nonsense_and_long_lines_get_no_answer_and_silence_is_cut_off() {
    let dir = tempfile::tempdir().unwrap();
    let (_window, events) = open(dir.path());
    let hash = key(1).sha256();
    assert_eq!(send(dir.path(), b"nonsense\n"), "");
    assert_eq!(
        send(dir.path(), line(&"x".repeat(5000), &hash).as_bytes()),
        ""
    );
    let extra = line("A", &hash).replace("\"v\":1", "\"v\":1,\"allow\":true");
    assert_eq!(send(dir.path(), extra.as_bytes()), "");
    let start = Instant::now();
    assert_eq!(send(dir.path(), b"{\"v\":1,"), "");
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "2 seconds to send"
    );
    assert!(events.try_recv().is_err());

    assert_eq!(
        send(dir.path(), line("A", &hash).as_bytes()),
        "{\"v\":1,\"state\":\"waiting\"}\n"
    );
}

#[test]
fn ask_gives_up_on_a_socket_that_says_nothing_or_nonsense() {
    let dir = tempfile::tempdir().unwrap();
    let listener = UnixListener::bind(sock(dir.path())).unwrap();
    let start = Instant::now();
    assert_eq!(ask(dir.path(), "A", &key(1)), Asked::Busy);
    let took = start.elapsed();
    assert!(took >= Duration::from_secs(1) && took < Duration::from_secs(3));

    for reply in ["{\"v\":1,\"state\":\"allowed\"}\n", "{\"v\":2}\n", "yes\n"] {
        let listener = listener.try_clone().unwrap();
        let other = std::thread::spawn(move || {
            // The first caller in the queue is the silent one from above.
            loop {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(WAIT)).unwrap();
                let mut buf = [0; 4096];
                let n = stream.read(&mut buf).unwrap();
                if stream.write_all(reply.as_bytes()).is_ok() && n > 0 {
                    break;
                }
            }
        });
        assert_eq!(ask(dir.path(), "A", &key(1)), Asked::Shut, "{reply}");
        other.join().unwrap();
    }
}

#[test]
fn second_dhruva_window_leaves_a_live_socket_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (_window, events) = open(dir.path());
    let (tx, _rx) = channel();
    let err = Window::open(dir.path(), tx).err().unwrap();
    assert_eq!(err.to_string(), "Another Dhruva window has this open.");
    assert_eq!(ask(dir.path(), "A", &key(1)), waiting(&key(1)));
    request(&events);

    // A live socket made by someone else is left alone too.
    let other = tempfile::tempdir().unwrap();
    let _listener = UnixListener::bind(sock(other.path())).unwrap();
    let (tx, _rx) = channel();
    assert!(matches!(
        Window::open(other.path(), tx),
        Err(GateError::AnotherWindow)
    ));
    assert!(sock(other.path()).exists());
}

#[test]
fn a_socket_left_by_a_crash_is_replaced_and_other_files_are_not() {
    let dir = tempfile::tempdir().unwrap();
    drop(UnixListener::bind(sock(dir.path())).unwrap());
    assert!(sock(dir.path()).exists());
    assert_eq!(ask(dir.path(), "A", &key(1)), Asked::Shut);
    let (window, _events) = open(dir.path());
    assert_eq!(ask(dir.path(), "A", &key(1)), waiting(&key(1)));
    drop(window);

    fs::write(sock(dir.path()), "a file").unwrap();
    let (tx, _rx) = channel();
    assert!(Window::open(dir.path(), tx).is_err());
    assert_eq!(fs::read_to_string(sock(dir.path())).unwrap(), "a file");
}

#[test]
fn a_window_removes_only_its_own_socket() {
    let dir = tempfile::tempdir().unwrap();
    let (window, _events) = open(dir.path());
    fs::remove_file(sock(dir.path())).unwrap();
    fs::write(sock(dir.path()), "someone else's").unwrap();
    drop(window);
    assert!(sock(dir.path()).exists());
}

#[test]
fn a_long_data_folder_path_works() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("a".repeat(100)).join("b".repeat(100));
    let (window, events) = open(&data);
    assert!(sock(&data).as_os_str().len() > 107);
    let meta = fs::symlink_metadata(sock(&data)).unwrap();
    assert!(meta.file_type().is_socket());
    assert_eq!(ask(&data, "A", &key(1)), waiting(&key(1)));
    let (id, ..) = request(&events);
    window.answer(id, Some(Allow::default())).unwrap();
    assert!(Grants::at(&data).find(&key(1)).is_some());
    drop(window);
    assert!(!sock(&data).exists());
    assert_eq!(ask(&data, "A", &key(1)), Asked::Shut);
}

/// The other half of `another_user_is_not_heard`, run as another user.
#[test]
fn other_user_child() {
    let Some(folder) = std::env::var_os("DHRUVA_PAIRING_CHILD") else {
        return;
    };
    let folder = Path::new(&folder);
    // It does get through to the socket, and is closed there.
    assert_eq!(send(folder, line("Other", &key(5).sha256()).as_bytes()), "");
    assert_eq!(ask(folder, "Other", &key(5)), Asked::Busy);
}

#[test]
fn another_user_is_not_heard() {
    // Only root can start a process as someone else. CI's root step sets
    // DHRUVA_TEST_NETNS, and there this fails rather than skips.
    if !rustix::process::getuid().is_root() {
        assert!(
            std::env::var_os("DHRUVA_TEST_NETNS").is_none(),
            "this test needs root"
        );
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (_window, events) = open(dir.path());
    // Open the file permissions, so that only the caller check is left.
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(sock(dir.path()), fs::Permissions::from_mode(0o666)).unwrap();
    let exe = dir.path().join("test-program");
    fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
    let status = Command::new(&exe)
        .args(["other_user_child", "--exact"])
        .env("DHRUVA_PAIRING_CHILD", dir.path())
        .current_dir(dir.path())
        .uid(65534)
        .gid(65534)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    assert!(events.try_recv().is_err(), "no request from another user");
}

/// Runs as any user: the window is told to expect someone else.
#[test]
fn a_caller_with_another_uid_is_dropped_without_an_event() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, events) = channel();
    let clock = || Duration::ZERO;
    let _window = Window::open_with_clock(dir.path(), tx, me() + 1, clock).unwrap();
    assert_eq!(send(dir.path(), line("A", &key(1).sha256()).as_bytes()), "");
    assert_eq!(ask(dir.path(), "A", &key(1)), Asked::Busy);
    assert!(events.try_recv().is_err());
}

#[test]
fn a_panic_on_the_gate_thread_shuts_the_gate() {
    let dir = tempfile::tempdir().unwrap();
    let armed = Arc::new(AtomicBool::new(false));
    let theirs = armed.clone();
    let (tx, events) = channel();
    let window = Window::open_with_clock(dir.path(), tx, me(), move || {
        let gate = std::thread::current().name() == Some("ai-gate");
        assert!(!(gate && theirs.load(Ordering::SeqCst)), "test panic");
        Duration::ZERO
    })
    .unwrap();
    assert!(sock(dir.path()).exists());

    armed.store(true, Ordering::SeqCst);
    assert_eq!(events.recv_timeout(WAIT).unwrap(), PairingEvent::Closed);
    assert!(!sock(dir.path()).exists());
    assert!(matches!(
        window.answer(Uuid::new_v4(), Some(Allow::default())),
        Err(GateError::Shut)
    ));
    assert_eq!(ask(dir.path(), "A", &key(1)), Asked::Shut);
}

#[test]
fn silent_callers_holding_every_place_do_not_shut_out_a_slower_one() {
    let dir = tempfile::tempdir().unwrap();
    let (_window, events) = open(dir.path());
    let connect = || {
        let stream = UnixStream::connect(sock(dir.path())).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        stream
    };
    let mut silent: Vec<UnixStream> = (0..4).map(|_| connect()).collect();
    // Connected, but its line isn't there yet.
    let mut late = connect();
    // Callers are taken in order, so once this one is answered the five
    // before it have been taken.
    let hash = key(2).sha256();
    let barrier = send(dir.path(), line("First", &hash).as_bytes());
    assert_eq!(barrier, "{\"v\":1,\"state\":\"waiting\"}\n");
    // At most 4 at once: the one silent longest was closed, at once.
    let start = Instant::now();
    assert_eq!(silent[0].read(&mut [0; 1]).unwrap(), 0);
    assert!(start.elapsed() < Duration::from_secs(1));

    late.write_all(line("First", &hash).as_bytes()).unwrap();
    let mut reply = String::new();
    late.read_to_string(&mut reply).unwrap();
    assert_eq!(reply, "{\"v\":1,\"state\":\"waiting\"}\n");
    request(&events);
}

fn phone() -> IpAddr {
    "100.101.102.103".parse().unwrap()
}

fn vpn_waiting(key: &VpnKey) -> Asked {
    Asked::Waiting {
        code: code(&key.sha256()),
    }
}

#[test]
fn the_expected_key_makes_a_request_with_name_and_device() {
    let dir = tempfile::tempdir().unwrap();
    let (window, events) = open(dir.path());
    let key = VpnKey::make().unwrap();
    window.expect(" My\u{202e} phone ", &key).unwrap();
    let asked = ask_vpn(dir.path(), &key.sha256(), phone());
    assert_eq!(asked, vpn_waiting(&key));
    match events.recv_timeout(WAIT).unwrap() {
        PairingEvent::Request {
            name,
            code: shown,
            device,
            ..
        } => {
            assert_eq!(name, "My phone");
            assert_eq!(shown, code(&key.sha256()));
            assert_eq!(device, Some(phone()));
        }
        PairingEvent::Closed => panic!("closed"),
    }
    assert!(Grants::at(dir.path()).find_vpn(&key.sha256()).is_none());
}

#[test]
fn another_key_is_unknown_and_shows_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (window, events) = open(dir.path());
    let other = VpnKey::make().unwrap();
    // With no key expected, and with another one.
    assert_eq!(
        ask_vpn(dir.path(), &other.sha256(), phone()),
        Asked::Unknown
    );
    window.expect("Phone", &VpnKey::make().unwrap()).unwrap();
    assert_eq!(
        ask_vpn(dir.path(), &other.sha256(), phone()),
        Asked::Unknown
    );
    assert!(events.try_recv().is_err());
    // And it does not stand in the way of an app on this computer.
    assert_eq!(ask(dir.path(), "A", &key(1)), waiting(&key(1)));
}

#[test]
fn the_expected_key_from_this_computer_is_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let (window, events) = open(dir.path());
    let secret = VpnKey::make().unwrap();
    window.expect("Phone", &secret).unwrap();
    // The line an app on this computer sends: a hash and no device.
    let reply = send(dir.path(), line("A", &secret.sha256()).as_bytes());
    assert_eq!(reply, "{\"v\":1,\"state\":\"unknown\"}\n");
    assert!(events.try_recv().is_err());
}

#[test]
fn a_new_key_ends_the_earlier_one() {
    let dir = tempfile::tempdir().unwrap();
    let (window, events) = open(dir.path());
    let first = VpnKey::make().unwrap();
    let second = VpnKey::make().unwrap();
    window.expect("First", &first).unwrap();
    ask_vpn(dir.path(), &first.sha256(), phone());
    let (id, ..) = request(&events);
    window.expect("Second", &second).unwrap();
    // The request already shown goes with its key.
    assert!(matches!(
        window.answer(id, Some(Allow::default())),
        Err(GateError::NoRequest)
    ));
    assert_eq!(
        ask_vpn(dir.path(), &first.sha256(), phone()),
        Asked::Unknown
    );
    let asked = ask_vpn(dir.path(), &second.sha256(), phone());
    assert_eq!(asked, vpn_waiting(&second));
    assert_eq!(request(&events).1, "Second");
    assert!(Grants::at(dir.path()).list().unwrap().is_empty());
}

#[test]
fn closing_the_window_ends_an_unused_key() {
    let dir = tempfile::tempdir().unwrap();
    let (window, _events) = open(dir.path());
    let secret = VpnKey::make().unwrap();
    window.expect("Phone", &secret).unwrap();
    drop(window);
    assert_eq!(ask_vpn(dir.path(), &secret.sha256(), phone()), Asked::Shut);
    let (_window, events) = open(dir.path());
    assert_eq!(
        ask_vpn(dir.path(), &secret.sha256(), phone()),
        Asked::Unknown
    );
    assert!(events.try_recv().is_err());
}

#[test]
fn a_yes_adds_a_vpn_app_and_a_no_adds_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let (window, events) = open(dir.path());
    let no = VpnKey::make().unwrap();
    window.expect("No", &no).unwrap();
    ask_vpn(dir.path(), &no.sha256(), phone());
    let (id, ..) = request(&events);
    window.answer(id, None).unwrap();
    assert!(grants.list().unwrap().is_empty());
    assert_eq!(ask_vpn(dir.path(), &no.sha256(), phone()), Asked::Refused);

    let yes = VpnKey::make().unwrap();
    window.expect("Phone", &yes).unwrap();
    ask_vpn(dir.path(), &yes.sha256(), phone());
    let (id, ..) = request(&events);
    let allow = Allow {
        routes: true,
        position: false,
    };
    window.answer(id, Some(allow)).unwrap();
    let app = grants.find_vpn(&yes.sha256()).unwrap();
    assert_eq!(
        (app.name.as_str(), app.allow, app.via),
        ("Phone", allow, Via::Vpn)
    );
    // Used up: it can not ask a second time.
    grants.remove(app.id).unwrap();
    assert_eq!(ask_vpn(dir.path(), &yes.sha256(), phone()), Asked::Unknown);
}

#[test]
fn a_second_device_with_the_same_key_gets_no_code() {
    let dir = tempfile::tempdir().unwrap();
    let (window, events) = open(dir.path());
    let secret = VpnKey::make().unwrap();
    window.expect("Phone", &secret).unwrap();
    assert_eq!(
        ask_vpn(dir.path(), &secret.sha256(), phone()),
        vpn_waiting(&secret)
    );
    request(&events);
    let other: IpAddr = "100.101.102.104".parse().unwrap();
    assert_eq!(ask_vpn(dir.path(), &secret.sha256(), other), Asked::Busy);
    // The first one still waits, and nothing new is shown.
    assert_eq!(
        ask_vpn(dir.path(), &secret.sha256(), phone()),
        vpn_waiting(&secret)
    );
    assert!(events.try_recv().is_err());
}

#[test]
fn an_expected_key_ends_after_ten_minutes_by_the_clock() {
    let dir = tempfile::tempdir().unwrap();
    let seconds = Arc::new(AtomicU64::new(100));
    let clock = seconds.clone();
    let (tx, events) = channel();
    let window = Window::open_with_clock(dir.path(), tx, me(), move || {
        Duration::from_secs(clock.load(Ordering::SeqCst))
    })
    .unwrap();
    let secret = VpnKey::make().unwrap();
    window.expect("Phone", &secret).unwrap();
    // A second before the end it can still ask.
    seconds.store(100 + 599, Ordering::SeqCst);
    assert_eq!(
        ask_vpn(dir.path(), &secret.sha256(), phone()),
        vpn_waiting(&secret)
    );
    let (id, ..) = request(&events);
    seconds.store(100 + 600, Ordering::SeqCst);
    assert!(matches!(
        window.answer(id, Some(Allow::default())),
        Err(GateError::Shut)
    ));
    assert!(matches!(
        window.expect("Phone", &VpnKey::make().unwrap()),
        Err(GateError::Shut)
    ));
    assert_eq!(events.recv_timeout(WAIT).unwrap(), PairingEvent::Closed);
    assert_eq!(ask_vpn(dir.path(), &secret.sha256(), phone()), Asked::Shut);
    assert!(Grants::at(dir.path()).list().unwrap().is_empty());
}
