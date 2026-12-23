// SPDX-License-Identifier: GPL-3.0-or-later
//! Safety needs no network: the anchor alarm, route following and the
//! chart list work while downloads fail, stall or have no server.

mod common;
mod dl_support;

use std::fs;
use std::net::TcpListener;

use common::fix_at;
use dhruva_core::LatLon;
use dhruva_download::sources::{ArchiveKind, Format};
use dhruva_engine::downloads::{JobPhase, PauseWhy};
use dhruva_engine::{AnchorState, EngineError, Route, Waypoint};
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
        for bad in ["downloads", "dhruva_download", "ureq"] {
            assert!(!text.contains(bad), "{name} mentions {bad}");
        }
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
    }
}

#[test]
fn anchor_alarm_while_download_fails() {
    // A source whose server is gone: nothing listens on the port.
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let f = fx();
    let l = list(vec![source(
        "osm-kap",
        Format::Kap,
        ArchiveKind::SevenZ,
        &["*.kap"],
        vec![pack(
            "baltic-kap",
            "Baltic",
            format!("http://127.0.0.1:{port}/baltic.7z"),
        )],
    )]);
    let e = f.open(&l);
    let rx = e.subscribe();

    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(spot(), &f.clock));
    e.arm_anchor(Some(spot()), 30.0).unwrap();

    // The download fails now, or pauses with NoInternet.
    match e.download_pack("osm-kap", "baltic-kap", false) {
        Err(EngineError::NoInternet) => {}
        Ok(id) => {
            let j = wait_job(&rx, &mut Vec::new(), &id, "Paused", |j| {
                matches!(j.phase, JobPhase::Paused(_))
            });
            assert_eq!(j.phase, JobPhase::Paused(PauseWhy::NoInternet));
        }
        other => panic!("{other:?}"),
    }

    // A drag outside the radius still raises the alarm.
    let mut dragged = false;
    for _ in 0..10 {
        f.clock.advance(1);
        e.push_fix(fix_at(east(200.0), &f.clock));
        e.tick();
        dragged |= matches!(e.anchor_state(), AnchorState::Dragging { .. });
    }
    assert!(dragged, "{:?}", e.anchor_state());
    assert!(e.anchor_state().is_alarm());
}

#[test]
fn route_follow_while_downloading() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();

    // A download paused part way, then the server stopped.
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut seen, &id, "progress", |j| {
        j.phase == JobPhase::Downloading && j.done_bytes > 0
    });
    e.pause_download(&id).unwrap();
    s.release();
    wait_job(&rx, &mut seen, &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    s.stop();

    let r = Route {
        id: uuid::Uuid::new_v4(),
        name: "North".into(),
        points: vec![wp("A", 15.5), wp("B", 15.6)],
    };
    e.save_route(&r).unwrap();
    e.activate_route(r.id).unwrap();
    let mut last = f64::MAX;
    for i in 0..5 {
        f.clock.advance(10);
        let lat = 15.40 + 0.01 * i as f64;
        e.push_fix(fix_at(LatLon { lat, lon: 73.8 }, &f.clock));
        let st = e.follow_status().expect("follow status after each fix");
        assert_eq!(st.next_name, "A");
        assert!(st.dtw_nm < last, "dtw {} !< {last}", st.dtw_nm);
        last = st.dtw_nm;
    }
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
    // A chart already in the Charts folder loads.
    fs::create_dir_all(&f.lib).unwrap();
    let kap = kap_bytes(f.dir.path(), "own.kap", 60.0);
    fs::write(f.lib.join("own.kap"), kap).unwrap();

    // No server, no source override: the engine opens and shows the job.
    let e = common::open(f.cfg());
    let j = job(&e, &id);
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Restarted));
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
    // The alarm works too.
    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(spot(), &f.clock));
    e.arm_anchor(Some(spot()), 30.0).unwrap();
    f.clock.advance(120);
    e.tick();
    assert!(e.anchor_state().is_alarm(), "{:?}", e.anchor_state());
}
