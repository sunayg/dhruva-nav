// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Plugin components run under the kit (needs `scripts/build-plugins.sh`).

mod common;

use common::*;
use dhruva_plugin_testkit::geo::distance_nm;
use dhruva_plugin_testkit::protocol::{Geometry, UiKind};
use dhruva_plugin_testkit::{CallError, FaultKind, KitError, Permission, Value};

const RINGS: &[Permission] = &[Permission::Position, Permission::RoutesRead];

fn float(v: f64) -> Value {
    Value::Float(v)
}

fn text(v: Value) -> String {
    match v {
        Value::Text(t) => t,
        other => panic!("not a text: {other:?}"),
    }
}

// ------------------------------------------------------------ range-rings

#[test]
fn range_rings_draws_its_rings_around_the_boat() {
    let kit = plugin("range-rings")
        .permissions(RINGS)
        .settings_json(r#"{"ring_step_nm": 2, "rings": 3}"#)
        .fix(60.0, 5.0)
        .start()
        .expect("range-rings starts");
    let layer = kit.layer("rings").expect("the plugin drew its layer");
    let ids: Vec<_> = layer
        .features
        .iter()
        .map(|f| f.id.clone().unwrap())
        .collect();
    assert_eq!(ids, ["ring-2", "ring-4", "ring-6"]);
    for (f, want_nm) in layer.features.iter().zip([2.0, 4.0, 6.0]) {
        let Geometry::Polyline { points, label, .. } = &f.geometry else {
            panic!("a ring is a polyline");
        };
        assert_eq!(label.as_deref(), Some(format!("{want_nm} nm").as_str()));
        assert!(points.len() > 32);
        assert_eq!(points.first(), points.last(), "a ring is closed");
        for p in points {
            let d = distance_nm((60.0, 5.0), (p.lat_deg, p.lon_deg));
            assert!(
                (d - want_nm).abs() < 0.01,
                "{d} nm from the centre, want {want_nm}"
            );
        }
    }
    let panel = kit.panel("main").expect("a panel");
    assert!(matches!(panel.kind, UiKind::Column));
    assert!(kit.problems().is_empty(), "{:?}", kit.problems());
}

#[test]
fn range_rings_follow_the_boat_and_the_settings() {
    let mut kit = plugin("range-rings")
        .permissions(RINGS)
        .fix(60.0, 5.0)
        .start()
        .unwrap();
    let first = kit.layer_replacements("rings");
    kit.clock().advance_secs(5);
    kit.push_fix(60.5, 5.5).unwrap();
    assert_eq!(kit.layer_replacements("rings"), first + 1);
    let layer = kit.layer("rings").unwrap();
    let Geometry::Polyline { points, .. } = &layer.features[0].geometry else {
        panic!()
    };
    let d = distance_nm((60.5, 5.5), (points[0].lat_deg, points[0].lon_deg));
    assert!((d - 1.0).abs() < 0.01, "rings moved with the fix: {d}");
    kit.set_settings_json(r#"{"ring_step_nm": 0.5, "rings": 5}"#)
        .unwrap();
    assert_eq!(kit.layer("rings").unwrap().features.len(), 5);
}

#[test]
fn a_plugin_that_lacks_a_permission_sees_it_as_the_user_would() {
    // No `position`: the fix is refused, so there is nothing to draw around.
    let kit = plugin("range-rings").fix(60.0, 5.0).start().unwrap();
    assert!(kit.layer("rings").unwrap().features.is_empty());
}

#[test]
fn range_rings_around_a_named_mark() {
    let kit = plugin("range-rings")
        .permissions(RINGS)
        .settings_json(r#"{"mark_name": "m1"}"#)
        .mark("m1", "Anchorage", 59.0, 4.0)
        .fix(60.0, 5.0)
        .start()
        .unwrap();
    let layer = kit.layer("rings").unwrap();
    let Geometry::Polyline { points, .. } = &layer.features[0].geometry else {
        panic!()
    };
    let d = distance_nm((59.0, 4.0), (points[0].lat_deg, points[0].lon_deg));
    assert!((d - 1.0).abs() < 0.01, "{d}");
}

// ------------------------------------------------------------ faults

#[test]
fn a_crash_in_init_is_reported_not_a_panic() {
    let e = plugin("trap-init").start().err().expect("init traps");
    match e {
        KitError::LoadFailed { fault, .. } => {
            let (kind, _) = fault.expect("a fault is named");
            assert_eq!(kind, FaultKind::Trap);
        }
        other => panic!("{other}"),
    }
}

#[test]
fn a_crash_in_a_command_is_a_fault_and_the_plugin_stays_stopped() {
    let mut kit = plugin("stack-overflow").start().unwrap();
    let e = kit.command("go", &[]).unwrap_err();
    assert!(
        matches!(
            e,
            CallError::Fault {
                kind: FaultKind::StackOverflow,
                ..
            }
        ),
        "{e}"
    );
    assert_eq!(kit.faults().len(), 1);
    // The host stopped it for good.
    assert!(matches!(kit.command("go", &[]), Err(CallError::Failed(_))));
    assert!(e.to_string().contains("StackOverflow"));
}

#[test]
fn a_command_the_plugin_does_not_offer_is_refused() {
    let mut kit = plugin("stack-overflow").start().unwrap();
    assert_eq!(
        kit.command("nope", &[]).unwrap_err(),
        CallError::NoSuchCommand("nope".into())
    );
}

#[test]
fn a_plugin_that_spins_hits_its_deadline() {
    let mut kit = plugin("spin-quick")
        .deadlines_ms(5000, 200)
        .start()
        .unwrap();
    let e = kit.event(dhruva_plugin_testkit::Event::Paused);
    // The spin is in `on-event`: it never gets there unless the plugin wants
    // events; the kit delivers the event whatever the offers say.
    assert!(
        matches!(
            e,
            Err(CallError::Fault {
                kind: FaultKind::Deadline,
                ..
            })
        ),
        "{e:?}"
    );
}

// ------------------------------------------------------------ network

const FETCH_URL: &str = "https://api.example.org/forecast?lat=60";

#[test]
fn an_unrecorded_fetch_fails_clearly() {
    let mut kit = plugin("kit-probe")
        .permissions(&[Permission::Network])
        .recorded_replies(
            r#"[{"request": {"url": "https://api.example.org/other"}, "reply": {"status": 200}}]"#,
        )
        .start()
        .unwrap();
    let e = kit
        .command("fetch", &[("url", Value::Text(FETCH_URL.into()))])
        .unwrap_err();
    let CallError::Failed(t) = e else {
        panic!("{e}")
    };
    assert!(
        t.contains("no recorded reply for GET https://api.example.org/forecast?lat=60"),
        "{t}"
    );
    assert_eq!(
        kit.unrecorded_fetches(),
        ["no recorded reply for GET https://api.example.org/forecast?lat=60"]
    );
}

#[test]
fn a_recorded_fetch_gets_its_reply() {
    let replies = format!(
        r#"{{"replies": [
            {{"request": {{"method": "GET", "url": "{FETCH_URL}"}},
              "reply": {{"status": 200, "headers": [["content-type", "text/plain"]], "body": "wind 12"}}}},
            {{"request": {{"url": "{FETCH_URL}"}}, "reply": {{"status": 503, "body": "busy"}}}}
        ]}}"#
    );
    let mut kit = plugin("kit-probe")
        .permissions(&[Permission::Network])
        .recorded_replies(&replies)
        .start()
        .unwrap();
    let args = [("url", Value::Text(FETCH_URL.into()))];
    // Pairs for one request are used in order; the last repeats.
    assert_eq!(text(kit.command("fetch", &args).unwrap()), "200 wind 12");
    assert_eq!(text(kit.command("fetch", &args).unwrap()), "503 busy");
    assert_eq!(text(kit.command("fetch", &args).unwrap()), "503 busy");
    assert!(kit.unrecorded_fetches().is_empty());
}

#[test]
fn a_fetch_without_the_network_permission_is_refused() {
    let mut kit = plugin("kit-probe").recorded_replies("[]").start().unwrap();
    let e = kit
        .command("fetch", &[("url", Value::Text(FETCH_URL.into()))])
        .unwrap_err();
    assert!(
        matches!(&e, CallError::Failed(t) if t.contains("NotAllowed")),
        "{e}"
    );
}

#[test]
fn a_bad_replies_file_is_a_setup_error() {
    let e = plugin("kit-probe")
        .recorded_replies("{")
        .start()
        .err()
        .unwrap();
    assert!(
        matches!(&e, KitError::Setup(t) if t.contains("replies")),
        "{e}"
    );
}

// ------------------------------------------------------------ chart-query under wasm

fn island_charts() -> String {
    collection(vec![
        coverage("enc", 3, 0.0, 59.0, 10.0, 61.0),
        land("enc", 4.9, 59.95, 5.1, 60.05),
    ])
}

fn pos(lat: f64, lon: f64) -> Value {
    Value::Position(dhruva_plugin_testkit::LatLon {
        lat_deg: lat,
        lon_deg: lon,
    })
}

#[test]
fn a_guest_checking_a_segment_across_an_island_gets_land_at_the_shore() {
    let mut kit = plugin("kit-probe")
        .permissions(&[Permission::ChartQuery])
        .charts_geojson(&island_charts())
        .start()
        .unwrap();
    let args = [
        ("from", pos(60.0, 4.0)),
        ("to", pos(60.0, 6.0)),
        ("min_depth_m", float(0.0)),
        ("clearance_m", float(0.0)),
    ];
    let t = text(kit.command("check", &args).unwrap());
    let words: Vec<&str> = t.split(' ').collect();
    assert_eq!(words[0], "land", "{t}");
    let (lat, lon): (f64, f64) = (words[1].parse().unwrap(), words[2].parse().unwrap());
    // The great circle runs 0.0037° north of the parallel here.
    assert!(
        (lon - 4.9).abs() < 0.0001 && (lat - 60.0037).abs() < 0.0005,
        "{t}"
    );
    assert_eq!(words[3], "base-map-only=false");
    // A leg that misses it.
    let args = [
        ("from", pos(60.5, 4.0)),
        ("to", pos(60.5, 6.0)),
        ("min_depth_m", float(0.0)),
        ("clearance_m", float(0.0)),
    ];
    assert_eq!(text(kit.command("check", &args).unwrap()), "clear");
}

#[test]
fn a_guest_asking_for_a_mask_and_the_safety_depth() {
    let charts = ChartSetHolder::new();
    let mut kit = plugin("kit-probe")
        .permissions(&[Permission::ChartQuery])
        .charts(charts.0.with_safety_depth_m(7.5))
        .start()
        .unwrap();
    assert_eq!(kit.command("depth", &[]).unwrap(), Value::Float(7.5));
    let args = [
        ("south", float(59.5)),
        ("west", float(4.0)),
        ("north", float(60.5)),
        ("east", float(6.0)),
        ("cell_deg", float(0.5)),
        ("min_depth_m", float(0.0)),
        ("clearance_m", float(0.0)),
    ];
    // 4 columns (lon 4.0 to 6.0) and 2 rows (north row lat 60.0 to 60.5, south
    // row 59.5 to 60.0). The island is at lon 4.9 to 5.1, lat 59.95 to 60.05:
    // it touches the second and third columns in both rows, so those four
    // cells are `check` (0) and the rest are `open` (2).
    let t = text(kit.command("mask", &args).unwrap());
    assert_eq!(t, "4x2 2002/2002", "{t}");
}

struct ChartSetHolder(dhruva_plugin_testkit::ChartSet);

impl ChartSetHolder {
    fn new() -> ChartSetHolder {
        ChartSetHolder(dhruva_plugin_testkit::ChartSet::from_geojson(&island_charts()).unwrap())
    }
}

#[test]
fn chart_query_needs_its_permission() {
    let mut kit = plugin("kit-probe")
        .charts_geojson(&island_charts())
        .start()
        .unwrap();
    let e = kit.command("depth", &[]).unwrap_err();
    assert!(
        matches!(&e, CallError::Failed(t) if t.contains("NotAllowed")),
        "{e}"
    );
}

#[test]
fn a_bad_chart_file_is_a_setup_error() {
    let e = plugin("kit-probe")
        .charts_geojson("[]")
        .start()
        .err()
        .unwrap();
    assert!(
        matches!(&e, KitError::Setup(t) if t.contains("chart file")),
        "{e}"
    );
}

// ------------------------------------------------------------ fields under wasm

#[test]
fn a_guest_publishing_and_sampling_a_field() {
    let mut kit = plugin("kit-probe").start().unwrap();
    // Corners 1, 2, 3, 4: the middle is their mean.
    assert_eq!(kit.command("fields", &[]).unwrap(), Value::Float(2.5));
}

#[test]
fn kit_lists_published_fields() {
    use dhruva_plugin_testkit::PublishedField;
    use dhruva_plugin_testkit::field_types::{FieldLevel, FieldQuantity};
    let mut kit = plugin("field-probe").start().unwrap();
    assert!(kit.published_fields().is_empty());
    kit.job(1, "small:alpha", &[]).unwrap();
    kit.job(2, "small:beta", &[]).unwrap();
    kit.job(3, "remove:field-1", &[]).unwrap();
    let got: Vec<PublishedField> = kit.published_fields();
    assert_eq!(got.len(), 2, "{got:?}");
    // In the order they were first published; a removed field stays, marked.
    let (alpha, beta) = (&got[0], &got[1]);
    assert_eq!(alpha.id, "field-1");
    assert_eq!(alpha.dataset, "alpha");
    assert!(alpha.removed && !alpha.replaced);
    assert_eq!(beta.id, "field-2");
    assert_eq!(beta.dataset, "beta");
    assert!(!beta.removed && !beta.replaced);
    assert_eq!(beta.quantity, FieldQuantity::PressureMslPa);
    assert!(matches!(beta.level, FieldLevel::HeightM(h) if h == 10.0));
    assert_eq!(beta.part, 0);
    assert_eq!(beta.source, "field-probe");
    assert_eq!(beta.run_time_ms, 0);
    assert_eq!(beta.valid_times_ms, [0]);
    assert_eq!(beta.grid_shapes, [(2, 2)]);
    assert_eq!(beta.value_count, 4);
}

#[test]
fn kit_to_file_non_2xx_writes_nothing() {
    const URL: &str = "https://api.example.org/model.grib2";
    let replies = format!(
        r#"[{{"request": {{"url": "{URL}"}}, "reply": {{"status": 429, "body": "slow down"}}}},
            {{"request": {{"url": "{URL}?ok"}}, "reply": {{"status": 200, "body": "GRIB1234"}}}}]"#
    );
    let mut kit = plugin("kit-probe")
        .permissions(&[Permission::Network])
        .recorded_replies(&replies)
        .storage_bytes(1 << 20)
        .start()
        .unwrap();
    let args = |url: &str| {
        [
            ("url", Value::Text(url.into())),
            ("name", Value::Text("m.grib2".into())),
        ]
    };
    // Not 2xx: no body, no file, `file-bytes: none`, as the engine does.
    assert_eq!(
        text(kit.command("download", &args(URL)).unwrap()),
        "429 None 0"
    );
    let dir = kit.data_path().unwrap().to_path_buf();
    assert!(!dir.join("m.grib2").exists());
    // 2xx: the file is written.
    let ok = format!("{URL}?ok");
    assert_eq!(
        text(kit.command("download", &args(&ok)).unwrap()),
        "200 Some(8) 0"
    );
    assert_eq!(std::fs::read(dir.join("m.grib2")).unwrap(), b"GRIB1234");
}

// ------------------------------------------------------------ published data

#[test]
fn layers_panels_notices_and_drafts_are_kept_and_stamped() {
    let clock = dhruva_plugin_testkit::FakeClock::at_utc_ms(1_000);
    let mut kit = plugin("kit-probe")
        .permissions(&[Permission::Notices, Permission::Propose])
        .clock(clock.clone())
        .start()
        .unwrap();
    clock.advance_ms(500);
    let id = text(kit.command("show", &[]).unwrap());
    assert_eq!(id, "draft-1");
    assert_eq!(kit.layer("probe").unwrap().features.len(), 1);
    assert!(kit.panel("main").is_some());
    let notices = kit.notices();
    assert_eq!((notices.len(), notices[0].at_utc_ms), (1, 1_500));
    assert_eq!(notices[0].value.title, "Probe");
    let drafts = kit.drafts();
    assert_eq!(
        (drafts.len(), drafts[0].id.as_str(), drafts[0].at_utc_ms),
        (1, "draft-1", 1_500)
    );
    assert!(kit.problems().is_empty(), "{:?}", kit.problems());
    // The probe does not want `draft-result` events: approving is a no-op.
    kit.approve_draft(&id).unwrap();
}

#[test]
fn an_unknown_hint_is_a_warning_not_a_failure() {
    let mut kit = plugin("kit-probe")
        .permissions(&[Permission::Notices, Permission::Propose])
        .start()
        .unwrap();
    assert!(kit.warnings().is_empty());
    kit.command("show", &[]).unwrap();
    assert_eq!(
        kit.warnings(),
        ["panel \"main\": hint \"sparkle\" on node \"t\" is not known"]
    );
    assert!(kit.problems().is_empty(), "{:?}", kit.problems());
}

#[test]
fn checks_find_what_a_person_would_call_a_bug() {
    let mut kit = plugin("kit-probe").start().unwrap();
    kit.command("messy", &[]).unwrap();
    let p = kit.problems();
    assert!(
        p.iter()
            .any(|s| s.contains("the id is used by another feature")),
        "{p:?}"
    );
    assert!(
        p.iter().any(|s| s.contains("needs at least 3 points")),
        "{p:?}"
    );
    assert!(
        p.iter().any(|s| s.contains("node id \"a\" is used twice")),
        "{p:?}"
    );
}

#[test]
fn notices_and_drafts_need_their_permissions() {
    let mut kit = plugin("kit-probe").start().unwrap();
    let e = kit.command("show", &[]).unwrap_err();
    // The layer and panel need none; the notice does.
    assert!(
        matches!(&e, CallError::Failed(t) if t.contains("NotAllowed")),
        "{e}"
    );
    assert!(kit.layer("probe").is_some());
    assert!(kit.notices().is_empty());
}

// ------------------------------------------------------------ time events

#[test]
fn the_kit_sends_time_events_to_a_real_guest_in_order() {
    // timed-layer asks for chart-time and logs each time event it gets.
    let mut kit = plugin("timed-layer").start().expect("starts");
    kit.chart_time_changed(5_000).unwrap();
    kit.chart_time_now().unwrap();
    kit.field_dropped("fld-1").unwrap();
    kit.field_replaced("fld-2").unwrap();
    kit.fields_changed().unwrap();
    kit.time_event(dhruva_plugin_testkit::protocol::TimeEvent::ChartTimeChanged(7))
        .unwrap();
    let got: Vec<String> = kit
        .logs()
        .into_iter()
        .map(|l| l.text)
        .filter(|t| t.starts_with("time-event "))
        .collect();
    assert_eq!(
        got,
        [
            "time-event changed 5000",
            "time-event now",
            "time-event dropped fld-1",
            "time-event replaced fld-2",
            "time-event fields changed",
            "time-event changed 7",
        ]
    );
}

#[test]
fn a_time_event_for_a_guest_without_the_export_is_an_error_not_a_panic() {
    let mut kit = plugin("chart-time-no-export")
        .settings_json(r#"{"no-wants": true}"#)
        .start()
        .expect("loads: it asks for no time events");
    match kit.chart_time_now() {
        Err(CallError::Failed(t)) => assert!(t.contains("time-guest"), "{t}"),
        other => panic!("{other:?}"),
    }
    // The plugin is fine afterwards.
    assert!(kit.faults().is_empty());
}

// ------------------------------------------------------------ jobs.start

fn press(kit: &mut dhruva_plugin_testkit::Kit, node: &str) {
    kit.ui("main", node, dhruva_plugin_testkit::UiAction::Press)
        .expect("the press is handled");
}

fn log_texts(kit: &dhruva_plugin_testkit::Kit) -> Vec<String> {
    kit.logs().into_iter().map(|l| l.text).collect()
}

#[test]
fn a_press_that_starts_a_job_runs_it_after_the_press_returns() {
    let mut kit = plugin("kit-probe").start().expect("starts");
    press(&mut kit, "start");
    let started = kit.started_jobs();
    assert_eq!(started.len(), 1, "{started:?}");
    assert_eq!(started[0].name, "work");
    let job = started[0].job;
    assert_eq!(
        started[0].result,
        Ok(Value::Text(format!("work {job} args=0")))
    );
    // The plugin was told the same id, at once.
    assert!(log_texts(&kit).contains(&format!("start work: job {job}")));
    // The job's progress shows like any job's.
    assert_eq!(kit.progress(), vec![(job, Some(0.5), "half".to_string())]);
    // Another press starts another job, with a new id.
    press(&mut kit, "start-with-args");
    let started = kit.started_jobs();
    assert_eq!(started.len(), 2);
    assert_ne!(started[1].job, job);
    assert_eq!(started[1].args.len(), 2);
    assert_eq!(
        started[1].result,
        Ok(Value::Text(format!("work {} args=2", started[1].job)))
    );
    press(&mut kit, "start-at");
    assert_eq!(kit.started_jobs()[2].name, "work-at");
    assert!(kit.faults().is_empty(), "{:?}", kit.faults());
}

#[test]
fn start_is_refused_from_init_events_commands_and_jobs() {
    let mut kit = plugin("kit-probe").fix(60.0, 5.0).start().expect("starts");
    assert_eq!(
        kit.command("init-start", &[]),
        Ok(Value::Text("start work: HostError::NotAllowed".into()))
    );
    // From an event: the probe wants fixes.
    kit.push_fix(60.1, 5.1).expect("a fix");
    assert!(log_texts(&kit).contains(&"event start work: HostError::NotAllowed".to_string()));
    // From a command.
    assert_eq!(
        kit.command("start", &[]),
        Ok(Value::Text("start work: HostError::NotAllowed".into()))
    );
    // From a job: refused, not busy.
    press(&mut kit, "start");
    assert!(log_texts(&kit).contains(&"job start work: HostError::NotAllowed".to_string()));
    assert!(kit.started_jobs().len() == 1, "only the press started one");
}

#[test]
fn start_refuses_what_is_not_an_offered_job_or_has_bad_arguments() {
    let mut kit = plugin("kit-probe").start().expect("starts");
    press(&mut kit, "start-not-a-job");
    press(&mut kit, "start-unknown");
    press(&mut kit, "start-bad-args");
    let logs = log_texts(&kit);
    for line in [
        "start check: HostError::InvalidInput",
        "start nope: HostError::InvalidInput",
        "start work: HostError::InvalidInput",
    ] {
        assert!(logs.iter().any(|l| l.starts_with(line)), "{line}: {logs:?}");
    }
    assert!(kit.started_jobs().is_empty());
}

#[test]
fn a_second_start_in_one_press_is_busy() {
    let mut kit = plugin("kit-probe").start().expect("starts");
    press(&mut kit, "start-twice");
    let logs = log_texts(&kit);
    let first = kit.started_jobs();
    assert_eq!(first.len(), 1, "one job ran");
    assert!(logs.contains(&format!("start work: job {}", first[0].job)));
    assert!(
        logs.contains(&"start work: HostError::Busy".to_string()),
        "{logs:?}"
    );
    // The next press may start one again.
    press(&mut kit, "start");
    assert_eq!(kit.started_jobs().len(), 2);
}

#[test]
fn kit_takes_show_and_lists_shown_fields_first() {
    use dhruva_plugin_testkit::protocol::LookName;
    let mut kit = plugin("field-probe").start().unwrap();
    kit.job(1, "small:alpha", &[]).unwrap();
    kit.job(2, "small:beta", &[]).unwrap();
    assert!(kit.shown_fields().is_empty());
    kit.job(3, "show:field-2", &[]).unwrap();
    assert_eq!(kit.shown_fields(), [("field-2".into(), LookName::Numbers)]);
    kit.job(4, "show:field-9", &[]).unwrap();
    assert_eq!(kit.shown_fields().len(), 1);
}
