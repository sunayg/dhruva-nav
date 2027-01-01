// SPDX-License-Identifier: Apache-2.0 OR MIT
//! `forecasts` on the wire (protocol 10) and the rules of a want and of an
//! answer.

use dhruva_plugin_protocol::*;

type Change<T> = fn(&mut T);

fn want() -> ForecastWant {
    ForecastWant {
        area: Bbox {
            south_deg: 10.0,
            west_deg: 20.0,
            north_deg: 12.0,
            east_deg: 25.0,
        },
        from_ms: 1_000,
        to_ms: 2_000,
        quantities: vec![FieldQuantity::WindMps],
    }
}

fn job(name: &str, is_job: bool, takes_position: bool) -> CommandInfo {
    CommandInfo {
        name: name.into(),
        title: name.into(),
        effect: EffectClass::Network,
        is_job,
        takes_position,
    }
}

fn offer() -> ForecastOffer {
    ForecastOffer {
        title: "GFS 5 days".into(),
        about: "0.25°".into(),
        ends_ms: 5_000,
        size_bytes: 100,
        job: "fetch".into(),
        args: vec![("days".into(), Value::Int(5))],
    }
}

#[test]
fn a_good_want_passes_also_across_180() {
    assert_eq!(check_forecast_want(&want()), Ok(()));
    let mut w = want();
    (w.area.west_deg, w.area.east_deg) = (170.0, -170.0);
    assert_eq!(check_forecast_want(&w), Ok(()));
}

#[test]
fn a_bad_want_is_refused() {
    let cases: Vec<(&str, Change<ForecastWant>)> = vec![
        ("nan", |w| w.area.south_deg = f64::NAN),
        ("inf", |w| w.area.east_deg = f64::INFINITY),
        ("lat", |w| w.area.north_deg = 90.5),
        ("lon", |w| w.area.west_deg = -181.0),
        ("south=north", |w| w.area.south_deg = 12.0),
        ("south>north", |w| w.area.south_deg = 13.0),
        ("no width", |w| w.area.west_deg = 25.0),
        ("times equal", |w| w.to_ms = w.from_ms),
        ("times reversed", |w| w.to_ms = 0),
        ("before 1970", |w| w.from_ms = -1),
        ("after 9999", |w| w.to_ms = MAX_PANEL_TIME_MS + 1),
        ("no quantity", |w| w.quantities.clear()),
        ("nine", |w| {
            use FieldQuantity::*;
            w.quantities = vec![
                WindMps,
                GustMps,
                PressureMslPa,
                CurrentMps,
                WaveHeightM,
                SwellHeightM,
                CapeJKg,
                CloudCoverPct,
                SeaTemperatureK,
            ];
        }),
        ("twice", |w| w.quantities.push(FieldQuantity::WindMps)),
    ];
    for (what, change) in cases {
        let mut w = want();
        change(&mut w);
        assert!(check_forecast_want(&w).is_err(), "{what}");
    }
}

#[test]
fn a_bad_answer_is_refused() {
    let cmds = [job("fetch", true, false), job("peek", false, false)];
    assert_eq!(check_forecast_offers(&[offer()], &cmds), Ok(()));
    assert_eq!(check_forecast_offers(&[], &cmds), Ok(()));
    assert_eq!(check_forecast_offers(&vec![offer(); 8], &cmds), Ok(()));
    assert!(check_forecast_offers(&vec![offer(); 9], &cmds).is_err());
    let cases: Vec<(&str, Change<ForecastOffer>)> = vec![
        ("no title", |o| o.title = " \n ".into()),
        ("long title", |o| o.title = "é".repeat(61)),
        ("long about", |o| o.about = "x".repeat(121)),
        ("ends", |o| o.ends_ms = -1),
        ("unknown job", |o| o.job = "nope".into()),
        ("not a job", |o| o.job = "peek".into()),
        ("bad args", |o| {
            o.args = vec![("a".into(), Value::Float(f64::NAN))]
        }),
        ("a position too many", |o| {
            o.args = vec![(
                "at".into(),
                Value::Position(LatLon {
                    lat_deg: 0.0,
                    lon_deg: 0.0,
                }),
            )]
        }),
    ];
    for (what, change) in cases {
        let mut o = offer();
        change(&mut o);
        assert!(check_forecast_offers(&[o], &cmds).is_err(), "{what}");
    }
    let mut o = offer();
    o.title = "é".repeat(60);
    o.about = "x".repeat(120);
    assert_eq!(check_forecast_offers(&[o], &cmds), Ok(()));
    // The whole answer is bounded.
    let mut o = offer();
    o.args = (0..5)
        .map(|i| (format!("a{i}"), Value::Text("x".repeat(16 * 1024))))
        .collect();
    assert!(check_forecast_offers(&[o], &cmds).is_err());
}

#[test]
fn the_new_cases_are_last_on_the_wire() {
    // The older cases keep their numbers.
    assert_eq!(
        postcard::to_allocvec(&EventKind::FieldsChanged).unwrap(),
        [9]
    );
    assert_eq!(
        postcard::to_allocvec(&EventKind::ForecastAsked).unwrap(),
        [10]
    );
}

#[test]
fn messages_come_back_as_they_were_sent() {
    let requests = [
        Request::ForecastAsk(want()),
        Request::ForecastAnswer {
            ask: 3,
            offers: vec![offer()],
        },
        Request::ForecastGet {
            ask: 3,
            offer: "o1".into(),
        },
        Request::ForecastCancel { ask: 3 },
    ];
    for r in requests {
        let bytes = postcard::to_allocvec(&r).unwrap();
        assert_eq!(postcard::from_bytes::<Request>(&bytes).unwrap(), r);
    }
    let events = [
        ForecastEvent::Asked {
            ask: 1,
            want: want(),
        },
        ForecastEvent::Offers {
            ask: 1,
            metered: true,
            unanswered: 2,
            offers: vec![ForecastOffered {
                id: "o1".into(),
                title: "t".into(),
                about: "a".into(),
                ends_ms: 1,
                size_bytes: 2,
                supplier: "Weather".into(),
            }],
        },
        ForecastEvent::Progress {
            fraction: Some(0.5),
            text: "half".into(),
        },
        ForecastEvent::Done,
        ForecastEvent::Stopped,
        ForecastEvent::Failed("No".into()),
    ];
    for e in events {
        let c = Call::ForecastEvent(e);
        let bytes = postcard::to_allocvec(&c).unwrap();
        assert_eq!(postcard::from_bytes::<Call>(&bytes).unwrap(), c);
    }
}
