// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Both sides of `forecasts` in the kit, with the `forecast-probe` plugin.

mod common;

use common::plugin;
use dhruva_plugin_testkit::{
    Bbox, CallError, FieldQuantity, ForecastEvent, ForecastOffered, ForecastWant, Kit, Permission,
    UiAction, Value,
};

fn probe() -> Kit {
    plugin("forecast-probe")
        .permissions(&[Permission::FieldsRead, Permission::RoutesRead])
        .start()
        .unwrap()
}

fn said(kit: &Kit) -> Vec<String> {
    kit.logs()
        .into_iter()
        .filter_map(|l| l.text.strip_prefix("forecast ").map(str::to_string))
        .collect()
}

fn last(kit: &Kit) -> String {
    said(kit).pop().unwrap_or_default()
}

fn press(kit: &mut Kit, node: &str) -> String {
    kit.ui("main", node, UiAction::Press).unwrap();
    last(kit)
}

fn offered(id: &str) -> ForecastOffered {
    ForecastOffered {
        id: id.into(),
        title: "GFS".into(),
        about: "".into(),
        ends_ms: 5,
        size_bytes: 6,
        supplier: "Weather".into(),
    }
}

#[test]
fn the_plugin_asks_shows_gets_and_hears_the_end() {
    let mut kit = probe();
    assert_eq!(press(&mut kit, "ask"), "ask ok 1");
    let asks = kit.forecast_asks();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].1.area.west_deg, 170.0);
    kit.forecast_offers(true, &[offered("x"), offered("y")])
        .unwrap();
    assert_eq!(
        last(&kit),
        "offers 1 metered=true unanswered=0 [GFS|Weather|5|6][GFS|Weather|5|6]"
    );
    assert_eq!(press(&mut kit, "get-1"), "get-1 ok ()");
    assert_eq!(kit.forecast_gets(), [(1, "y".to_string())]);
    assert_eq!(press(&mut kit, "get-0"), "get-0 err HostError::Busy");
    let events = [
        (
            ForecastEvent::Progress {
                fraction: Some(0.5),
                text: "half".into(),
            },
            "progress Some(0.5) half",
        ),
        (ForecastEvent::Done, "done"),
        (ForecastEvent::Stopped, "stopped"),
        (ForecastEvent::Failed("No".into()), "failed No"),
    ];
    for (e, shown) in events {
        kit.forecast_event(e).unwrap();
        assert_eq!(last(&kit), shown);
    }
    assert_eq!(press(&mut kit, "get-0"), "get-0 ok ()");
    assert_eq!(press(&mut kit, "cancel"), "cancel ok ()");
    assert_eq!(kit.forecast_cancels(), [1]);
    // At most one ask a second, by the kit's clock.
    assert!(press(&mut kit, "ask").contains("RateLimited"));
    kit.clock().advance_ms(1000);
    assert_eq!(press(&mut kit, "ask"), "ask ok 2");
}

#[test]
fn get_is_refused_outside_a_press() {
    let mut kit = probe();
    press(&mut kit, "ask");
    kit.forecast_offers(false, &[offered("x")]).unwrap();
    let r = kit.command("get", &[]).unwrap();
    let Value::Text(t) = r else { panic!("{r:?}") };
    assert!(t.contains("NotAllowed"), "{t}");
    assert!(kit.forecast_gets().is_empty());
}

#[test]
fn ask_needs_fields_read() {
    let mut kit = plugin("forecast-probe").start().unwrap();
    assert!(press(&mut kit, "ask").contains("NotAllowed"));
    assert!(kit.forecast_asks().is_empty());
}

fn want(quantities: Vec<FieldQuantity>) -> ForecastWant {
    ForecastWant {
        area: Bbox {
            south_deg: -1.5,
            west_deg: 2.0,
            north_deg: 3.0,
            east_deg: 4.0,
        },
        from_ms: 10,
        to_ms: 20,
        quantities,
    }
}

#[test]
fn the_plugin_is_asked_and_its_offers_are_read() {
    let mut kit = probe();
    let offers = kit
        .ask_forecast(want(vec![FieldQuantity::WindMps]))
        .unwrap()
        .expect("it answered");
    let titles: Vec<&str> = offers.iter().map(|o| o.title.as_str()).collect();
    assert_eq!(titles, ["Probe ok", "Probe fail", "Probe wait"]);
    assert_eq!(offers[0].args, [("mode".into(), Value::Text("ok".into()))]);
    assert!(said(&kit).contains(&"answered ok ()".to_string()));
    // Every quantity crosses into the guest as itself.
    use FieldQuantity::*;
    let all = [
        WindMps,
        GustMps,
        PressureMslPa,
        CurrentMps,
        WaveHeightM,
        WaveDirMeanFromDeg,
        WaveDirPeakFromDeg,
        WavePeriodMeanS,
        WavePeriodPeakS,
        WindWaveHeightM,
        WindWaveDirFromDeg,
        WindWavePeriodS,
        SwellHeightM,
        SwellDirFromDeg,
        SwellPeriodS,
        RainRateKgM2S,
        AirTemperatureK,
        SeaTemperatureK,
        CapeJKg,
        CloudCoverPct,
    ];
    for some in all.chunks(8) {
        kit.ask_forecast(want(some.to_vec())).unwrap().unwrap();
        let line = said(&kit)
            .into_iter()
            .rev()
            .find(|l| l.starts_with("asked"))
            .unwrap();
        for q in some {
            assert!(line.contains(&format!("FieldQuantity::{q:?}")), "{line}");
        }
        assert!(line.contains(" -1.5 2 3 4 10 20 "), "{line}");
    }
    assert!(kit.faults().is_empty(), "{:?}", kit.faults());
}

#[test]
fn a_plugin_without_the_export_cannot_ask_and_is_told_so() {
    let mut kit = plugin("forecast-no-export")
        .permissions(&[Permission::FieldsRead])
        .settings_json(r#"{"no-wants": true}"#)
        .start()
        .unwrap();
    let Value::Text(t) = kit.command("ask", &[]).unwrap() else {
        panic!("not text")
    };
    assert!(t.contains("Unavailable"), "{t}");
    let e = kit.forecast_event(ForecastEvent::Done).unwrap_err();
    assert!(
        matches!(&e, CallError::Failed(t) if t.contains("forecast-guest")),
        "{e}"
    );
}

/// Before the freeze a type of the API may grow (as `event-kind` did for
/// `forecast-asked`): a plugin built before is told to be rebuilt, and that
/// is not a crash.
#[test]
fn a_plugin_built_with_other_types_is_told_to_rebuild() {
    let e = plugin("old-shape").start().err().expect("refused");
    match e {
        dhruva_plugin_testkit::KitError::LoadFailed { text, fault } => {
            assert_eq!(text, "Rebuild this plugin for this Dhruva");
            assert_eq!(fault, None);
        }
        other => panic!("{other}"),
    }
}

#[test]
fn the_kit_can_say_that_suppliers_did_not_answer() {
    let mut kit = probe();
    press(&mut kit, "ask");
    kit.forecast_offers_unanswered(false, 2, &[]).unwrap();
    assert_eq!(last(&kit), "offers 1 metered=false unanswered=2 ");
}

#[test]
fn a_supplier_without_routes_read_is_not_asked_by_the_kit_either() {
    let mut kit = plugin("forecast-probe").start().unwrap();
    let e = kit
        .ask_forecast(want(vec![FieldQuantity::WindMps]))
        .unwrap_err();
    assert!(
        matches!(&e, CallError::Failed(t) if t.contains("routes-read")),
        "{e}"
    );
    assert!(said(&kit).is_empty());
}
