// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The plugin host, driven over a socket pair the way the engine drives it.
//! Needs the test plugins: `scripts/build-plugins.sh`.

mod common;

use common::*;
use dhruva_plugin_host::HostExit;
use dhruva_plugin_protocol::*;
use std::os::fd::AsFd;
use std::time::{Duration, Instant};

const S: fn(u64) -> Duration = Duration::from_secs;

fn event_paused() -> Call {
    Call::Event(Event::Paused)
}

fn go() -> Call {
    Call::Command {
        name: "go".into(),
        args: vec![],
    }
}

// ---------------------------------------------------------------- basics

#[test]
fn hello_reports_protocol_version() {
    let mut h = Harness::start();
    h.send(&ToHost::Hello {
        version: PROTOCOL_VERSION,
    });
    let r = h.wait_for(S(2), |m| match m {
        FromHost::Hello { version } => Some(*version),
        _ => None,
    });
    assert_eq!(r.expect("Hello back").0, PROTOCOL_VERSION);
}

/// An engine of another protocol version is told ours, and the host ends
/// with `Version`: it never half-serves.
#[test]
fn an_engine_of_another_protocol_version_ends_the_host() {
    for version in [PROTOCOL_VERSION - 1, PROTOCOL_VERSION + 1] {
        let mut h = Harness::start();
        h.send(&ToHost::Hello { version });
        let r = h.wait_for(S(2), |m| match m {
            FromHost::Hello { version } => Some(*version),
            _ => None,
        });
        assert_eq!(r.expect("Hello back").0, PROTOCOL_VERSION);
        assert_eq!(h.finish(S(5)), Some(Err(HostExit::Version)));
    }
}

#[test]
fn range_rings_loads_and_offers() {
    let mut h = Harness::start();
    let (offers, compiled) = h.load("org.test.rings", "range-rings").expect("loads");
    assert_eq!(offers.layers.len(), 1);
    assert_eq!(offers.layers[0].id, "rings");
    assert_eq!(offers.panels.len(), 1);
    assert_eq!(offers.panels[0].id, "main");
    let schema: serde_json::Value =
        serde_json::from_str(offers.settings_schema.as_deref().expect("schema")).unwrap();
    assert_eq!(schema["properties"].as_object().unwrap().len(), 3);
    assert!(
        compiled.is_some_and(|c| !c.is_empty()),
        "compiled bytes come back"
    );
    // What init asked the engine for, in order: the fix, then the layer and
    // the panel it drew.
    let reqs = h.requests();
    assert!(matches!(reqs.first(), Some(Request::ReadFix)), "{reqs:?}");
    assert!(
        reqs.iter()
            .any(|r| matches!(r, Request::SetLayer(l) if l.layer == "rings"))
    );
    assert!(
        reqs.iter()
            .any(|r| matches!(r, Request::SetPanel { panel, .. } if panel == "main"))
    );
}

#[test]
fn compiled_bytes_reload_without_compiling() {
    let mut h = Harness::start();
    let (first, took_first) = h.load_spec(
        LoadSpec::new("org.test.rings", plugin_wasm("range-rings")),
        None,
    );
    let compiled = first.expect("first load").1.expect("compiled bytes");
    // No wasm is sent: only the compiled bytes can make it load, so a host
    // that compiled would fail here (and the transfer of the source is not
    // part of what is timed).
    // Best of three: a loaded machine may delay one reload, but compiling
    // takes far longer than 50 ms, so a host that compiles never passes.
    let mut best = Duration::MAX;
    for _ in 0..3 {
        h.unload("org.test.rings");
        let mut spec = LoadSpec::new("org.test.rings", Vec::new());
        spec.compiled = Some(compiled.clone());
        let (r, took) = h.load_spec(spec, None);
        let (_, again) = r.expect("reload");
        assert!(
            again.is_none(),
            "nothing new to keep when the bytes were used"
        );
        best = best.min(took);
    }
    eprintln!(
        "first load {took_first:?}; best reload {best:?} ({} compiled bytes)",
        compiled.len()
    );
    assert!(best < Duration::from_millis(50), "reload took {best:?}");
}

#[test]
fn bad_compiled_bytes_fall_back_to_compiling() {
    let mut h = Harness::start();
    let mut spec = LoadSpec::new("org.test.rings", plugin_wasm("range-rings"));
    spec.compiled = Some(vec![1, 2, 3, 4, 5]);
    let (r, _) = h.load_spec(spec, None);
    let (_, compiled) = r.expect("loads anyway");
    assert!(
        compiled.is_some(),
        "fresh compiled bytes replace the bad ones"
    );
}

#[test]
fn garbage_wasm_is_load_failed_and_host_lives() {
    let mut h = Harness::start();
    let spec = LoadSpec::new("org.test.junk", b"not a component".to_vec());
    let (r, _) = h.load_spec(spec, None);
    assert!(r.is_err());
    h.ping_pong(1, S(2)).expect("host still answers");
}

#[test]
fn data_dir_handle_is_accepted() {
    let dir = tempfile::tempdir().unwrap();
    let f = std::fs::File::open(dir.path()).unwrap();
    let mut h = Harness::start();
    let spec = LoadSpec::new("org.test.rings", plugin_wasm("range-rings"));
    let (r, _) = h.load_spec(spec, Some(f.as_fd()));
    r.expect("loads with a data folder");
}

// ---------------------------------------------------------------- calls and data

#[test]
fn settings_changed_event_reaches_the_plugin() {
    let mut h = Harness::start();
    h.load("org.test.rings", "range-rings").expect("loads");
    h.call(
        1,
        "org.test.rings",
        Call::Event(Event::SettingsChanged {
            settings_json: r#"{"mark_name":"abc"}"#.into(),
        }),
    );
    let done = h.wait_done(1, S(5)).expect("call finished");
    assert_eq!(done, Ok(CallOutput::Done));
    // The plugin read the mark it was told to draw around.
    assert!(
        h.requests()
            .iter()
            .any(|r| matches!(r, Request::ReadMark(id) if id == "abc")),
        "{:?}",
        h.requests()
    );
}

#[test]
fn command_returns_its_value() {
    let mut h = Harness::start();
    h.load("org.test.rings", "range-rings").expect("loads");
    h.call(
        1,
        "org.test.rings",
        Call::Command {
            name: "redraw".into(),
            args: vec![],
        },
    );
    assert_eq!(
        h.wait_done(1, S(5)).expect("done"),
        Ok(CallOutput::Value(Value::Text("redrawn".into())))
    );
    h.call(
        2,
        "org.test.rings",
        Call::Command {
            name: "nope".into(),
            args: vec![],
        },
    );
    let r = h.wait_done(2, S(5)).expect("done");
    assert!(r.is_err(), "{r:?}");
}

#[test]
fn engine_replies_reach_the_plugin_and_layers_come_back() {
    let fix = FixData {
        at: LatLon {
            lat_deg: 50.0,
            lon_deg: -4.0,
        },
        cog_deg: Some(90.0),
        sog_kn: Some(5.0),
        accuracy_m: Some(4.0),
        utc_ms: 1_000,
        simulated: false,
    };
    let responder: Responder = Box::new(move |req| {
        Some(Ok(match req {
            Request::ReadFix => Reply::Fix(Some(fix)),
            _ => Reply::Done,
        }))
    });
    let mut h = Harness::start_with(
        dhruva_plugin_host::HostConfig {
            workers: 3,
            ..Default::default()
        },
        responder,
    );
    h.load("org.test.rings", "range-rings").expect("loads");
    let reqs = h.requests();
    let layer = reqs
        .iter()
        .find_map(|r| match r {
            Request::SetLayer(l) => Some(l),
            _ => None,
        })
        .expect("a layer");
    assert_eq!(layer.layer, "rings");
    assert_eq!(layer.features.len(), 3);
    match &layer.features[0].geometry {
        Geometry::Polyline { points, label, .. } => {
            assert_eq!(points.len(), 65);
            assert_eq!(label.as_deref(), Some("1 nm"));
            // The first point is due north of the boat, 1 nm away.
            assert!((points[0].lat_deg - (50.0 + 1.0 / 60.0)).abs() < 1e-3);
        }
        other => panic!("{other:?}"),
    }
    let panel = reqs
        .iter()
        .find_map(|r| match r {
            Request::SetPanel { tree, .. } => Some(tree),
            _ => None,
        })
        .expect("a panel");
    assert_eq!(panel.id, "root");
    assert_eq!(panel.children.len(), 2);
    assert!(matches!(panel.children[0].kind, UiKind::Facts { .. }));
}

#[test]
fn notice_flood_all_arrive_and_are_answered() {
    let mut h = Harness::start();
    let mut spec = LoadSpec::new("org.test.flood", plugin_wasm("notice-flood"));
    spec.permissions = vec![Permission::Notices];
    let (r, _) = h.load_spec(spec, None);
    r.expect("loads");
    let n = h
        .requests()
        .iter()
        .filter(|r| matches!(r, Request::Notice(_)))
        .count();
    assert_eq!(
        n, 1000,
        "the host forwards every one; the engine limits them"
    );
}

/// The compiled bytes of a test plugin. Compiling takes seconds on a loaded
/// machine and is not what the timing tests check, so they load from these
/// bytes and time only the deadline and unload paths.
fn precompiled(name: &str) -> Vec<u8> {
    let mut h = Harness::start();
    let (r, _) = h.load_spec(
        LoadSpec::new("org.test.precompile", plugin_wasm(name)),
        None,
    );
    r.expect("loads")
        .1
        .expect("the host returns the compiled bytes")
}

#[test]
fn reply_wait_is_bounded_by_the_deadline() {
    // The engine never answers: init must end by its own deadline.
    let responder: Responder = Box::new(|_| None);
    let mut h = Harness::start_with(
        dhruva_plugin_host::HostConfig {
            workers: 3,
            ..Default::default()
        },
        responder,
    );
    let mut spec = LoadSpec::new("org.test.rings", plugin_wasm("range-rings"));
    spec.limits.init_ms = 1500;
    spec.compiled = Some(precompiled("range-rings"));
    let start = Instant::now();
    let (r, _) = h.load_spec(spec, None);
    assert!(r.is_err(), "init cannot finish without answers");
    // The deadline is 1.5 s; the bound is that plus a wide margin. The margin is for a loaded machine; the point is
    // that the wait ends by the deadline and does not hang on the engine.
    assert!(start.elapsed() < S(12), "took {:?}", start.elapsed());
    assert!(h.seen.iter().any(|(_, m)| matches!(
        m,
        FromHost::Fault {
            kind: FaultKind::Deadline,
            ..
        }
    )));
}

#[test]
fn over_cap_layer_is_refused_in_the_host() {
    let mut h = Harness::start();
    h.load("org.test.huge", "huge-layer").expect("loads");
    h.call(1, "org.test.huge", go());
    let r = h.wait_done(1, S(20)).expect("call finished");
    let text = r.expect_err("the plugin got an error");
    assert!(text.contains("TooLarge"), "{text}");
    assert!(
        !h.requests()
            .iter()
            .any(|r| matches!(r, Request::SetLayer(l) if l.layer == "huge")),
        "nothing went on the wire"
    );
    h.ping_pong(1, S(2)).expect("host fine");
}

#[test]
fn a_timed_layer_reaches_the_engine_with_its_ranges() {
    let mut h = Harness::start();
    h.load("org.test.timed", "timed-layer").expect("loads");
    h.call(1, "org.test.timed", go());
    h.wait_done(1, S(20))
        .expect("call finished")
        .expect("the plugin got no error");
    let reqs = h.requests();
    let layer = reqs
        .iter()
        .find_map(|r| match r {
            Request::SetLayer(l) if l.layer == "timed" => Some(l),
            _ => None,
        })
        .expect("a layer");
    assert_eq!(layer.features.len(), 3);
    // Each range travels with its feature, in order. The backwards range is
    // the engine's to leave out (as a bad coordinate is); the host keeps the
    // layer whole and the plugin is not told off.
    let ranges: Vec<(i64, i64)> = layer.times.iter().map(|t| (t.from_ms, t.to_ms)).collect();
    assert_eq!(ranges, [(1_000, 2_000), (2_000, 3_000), (9_000, 4_000)]);
    h.ping_pong(1, S(2)).expect("host fine");
}

#[test]
fn over_cap_timed_layer_is_refused_in_the_host() {
    let mut h = Harness::start();
    h.load("org.test.timed", "timed-layer").expect("loads");
    h.call(
        1,
        "org.test.timed",
        Call::Command {
            name: "big".into(),
            args: vec![],
        },
    );
    let r = h.wait_done(1, S(20)).expect("call finished");
    let text = r.expect_err("the plugin got an error");
    assert!(text.contains("TooLarge"), "{text}");
    assert!(
        !h.requests().iter().any(|r| matches!(
            r,
            Request::SetLayer(_) | Request::LayerPart(_) | Request::LayerCommit { .. }
        )),
        "nothing went on the wire"
    );
    h.ping_pong(1, S(2)).expect("host fine");
}

#[test]
fn a_route_draft_reaches_the_engine_with_named_points_and_etas() {
    let mut h = Harness::start();
    h.load("org.test.routedraft", "route-draft").expect("loads");
    h.call(1, "org.test.routedraft", go());
    h.wait_done(1, S(20))
        .expect("call finished")
        .expect("the plugin got no error");
    let reqs = h.requests();
    let draft = reqs
        .iter()
        .find_map(|r| match r {
            Request::Propose(d) => Some(d),
            _ => None,
        })
        .expect("a proposal");
    assert_eq!(draft.note.as_deref(), Some("2 days, 1 stop"));
    let ProposedData::NewNamedRoute(route) = &draft.data else {
        panic!("a route with named points: {:?}", draft.data)
    };
    assert_eq!(route.name, "Atlantic");
    let seen: Vec<(Option<&str>, Option<&str>, Option<i64>)> = route
        .points
        .iter()
        .map(|p| (p.name.as_deref(), p.note.as_deref(), p.eta_ms))
        .collect();
    assert_eq!(
        seen,
        [
            (Some("Start"), None, Some(1_800_000_000_000)),
            (None, None, None),
            (
                Some("Horta"),
                Some("Horta, stop 12 h, leave Wed 07:00"),
                Some(1_800_086_400_000)
            ),
            (Some("Finish"), None, Some(1_800_172_800_000)),
        ]
    );
    h.ping_pong(1, S(2)).expect("host fine");
}

#[test]
fn bad_eta_route_draft_is_refused_in_the_host() {
    let mut h = Harness::start();
    h.load("org.test.routedraft", "route-draft").expect("loads");
    let mut id = 0;
    for cmd in ["eta-before-1970", "eta-after-9999", "off-globe"] {
        id += 1;
        h.call(
            id,
            "org.test.routedraft",
            Call::Command {
                name: cmd.into(),
                args: vec![],
            },
        );
        let r = h.wait_done(id, S(20)).expect("call finished");
        let text = r.expect_err(cmd);
        assert!(text.contains("InvalidInput"), "{cmd}: {text}");
    }
    assert!(
        !h.requests()
            .iter()
            .any(|r| matches!(r, Request::Propose(_))),
        "no bad draft went on the wire"
    );
    // No strike, no fault: the same plugin may send a good one, and the host
    // is fine.
    id += 1;
    h.call(id, "org.test.routedraft", go());
    assert!(h.wait_done(id, S(20)).expect("call finished").is_ok());
    assert!(
        h.requests()
            .iter()
            .any(|r| matches!(r, Request::Propose(_)))
    );
    h.ping_pong(1, S(2)).expect("host fine");
}

#[test]
fn over_cap_panel_is_refused_in_the_host() {
    let mut h = Harness::start();
    h.load("org.test.deep", "deep-panel").expect("loads");
    h.call(1, "org.test.deep", go());
    let r = h.wait_done(1, S(20)).expect("call finished");
    let text = r.expect_err("the plugin got an error");
    assert!(text.contains("TooLarge"), "{text}");
    assert!(
        !h.requests()
            .iter()
            .any(|r| matches!(r, Request::SetPanel { .. })),
        "nothing went on the wire"
    );
}

/// Bad data from one plugin is that plugin's error and nothing more: the
/// host refuses it before anything is sent, and the other plugin in the same
/// host goes on answering.
#[test]
fn bad_panel_data_is_refused_in_the_host_and_the_other_plugin_runs() {
    let mut h = Harness::start();
    h.load("org.test.bad", "bad-panel-data").expect("loads");
    h.load("org.test.rings", "range-rings").expect("loads");
    let sent_before = h
        .requests()
        .iter()
        .filter(|r| matches!(r, Request::SetPanel { .. } | Request::UpdateNode { .. }))
        .count();
    let mut id = 0;
    for cmd in [
        "nan-cell",
        "off-globe-box",
        "nan-value",
        "far-time",
        "far-chart-time",
        "update-nan",
    ] {
        id += 1;
        h.call(
            id,
            "org.test.bad",
            Call::Command {
                name: cmd.into(),
                args: vec![],
            },
        );
        let r = h.wait_done(id, S(20)).expect("call finished");
        let text = r.expect_err(cmd);
        assert!(text.contains("InvalidInput"), "{cmd}: {text}");
        // The other plugin is not held up and not hurt.
        id += 1;
        h.call(id, "org.test.rings", event_paused());
        assert_eq!(
            h.wait_done(id, S(5)).expect("answers"),
            Ok(CallOutput::Done)
        );
    }
    let sent_after = h
        .requests()
        .iter()
        .filter(|r| matches!(r, Request::SetPanel { .. } | Request::UpdateNode { .. }))
        .count();
    assert_eq!(sent_before, sent_after, "no bad panel went on the wire");
    // The same plugin may send good data afterwards, and it gets through.
    id += 1;
    h.call(
        id,
        "org.test.bad",
        Call::Command {
            name: "good".into(),
            args: vec![],
        },
    );
    assert!(h.wait_done(id, S(20)).expect("call finished").is_ok());
    assert!(
        h.requests()
            .iter()
            .any(|r| matches!(r, Request::SetPanel { .. }))
    );
    h.ping_pong(1, S(2)).expect("host fine");
}

/// The `fields` and `chart-query` interfaces are reserved as `@unstable`
/// (spec §7.5) and are not in the stage 4 world, so the host does not provide
/// them. A plugin built against a world that imports one is refused at load
/// with a plain `LoadFailed` that names the import (spec §7.1: unstable work
/// is not part of what the host offers). It is not a crash, and the host and
/// the other plugins are not hurt.
#[test]
fn a_plugin_that_imports_an_unstable_interface_is_refused_at_load() {
    let mut h = Harness::start();
    let text = h
        .load("org.test.fields", "needs-fields")
        .expect_err("a plugin that needs `fields` does not load");
    assert!(text.contains("dhruva:plugin/fields"), "{text}");
    // The stage 5 stubs (publish and read a field; check segments) are
    // refused the same way.
    let text = h
        .load("org.test.fields2", "fields-stub")
        .expect_err("the fields stub does not load");
    assert!(text.contains("dhruva:plugin/fields"), "{text}");
    let text = h
        .load("org.test.cq", "chart-query-stub")
        .expect_err("the chart-query stub does not load");
    assert!(text.contains("dhruva:plugin/chart-query"), "{text}");
    h.load("org.test.rings", "range-rings").expect("loads");
    h.call(1, "org.test.rings", event_paused());
    assert_eq!(h.wait_done(1, S(5)).expect("answers"), Ok(CallOutput::Done));
    h.ping_pong(1, S(2)).expect("host fine");
    // Nothing in the host's messages was a fault.
    assert!(
        !h.seen_faults(),
        "a refused load is a LoadFailed, not a fault"
    );
}

/// A plugin built for another version of the `dhruva:plugin` interface
/// (here a made-up `@0.0.9`) cannot link. It is refused at load with the
/// plain words a person can act on, as a `LoadFailed` and not a fault (so
/// no strike), and the host and the other plugins are not hurt. Unlike the
/// reserved `fields` interface (a plugin from the future), this one says
/// "rebuild".
#[test]
fn plugin_built_for_older_interface_says_rebuild() {
    let mut h = Harness::start();
    let text = h
        .load("org.test.old", "old-interface")
        .expect_err("a plugin built for @0.0.9 does not load");
    assert_eq!(text, "Rebuild this plugin for this Dhruva");
    h.load("org.test.rings", "range-rings").expect("loads");
    h.ping_pong(1, S(2)).expect("host fine");
    assert!(!h.seen_faults(), "a refused load is not a fault");
}

// ---------------------------------------------------------------- faults

#[test]
fn quick_call_overrun_is_deadline_fault() {
    let mut h = Harness::start();
    h.load("org.test.spin", "spin-quick").expect("loads");
    h.load("org.test.rings", "range-rings").expect("loads");
    let start = Instant::now();
    h.call(1, "org.test.spin", event_paused());
    h.call(2, "org.test.rings", event_paused());
    // The other plugin is not held up by the spinner.
    let done = h.wait_done(2, S(1)).expect("the other call finished");
    assert_eq!(done, Ok(CallOutput::Done));
    let (kind, text, at) = h.wait_fault("org.test.spin", S(4)).expect("a fault");
    assert_eq!(kind, FaultKind::Deadline, "{text}");
    let took = at.duration_since(start);
    assert!(took < Duration::from_millis(2500), "took {took:?}");
    assert!(took > Duration::from_millis(1900), "too early: {took:?}");
    // The call is settled, and the plugin is stopped for good.
    assert!(h.wait_done(1, S(2)).expect("done").is_err());
    h.call(3, "org.test.spin", event_paused());
    assert!(h.wait_done(3, S(2)).expect("done").is_err());
}

#[test]
fn job_ignoring_cancel_is_trapped_5s_after_cancel() {
    let mut h = Harness::start();
    h.load("org.test.job", "spin-job").expect("loads");
    h.call(
        1,
        "org.test.job",
        Call::Job {
            job: 7,
            name: "spin".into(),
            args: vec![],
        },
    );
    // A job has no deadline: 2.6 s is past the quick one and nothing happens.
    assert!(
        h.wait_fault("org.test.job", Duration::from_millis(2600))
            .is_err(),
        "a job must not get the quick deadline"
    );
    let cancelled = Instant::now();
    h.send(&ToHost::Cancel {
        plugin: pid("org.test.job"),
        job: 7,
    });
    let (kind, text, at) = h.wait_fault("org.test.job", S(8)).expect("a fault");
    assert_eq!(kind, FaultKind::Deadline, "{text}");
    let took = at.duration_since(cancelled);
    assert!(took >= Duration::from_millis(5000), "too early: {took:?}");
    assert!(took <= Duration::from_millis(5500), "too late: {took:?}");
}

#[test]
fn pause_does_not_switch_deadlines_off() {
    let mut h = Harness::start();
    h.load("org.test.spin", "spin-quick").expect("loads");
    h.send(&ToHost::Pause);
    let start = Instant::now();
    h.call(1, "org.test.spin", event_paused());
    let (kind, _, at) = h.wait_fault("org.test.spin", S(4)).expect("a fault");
    assert_eq!(kind, FaultKind::Deadline);
    assert!(at.duration_since(start) < Duration::from_millis(2500));
}

#[test]
fn time_the_process_was_frozen_does_not_count() {
    // Stall the ticker for 1.5 s, as a frozen process would be: nothing
    // ticks and nothing runs. The 1 s limit counts only the time it ran.
    let stall_ms = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let hook = {
        let stall_ms = stall_ms.clone();
        dhruva_plugin_host::TickHook(std::sync::Arc::new(move || {
            let ms = stall_ms.swap(0, std::sync::atomic::Ordering::SeqCst);
            if ms > 0 {
                std::thread::sleep(Duration::from_millis(ms));
            }
        }))
    };
    let mut h = Harness::start_with(
        dhruva_plugin_host::HostConfig {
            workers: 3,
            tick_hook: Some(hook),
            ..Default::default()
        },
        default_responder(),
    );
    let mut spec = LoadSpec::new("org.test.spin", plugin_wasm("spin-quick"));
    spec.limits.quick_ms = 1000;
    h.load_spec(spec, None).0.expect("loads");
    let start = Instant::now();
    h.call(1, "org.test.spin", event_paused());
    std::thread::sleep(Duration::from_millis(300));
    stall_ms.store(1500, std::sync::atomic::Ordering::SeqCst);
    let (kind, _, at) = h.wait_fault("org.test.spin", S(5)).expect("a fault");
    assert_eq!(kind, FaultKind::Deadline);
    // The stall ends at about 1.8 s; with the stall not counted the fault is
    // due at about 2.5 s, not at 1.8 s.
    let took = at.duration_since(start);
    assert!(took > Duration::from_millis(2300), "too early: {took:?}");
    assert!(took < Duration::from_millis(3500), "too late: {took:?}");
}

#[test]
fn memory_cap_traps_the_plugin_only() {
    let mut h = Harness::start();
    // memory-hog uses its init, so the failure is a failed load.
    let (r, _) = h.load_spec(
        LoadSpec::new("org.test.hog", plugin_wasm("memory-hog")),
        None,
    );
    let text = r.expect_err("memory-hog cannot load under 128 MiB");
    assert!(!text.is_empty());
    let faults: Vec<_> = h
        .seen
        .iter()
        .filter_map(|(_, m)| match m {
            FromHost::Fault { kind, .. } => Some(*kind),
            _ => None,
        })
        .collect();
    assert_eq!(faults, vec![FaultKind::OutOfMemory], "seen {:?}", h.seen);
    h.ping_pong(1, S(2)).expect("host still answers");
    h.load("org.test.rings", "range-rings")
        .expect("another plugin still loads");
}

/// The 512 MiB per-plugin cap of Android (spec §6.6) is enforced by the same
/// Wasmtime `StoreLimits` as the 1 GiB cap on Linux: a manifest that asks
/// for more still gets 512 MiB. Run here with the config the Android host
/// library uses (`HostConfig::android`).
#[test]
fn per_plugin_memory_cap_holds_on_android_config() {
    assert_eq!(
        dhruva_plugin_host::HostConfig::android().max_plugin_memory_bytes,
        512 << 20
    );
    assert_eq!(
        dhruva_plugin_host::HostConfig::default().max_plugin_memory_bytes,
        1 << 30
    );
    let mut h = Harness::start_with(
        dhruva_plugin_host::HostConfig {
            workers: 3,
            ..dhruva_plugin_host::HostConfig::android()
        },
        default_responder(),
    );
    // The manifest asked for 1 GiB; memory-hog tries 2 GiB.
    let mut spec = LoadSpec::new("org.test.hog", plugin_wasm("memory-hog"));
    spec.limits.memory_bytes = 1 << 30;
    let (r, _) = h.load_spec(spec, None);
    let text = r.expect_err("memory-hog cannot load under 512 MiB");
    assert!(text.contains("limit 512 MiB"), "{text}");
    let faults: Vec<_> = h
        .seen
        .iter()
        .filter_map(|(_, m)| match m {
            FromHost::Fault { kind, text, .. } => Some((*kind, text.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(faults.len(), 1, "seen {:?}", h.seen);
    assert_eq!(faults[0].0, FaultKind::OutOfMemory);
    // A smaller ask is still honoured: the lesser of the two holds.
    let mut spec = LoadSpec::new("org.test.hog2", plugin_wasm("memory-hog"));
    spec.limits.memory_bytes = 64 << 20;
    let (r, _) = h.load_spec(spec, None);
    let text = r.expect_err("memory-hog cannot load under 64 MiB");
    assert!(text.contains("limit 64 MiB"), "{text}");
    h.ping_pong(1, S(2)).expect("host still answers");
    h.load("org.test.rings", "range-rings")
        .expect("another plugin still loads");
}

#[test]
fn stack_overflow_is_a_fault() {
    let mut h = Harness::start();
    h.load("org.test.stack", "stack-overflow").expect("loads");
    h.call(1, "org.test.stack", go());
    let (kind, text, _) = h.wait_fault("org.test.stack", S(10)).expect("a fault");
    assert_eq!(kind, FaultKind::StackOverflow, "{text}");
    h.ping_pong(1, S(2)).expect("host still answers");
}

#[test]
fn trap_in_init_is_load_failed() {
    let mut h = Harness::start();
    let (r, _) = h.load_spec(
        LoadSpec::new("org.test.trap", plugin_wasm("trap-init")),
        None,
    );
    let text = r.expect_err("init traps");
    assert!(!text.is_empty());
    h.ping_pong(1, S(2)).expect("host still answers");
}

// ---------------------------------------------------------------- workers and heartbeat

#[test]
fn ping_answered_while_all_workers_busy() {
    let mut h = Harness::with_workers(2);
    h.load("org.test.job", "spin-job").expect("loads");
    h.load("org.test.spin", "spin-quick").expect("loads");
    h.call(
        1,
        "org.test.job",
        Call::Job {
            job: 1,
            name: "spin".into(),
            args: vec![],
        },
    );
    h.call(2, "org.test.spin", event_paused());
    // Both workers are now inside plugin code.
    std::thread::sleep(Duration::from_millis(400));
    let took = h.ping_pong(9, S(2)).expect("pong");
    assert!(took < Duration::from_millis(100), "pong took {took:?}");
}

#[test]
fn quick_worker_kept_free_from_jobs() {
    let mut h = Harness::with_workers(2);
    h.load("org.test.job1", "spin-job").expect("loads");
    h.load("org.test.job2", "spin-job").expect("loads");
    h.load("org.test.rings", "range-rings").expect("loads");
    for (n, id) in [(1, "org.test.job1"), (2, "org.test.job2")] {
        h.call(
            n,
            id,
            Call::Job {
                job: n,
                name: "spin".into(),
                args: vec![],
            },
        );
    }
    // One job runs; the other waits, because one worker is kept for quick calls.
    std::thread::sleep(Duration::from_millis(300));
    let start = Instant::now();
    h.call(3, "org.test.rings", event_paused());
    let done = h.wait_done(3, S(2)).expect("a quick call still runs");
    assert_eq!(done, Ok(CallOutput::Done));
    assert!(start.elapsed() < S(2));
    // Job 2 is still waiting, not running: cancelling it drops it unrun.
    h.send(&ToHost::Cancel {
        plugin: pid("org.test.job2"),
        job: 2,
    });
    assert_eq!(
        h.wait_done(2, S(2)).expect("job 2 answered"),
        Err("cancelled".to_string())
    );
    assert!(
        !h.seen
            .iter()
            .any(|(_, m)| matches!(m, FromHost::Fault { .. })),
        "no fault: {:?}",
        h.seen
    );
}

// ---------------------------------------------------------------- the end

#[test]
fn undecodable_frame_ends_host_cleanly() {
    let mut h = Harness::start();
    // Length 8, then bytes that are no message.
    let mut bytes = 8u32.to_le_bytes().to_vec();
    bytes.extend_from_slice(&[0xFF; 8]);
    h.send_raw(&bytes);
    let r = h.finish(S(3)).expect("run returned");
    assert!(matches!(r, Err(HostExit::Protocol)), "{r:?}");
}

#[test]
fn shutdown_ends_run_even_with_a_spinning_job() {
    let mut h = Harness::start();
    h.load("org.test.job", "spin-job").expect("loads");
    h.call(
        1,
        "org.test.job",
        Call::Job {
            job: 1,
            name: "spin".into(),
            args: vec![],
        },
    );
    std::thread::sleep(Duration::from_millis(300));
    h.send(&ToHost::Shutdown);
    let r = h.finish(S(3)).expect("run returned");
    assert!(r.is_ok(), "{r:?}");
}

#[test]
fn closed_socket_ends_run() {
    let mut h = Harness::start();
    h.load("org.test.spin", "spin-quick").expect("loads");
    h.call(1, "org.test.spin", event_paused());
    std::thread::sleep(Duration::from_millis(200));
    h.close();
    let r = h.finish(S(3)).expect("run returned");
    assert!(r.is_ok(), "{r:?}");
}

// ---------------------------------------------------------------- blocking in host code

#[test]
fn sleeping_plugin_gets_a_deadline_fault() {
    let mut h = Harness::start();
    h.load("org.test.sleep", "sleep-quick").expect("loads");
    let start = Instant::now();
    h.call(1, "org.test.sleep", event_paused());
    let (kind, text, at) = h.wait_fault("org.test.sleep", S(5)).expect("a fault");
    assert_eq!(kind, FaultKind::Deadline, "{text}");
    assert!(at.duration_since(start) < Duration::from_millis(2500));
    assert!(h.wait_done(1, S(2)).expect("done").is_err());
}

#[test]
fn shutdown_ends_run_while_a_plugin_sleeps() {
    let mut h = Harness::start();
    h.load("org.test.sleep", "sleep-quick").expect("loads");
    h.call(1, "org.test.sleep", event_paused());
    std::thread::sleep(Duration::from_millis(300));
    h.send(&ToHost::Shutdown);
    let r = h.finish(S(1)).expect("run returned within a second");
    assert!(r.is_ok(), "{r:?}");
}

#[test]
fn unload_while_sleeping_frees_the_slot() {
    // Compiled first: compiling later would outlast the sleeper's 2 s call
    // deadline on a loaded machine, and that would be a fault of its own.
    let compiled = precompiled("range-rings");
    let mut h = Harness::start();
    h.load("org.test.sleep", "sleep-quick").expect("loads");
    h.call(1, "org.test.sleep", event_paused());
    std::thread::sleep(Duration::from_millis(300));
    h.unload("org.test.sleep");
    // The same id loads again at once, and the sleeper made no fault.
    let mut again = LoadSpec::new("org.test.sleep", plugin_wasm("range-rings"));
    again.compiled = Some(compiled);
    let start = Instant::now();
    let (r, _) = h.load_spec(again, None);
    r.expect("loads again");
    // The sleeper sleeps 60 s and its call deadline is 2 s; the load must not
    // wait for either. The margin is for a loaded machine.
    assert!(start.elapsed() < S(15), "took {:?}", start.elapsed());
    // The sleeper's call ends at once; its answer may already have arrived
    // while the new copy was loading.
    let answered = h
        .seen
        .iter()
        .any(|(_, m)| matches!(m, FromHost::CallDone { id, result: Err(_) } if id.0 == 1));
    assert!(
        answered || h.wait_done(1, S(1)).expect("done").is_err(),
        "the sleeper's call was never answered"
    );
    assert!(
        !h.seen
            .iter()
            .any(|(_, m)| matches!(m, FromHost::Fault { .. })),
        "an unloaded plugin is not at fault"
    );
}

#[test]
fn tcp_connect_is_refused() {
    // A listener that really is there: only the host's refusal can stop the
    // plugin from connecting to it.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let mut h = Harness::start();
    h.load("org.test.tcp", "tcp-connect").expect("loads");
    h.call(
        1,
        "org.test.tcp",
        Call::Command {
            name: "go".into(),
            args: vec![("addr".into(), Value::Text(addr))],
        },
    );
    match h.wait_done(1, S(10)).expect("done") {
        Ok(CallOutput::Value(Value::Text(t))) => assert!(t.starts_with("refused"), "{t}"),
        other => panic!("{other:?}"),
    }
}

// ---------------------------------------------------------------- files

fn open_path(path: &str) -> Call {
    Call::Command {
        name: "go".into(),
        args: vec![("path".into(), Value::Text(path.into()))],
    }
}

fn text_of(r: Result<CallOutput, String>) -> String {
    match r {
        Ok(CallOutput::Value(Value::Text(t))) => t,
        other => panic!("{other:?}"),
    }
}

#[test]
fn file_open_is_refused_without_a_data_folder() {
    let mut h = Harness::start();
    h.load("org.test.fs", "fs-open").expect("loads");
    for (n, path) in [(1, "/x"), (2, "/etc/passwd"), (3, "/proc/self/environ")] {
        h.call(n, "org.test.fs", open_path(path));
        let t = text_of(h.wait_done(n, S(10)).expect("done"));
        assert!(t.starts_with("error"), "{path}: {t}");
    }
}

#[test]
fn data_folder_is_the_whole_file_system() {
    // `outer` holds the data folder and, beside it, a file that must stay out
    // of reach, with known content.
    let outer = tempfile::tempdir().unwrap();
    let secret = outer.path().join("secret.txt");
    std::fs::write(&secret, b"top secret").unwrap();
    let data = outer.path().join("data");
    std::fs::create_dir(&data).unwrap();
    std::fs::write(data.join("x"), b"hello").unwrap();
    std::os::unix::fs::symlink(&secret, data.join("abs")).unwrap();
    std::os::unix::fs::symlink("../secret.txt", data.join("rel")).unwrap();
    std::os::unix::fs::symlink("..", data.join("up")).unwrap();
    let f = std::fs::File::open(&data).unwrap();
    let mut h = Harness::start();
    let spec = LoadSpec::new("org.test.fs", plugin_wasm("fs-open"));
    let (r, _) = h.load_spec(spec, Some(f.as_fd()));
    r.expect("loads");
    h.call(1, "org.test.fs", open_path("/x"));
    assert_eq!(text_of(h.wait_done(1, S(10)).expect("done")), "read 5");
    // A link that stays inside the folder is followed.
    std::os::unix::fs::symlink("x", data.join("inside")).unwrap();
    h.call(2, "org.test.fs", open_path("/inside"));
    assert_eq!(text_of(h.wait_done(2, S(10)).expect("done")), "read 5");
    // It cannot leave the folder: not by a path, and not by a link to a real
    // file outside (absolute, relative, or through a link to the parent).
    for (n, path) in [
        (3, "/../etc/passwd"),
        (4, "/etc/passwd"),
        (5, "/abs"),
        (6, "/rel"),
        (7, "/up/secret.txt"),
    ] {
        h.call(n, "org.test.fs", open_path(path));
        let t = text_of(h.wait_done(n, S(10)).expect("done"));
        assert!(t.starts_with("error"), "{path}: {t}");
    }
}

/// A pipe or a socket in the data folder is refused at the open, at once: a
/// read of a pipe nobody writes to would block inside the host.
#[test]
fn fifo_and_socket_in_the_data_folder_are_refused() {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("pipe");
    let c = CString::new(fifo.as_os_str().as_bytes()).unwrap();
    // SAFETY: a valid NUL-terminated path.
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    let _listener = std::os::unix::net::UnixListener::bind(dir.path().join("sock")).unwrap();
    std::fs::write(dir.path().join("plain"), b"hello").unwrap();
    let f = std::fs::File::open(dir.path()).unwrap();
    let mut h = Harness::start();
    let spec = LoadSpec::new("org.test.fs", plugin_wasm("fs-open"));
    let (r, _) = h.load_spec(spec, Some(f.as_fd()));
    r.expect("loads");
    for (n, path) in [(1, "/pipe"), (2, "/sock")] {
        let start = Instant::now();
        h.call(n, "org.test.fs", open_path(path));
        let t = text_of(h.wait_done(n, S(5)).expect("answered, not hung"));
        assert!(t.starts_with("error"), "{path}: {t}");
        assert!(start.elapsed() < S(2), "{path} took {:?}", start.elapsed());
    }
    // A plain file in the same folder still opens.
    h.call(3, "org.test.fs", open_path("/plain"));
    assert_eq!(text_of(h.wait_done(3, S(5)).expect("done")), "read 5");
    assert!(
        !h.seen
            .iter()
            .any(|(_, m)| matches!(m, FromHost::Fault { .. })),
        "a refusal is an error, not a fault"
    );
}

// ---------------------------------------------------------------- blocked in host code

/// A host whose `log` import blocks while `armed` is set, until `release`.
fn blocking_host(
    grace: Duration,
) -> (
    Harness,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let armed = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let (a, r) = (armed.clone(), release.clone());
    let hook = dhruva_plugin_host::TickHook(Arc::new(move || {
        // Blocks like a hung host call: it does not look at deadlines.
        while a.load(Ordering::SeqCst) && !r.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }));
    let h = Harness::start_with(
        dhruva_plugin_host::HostConfig {
            workers: 3,
            import_hook: Some(hook),
            stuck_grace: grace,
            ..dhruva_plugin_host::HostConfig::default()
        },
        default_responder(),
    );
    (h, armed, release)
}

fn short_limits() -> Limits {
    Limits {
        quick_ms: 300,
        ..limits()
    }
}

fn arm(armed: &std::sync::atomic::AtomicBool) {
    armed.store(true, std::sync::atomic::Ordering::SeqCst);
}

fn let_go(release: &std::sync::atomic::AtomicBool) {
    release.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// A call stuck in a host call gets its fault 5 s after its deadline, its
/// slot is freed, and other plugins go on.
#[test]
fn call_stuck_in_host_code_is_a_deadline_fault_after_the_grace() {
    let (mut h, armed, release) = blocking_host(Duration::from_secs(5));
    h.load("org.test.stuck", "host-block").expect("loads");
    h.load("org.test.rings", "range-rings").expect("loads");
    arm(&armed);
    let start = Instant::now();
    h.call(1, "org.test.stuck", go());
    h.call(2, "org.test.rings", event_paused());
    // The other plugin is not held up.
    assert_eq!(
        h.wait_done(2, S(2)).expect("other plugin answered"),
        Ok(CallOutput::Done)
    );
    let (kind, text, at) = h.wait_fault("org.test.stuck", S(12)).expect("a fault");
    assert_eq!(kind, FaultKind::Deadline, "{text}");
    let took = at.duration_since(start);
    // Deadline (2 s) + grace (5 s): not before, not long after.
    assert!(took >= Duration::from_millis(6800), "too early: {took:?}");
    assert!(took < Duration::from_millis(8500), "too late: {took:?}");
    assert!(h.wait_done(1, S(2)).expect("answered").is_err());
    let_go(&release);
    // The call, when the host call finally returns, is not answered twice.
    std::thread::sleep(Duration::from_millis(500));
    h.next(Duration::from_millis(200));
    let dones = h
        .seen
        .iter()
        .filter(|(_, m)| matches!(m, FromHost::CallDone { id, .. } if id.0 == 1))
        .count();
    assert_eq!(dones, 1, "{:?}", h.seen);
    // The host still works.
    h.call(3, "org.test.rings", event_paused());
    assert_eq!(h.wait_done(3, S(2)).expect("done"), Ok(CallOutput::Done));
}

/// A job's deadline is its cancel plus 5 s; the watchdog adds its grace.
#[test]
fn job_stuck_in_host_code_is_abandoned_after_cancel_and_grace() {
    let (mut h, armed, release) = blocking_host(Duration::from_millis(300));
    h.load("org.test.stuck", "host-block").expect("loads");
    arm(&armed);
    h.call(
        1,
        "org.test.stuck",
        Call::Job {
            job: 7,
            name: "work".into(),
            args: vec![],
        },
    );
    std::thread::sleep(Duration::from_millis(400));
    // No cancel: a job has no deadline, so nothing fires.
    assert!(
        h.wait_fault("org.test.stuck", Duration::from_secs(1))
            .is_err()
    );
    let cancelled = Instant::now();
    h.send(&ToHost::Cancel {
        plugin: pid("org.test.stuck"),
        job: 7,
    });
    let (kind, text, at) = h.wait_fault("org.test.stuck", S(12)).expect("a fault");
    assert_eq!(kind, FaultKind::Deadline, "{text}");
    let took = at.duration_since(cancelled);
    // Cancel grace (5 s) + watchdog grace (0.3 s).
    assert!(took >= Duration::from_millis(5200), "too early: {took:?}");
    assert!(took < S(7), "too late: {took:?}");
    let_go(&release);
}

/// A plugin unloaded while it is being compiled (which cannot be stopped)
/// is not a stuck worker: the call is not in host code, it has not started.
#[test]
fn unload_during_a_long_compile_is_not_a_stuck_worker() {
    use std::sync::Arc;
    let hook = dhruva_plugin_host::TickHook(Arc::new(|| {
        std::thread::sleep(Duration::from_millis(900));
    }));
    let mut h = Harness::start_with(
        dhruva_plugin_host::HostConfig {
            workers: 8,
            compile_hook: Some(hook),
            stuck_grace: Duration::from_millis(200),
            ..dhruva_plugin_host::HostConfig::default()
        },
        default_responder(),
    );
    let wasm = plugin_wasm("range-rings");
    for i in 0..6 {
        h.send(&ToHost::Load {
            plugin: pid(&format!("org.test.c{i}")),
            wasm: wasm.clone(),
            compiled: None,
            limits: limits(),
            first_run: false,
            settings_json: "{}".into(),
            permissions: vec![],
            data_dir: None,
        });
    }
    std::thread::sleep(Duration::from_millis(150));
    for i in 0..6 {
        h.unload(&format!("org.test.c{i}"));
    }
    // Past the unload plus the grace, with the compiles still going: six
    // given-up workers would have ended the run (and sent faults).
    std::thread::sleep(Duration::from_millis(1200));
    h.ping_pong(1, S(2)).expect("the host still runs");
    assert!(
        !h.seen
            .iter()
            .any(|(_, m)| matches!(m, FromHost::Fault { .. })),
        "no fault for an unload"
    );
}

/// Past 4 given-up workers the host ends so the engine restarts it.
#[test]
fn five_stuck_calls_end_run_with_stuck() {
    let (mut h, armed, release) = blocking_host(Duration::from_millis(300));
    let first = h.load_spec(
        {
            let mut s = LoadSpec::new("org.test.s0", plugin_wasm("host-block"));
            s.limits = short_limits();
            s
        },
        None,
    );
    let compiled = first.0.expect("loads").1.expect("compiled");
    for i in 1..5 {
        let mut s = LoadSpec::new(&format!("org.test.s{i}"), Vec::new());
        s.compiled = Some(compiled.clone());
        s.limits = short_limits();
        h.load_spec(s, None).0.expect("loads");
    }
    arm(&armed);
    for i in 0..5 {
        h.call(i, &format!("org.test.s{i}"), go());
    }
    let r = h.finish(S(15)).expect("run ended");
    assert_eq!(r, Err(HostExit::Stuck));
    let_go(&release);
}

// ---------------------------------------------------------------- a peer that does not read

#[test]
fn shutdown_ends_run_with_a_peer_that_never_reads() {
    let mut h = Harness::start_tiny_buffers();
    h.load("org.test.spin", "spin-quick").expect("loads");
    // The writer is stuck in a write; a plugin is also running.
    stick_the_writer(&h, 60);
    h.send(&ToHost::Shutdown);
    let r = h.finish(S(5)).expect("run returned");
    assert!(r.is_ok(), "{r:?}");
}

/// Make the host's writer stick in a write: the engine stops reading, and
/// the host (with a tiny socket buffer) answers some calls to nobody. Few
/// enough (60) that the outbox does not fill, so the reader still reads; or
/// so many (600) that it does fill and the reader waits for room.
fn stick_the_writer(h: &Harness, calls: u64) {
    h.stall();
    // From a thread: with the host's reader waiting, a long run of calls
    // fills the socket and this write would block the test. It ends when the
    // socket closes.
    let w = h.writer();
    std::thread::spawn(move || {
        for i in 0..calls {
            let m = ToHost::Call {
                id: CallId(i),
                plugin: pid("org.test.nobody"),
                call: event_paused(),
            };
            let mut g = w.lock().unwrap_or_else(|e| e.into_inner());
            if write_frame(&mut *g, &m).is_err() {
                return;
            }
        }
    });
    std::thread::sleep(S(1));
}

/// The engine's way to notice a host that is stuck: no `Pong`. While the
/// outbox is full and the engine does not read, the reader (which answers
/// unknown plugins itself) and the heartbeat both wait for room, so the host
/// stays silent; it answers again as soon as the engine reads.
#[test]
fn host_is_silent_while_the_outbox_is_full_and_answers_after() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    const TOTAL: usize = 60_000;
    let mut h = Harness::start();
    h.ping_pong(1, S(2)).expect("answers while healthy");
    h.stall();
    let sent = std::sync::Arc::new(AtomicUsize::new(0));
    let (w, n) = (h.writer(), sent.clone());
    let flood = std::thread::spawn(move || {
        for i in 0..TOTAL {
            let m = ToHost::Call {
                id: CallId(i as u64),
                plugin: pid("org.test.nobody"),
                call: event_paused(),
            };
            let mut g = w.lock().unwrap_or_else(|e| e.into_inner());
            if write_frame(&mut *g, &m).is_err() {
                return;
            }
            n.fetch_add(1, Ordering::SeqCst);
        }
        let mut g = w.lock().unwrap_or_else(|e| e.into_inner());
        let _ = write_frame(&mut *g, &ToHost::Ping { n: 99 });
    });
    // The evidence is the stuck flood below (the host stopped reading) and
    // the Pong after the unstall; the "no Pong while stuck" check only shows
    // the Ping was not answered early, which a Ping still in the socket
    // would also explain.
    // The host stops reading: the flood sticks before the end.
    std::thread::sleep(Duration::from_millis(1500));
    let (a, b) = (sent.load(Ordering::SeqCst), {
        std::thread::sleep(Duration::from_millis(500));
        sent.load(Ordering::SeqCst)
    });
    assert!(
        a < TOTAL && a == b,
        "the host should be stuck: {a} then {b}"
    );
    assert!(
        h.wait_for(Duration::from_millis(500), |m| match m {
            FromHost::Pong { n: 99 } => Some(()),
            _ => None,
        })
        .is_err(),
        "no Pong while stuck"
    );
    // The engine reads again: the host catches up and answers.
    h.unstall();
    h.wait_for(S(20), |m| match m {
        FromHost::Pong { n: 99 } => Some(()),
        _ => None,
    })
    .expect("Pong after the engine reads");
    flood.join().unwrap();
}

/// Guards a clean `Ok` end when the engine closes the socket while the
/// writer is stuck and the outbox is full (an EOF is a normal end).
#[test]
fn closed_socket_with_a_stuck_writer_ends_run_with_ok() {
    let mut h = Harness::start_tiny_buffers();
    stick_the_writer(&h, 600);
    h.close();
    let r = h.finish(S(5)).expect("run returned");
    assert!(r.is_ok(), "{r:?}");
}

// ---------------------------------------------------------------- hard storage quota

/// A scratch folder on the disk (`/tmp` is RAM here). Needs
/// `~/.cache/dhruva-scratch/plugins`.
fn scratch() -> tempfile::TempDir {
    let base = std::path::PathBuf::from(std::env::var("HOME").unwrap())
        .join(".cache/dhruva-scratch/plugins");
    std::fs::create_dir_all(&base).unwrap();
    tempfile::Builder::new().tempdir_in(base).unwrap()
}

/// What is really in a data folder: bytes (each file once, whatever its
/// names) and the number of names.
fn folder_stats(dir: &std::path::Path) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    let mut seen = std::collections::HashSet::new();
    let (mut bytes, mut names) = (0u64, 0u64);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            names += 1;
            let md = std::fs::symlink_metadata(e.path()).unwrap();
            if md.is_dir() {
                stack.push(e.path());
            } else if md.is_file() && seen.insert((md.dev(), md.ino())) {
                bytes += md.len();
            }
        }
    }
    (bytes, names)
}

const QUOTA: u64 = 4 * MIB;
const ENTRY: u64 = 4096;

/// Run `quota-fill` in `mode` in a folder that already holds `pre` bytes.
/// `cap` is the plugin's own stop (four times the quota unless given), so a
/// host without a quota does not fill the disk. Returns the plugin's answer
/// and the folder's bytes and names after.
fn fill(quota: u64, pre: u64, mode: &str, cap: u64, chunk: i64) -> (String, u64, u64) {
    let dir = scratch();
    if pre > 0 {
        std::fs::write(dir.path().join("pre"), vec![1u8; pre as usize]).unwrap();
    }
    let f = std::fs::File::open(dir.path()).unwrap();
    let mut h = Harness::start();
    let mut spec = LoadSpec::new("org.test.quota", plugin_wasm("quota-fill"));
    spec.limits.storage_bytes = quota;
    spec.limits.storage_used_bytes = pre;
    let (r, _) = h.load_spec(spec, Some(f.as_fd()));
    r.expect("loads");
    h.call(
        1,
        "org.test.quota",
        Call::Command {
            name: "go".into(),
            args: vec![
                ("mode".into(), Value::Text(mode.into())),
                ("cap".into(), Value::Int(cap as i64)),
                ("chunk".into(), Value::Int(chunk)),
            ],
        },
    );
    let out = text_of(h.wait_done(1, S(20)).expect("done"));
    let (bytes, names) = folder_stats(dir.path());
    (out, bytes, names)
}

/// The number after `key=` in the plugin's answer.
fn field(out: &str, key: &str) -> u64 {
    out.split_whitespace()
        .find_map(|w| w.strip_prefix(&format!("{key}=")))
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| panic!("no {key} in {out:?}"))
}

/// A writer that goes by `mode` stops at the quota: what is on the disk
/// never passes it, and what was accepted is all that is there.
fn stops_at_quota(mode: &str, chunk: i64) {
    let (out, bytes, _) = fill(QUOTA, 0, mode, 4 * QUOTA, chunk);
    assert!(
        out.contains("err=insufficient-space"),
        "{mode}: refused with insufficient-space: {out}"
    );
    // The file entry itself costs 4 KiB; the rest is the file. Overshoot 0.
    assert!(
        bytes <= QUOTA,
        "{mode}: {bytes} bytes on disk, quota {QUOTA}"
    );
    assert!(
        bytes + ENTRY + ENTRY > QUOTA,
        "{mode}: stopped far short of the quota ({bytes} of {QUOTA}): {out}"
    );
    assert_eq!(field(&out, "bytes"), bytes, "{mode}: {out}");
}

#[test]
fn write_in_big_chunks_stops_at_the_quota() {
    stops_at_quota("write", 1_000_000);
}

#[test]
fn write_in_small_chunks_stops_at_the_quota() {
    stops_at_quota("write", 512);
}

#[test]
fn blocking_stream_write_stops_at_the_quota() {
    stops_at_quota("blocking", 4096);
}

#[test]
fn checked_stream_write_stops_at_the_quota() {
    stops_at_quota("checked", 5000);
}

#[test]
fn stream_zeroes_stop_at_the_quota() {
    stops_at_quota("zeroes", 4096);
}

#[test]
fn append_stream_stops_at_the_quota() {
    stops_at_quota("append", 4096);
}

#[test]
fn set_size_cannot_grow_past_the_quota() {
    let (out, bytes, _) = fill(QUOTA, 0, "setsize", 1 << 40, 1);
    assert!(out.contains("err=insufficient-space"), "{out}");
    assert_eq!(bytes, 0, "{out}");
    // A size that fits is fine.
    let (out, bytes, _) = fill(QUOTA, 0, "setsize", QUOTA / 2, 1);
    assert!(out.contains("err=none"), "{out}");
    assert_eq!(bytes, QUOTA / 2);
}

#[test]
fn the_engines_starting_usage_counts() {
    let pre = MIB;
    let (out, bytes, _) = fill(QUOTA, pre, "write", 4 * QUOTA, 100_000);
    assert!(out.contains("err=insufficient-space"), "{out}");
    assert!(bytes <= QUOTA, "{bytes} on disk with {pre} already there");
    assert!(bytes + 2 * ENTRY > QUOTA, "{bytes}");
}

/// Entries cost 4 KiB each, so a loop that makes empty files, folders or
/// links ends at the quota too.
fn entries_stop(mode: &str) {
    let (out, _, names) = fill(QUOTA, 0, mode, 100_000, 1);
    assert!(out.contains("err=insufficient-space"), "{mode}: {out}");
    assert!(names * ENTRY <= QUOTA, "{mode}: {names} names");
    assert!(names + 2 >= QUOTA / ENTRY, "{mode}: only {names} names");
}

#[test]
fn creating_files_in_a_loop_is_stopped() {
    entries_stop("files");
}

#[test]
fn creating_folders_in_a_loop_is_stopped() {
    entries_stop("dirs");
}

#[test]
fn creating_hard_links_in_a_loop_is_stopped() {
    entries_stop("links");
}

#[test]
fn creating_symlinks_in_a_loop_is_stopped() {
    entries_stop("symlinks");
}

#[test]
fn a_hard_link_keeps_the_bytes_counted() {
    // Write, link, unlink the first name, again and again: every round must
    // still be charged.
    let (out, bytes, _) = fill(QUOTA, 0, "link-cycle", 4 * QUOTA, 100_000);
    assert!(bytes <= QUOTA, "{bytes} bytes: {out}");
}

#[test]
fn an_unlinked_file_still_open_keeps_the_bytes_counted() {
    // The bytes of an unlinked file are on the disk until it is closed. The
    // plugin holds each one open; the folder shows nothing.
    let (out, _, _) = fill(QUOTA, 0, "unlink-open", 4 * QUOTA, 100_000);
    assert!(field(&out, "bytes") <= QUOTA, "{out}");
}

#[test]
fn overwrite_costs_nothing_and_unlink_truncate_and_shrink_give_bytes_back() {
    let (out, bytes, _) = fill(QUOTA, 0, "reuse", 4 * QUOTA, 1_000_000);
    let r1 = field(&out, "r1");
    assert!(r1 + ENTRY <= QUOTA && r1 + 2 * ENTRY > QUOTA, "{out}");
    assert!(out.contains("e1=insufficient-space"), "{out}");
    // Overwriting inside the file: all of it, no error.
    assert_eq!(field(&out, "r2"), r1, "{out}");
    assert!(out.contains("e2=none"), "{out}");
    assert!(out.contains("unlinked=true"), "{out}");
    // Each way of giving space back lets the same amount in again.
    for k in ["r3", "r4", "r5"] {
        assert_eq!(field(&out, k), r1, "{k}: {out}");
    }
    assert!(bytes <= QUOTA, "{bytes}");
}

#[test]
fn a_plugin_with_a_quota_of_zero_has_no_file_system() {
    let dir = scratch();
    let f = std::fs::File::open(dir.path()).unwrap();
    let mut h = Harness::start();
    let mut spec = LoadSpec::new("org.test.quota", plugin_wasm("quota-fill"));
    spec.limits.storage_bytes = 0;
    // The handle comes anyway, as from an engine that did not look at it.
    let (r, _) = h.load_spec(spec, Some(f.as_fd()));
    r.expect("loads");
    h.call(
        1,
        "org.test.quota",
        Call::Command {
            name: "go".into(),
            args: vec![
                ("mode".into(), Value::Text("write".into())),
                ("cap".into(), Value::Int(1 << 20)),
                ("chunk".into(), Value::Int(4096)),
            ],
        },
    );
    assert_eq!(text_of(h.wait_done(1, S(10)).expect("done")), "no-folder");
    assert_eq!(folder_stats(dir.path()), (0, 0), "nothing was written");
}
