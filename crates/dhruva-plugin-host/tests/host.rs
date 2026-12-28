// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The plugin host, driven over a socket pair the way the engine drives it.
//! Needs the test plugins: `scripts/build-plugins.sh`.

mod common;

use common::*;
use dhruva_plugin_host::HostExit;
use dhruva_plugin_protocol::*;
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
    let (first, took_first) =
        h.load_spec(LoadSpec::new("org.test.rings", plugin_wasm("range-rings")));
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
        let (r, took) = h.load_spec(spec);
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
    let (r, _) = h.load_spec(spec);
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
    let (r, _) = h.load_spec(spec);
    assert!(r.is_err());
    h.ping_pong(1, S(2)).expect("host still answers");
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
    let (r, _) = h.load_spec(spec);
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
    let (r, _) = h.load_spec(LoadSpec::new("org.test.precompile", plugin_wasm(name)));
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
    let (r, _) = h.load_spec(spec);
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

/// The `drafts-later` interface is reserved as `@unstable` (spec §7.5) and is
/// not in the world, so the host does not provide it. A plugin built against
/// a world that imports it is refused at load with a plain `LoadFailed` that
/// names the import (spec §7.1: unstable work is not part of what the host
/// offers). It is not a crash, and the host and the other plugins are not
/// hurt. (`fields` and `chart-query` are in the world now: see the engine's
/// `plugin_fields` and `plugin_chart_query` tests.)
#[test]
fn a_plugin_that_imports_an_unstable_interface_is_refused_at_load() {
    let mut h = Harness::start();
    let text = h
        .load("org.test.cq", "drafts-later-stub")
        .expect_err("the drafts-later stub does not load");
    assert!(text.contains("dhruva:plugin/drafts-later"), "{text}");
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
/// reserved `drafts-later` interface (a plugin from the future), this one says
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
    h.load_spec(spec).0.expect("loads");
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
    let (r, _) = h.load_spec(LoadSpec::new("org.test.hog", plugin_wasm("memory-hog")));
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
    let (r, _) = h.load_spec(spec);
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
    let (r, _) = h.load_spec(spec);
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
    let (r, _) = h.load_spec(LoadSpec::new("org.test.trap", plugin_wasm("trap-init")));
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
    let (r, _) = h.load_spec(again);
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

/// The host holds no folder for a plugin: the WASI file system is linked
/// (the guest's `std` imports it) but has no root, so every path fails with
/// an error, never a trap, and never reaches the host's own files.
#[test]
fn std_fs_finds_no_folder() {
    let mut h = Harness::start();
    h.load("org.test.fs", "fs-open").expect("loads");
    for (n, path) in [
        (1, "/x"),
        (2, "/etc/passwd"),
        (3, "/proc/self/environ"),
        (4, "/"),
        (5, "x"),
        (6, "/../etc/passwd"),
    ] {
        h.call(n, "org.test.fs", open_path(path));
        let t = text_of(h.wait_done(n, S(10)).expect("done"));
        assert!(t.starts_with("error"), "{path}: {t}");
    }
    assert!(!h.seen_faults(), "a refusal is an error, not a fault");
}

/// A frame with a file handle attached is a broken frame: the host closes the
/// handle and ends (the engine never sends one).
#[test]
fn a_frame_with_a_file_handle_ends_the_host() {
    use std::os::fd::AsFd;
    let f = std::fs::File::open("/dev/null").unwrap();
    let mut h = Harness::start();
    h.send_with_a_handle(&ToHost::Ping { n: 1 }, f.as_fd());
    let r = h.finish(S(10)).expect("the host ended");
    assert_eq!(r, Err(HostExit::Protocol));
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
    let first = h.load_spec({
        let mut s = LoadSpec::new("org.test.s0", plugin_wasm("host-block"));
        s.limits = short_limits();
        s
    });
    let compiled = first.0.expect("loads").1.expect("compiled");
    for i in 1..5 {
        let mut s = LoadSpec::new(&format!("org.test.s{i}"), Vec::new());
        s.compiled = Some(compiled.clone());
        s.limits = short_limits();
        h.load_spec(s).0.expect("loads");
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

// ---------------------------------------------------------------- storage and picked files

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// An engine that keeps the plugin's files in memory, and one picked file
/// (`pick` 7, `picked`), and answers the way the real one does.
fn fake_storage(files: Files, picked: Vec<u8>) -> Responder {
    Box::new(move |req| {
        let mut m = files.lock().unwrap();
        Some(match req {
            Request::Storage(op) => match op {
                StorageOp::Write { name, offset, data } => {
                    let f = m.entry(name.clone()).or_default();
                    let end = *offset as usize + data.len();
                    if f.len() < end {
                        f.resize(end, 0);
                    }
                    f[*offset as usize..end].copy_from_slice(data);
                    Ok(Reply::Done)
                }
                StorageOp::Read { name, offset, len } => match m.get(name) {
                    Some(f) => {
                        let from = (*offset as usize).min(f.len());
                        let to = (from + *len as usize).min(f.len());
                        Ok(Reply::Bytes(f[from..to].to_vec()))
                    }
                    None => Err(HostError::InvalidInput("no such file".into())),
                },
                StorageOp::SetSize { name, size_bytes } => match m.get_mut(name) {
                    Some(f) => {
                        f.resize(*size_bytes as usize, 0);
                        Ok(Reply::Done)
                    }
                    None => Err(HostError::InvalidInput("no such file".into())),
                },
                StorageOp::Size { name } => Ok(Reply::Size(m.get(name).map(|f| f.len() as u64))),
                StorageOp::List => Ok(Reply::Stored(
                    m.iter()
                        .map(|(n, f)| StoredFile {
                            name: n.clone(),
                            size_bytes: f.len() as u64,
                        })
                        .collect(),
                )),
                StorageOp::Remove { name } => match m.remove(name) {
                    Some(_) => Ok(Reply::Done),
                    None => Err(HostError::InvalidInput("no such file".into())),
                },
                StorageOp::Rename { from, to } => match m.remove(from) {
                    Some(f) => {
                        m.insert(to.clone(), f);
                        Ok(Reply::Done)
                    }
                    None => Err(HostError::InvalidInput("no such file".into())),
                },
            },
            Request::PickFile { .. } => Ok(Reply::Picked {
                pick: 7,
                name: "chart.kap".into(),
                size_bytes: picked.len() as u64,
            }),
            Request::PickedRead {
                pick: 7,
                offset,
                len,
            } => {
                let from = (*offset as usize).min(picked.len());
                let to = (from + *len as usize).min(picked.len());
                Ok(Reply::Bytes(picked[from..to].to_vec()))
            }
            // No answer to a close.
            Request::PickedClose { .. } => return None,
            Request::Log(_) => Ok(Reply::Done),
            _ => Ok(Reply::Done),
        })
    })
}

fn storage_host(files: Files, picked: Vec<u8>) -> Harness {
    Harness::start_with(
        dhruva_plugin_host::HostConfig {
            workers: 3,
            ..Default::default()
        },
        fake_storage(files, picked),
    )
}

fn op(name: &str, args: Vec<(&str, Value)>) -> Call {
    let mut a: Vec<(String, Value)> = vec![("op".into(), Value::Text(name.into()))];
    a.extend(args.into_iter().map(|(k, v)| (k.to_string(), v)));
    Call::Command {
        name: "go".into(),
        args: a,
    }
}

fn t(s: &str) -> Value {
    Value::Text(s.into())
}

fn run_op(h: &mut Harness, n: u64, c: Call) -> String {
    h.call(n, "org.test.st", c);
    text_of(h.wait_done(n, S(20)).expect("done"))
}

#[test]
fn storage_calls_go_to_the_engine_by_name_and_answers_come_back() {
    let files: Files = Arc::default();
    let mut h = storage_host(files.clone(), vec![]);
    h.load("org.test.st", "storage-ops").expect("loads");
    let w = |h: &mut Harness, n, name: &str, data: &str, off: i64| {
        run_op(
            h,
            n,
            op(
                "write",
                vec![
                    ("name", t(name)),
                    ("data", t(data)),
                    ("offset", Value::Int(off)),
                ],
            ),
        )
    };
    assert_eq!(w(&mut h, 1, "tiles/a.txt", "hello", 0), "ok");
    assert_eq!(w(&mut h, 2, "tiles/a.txt", " world", 5), "ok");
    let read = op(
        "read",
        vec![("name", t("tiles/a.txt")), ("len", Value::Int(64))],
    );
    assert_eq!(run_op(&mut h, 3, read), "11:hello world");
    let size = op("size", vec![("name", t("tiles/a.txt"))]);
    assert_eq!(run_op(&mut h, 4, size), "size=11");
    let none = op("size", vec![("name", t("nope"))]);
    assert_eq!(run_op(&mut h, 5, none), "none");
    assert_eq!(run_op(&mut h, 6, op("list", vec![])), "tiles/a.txt:11");
    let set = op(
        "set-size",
        vec![("name", t("tiles/a.txt")), ("cap", Value::Int(5))],
    );
    assert_eq!(run_op(&mut h, 7, set), "ok");
    let rename = op(
        "rename",
        vec![("name", t("tiles/a.txt")), ("to", t("b.txt"))],
    );
    assert_eq!(run_op(&mut h, 8, rename), "ok");
    assert_eq!(run_op(&mut h, 9, op("list", vec![])), "b.txt:5");
    let rm = op("remove", vec![("name", t("b.txt"))]);
    assert_eq!(run_op(&mut h, 10, rm), "ok");
    assert!(files.lock().unwrap().is_empty());
    // The calls were requests by name, in the order made.
    let storage: Vec<_> = h
        .requests()
        .into_iter()
        .filter_map(|r| match r {
            Request::Storage(op) => Some(op.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        storage[0],
        StorageOp::Write {
            name: "tiles/a.txt".into(),
            offset: 0,
            data: b"hello".to_vec()
        }
    );
    assert_eq!(
        storage[7],
        StorageOp::Rename {
            from: "tiles/a.txt".into(),
            to: "b.txt".into()
        }
    );
    assert!(!h.seen_faults());
}

#[test]
fn an_engine_refusal_reaches_the_plugin_as_an_error_not_a_fault() {
    let mut h = Harness::start_with(
        dhruva_plugin_host::HostConfig {
            workers: 3,
            ..Default::default()
        },
        Box::new(|req| match req {
            Request::Storage(_) => Some(Err(HostError::Unavailable("no room".into()))),
            _ => Some(Ok(Reply::Done)),
        }),
    );
    h.load("org.test.st", "storage-ops").expect("loads");
    let w = op("write", vec![("name", t("a")), ("data", t("x"))]);
    assert_eq!(
        run_op(&mut h, 1, w),
        "err HostError::Unavailable(\"no room\")",
        "the refusal comes whole"
    );
    assert!(!h.seen_faults());
}

#[test]
fn a_read_is_cut_to_one_part_and_a_write_over_one_part_is_refused_here() {
    let files: Files = Arc::default();
    files
        .lock()
        .unwrap()
        .insert("big".into(), vec![9u8; 3 * MAX_FILE_PART_BYTES]);
    let mut h = storage_host(files, vec![]);
    h.load("org.test.st", "storage-ops").expect("loads");
    // Four MiB asked for: one MiB asked of the engine, one MiB came back.
    let read = op(
        "read",
        vec![("name", t("big")), ("len", Value::Int(4 << 20))],
    );
    let got = run_op(&mut h, 1, read);
    assert!(
        got.starts_with(&format!("{MAX_FILE_PART_BYTES}:")),
        "{}",
        &got[..20]
    );
    let asked: Vec<u32> = h
        .requests()
        .into_iter()
        .filter_map(|r| match r {
            Request::Storage(StorageOp::Read { len, .. }) => Some(*len),
            _ => None,
        })
        .collect();
    assert_eq!(asked, vec![MAX_FILE_PART_BYTES as u32]);
    // A write of one byte over a part never leaves the host.
    let big = "x".repeat(MAX_FILE_PART_BYTES + 1);
    let w = op("write", vec![("name", t("a")), ("data", Value::Text(big))]);
    let got = run_op(&mut h, 2, w);
    assert!(got.starts_with("err HostError::InvalidInput"), "{got}");
    // A long name neither.
    let w = op(
        "write",
        vec![("name", t(&"n".repeat(300))), ("data", t("x"))],
    );
    let got = run_op(&mut h, 3, w);
    assert!(got.starts_with("err HostError::InvalidInput"), "{got}");
    assert!(
        !h.requests()
            .iter()
            .any(|r| matches!(r, Request::Storage(StorageOp::Write { .. }))),
        "nothing was sent"
    );
    assert!(!h.seen_faults());
}

/// A file of 5 MiB + 3 bytes is read through in parts and arrives whole.
#[test]
fn a_file_is_read_through_in_parts_inside_the_memory_cap() {
    let data: Vec<u8> = (0..5 * MAX_FILE_PART_BYTES + 3)
        .map(|i| (i % 251) as u8)
        .collect();
    let files: Files = Arc::default();
    files.lock().unwrap().insert("big.bin".into(), data.clone());
    let mut h = storage_host(files, vec![]);
    // A cap far under the file: it cannot hold the whole of it.
    let mut spec = LoadSpec::new("org.test.st", plugin_wasm("storage-ops"));
    spec.limits.memory_bytes = 16 * MIB;
    h.load_spec(spec).0.expect("loads");
    let got = run_op(&mut h, 1, op("read-all", vec![("name", t("big.bin"))]));
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    for b in &data {
        sum ^= u64::from(*b);
        sum = sum.wrapping_mul(0x100_0000_01b3);
    }
    assert_eq!(got, format!("total={} sum={sum:016x}", data.len()));
}

/// The engine does not answer: the plugin's call ends at its deadline, as it
/// does for any engine call.
#[test]
fn a_storage_call_the_engine_never_answers_ends_at_the_call_deadline() {
    let mut h = Harness::start_with(
        dhruva_plugin_host::HostConfig {
            workers: 3,
            ..Default::default()
        },
        Box::new(|req| match req {
            Request::Storage(_) => None,
            _ => Some(Ok(Reply::Done)),
        }),
    );
    let mut spec = LoadSpec::new("org.test.st", plugin_wasm("storage-ops"));
    spec.limits = short_limits();
    h.load_spec(spec).0.expect("loads");
    h.call(1, "org.test.st", op("size", vec![("name", t("a"))]));
    let (kind, _, _) = h.wait_fault("org.test.st", S(20)).expect("a fault");
    assert_eq!(kind, FaultKind::Deadline);
    let done = h.wait_done(1, S(20)).expect("done");
    assert!(done.is_err(), "{done:?}");
    h.ping_pong(1, S(5)).expect("the host still answers");
}

#[test]
fn a_picked_file_is_read_by_number_and_closed_by_number() {
    let picked: Vec<u8> = (0..3 * MAX_FILE_PART_BYTES + 5)
        .map(|i| (i % 253) as u8)
        .collect();
    let mut h = storage_host(Arc::default(), picked.clone());
    h.load("org.test.st", "storage-ops").expect("loads");
    let got = run_op(&mut h, 1, op("pick", vec![]));
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    for b in &picked {
        sum ^= u64::from(*b);
        sum = sum.wrapping_mul(0x100_0000_01b3);
    }
    assert_eq!(
        got,
        format!(
            "name=chart.kap size={} total={} sum={sum:016x}",
            picked.len(),
            picked.len()
        )
    );
    // Every read asked for at most a part, whatever the plugin asked.
    let lens: Vec<u32> = h
        .requests()
        .into_iter()
        .filter_map(|r| match r {
            Request::PickedRead { pick: 7, len, .. } => Some(*len),
            _ => None,
        })
        .collect();
    assert!(lens.len() >= 4 && lens.iter().all(|l| *l as usize <= MAX_FILE_PART_BYTES));
    assert_eq!(run_op(&mut h, 2, op("picks", vec![])), "picks=1");
    // Dropping the handle tells the engine, by number, with no request id a
    // reply could be waiting on.
    assert_eq!(run_op(&mut h, 3, op("pick-drop", vec![])), "ok");
    let close: Vec<ReqId> = h
        .seen
        .iter()
        .filter_map(|(_, m)| match m {
            FromHost::Request {
                req,
                request: Request::PickedClose { pick: 7 },
                ..
            } => Some(*req),
            _ => None,
        })
        .collect();
    assert_eq!(
        close,
        vec![ReqId(0)],
        "told once, with no request id to answer"
    );
    assert!(!h.seen_faults());
}

/// A part that the engine answers with an error ends the field: the host
/// tells the engine to drop the half-sent upload, so it never holds budget
/// for data that will not arrive, and nothing is committed.
#[test]
fn a_failed_field_part_is_followed_by_an_abort_and_no_commit() {
    let mut h = Harness::start_with(
        dhruva_plugin_host::HostConfig {
            workers: 3,
            ..Default::default()
        },
        Box::new(|req| match req {
            Request::FieldPart(p) if p.seq == 1 => Some(Err(HostError::Busy)),
            _ => Some(Ok(Reply::Done)),
        }),
    );
    h.load("org.test.fp", "field-probe").expect("loads");
    h.call(
        1,
        "org.test.fp",
        Call::Job {
            job: 1,
            name: "big".into(),
            args: vec![],
        },
    );
    let _ = h.wait_done(1, S(60)).expect("done");
    let reqs = h.requests();
    let first = reqs
        .iter()
        .find_map(|r| match r {
            Request::FieldPart(p) if p.seq == 0 => Some(p.upload),
            _ => None,
        })
        .expect("part 0 was sent");
    let aborts: Vec<u32> = reqs
        .iter()
        .filter_map(|r| match r {
            Request::FieldAbort { upload } => Some(*upload),
            _ => None,
        })
        .collect();
    assert_eq!(aborts, vec![first], "one abort, for that upload");
    assert!(
        !reqs
            .iter()
            .any(|r| matches!(r, Request::FieldCommit { .. })),
        "nothing was committed"
    );
    // No part after the failed one.
    assert!(
        !reqs
            .iter()
            .any(|r| matches!(r, Request::FieldPart(p) if p.seq > 1))
    );
    assert!(!h.seen_faults());
}

// ---------------------------------------------------------------- chart-query

fn kit_call(h: &mut Harness, n: u64, name: &str, args: Vec<(&str, Value)>) -> String {
    h.call(
        n,
        "org.test.kit",
        Call::Command {
            name: name.into(),
            args: args.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        },
    );
    match h.wait_done(n, S(20)).expect("done") {
        Ok(CallOutput::Value(Value::Text(t))) => t,
        // A command that failed says why.
        Err(e) => e,
        other => panic!("{other:?}"),
    }
}

fn pos_arg(lat: f64, lon: f64) -> Value {
    Value::Position(LatLon {
        lat_deg: lat,
        lon_deg: lon,
    })
}

/// `chart-query` is in the plugin world: a plugin that imports it loads,
/// its calls go to the engine as one request each, the reply comes back as
/// the plugin's own types, and numbers that break the rules never leave the
/// host (nothing is sent, the plugin is told `invalid-input`).
#[test]
fn chart_query_calls_go_to_the_engine_and_bad_numbers_never_leave() {
    let responder: Responder = Box::new(|req| match req {
        Request::ChartCheck { segments, .. } => Some(Ok(Reply::ChartResults(
            segments
                .iter()
                .map(|_| SegmentResult {
                    class: SegmentClass::Shallow,
                    first_fail: Some(LatLon {
                        lat_deg: 1.0,
                        lon_deg: 2.0,
                    }),
                    base_map_only: false,
                })
                .collect(),
        ))),
        Request::ChartSafetyDepth => Some(Ok(Reply::ChartDepth(4.5))),
        // The probe tries `jobs.start` in init; the engine refuses it there.
        Request::StartJob { .. } => Some(Err(HostError::NotAllowed)),
        _ => None,
    });
    let mut h = Harness::start_with(Default::default(), responder);
    h.load("org.test.kit", "kit-probe").expect("loads");
    let opts = |d: f64, c: f64| {
        vec![
            ("min_depth_m", Value::Float(d)),
            ("clearance_m", Value::Float(c)),
        ]
    };
    let mut args = vec![("from", pos_arg(50.0, 4.0)), ("to", pos_arg(50.0, 5.0))];
    args.extend(opts(5.0, 100.0));
    assert_eq!(
        kit_call(&mut h, 1, "check", args),
        "shallow 1.00000 2.00000 base-map-only=false"
    );
    h.call(
        2,
        "org.test.kit",
        Call::Command {
            name: "depth".into(),
            args: vec![],
        },
    );
    assert_eq!(
        h.wait_done(2, S(20)).expect("done"),
        Ok(CallOutput::Value(Value::Float(4.5)))
    );
    let sent = h
        .requests()
        .iter()
        .filter(|r| matches!(r, Request::ChartCheck { .. }))
        .count();
    assert_eq!(sent, 1);
    // A negative depth, a latitude of 91: refused here.
    let mut args = vec![("from", pos_arg(50.0, 4.0)), ("to", pos_arg(50.0, 5.0))];
    args.extend(opts(-1.0, 0.0));
    let got = kit_call(&mut h, 3, "check", args);
    assert!(got.contains("InvalidInput"), "{got}");
    let mut args = vec![("from", pos_arg(91.0, 4.0)), ("to", pos_arg(50.0, 5.0))];
    args.extend(opts(1.0, 0.0));
    let got = kit_call(&mut h, 4, "check", args);
    assert!(got.contains("InvalidInput"), "{got}");
    assert_eq!(
        h.requests()
            .iter()
            .filter(|r| matches!(r, Request::ChartCheck { .. }))
            .count(),
        1,
        "the bad ones were not sent"
    );
    // A mask over the cap is told here too.
    let got = kit_call(
        &mut h,
        5,
        "mask",
        vec![
            ("south", Value::Float(0.0)),
            ("west", Value::Float(0.0)),
            ("north", Value::Float(20.0)),
            ("east", Value::Float(20.002)),
            ("cell_deg", Value::Float(0.01)),
            ("min_depth_m", Value::Float(0.0)),
            ("clearance_m", Value::Float(0.0)),
        ],
    );
    assert!(got.contains("TooLarge"), "{got}");
    assert!(!h.seen_faults());
}

// ---------------------------------------------------------------- waiting for the person

/// The time a call spends waiting for the person to pick a file is the
/// person's, not the plugin's: a call with a 300 ms deadline that waits
/// 1.5 s at the picker ends well, with no fault, even though the watchdog's
/// grace (100 ms) is far shorter than the wait.
#[test]
fn time_waiting_at_the_file_picker_does_not_count_against_the_deadline() {
    let picked: Vec<u8> = vec![1, 2, 3];
    let sent = picked.clone();
    let responder: Responder = Box::new(move |req| match req {
        Request::PickFile { .. } => {
            std::thread::sleep(Duration::from_millis(1500));
            Some(Ok(Reply::Picked {
                pick: 7,
                name: "chart.kap".into(),
                size_bytes: sent.len() as u64,
            }))
        }
        Request::PickedRead { offset, len, .. } => {
            let from = (*offset as usize).min(picked.len());
            let to = (from + *len as usize).min(picked.len());
            Some(Ok(Reply::Bytes(picked[from..to].to_vec())))
        }
        Request::PickedClose { .. } => None,
        _ => Some(Ok(Reply::Done)),
    });
    let mut h = Harness::start_with(
        dhruva_plugin_host::HostConfig {
            workers: 3,
            stuck_grace: Duration::from_millis(100),
            ..Default::default()
        },
        responder,
    );
    let mut spec = LoadSpec::new("org.test.st", plugin_wasm("storage-ops"));
    spec.limits = short_limits();
    h.load_spec(spec).0.expect("loads");
    let started = Instant::now();
    h.call(1, "org.test.st", op("pick", vec![]));
    let done = h.wait_done(1, S(20)).expect("the call ended");
    assert!(
        started.elapsed() >= Duration::from_millis(1400),
        "the pick was waited for"
    );
    assert!(done.is_ok(), "{done:?}");
    assert!(
        !h.seen
            .iter()
            .any(|(_, m)| matches!(m, FromHost::Fault { .. })),
        "no fault: {:?}",
        h.seen
    );
    h.ping_pong(1, S(5)).expect("the host still answers");
    // The deadline is back after the pick: it counts the plugin's own time
    // only, so a second, ordinary call is held to it as before.
    h.call(2, "org.test.st", op("list", vec![]));
    assert!(h.wait_done(2, S(5)).expect("done").is_ok());
}

// ---------------------------------------------------------------- tools for AI apps

const PROBE: &str = "org.test.assist";

fn assist(name: &str, args: &str, is_job: bool) -> Call {
    Call::Assist {
        job: 7,
        name: name.into(),
        args: args.into(),
        is_job,
    }
}

fn probe(limits: Limits) -> Harness {
    let mut h = Harness::start();
    let mut spec = LoadSpec::new(PROBE, plugin_wasm("assist-probe"));
    spec.limits = limits;
    h.load_spec(spec).0.expect("assist-probe loads");
    h
}

#[test]
fn a_plugin_without_the_export_loads_and_has_no_tools() {
    let mut h = Harness::start();
    h.load("org.test.rings", "range-rings").expect("loads");
    assert_eq!(h.tools("org.test.rings"), []);
    h.call(1, "org.test.rings", assist("echo", "{}", false));
    let r = h.wait_done(1, S(5)).expect("done").expect_err("no tools");
    assert!(r.contains("no tools"), "{r}");
    h.call(
        2,
        "org.test.rings",
        Call::AssistAsk {
            name: "echo".into(),
            args: "{}".into(),
        },
    );
    assert!(h.wait_done(2, S(5)).expect("done").is_err());
    assert!(!h.seen_faults());
}

#[test]
fn tools_are_listed_and_run() {
    let mut h = probe(limits());
    let tools = h.tools(PROBE);
    let flags: Vec<_> = tools
        .iter()
        .map(|t| (t.name.as_str(), t.is_job, t.uses_network))
        .collect();
    assert_eq!(
        flags,
        [
            ("echo", false, false),
            ("slow", true, false),
            ("stubborn", true, false),
            ("touch", false, false),
            ("field", false, false),
            ("get", true, true),
        ]
    );
    check_assist_tools(&tools).expect("a good list");

    h.call(1, PROBE, assist("echo", r#"{"n":3}"#, false));
    assert_eq!(
        h.wait_done(1, S(5)).expect("done"),
        Ok(CallOutput::Value(Value::Text(r#"{"echo":{"n":3}}"#.into())))
    );
    h.call(
        2,
        PROBE,
        Call::AssistAsk {
            name: "get".into(),
            args: r#"{"url":"https://example.org/w"}"#.into(),
        },
    );
    assert_eq!(
        h.wait_done(2, S(5)).expect("done"),
        Ok(CallOutput::Value(Value::Text(
            "Get a forecast from https://example.org/w (at most 4 kB)".into()
        )))
    );
    // The plugin's own refusal comes back as its text.
    h.call(3, PROBE, assist("nope", "{}", false));
    let r = h.wait_done(3, S(5)).expect("done").expect_err("unknown");
    assert!(r.contains("nope"), "{r}");
}

#[test]
fn bad_tool_lists_give_no_tools_and_the_plugin_runs() {
    for (case, why) in [
        ("many", "16"),
        ("twice", "twice"),
        ("schema", "schema"),
        ("trap", "tools() failed"),
    ] {
        let mut h = Harness::start();
        let mut spec = LoadSpec::new("org.test.bad", plugin_wasm("assist-bad"));
        spec.settings_json = format!(r#"{{"case":"{case}"}}"#);
        h.load_spec(spec).0.expect("loads");
        assert_eq!(h.tools("org.test.bad"), [], "{case}");
        let logged = h.requests().iter().any(
            |r| matches!(r, Request::Log(l) if l.level == LogLevel::Warn && l.text.contains(why)),
        );
        assert!(logged, "{case}: {:?}", h.requests());
        // It runs as any plugin, and offers an AI nothing.
        h.call(1, "org.test.bad", event_paused());
        assert_eq!(h.wait_done(1, S(5)).expect("done"), Ok(CallOutput::Done));
        h.call(2, "org.test.bad", assist("t0", "{}", false));
        assert!(h.wait_done(2, S(5)).expect("done").is_err());
        assert!(!h.seen_faults());
    }
}

#[test]
fn a_quick_tool_has_the_quick_deadline_and_a_job_has_none() {
    let short = Limits {
        quick_ms: 300,
        ..limits()
    };
    let mut h = probe(short);
    // A job may take longer than a quick call.
    h.call(1, PROBE, assist("slow", r#"{"ms":900}"#, true));
    assert_eq!(
        h.wait_done(1, S(10)).expect("done"),
        Ok(CallOutput::Value(Value::Text(
            r#"{"waited_ms":900}"#.into()
        )))
    );
    // The same work as a quick tool is cut off.
    h.call(2, PROBE, assist("slow", r#"{"ms":900}"#, false));
    let (kind, _, _) = h.wait_fault(PROBE, S(10)).expect("a fault");
    assert_eq!(kind, FaultKind::Deadline);
}

#[test]
fn a_cancelled_job_stops_and_a_stubborn_one_is_a_deadline_fault() {
    let cancel = |h: &Harness| {
        h.send(&ToHost::Cancel {
            plugin: pid(PROBE),
            job: 7,
        })
    };
    let mut h = probe(limits());
    h.call(1, PROBE, assist("slow", r#"{"ms":60000}"#, true));
    std::thread::sleep(Duration::from_millis(200));
    cancel(&h);
    assert_eq!(
        h.wait_done(1, S(3)).expect("stops at once"),
        Err("cancelled".to_string())
    );
    assert!(!h.seen_faults());

    h.call(2, PROBE, assist("stubborn", "{}", true));
    std::thread::sleep(Duration::from_millis(200));
    let start = Instant::now();
    cancel(&h);
    let (kind, _, at) = h.wait_fault(PROBE, S(15)).expect("a fault");
    assert_eq!(kind, FaultKind::Deadline);
    let took = at.duration_since(start);
    assert!(took >= S(4) && took < S(8), "{took:?}");
}

#[test]
fn an_answer_over_48_kib_is_refused() {
    let mut h = probe(limits());
    let max = MAX_ASSIST_ANSWER_BYTES;
    assert_eq!(max, 48 * 1024);
    h.call(
        1,
        PROBE,
        assist("echo", &format!(r#"{{"bytes":{max}}}"#), false),
    );
    match h.wait_done(1, S(5)).expect("done") {
        Ok(CallOutput::Value(Value::Text(t))) => assert_eq!(t.len(), max),
        other => panic!("{other:?}"),
    }
    let over = format!(r#"{{"bytes":{}}}"#, max + 1);
    h.call(2, PROBE, assist("echo", &over, false));
    assert_eq!(
        h.wait_done(2, S(5)).expect("done"),
        Err("the result is too large".to_string())
    );
    h.call(
        3,
        PROBE,
        Call::AssistAsk {
            name: "get".into(),
            args: format!(r#"{{"bytes":{}}}"#, max + 1),
        },
    );
    assert_eq!(
        h.wait_done(3, S(5)).expect("done"),
        Err("the result is too large".to_string())
    );
    assert!(!h.seen_faults());
}

#[test]
fn a_fault_in_tools_compiles_the_plugin_once() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let compiles = Arc::new(AtomicUsize::new(0));
    let seen = compiles.clone();
    let mut h = Harness::start_with(
        dhruva_plugin_host::HostConfig {
            workers: 3,
            compile_hook: Some(dhruva_plugin_host::TickHook(Arc::new(move || {
                seen.fetch_add(1, Ordering::SeqCst);
            }))),
            ..dhruva_plugin_host::HostConfig::default()
        },
        default_responder(),
    );
    let mut spec = LoadSpec::new("org.test.bad", plugin_wasm("assist-bad"));
    spec.settings_json = r#"{"case":"trap"}"#.into();
    let (_, compiled) = h.load_spec(spec).0.expect("loads");
    assert!(compiled.is_some(), "the engine keeps the compiled code");
    assert_eq!(compiles.load(Ordering::SeqCst), 1);
}
