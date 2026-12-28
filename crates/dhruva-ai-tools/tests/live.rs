// SPDX-License-Identifier: GPL-3.0-or-later

//! The socket of an open Dhruva: only a let-in app that proves its key is
//! answered, and nothing a caller does can hold Dhruva up.

use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dhruva_ai_tools::gate::{Allow, AppGrant, AppKey, Grants};
use dhruva_ai_tools::live::{
    AlarmsNow, Ask, BoatNow, DraftNow, ForecastNow, LeftOut, Live, No, OpenDesk, PluginNow,
    PluginsNow, Reached, RunNow, Told, ToolNow, WeatherAsk, WeatherNow, ask_dhruva,
};
use dhruva_ai_tools::pairing::{Asked, PairingEvent, Window, ask};
use dhruva_ai_tools::vpn::{Switch, save_switch};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use uuid::Uuid;

const WAIT: Duration = Duration::from_secs(5);
const ALL: Allow = Allow {
    routes: true,
    position: true,
};

fn key(n: u8) -> AppKey {
    AppKey::from_bytes([n; 32])
}

fn let_in(folder: &Path, n: u8) -> AppGrant {
    let grants = Grants::at(folder);
    grants
        .add(&format!("App {n}"), &key(n).sha256(), ALL)
        .unwrap()
}

fn sock(folder: &Path) -> PathBuf {
    folder.join("ai-open.sock")
}

fn soon() -> Instant {
    Instant::now() + WAIT
}

type Act = Box<dyn Fn(&AppGrant, &Ask) -> Result<Told, No> + Send + Sync>;

/// A Dhruva that does what the test says, and counts what it was asked.
struct Fake {
    act: Act,
    answered: AtomicUsize,
    minded: AtomicUsize,
    held: Mutex<Vec<bool>>,
}

impl Live for Fake {
    fn answer(&self, app: &AppGrant, ask: Ask, until: Instant) -> Result<Told, No> {
        assert!(until <= Instant::now() + Duration::from_secs(10));
        self.answered.fetch_add(1, Ordering::SeqCst);
        (self.act)(app, &ask)
    }

    fn mind(&self) {
        self.minded.fetch_add(1, Ordering::SeqCst);
    }

    fn holding(&self, holds: bool) {
        self.held.lock().unwrap().push(holds);
    }
}

fn fake(act: impl Fn(&AppGrant, &Ask) -> Result<Told, No> + Send + Sync + 'static) -> Arc<Fake> {
    Arc::new(Fake {
        act: Box::new(act),
        answered: AtomicUsize::new(0),
        minded: AtomicUsize::new(0),
        held: Mutex::default(),
    })
}

fn boat() -> Told {
    Told::Boat(BoatNow {
        fix: None,
        simulator: true,
        route: None,
    })
}

fn plain() -> Arc<Fake> {
    fake(|_, ask| {
        Ok(match ask {
            Ask::Boat => boat(),
            Ask::Alarms => Told::Alarms(AlarmsNow {
                simulator: false,
                known: true,
                anchor: "off".into(),
                anchor_alarm: false,
                anchor_distance_m: None,
                anchor_radius_m: None,
                mob: false,
                mob_sounding: false,
                mob_elapsed_s: None,
                problems: vec![],
            }),
            Ask::Weather(places) => Told::Weather(WeatherNow {
                available: true,
                plugins_on: true,
                values: vec![],
                unreadable: places.len(),
                last_valid_ms: None,
            }),
            Ask::Draft { id } => Told::Draft(DraftNow {
                summary: id.to_string(),
                warning: None,
            }),
            Ask::Plugins => Told::Plugins(PluginsNow {
                plugins: vec![],
                left_out: vec![LeftOut {
                    id: "big".into(),
                    name: "Big".into(),
                }],
            }),
            Ask::PluginOne { plugin } => Told::PluginOne(PluginNow {
                id: plugin.clone(),
                name: "Probe".into(),
                tools: vec![],
            }),
            Ask::PluginTool { tool, .. } => Told::PluginTool(ToolNow {
                name: tool.clone(),
                description: String::new(),
                needs_yes: false,
                input_schema: Some(serde_json::json!({"type": "object"})),
            }),
            // The arguments come back as the answer.
            Ask::PluginRun { args, .. } => Told::Run(run(1, Some(args.clone()))),
            Ask::PluginResult { run: n } => Told::Run(run(*n, None)),
        })
    })
}

fn run(n: u64, answer: Option<serde_json::Value>) -> RunNow {
    RunNow {
        run: n,
        running: answer.is_none(),
        text: String::new(),
        answer,
        failed: None,
        forecasts: vec![ForecastNow {
            source: "GFS".into(),
            run_ms: 1,
            last_valid_ms: 2,
        }],
    }
}

/// The largest arguments there are fit, also when every byte must be escaped
/// on the way.
#[test]
fn the_plugin_questions_cross_with_8_kib_of_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    let live = plain();
    let _desk = start(dir.path(), &live);
    // 8 KiB of JSON, nearly all of it quotes.
    let args = serde_json::json!({ "a": vec![""; 2728] });
    assert!(args.to_string().len() > 8 * 1024 - 10 && args.to_string().len() <= 8 * 1024);
    let (plugin, tool) = ("org.example.probe".to_string(), "echo".to_string());
    let ask = Ask::PluginRun {
        plugin: plugin.clone(),
        tool: tool.clone(),
        args: args.clone(),
    };
    let told = call(dir.path(), &app, 1, &ask);
    assert!(
        matches!(&told, Reached::Told(Told::Run(r)) if r.answer == Some(args.clone())),
        "{told:?}"
    );
    let told = call(dir.path(), &app, 1, &Ask::Plugins);
    assert!(matches!(told, Reached::Told(Told::Plugins(p)) if p.left_out[0].name == "Big"));
    let told = call(dir.path(), &app, 1, &Ask::PluginTool { plugin, tool });
    assert!(matches!(told, Reached::Told(Told::PluginTool(t)) if t.input_schema.is_some()));
    let told = call(dir.path(), &app, 1, &Ask::PluginResult { run: 7 });
    assert!(matches!(told, Reached::Told(Told::Run(r)) if r.run == 7 && r.running));
}

/// An answer that waits until the test lets it go.
struct Held {
    live: Arc<Fake>,
    /// One message for each answer that has begun.
    begun: Receiver<Uuid>,
    go: Sender<()>,
}

fn held() -> Held {
    let (begin, begun) = channel();
    let (go, gone) = channel::<()>();
    let gone = Mutex::new(gone);
    let live = fake(move |app, _| {
        begin.send(app.id).unwrap();
        let _ = gone.lock().unwrap().recv_timeout(Duration::from_secs(30));
        Ok(boat())
    });
    Held { live, begun, go }
}

fn start(folder: &Path, live: &Arc<Fake>) -> OpenDesk {
    OpenDesk::start(folder, live.clone()).unwrap()
}

/// A `live` that lost the socket of an earlier desk hears that it answers
/// again.
#[test]
fn a_desk_that_starts_with_the_socket_says_it_answers() {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (plain(), plain());
    let desk = start(dir.path(), &first);
    assert_eq!(*first.held.lock().unwrap(), [true]);
    // One that waits for the other window does not.
    let _waiting = start(dir.path(), &second);
    assert!(second.held.lock().unwrap().is_empty());
    drop(desk);
}

fn call(folder: &Path, app: &AppGrant, n: u8, what: &Ask) -> Reached {
    ask_dhruva(folder, app.id, &key(n), what, soon())
}

/// A caller written by hand: connect and read Dhruva's line.
fn hello(folder: &Path) -> (BufReader<UnixStream>, Vec<u8>) {
    let stream = UnixStream::connect(sock(folder)).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    let mut stream = BufReader::new(stream);
    let mut line = String::new();
    stream.read_line(&mut line).unwrap();
    let hello: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(hello["v"], 1);
    let nonce = hello["nonce"].as_str().unwrap();
    assert_eq!(nonce.len(), 64);
    let nonce = (0..64)
        .step_by(2)
        .map(|i| u8::from_str_radix(&nonce[i..i + 2], 16).unwrap())
        .collect();
    (stream, nonce)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn line(v: u32, app: Uuid, key: &AppKey, nonce: &[u8], ask: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key.sha256().as_bytes()).unwrap();
    mac.update(b"dhruva-ai-open-1");
    mac.update(nonce);
    mac.update(ask.as_bytes());
    let proof = hex(&mac.finalize().into_bytes());
    let line = serde_json::json!({"v": v, "app": app, "proof": proof, "ask": ask});
    format!("{line}\n")
}

/// Send `text` and read until Dhruva closes.
fn send(stream: &mut BufReader<UnixStream>, text: &[u8]) -> String {
    let _ = stream.get_mut().write_all(text);
    let mut reply = Vec::new();
    // A reset counts as closed too; a time-out does not.
    if let Err(e) = stream.read_to_end(&mut reply) {
        assert_eq!(e.kind(), std::io::ErrorKind::ConnectionReset, "{e}");
    }
    String::from_utf8(reply).unwrap()
}

fn gone(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err()
}

#[test]
fn a_let_in_app_is_answered() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    let theirs = app.clone();
    let inner = plain();
    let live = fake(move |who, what| {
        assert_eq!(who, &theirs);
        inner.answer(who, what.clone(), Instant::now())
    });
    let desk = start(dir.path(), &live);
    let meta = fs::symlink_metadata(sock(dir.path())).unwrap();
    assert!(meta.file_type().is_socket());
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);

    let told = call(dir.path(), &app, 1, &Ask::Boat);
    assert!(matches!(told, Reached::Told(Told::Boat(b)) if b.simulator));
    let told = call(dir.path(), &app, 1, &Ask::Alarms);
    assert!(matches!(told, Reached::Told(Told::Alarms(a)) if a.anchor == "off"));
    let place = WeatherAsk {
        lat_deg: 10.0,
        lon_deg: -61.0,
        time_ms: 5,
    };
    let told = call(dir.path(), &app, 1, &Ask::Weather(vec![place; 100]));
    assert!(matches!(told, Reached::Told(Told::Weather(w)) if w.unreadable == 100));
    let id = Uuid::new_v4();
    let told = call(dir.path(), &app, 1, &Ask::Draft { id });
    assert!(matches!(told, Reached::Told(Told::Draft(d)) if d.summary == id.to_string()));
    assert_eq!(live.answered.load(Ordering::SeqCst), 4);

    // The minder looks by itself and when woken.
    let minded = || live.minded.load(Ordering::SeqCst);
    let until = soon();
    while minded() == 0 {
        assert!(Instant::now() < until);
        std::thread::yield_now();
    }
    let before = minded();
    let start = Instant::now();
    desk.wake();
    while minded() == before {
        assert!(start.elapsed() < Duration::from_secs(1));
        std::thread::yield_now();
    }
    let before = minded();
    std::thread::sleep(Duration::from_millis(2500));
    assert!(minded() > before);

    drop(desk);
    assert!(gone(&sock(dir.path())));
    assert_eq!(call(dir.path(), &app, 1, &Ask::Boat), Reached::Closed);
}

#[test]
fn a_dhruva_with_no_desk_is_closed() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    assert_eq!(call(dir.path(), &app, 1, &Ask::Boat), Reached::Closed);
    let none = dir.path().join("none");
    assert_eq!(call(&none, &app, 1, &Ask::Boat), Reached::Closed);
    // Left by a crash.
    drop(UnixListener::bind(sock(dir.path())).unwrap());
    assert_eq!(call(dir.path(), &app, 1, &Ask::Boat), Reached::Closed);
}

#[test]
fn made_up_removed_and_replayed_proofs_get_nothing_and_no_work() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    let gone_app = let_in(dir.path(), 2);
    Grants::at(dir.path()).remove(gone_app.id).unwrap();
    let live = plain();
    let _desk = start(dir.path(), &live);

    for (who, n) in [(Uuid::new_v4(), 1), (app.id, 3), (gone_app.id, 2)] {
        let got = ask_dhruva(dir.path(), who, &key(n), &Ask::Boat, soon());
        assert_eq!(got, Reached::NoAnswer);
    }
    let (mut stream, nonce) = hello(dir.path());
    let good = line(1, app.id, &key(1), &nonce, "\"boat\"");
    let other = good.replace("boat", "alarms");
    assert_eq!(send(&mut stream, other.as_bytes()), "", "another question");
    // The same line again, on a new connection with a new nonce.
    let (mut stream, again) = hello(dir.path());
    assert_ne!(nonce, again);
    assert_eq!(send(&mut stream, good.as_bytes()), "");
    for nonsense in ["hello\n", "{\"v\":1}\n", "\n", "{\"v\":9}\n"] {
        let (mut stream, _) = hello(dir.path());
        assert_eq!(send(&mut stream, nonsense.as_bytes()), "", "{nonsense}");
    }
    let (mut stream, nonce) = hello(dir.path());
    let good = line(1, app.id, &key(1), &nonce, "\"boat\"");
    let extra = good.replacen('{', "{\"allow\":true,", 1);
    assert_eq!(send(&mut stream, extra.as_bytes()), "");
    let (mut stream, _) = hello(dir.path());
    assert_eq!(send(&mut stream, &[b'x'; 30_000]), "", "over 20 KiB");
    assert_eq!(live.answered.load(Ordering::SeqCst), 0);
}

#[test]
fn another_user_hears_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    let live = plain();
    let uid = rustix::process::getuid().as_raw();
    let _desk = OpenDesk::start_as(dir.path(), live.clone(), uid + 1).unwrap();
    let stream = UnixStream::connect(sock(dir.path())).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    assert_eq!(
        send(&mut BufReader::new(stream), b""),
        "",
        "not even a nonce"
    );
    assert_eq!(call(dir.path(), &app, 1, &Ask::Boat), Reached::NoAnswer);
    assert_eq!(live.answered.load(Ordering::SeqCst), 0);
}

#[test]
fn neither_key_nor_hash_crosses_the_socket() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 7);
    let _desk = start(dir.path(), &plain());
    // In between, writing down every byte.
    let between = tempfile::tempdir().unwrap();
    let listener = UnixListener::bind(sock(between.path())).unwrap();
    let real = sock(dir.path());
    let proxy = std::thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        let mut server = UnixStream::connect(real).unwrap();
        let mut all = Vec::new();
        let mut buf = [0; 4096];
        for _ in 0..2 {
            let n = server.read(&mut buf).unwrap();
            all.extend_from_slice(&buf[..n]);
            client.write_all(&buf[..n]).unwrap();
            if n == 0 || all.windows(6).any(|w| w == b"\"told\"") {
                break;
            }
            let n = client.read(&mut buf).unwrap();
            all.extend_from_slice(&buf[..n]);
            server.write_all(&buf[..n]).unwrap();
        }
        all
    });
    let got = call(between.path(), &app, 7, &Ask::Boat);
    assert!(matches!(got, Reached::Told(_)), "{got:?}");
    let all = proxy.join().unwrap();
    let text = String::from_utf8_lossy(&all);
    assert!(text.contains("proof") && text.contains("told"), "{text}");
    assert!(!text.contains(&key(7).sha256()));
    assert!(!text.contains(&hex(&[7; 32])));
    assert!(!all.windows(32).any(|w| w == [7; 32]));
    assert!(!text.contains("7,7,7,7"));
}

#[test]
fn removed_or_narrowed_halfway_gets_no_answer() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    let grants = Grants::at(dir.path());
    let step = Arc::new(AtomicUsize::new(0));
    let (theirs, list) = (step.clone(), grants.clone());
    let live = fake(move |app, _| {
        match theirs.load(Ordering::SeqCst) {
            0 => list.set_allow(
                app.id,
                ALL,
                Allow {
                    routes: false,
                    ..ALL
                },
            ),
            1 => list.set_allow(
                app.id,
                ALL,
                Allow {
                    position: false,
                    ..ALL
                },
            ),
            // Given more halfway: what was asked may still be told.
            2 => list.set_allow(app.id, Allow::default(), ALL),
            _ => list.remove(app.id),
        }
        .unwrap();
        Ok(boat())
    });
    let _desk = start(dir.path(), &live);
    for n in 0..2 {
        step.store(n, Ordering::SeqCst);
        let got = call(dir.path(), &app, 1, &Ask::Boat);
        assert_eq!(got, Reached::No(No::NotAllowed), "{n}");
        let now = grants.list().unwrap()[0].allow;
        grants.set_allow(app.id, now, ALL).unwrap();
    }
    step.store(2, Ordering::SeqCst);
    grants.set_allow(app.id, ALL, Allow::default()).unwrap();
    assert!(matches!(
        call(dir.path(), &app, 1, &Ask::Boat),
        Reached::Told(_)
    ));
    step.store(3, Ordering::SeqCst);
    assert_eq!(call(dir.path(), &app, 1, &Ask::Boat), Reached::NoAnswer);
    assert_eq!(live.answered.load(Ordering::SeqCst), 4);
}

#[test]
fn two_at_once_and_one_for_each_app() {
    let dir = tempfile::tempdir().unwrap();
    let apps: Vec<AppGrant> = (1..=3).map(|n| let_in(dir.path(), n)).collect();
    let Held { live, begun, go } = held();
    let _desk = start(dir.path(), &live);
    std::thread::scope(|s| {
        let first = s.spawn(|| call(dir.path(), &apps[0], 1, &Ask::Boat));
        assert_eq!(begun.recv_timeout(WAIT).unwrap(), apps[0].id);
        // One app can't take both.
        let again = call(dir.path(), &apps[0], 1, &Ask::Boat);
        assert_eq!(again, Reached::No(No::Busy));
        let second = s.spawn(|| call(dir.path(), &apps[1], 2, &Ask::Boat));
        assert_eq!(begun.recv_timeout(WAIT).unwrap(), apps[1].id);
        let third = call(dir.path(), &apps[2], 3, &Ask::Boat);
        assert_eq!(third, Reached::No(No::Busy));
        go.send(()).unwrap();
        go.send(()).unwrap();
        assert!(matches!(first.join().unwrap(), Reached::Told(_)));
        assert!(matches!(second.join().unwrap(), Reached::Told(_)));
    });
    // Both places are free as soon as the answers are out.
    go.send(()).unwrap();
    assert!(matches!(
        call(dir.path(), &apps[0], 1, &Ask::Boat),
        Reached::Told(_)
    ));
    assert_eq!(live.answered.load(Ordering::SeqCst), 3);
}

#[test]
fn a_stuck_or_panicking_answer_ends_in_time_and_the_other_slot_works() {
    let dir = tempfile::tempdir().unwrap();
    let stuck = let_in(dir.path(), 1);
    let fine = let_in(dir.path(), 2);
    let bad = let_in(dir.path(), 3);
    let (go, gone) = channel::<()>();
    let gone = Mutex::new(gone);
    let (stuck_id, bad_id) = (stuck.id, bad.id);
    let live = fake(move |app, _| {
        if app.id == bad_id {
            panic!("test panic");
        }
        if app.id == stuck_id {
            let _ = gone.lock().unwrap().recv_timeout(Duration::from_secs(30));
        }
        Ok(boat())
    });
    let _desk = start(dir.path(), &live);
    let ask_for = |app: &AppGrant, n: u8| {
        ask_dhruva(
            dir.path(),
            app.id,
            &key(n),
            &Ask::Boat,
            Instant::now() + Duration::from_secs(30),
        )
    };
    // A panic costs one answer, not a worker.
    for _ in 0..3 {
        assert_eq!(ask_for(&bad, 3), Reached::No(No::Failed));
    }
    std::thread::scope(|s| {
        let start = Instant::now();
        let waiting = s.spawn(|| ask_for(&stuck, 1));
        while live.answered.load(Ordering::SeqCst) < 4 {
            std::thread::yield_now();
        }
        for _ in 0..3 {
            assert!(matches!(ask_for(&fine, 2), Reached::Told(_)));
        }
        assert_eq!(waiting.join().unwrap(), Reached::NoAnswer);
        let took = start.elapsed();
        assert!(
            took >= Duration::from_secs(9) && took < Duration::from_secs(12),
            "{took:?}"
        );
    });
    // The late worker keeps its place until it has ended.
    assert_eq!(ask_for(&stuck, 1), Reached::No(No::Busy));
    assert!(matches!(ask_for(&fine, 2), Reached::Told(_)));
    go.send(()).unwrap();
    go.send(()).unwrap();
    let until = soon();
    while ask_for(&stuck, 1) == Reached::No(No::Busy) {
        assert!(Instant::now() < until);
        std::thread::yield_now();
    }
}

#[test]
fn a_caller_that_gives_up_first_is_not_kept_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    let Held { live, begun, go } = held();
    let _desk = start(dir.path(), &live);
    let start = Instant::now();
    let until = start + Duration::from_millis(500);
    let got = ask_dhruva(dir.path(), app.id, &key(1), &Ask::Boat, until);
    assert_eq!(got, Reached::NoAnswer);
    assert!(start.elapsed() < Duration::from_secs(2));
    begun.recv_timeout(WAIT).unwrap();
    go.send(()).unwrap();
}

#[test]
fn silence_floods_and_nonsense_do_not_block_an_honest_caller() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    let live = plain();
    let _desk = start(dir.path(), &live);
    let mut kept = Vec::new();
    let start = Instant::now();
    for i in 0..1000 {
        let mut stream = UnixStream::connect(sock(dir.path())).unwrap();
        match i % 4 {
            0 => kept.push(stream),
            1 => {
                let _ = stream.write_all(b"{\"v\":1,");
                kept.push(stream);
            }
            2 => {
                let _ = stream.write_all(b"nonsense\n");
            }
            _ => {}
        }
    }
    let got = call(dir.path(), &app, 1, &Ask::Boat);
    assert!(matches!(got, Reached::Told(_)), "{got:?}");
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(live.answered.load(Ordering::SeqCst), 1);
    // Silence is cut off after 2 seconds.
    let (mut stream, _) = hello(dir.path());
    let start = Instant::now();
    assert_eq!(send(&mut stream, b"{\"v\":1,"), "");
    assert!(start.elapsed() < Duration::from_secs(4));
}

#[test]
fn an_honest_caller_is_answered_while_a_flood_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    let live = plain();
    let _desk = start(dir.path(), &live);
    let stop = AtomicBool::new(false);
    let sent = AtomicUsize::new(0);
    std::thread::scope(|s| {
        s.spawn(|| {
            let mut kept = VecDeque::new();
            while !stop.load(Ordering::SeqCst) {
                if let Ok(stream) = UnixStream::connect(sock(dir.path())) {
                    kept.push_back(stream);
                    sent.fetch_add(1, Ordering::SeqCst);
                }
                if kept.len() > 300 {
                    kept.pop_front();
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        while sent.load(Ordering::SeqCst) < 200 {
            std::thread::yield_now();
        }
        let before = sent.load(Ordering::SeqCst);
        // One may be pushed out by the others; not every one.
        let until = soon();
        while !matches!(call(dir.path(), &app, 1, &Ask::Boat), Reached::Told(_)) {
            assert!(Instant::now() < until, "never answered");
        }
        while sent.load(Ordering::SeqCst) < before + 100 {
            std::thread::yield_now();
        }
        stop.store(true, Ordering::SeqCst);
    });
}

#[test]
fn no_more_than_64_callers_are_held() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    let _desk = start(dir.path(), &plain());
    let start = Instant::now();
    let mut silent: Vec<UnixStream> = (0..100)
        .map(|_| UnixStream::connect(sock(dir.path())).unwrap())
        .collect();
    // Answered, so all before it have been taken in.
    assert!(matches!(
        call(dir.path(), &app, 1, &Ask::Boat),
        Reached::Told(_)
    ));
    let open = silent
        .iter_mut()
        .filter_map(|stream| {
            stream.set_nonblocking(true).unwrap();
            let mut buf = [0; 256];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) => return None,
                    Ok(_) => {}
                    Err(e) => return (e.kind() == ErrorKind::WouldBlock).then_some(()),
                }
            }
        })
        .count();
    // Before silence itself would have closed them.
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!((32..=64).contains(&open), "{open}");
}

#[test]
fn a_list_that_turns_unreadable_during_the_work_gets_no_answer() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    let list = dir.path().join("connected_apps.json");
    let theirs = list.clone();
    let live = fake(move |_, _| {
        std::fs::write(&theirs, "rubbish").unwrap();
        Ok(boat())
    });
    let _desk = start(dir.path(), &live);
    assert_eq!(call(dir.path(), &app, 1, &Ask::Boat), Reached::NoAnswer);
    assert_eq!(live.answered.load(Ordering::SeqCst), 1);
}

#[test]
fn closing_halfway_is_no_answer_and_leaves_no_socket() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    let Held { live, begun, go } = held();
    let desk = start(dir.path(), &live);
    std::thread::scope(|s| {
        let asking = s.spawn(|| {
            let until = Instant::now() + Duration::from_secs(30);
            ask_dhruva(dir.path(), app.id, &key(1), &Ask::Boat, until)
        });
        begun.recv_timeout(WAIT).unwrap();
        let start = Instant::now();
        drop(desk);
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "no wait for a worker"
        );
        assert!(gone(&sock(dir.path())));
        assert_eq!(asking.join().unwrap(), Reached::NoAnswer);
        assert!(start.elapsed() < Duration::from_secs(2));
    });
    go.send(()).unwrap();
}

#[test]
fn a_second_window_waits_and_takes_over() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    let first_live = plain();
    let first = start(dir.path(), &first_live);
    let second_live = plain();
    let second = start(dir.path(), &second_live);
    second.wake();
    for _ in 0..3 {
        assert!(matches!(
            call(dir.path(), &app, 1, &Ask::Boat),
            Reached::Told(_)
        ));
    }
    assert_eq!(second_live.answered.load(Ordering::SeqCst), 0);
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(
        second_live.minded.load(Ordering::SeqCst),
        0,
        "it shows nothing"
    );

    drop(first);
    let start = Instant::now();
    while second_live.minded.load(Ordering::SeqCst) == 0 {
        assert!(
            start.elapsed() < Duration::from_secs(7),
            "it never took over"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(matches!(
        call(dir.path(), &app, 1, &Ask::Boat),
        Reached::Told(_)
    ));
    assert_eq!(second_live.answered.load(Ordering::SeqCst), 1);
    drop(second);
    assert!(gone(&sock(dir.path())));
}

#[test]
fn unknown_question_or_version_is_version() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    let live = plain();
    let _desk = start(dir.path(), &live);
    for (v, question) in [
        (2, "\"boat\""),
        (1, "\"sail\""),
        (
            1,
            "{\"draft\":{\"id\":\"00000000-0000-0000-0000-000000000000\",\"approve\":true}}",
        ),
        (1, "not json"),
    ] {
        let (mut stream, nonce) = hello(dir.path());
        let text = line(v, app.id, &key(1), &nonce, question);
        let reply = send(&mut stream, text.as_bytes());
        assert_eq!(reply, "{\"v\":1,\"no\":\"version\"}\n", "{question}");
    }
    assert_eq!(live.answered.load(Ordering::SeqCst), 0);

    // And a Dhruva of another version, as the caller sees it.
    for (first, then, want) in [
        ("{\"v\":2,\"nonce\":\"00\"}\n", "", Reached::No(No::Version)),
        ("hello\n", "", Reached::NoAnswer),
        ("", "{\"v\":2,\"told\":{}}\n", Reached::No(No::Version)),
        ("", "{\"v\":1,\"told\":{\"tide\":{}}}\n", Reached::NoAnswer),
        ("", "{\"v\":1}\n", Reached::NoAnswer),
    ] {
        let other = tempfile::tempdir().unwrap();
        let listener = UnixListener::bind(sock(other.path())).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            if !first.is_empty() {
                stream.write_all(first.as_bytes()).unwrap();
                return;
            }
            let nonce = "0".repeat(64);
            writeln!(stream, "{{\"v\":1,\"nonce\":\"{nonce}\"}}").unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            stream.write_all(then.as_bytes()).unwrap();
        });
        assert_eq!(
            call(other.path(), &app, 1, &Ask::Boat),
            want,
            "{first}{then}"
        );
        server.join().unwrap();
    }
}

#[test]
fn an_answer_over_64_kib_is_not_sent() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    let live = fake(|_, _| {
        Ok(Told::Draft(DraftNow {
            summary: "x".repeat(70_000),
            warning: None,
        }))
    });
    let _desk = start(dir.path(), &live);
    let id = Uuid::new_v4();
    let got = call(dir.path(), &app, 1, &Ask::Draft { id });
    assert_eq!(got, Reached::No(No::Failed));
}

#[test]
fn what_dhruva_refuses_is_passed_on() {
    let dir = tempfile::tempdir().unwrap();
    let app = let_in(dir.path(), 1);
    let live = fake(|_, _| Err(No::Refused("A route is being followed.".into())));
    let _desk = start(dir.path(), &live);
    let got = call(dir.path(), &app, 1, &Ask::Boat);
    assert_eq!(
        got,
        Reached::No(No::Refused("A route is being followed.".into()))
    );
}

#[test]
fn the_gate_and_the_open_desk_do_not_disturb_each_other() {
    // A long path too: the address goes by way of the folder.
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("a".repeat(100)).join("b".repeat(100));
    let app = let_in(&data, 1);
    let live = plain();
    let desk = start(&data, &live);
    let (tx, events) = channel();
    let window = Window::open(&data, tx).unwrap();
    assert!(matches!(ask(&data, "New", &key(9)), Asked::Waiting { .. }));
    assert!(matches!(
        events.recv_timeout(WAIT).unwrap(),
        PairingEvent::Request { .. }
    ));
    assert!(matches!(call(&data, &app, 1, &Ask::Boat), Reached::Told(_)));
    drop(window);
    assert!(gone(&data.join("ai.sock")));
    assert!(matches!(call(&data, &app, 1, &Ask::Boat), Reached::Told(_)));

    let (tx, _events) = channel();
    let _window = Window::open(&data, tx).unwrap();
    drop(desk);
    assert!(gone(&sock(&data)));
    assert!(matches!(ask(&data, "New", &key(9)), Asked::Waiting { .. }));
}

fn switch(folder: &Path, on: bool) {
    save_switch(folder, &Switch { on, device: None }).unwrap();
}

#[test]
fn an_app_on_another_device_gets_no_answer_while_the_switch_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let computer = let_in(dir.path(), 1);
    let there = Grants::at(dir.path())
        .add_vpn("Phone", &key(2).sha256(), ALL)
        .unwrap();
    let live = plain();
    let _desk = start(dir.path(), &live);
    let answered = Reached::Told(boat());

    // No switch file yet: off.
    assert_eq!(call(dir.path(), &there, 2, &Ask::Boat), Reached::NoAnswer);
    switch(dir.path(), true);
    assert_eq!(call(dir.path(), &there, 2, &Ask::Boat), answered);
    switch(dir.path(), false);
    assert_eq!(call(dir.path(), &there, 2, &Ask::Boat), Reached::NoAnswer);
    assert_eq!(live.answered.load(Ordering::SeqCst), 1, "no work done");
    // A damaged switch is off too.
    fs::write(dir.path().join("vpn.json"), "rubbish").unwrap();
    assert_eq!(call(dir.path(), &there, 2, &Ask::Boat), Reached::NoAnswer);
    // The app on this computer is as before.
    assert_eq!(call(dir.path(), &computer, 1, &Ask::Boat), answered);
}

#[test]
fn switched_off_during_the_work_gets_no_answer() {
    let dir = tempfile::tempdir().unwrap();
    switch(dir.path(), true);
    let there = Grants::at(dir.path())
        .add_vpn("Phone", &key(2).sha256(), ALL)
        .unwrap();
    let data = dir.path().to_path_buf();
    let live = fake(move |_, _| {
        switch(&data, false);
        Ok(boat())
    });
    let _desk = start(dir.path(), &live);
    assert_eq!(call(dir.path(), &there, 2, &Ask::Boat), Reached::NoAnswer);
    assert_eq!(live.answered.load(Ordering::SeqCst), 1);
}
