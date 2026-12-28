// SPDX-License-Identifier: GPL-3.0-or-later
//! Safety needs no network: the anchor alarm, route following and the
//! chart list work while downloads fail, stall or have no server.

mod common;
mod dl_support;

use std::fs;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::time::Duration;

use common::fix_at;
use dhruva_core::LatLon;
use dhruva_download::sources::{ArchiveKind, Format};
use dhruva_engine::downloads::{JobPhase, PauseWhy};
use dhruva_engine::{AnchorState, Engine, EngineError, Route, Waypoint};
use dl_support::*;

const SAFETY_FILES: [(&str, &str); 9] = [
    ("anchor.rs", include_str!("../src/anchor.rs")),
    ("follow.rs", include_str!("../src/follow.rs")),
    ("mob.rs", include_str!("../src/mob.rs")),
    ("position.rs", include_str!("../src/position.rs")),
    ("signal.rs", include_str!("../src/signal.rs")),
    ("safety_store.rs", include_str!("../src/safety_store.rs")),
    ("safety_split.rs", include_str!("../src/safety_split.rs")),
    ("mob_sidecar.rs", include_str!("../src/mob_sidecar.rs")),
    ("checkpoint.rs", include_str!("../src/checkpoint.rs")),
];

#[test]
fn safety_code_has_no_network() {
    for (name, text) in SAFETY_FILES {
        for bad in [
            "dhruva_download",
            "downloads::",
            "ureq",
            "dhruva_ai_tools",
            "dhruvad",
            "rmcp",
            "DraftSource",
            "ai_draft",
        ] {
            assert!(!text.contains(bad), "{name} mentions {bad}");
        }
    }
}

/// The engine never depends on the AI crates, under either spelling.
#[test]
fn engine_does_not_depend_on_ai_code() {
    let text = include_str!("../Cargo.toml");
    for bad in ["dhruva-ai-tools", "dhruva_ai_tools", "dhruvad", "rmcp"] {
        assert!(!text.contains(bad), "Cargo.toml mentions {bad}");
    }
}

#[test]
fn downloads_code_does_not_touch_safety_state() {
    // Code lines only: the module docs say alarms are not touched.
    let text = include_str!("../src/downloads.rs");
    for (n, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        for bad in [
            "AnchorState",
            "AnchorWatch",
            "AnchorConfig",
            "RouteFollower",
            "FollowStatus",
            "MobState",
            "MobActive",
        ] {
            assert!(!line.contains(bad), "downloads.rs:{} mentions {bad}", n + 1);
        }
    }
}

fn spot() -> LatLon {
    LatLon {
        lat: 15.4,
        lon: 73.8,
    }
}

fn east(dist_m: f64) -> LatLon {
    dhruva_core::destination(spot(), 90.0, dist_m / dhruva_core::M_PER_NM)
}

fn wp(name: &str, lat: f64) -> Waypoint {
    Waypoint {
        id: uuid::Uuid::new_v4(),
        name: name.into(),
        pos: LatLon { lat, lon: 73.8 },
        sym: None,
        note: None,
        created: None,
        eta: None,
    }
}

/// Run `work` on its own thread and fail if it does not finish in time:
/// a safety path that waits on a download must fail the test, not hang it.
fn bounded<T: Send + 'static>(what: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx.recv_timeout(Duration::from_secs(10))
        .unwrap_or_else(|_| panic!("{what} did not finish in 10 s: it waits on a download"))
}

/// Arm on Boat GPS at `spot()`, drag 200 m away, and report the last state.
/// Runs bounded, so a wait on a download fails fast.
fn drag_alarm(e: &Arc<Engine>, f: &Fx) -> AnchorState {
    let (e, clock) = (e.clone(), f.clock.clone());
    bounded("the anchor drag", move || {
        e.set_boat_gps(true).unwrap();
        e.push_fix(fix_at(spot(), &clock));
        e.arm_anchor(Some(spot()), 30.0).unwrap();
        let mut dragged = false;
        for _ in 0..10 {
            clock.advance(1);
            e.push_fix(fix_at(east(200.0), &clock));
            e.tick();
            dragged |= matches!(e.anchor_state(), AnchorState::Dragging { .. });
        }
        assert!(dragged, "{:?}", e.anchor_state());
        e.anchor_state()
    })
}

/// Follow a two-point route with five fixes; the distance to the next
/// point must fall on every fix. Bounded.
fn follow_route(e: &Arc<Engine>, f: &Fx) {
    let (e, clock) = (e.clone(), f.clock.clone());
    bounded("route following", move || {
        let r = Route {
            id: uuid::Uuid::new_v4(),
            name: "North".into(),
            points: vec![wp("A", 15.5), wp("B", 15.6)],
        };
        e.save_route(&r).unwrap();
        e.activate_route(r.id).unwrap();
        let mut last = f64::MAX;
        for i in 0..5 {
            clock.advance(10);
            let lat = 15.40 + 0.01 * i as f64;
            e.push_fix(fix_at(LatLon { lat, lon: 73.8 }, &clock));
            let st = e.follow_status().expect("follow status after each fix");
            assert_eq!(st.next_name, "A");
            assert!(st.dtw_nm < last, "dtw {} !< {last}", st.dtw_nm);
            last = st.dtw_nm;
        }
    })
}

/// A job that is `Downloading` with bytes in, the server holding the rest.
fn transfer_in_flight(f: &Fx) -> (Arc<Engine>, dhruva_download::test_support::Server, String) {
    let (s, l, _, _) = kap_fixture(f);
    let e = Arc::new(f.open(&l));
    let rx = e.subscribe();
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "progress", |j| {
        j.phase == JobPhase::Downloading && j.done_bytes > 0
    });
    (e, s, id)
}

#[test]
fn download_to_closed_port_fails_with_no_internet() {
    // Port 1 on loopback refuses connections: nothing listens there, and
    // unlike bind-then-drop no other process can be handed it.
    let f = fx();
    let l = list(vec![source(
        "osm-kap",
        Format::Kap,
        ArchiveKind::SevenZ,
        &["*.kap"],
        vec![pack(
            "baltic-kap",
            "Baltic",
            "http://127.0.0.1:1/baltic.7z".into(),
        )],
    )]);
    let e = f.open(&l);
    assert!(matches!(
        e.download_pack("osm-kap", "baltic-kap", false),
        Err(EngineError::NoInternet)
    ));
}

#[test]
fn anchor_alarm_while_job_paused_no_internet() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = Arc::new(f.open(&l));
    let rx = e.subscribe();
    s.cut_plain_get_after(2000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    let j = wait_job(&rx, &mut Vec::new(), &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::NoInternet));
    s.stop();
    assert!(drag_alarm(&e, &f).is_alarm());
    assert_eq!(job(&e, &id).phase, JobPhase::Paused(PauseWhy::NoInternet));
}

#[test]
fn anchor_alarm_during_transfer() {
    let f = fx();
    let (e, s, id) = transfer_in_flight(&f);
    assert!(drag_alarm(&e, &f).is_alarm());
    // The transfer was in flight the whole time.
    assert_eq!(job(&e, &id).phase, JobPhase::Downloading);
    s.release();
}

#[test]
fn route_follow_during_transfer() {
    let f = fx();
    let (e, s, id) = transfer_in_flight(&f);
    follow_route(&e, &f);
    assert_eq!(job(&e, &id).phase, JobPhase::Downloading);
    s.release();
}

#[test]
fn route_follow_while_paused_and_server_stopped() {
    let f = fx();
    let (e, s, id) = transfer_in_flight(&f);
    let rx = e.subscribe();
    e.pause_download(&id).unwrap();
    s.release();
    wait_job(&rx, &mut Vec::new(), &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    s.stop();
    follow_route(&e, &f);
}

#[test]
fn engine_opens_offline() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let id = {
        let e = f.open(&l);
        let rx = e.subscribe();
        s.cut_plain_get_after(2000);
        let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
        wait_job(&rx, &mut Vec::new(), &id, "Paused", |j| {
            matches!(j.phase, JobPhase::Paused(_))
        });
        id
    };
    s.stop();
    assert!(f.lib.join(format!(".download-{id}")).is_dir());
    let kap = kap_bytes(f.dir.path(), "own.kap", 60.0);
    fs::write(f.lib.join("own.kap"), kap).unwrap();

    // The "server" is a listener that counts every connection.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let hits = Arc::new(AtomicUsize::new(0));
    let watcher = {
        let (stop, hits) = (stop.clone(), hits.clone());
        std::thread::spawn(move || {
            while listener.accept().is_ok() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                hits.fetch_add(1, Ordering::SeqCst);
            }
        })
    };
    let mut l2 = l.clone();
    for src in &mut l2.sources {
        for p in &mut src.packs {
            p.url = format!("http://{addr}/baltic.7z");
        }
    }

    let e = Arc::new(common::open(f.cfg()));
    e.set_chart_sources_for_tests(Some(l2));
    e.set_chart_sources_url_for_tests(&format!("http://{addr}/list.json"));
    assert_eq!(job(&e, &id).phase, JobPhase::Paused(PauseWhy::Restarted));
    assert!(
        e.charts().iter().any(|c| c.path.ends_with("own.kap")),
        "{:?}",
        e.charts().iter().map(|c| &c.path).collect::<Vec<_>>()
    );
    assert!(
        !e.charts()
            .iter()
            .any(|c| c.path.to_string_lossy().contains(".download-")),
    );
    // A real drag alarm, not GPS lost.
    assert!(matches!(drag_alarm(&e, &f), AnchorState::Dragging { .. }));
    // Still paused, and nothing connected to the "server".
    assert_eq!(job(&e, &id).phase, JobPhase::Paused(PauseWhy::Restarted));
    stop.store(true, Ordering::SeqCst);
    let _ = TcpStream::connect(addr);
    watcher.join().unwrap();
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "the engine used the network"
    );
}
