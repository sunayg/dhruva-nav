// SPDX-License-Identifier: GPL-3.0-or-later

//! The alarms come on time while `dhruvad serve` is flooded. An engine with
//! an anchor watch and a followed route runs beside the server, on loopback,
//! as in `serve.rs`.

mod support;

use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use chrono::Utc;
use dhruva_ai_tools::desk::{DeskConfig, DeskHooks};
use dhruva_ai_tools::gate::{Allow, Grants};
use dhruva_ai_tools::reader::ReaderConfig;
use dhruva_ai_tools::vpn::{Switch, VpnKey, VpnState, read_status, save_switch};
use dhruva_core::LatLon;
use dhruva_engine::{
    AnchorState, Engine, EngineConfig, EngineEvent, FixSource, MobState, PositionFix, Route,
    Waypoint,
};
use dhruvad::serve::{Hooks, ServeConfig, run_with};
use serde_json::json;
use support::http::*;
use support::*;
use uuid::Uuid;

const CALLERS: u8 = 200;

/// A position `east_m` metres east of the anchor.
fn at(east_m: f64) -> LatLon {
    LatLon {
        lat: 15.4,
        lon: 73.8 + east_m / (111_320.0 * 15.4_f64.to_radians().cos()),
    }
}

fn fix(pos: LatLon) -> PositionFix {
    PositionFix {
        pos,
        sog_kn: Some(1.0),
        cog_deg: None,
        accuracy_m: Some(5.0),
        time: Utc::now(),
        source: FixSource::Device,
    }
}

/// Run `act`; the event that `wanted` accepts must come within a second.
fn soon(
    events: &Receiver<EngineEvent>,
    what: &str,
    act: impl FnOnce(),
    wanted: impl Fn(&EngineEvent) -> bool,
) {
    let start = Instant::now();
    act();
    loop {
        let left = Duration::from_secs(1).saturating_sub(start.elapsed());
        match events.recv_timeout(left) {
            Ok(e) if wanted(&e) => return,
            Ok(_) => {}
            Err(_) => panic!("{what} is late"),
        }
    }
}

/// The server on a listener of the test's own. A caller at 127.0.0.N is the
/// device 100.64.0.N. The receiver hears when it has ended.
fn serve(w: &World) -> (SocketAddr, Receiver<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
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
        usual: None,
        device: None,
        port: address.port(),
    };
    let hooks = Hooks {
        listener,
        caller: Arc::new(|from| match from {
            IpAddr::V4(a) => IpAddr::V4(Ipv4Addr::new(100, 64, 0, a.octets()[3])),
            other => other,
        }),
        desk: DeskHooks::default(),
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
    let start = Instant::now();
    while !matches!(
        read_status(&w.own()).map(|s| s.state),
        Some(VpnState::On { .. })
    ) {
        assert!(start.elapsed() < WAIT, "the server does not listen");
        thread::sleep(Duration::from_millis(20));
    }
    (address, ended)
}

#[derive(Default)]
struct Seen {
    answered: AtomicUsize,
    refused: AtomicUsize,
    half: AtomicUsize,
}

#[test]
fn alarms_on_time_while_serve_is_flooded() {
    let w = World::new();
    let later_s = Arc::new(AtomicI64::new(0));
    let mut cfg = EngineConfig::new(w.theirs(), vec![]);
    cfg.no_tides = true;
    let (start, later) = (Utc::now(), later_s.clone());
    cfg.clock = Some(Arc::new(move || {
        start + chrono::Duration::seconds(later.load(Ordering::SeqCst))
    }));
    let engine = Engine::open(cfg).unwrap();
    assert!(engine.wait_for_data_open(WAIT));
    engine.set_boat_gps(true).unwrap();
    engine.push_fix(fix(at(0.0)));
    engine.arm_anchor(Some(at(0.0)), 30.0).unwrap();
    let waypoint = |pos| Waypoint {
        id: Uuid::new_v4(),
        name: "W".to_string(),
        pos,
        sym: None,
        note: None,
        created: None,
        eta: None,
    };
    let route = Route {
        id: Uuid::new_v4(),
        name: "R".to_string(),
        points: vec![waypoint(at(1000.0)), waypoint(at(5000.0))],
    };
    engine.save_route(&route).unwrap();
    engine.activate_route(route.id).unwrap();

    // The switch on and one app on another device let in.
    let on = Switch {
        on: true,
        device: None,
    };
    save_switch(&w.theirs(), &on).unwrap();
    let key = VpnKey::make().unwrap();
    let allow = Allow {
        routes: true,
        position: false,
    };
    Grants::at(&w.theirs())
        .add_vpn("Phone", &key.sha256(), allow)
        .unwrap();
    let (address, ended) = serve(&w);

    let p = json!({"lat_deg": 15.4, "lon_deg": 73.8});
    let q = json!({"lat_deg": 15.5, "lon_deg": 73.8});
    let times = call(
        7,
        "route_times",
        json!({"route": {"points": [p, q]}, "speed_kn": 5.0}),
    );
    let stop = Arc::new(AtomicBool::new(false));
    let seen = Arc::new(Seen::default());
    let callers: Vec<_> = (0..CALLERS)
        .map(|n| {
            let (stop, seen, times) = (stop.clone(), seen.clone(), times.clone());
            // A third with the right key, a third wrong, a third half-sent.
            let key = match n % 3 {
                0 => key.shown(),
                _ => VpnKey::make().unwrap().shown(),
            };
            thread::Builder::new()
                .stack_size(128 * 1024)
                .spawn(move || {
                    let from = IpAddr::V4(Ipv4Addr::new(127, 0, 0, n + 2));
                    while !stop.load(Ordering::SeqCst) {
                        let Ok(mut stream) = connect_from(from, address) else {
                            continue;
                        };
                        if n % 3 == 2 {
                            if stream.write_all(b"POST /mcp HTTP/1.1\r\nHo").is_ok() {
                                seen.half.fetch_add(1, Ordering::SeqCst);
                            }
                            thread::sleep(Duration::from_millis(100));
                            continue;
                        }
                        let version = Some("2026-07-28");
                        if send(&mut stream, address, Some(&key), version, &times).is_err() {
                            continue;
                        }
                        match answer(&mut stream) {
                            Some((200, _)) => seen.answered.fetch_add(1, Ordering::SeqCst),
                            Some((401, _)) => seen.refused.fetch_add(1, Ordering::SeqCst),
                            _ => 0,
                        };
                    }
                })
                .unwrap()
        })
        .collect();
    // The flood is on: each kind of caller has been heard.
    let waited = Instant::now();
    while [&seen.answered, &seen.refused, &seen.half]
        .iter()
        .any(|count| count.load(Ordering::SeqCst) == 0)
    {
        assert!(waited.elapsed() < WAIT, "the flood did not start");
        thread::sleep(Duration::from_millis(10));
    }

    let events = engine.subscribe();
    // Three fixes outside the circle over 5 s of the engine's clock.
    soon(
        &events,
        "anchor alarm",
        || {
            for _ in 0..3 {
                later_s.fetch_add(3, Ordering::SeqCst);
                engine.push_fix(fix(at(200.0)));
            }
        },
        |e| matches!(e, EngineEvent::Anchor(AnchorState::Dragging { .. })),
    );
    soon(
        &events,
        "route arrival",
        || engine.push_fix(fix(at(1000.0))),
        |e| matches!(e, EngineEvent::Follow(Some(s)) if s.next_index == 1),
    );
    soon(
        &events,
        "MOB",
        || {
            engine.mark_mob();
        },
        |e| matches!(e, EngineEvent::Mob(MobState::Active(_))),
    );

    stop.store(true, Ordering::SeqCst);
    save_switch(&w.theirs(), &Switch::default()).unwrap();
    ended.recv_timeout(WAIT).unwrap();
    for caller in callers {
        caller.join().unwrap();
    }
}
