// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The `chart-query` messages: they round-trip, a full call decodes under
//! the engine's per-message cost, and the shared rules refuse what the WIT
//! says.

use dhruva_plugin_protocol::*;
use std::io::Cursor;

fn round_trip<M: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(
    m: M,
) {
    let mut buf = Vec::new();
    write_frame(&mut buf, &m).expect("write");
    let back: M = read_frame(&mut Cursor::new(buf)).expect("read");
    assert_eq!(back, m);
}

fn ll(lat: f64, lon: f64) -> LatLon {
    LatLon {
        lat_deg: lat,
        lon_deg: lon,
    }
}

fn seg(i: usize) -> ChartSegment {
    ChartSegment {
        from: ll(50.0 + i as f64 * 1e-4, 4.0),
        to: ll(50.0, 5.0),
    }
}

fn opts() -> ChartOptions {
    ChartOptions {
        min_depth_m: 3.0,
        clearance_m: 185.2,
    }
}

fn area() -> MaskArea {
    MaskArea {
        south_deg: 49.0,
        west_deg: 3.0,
        north_deg: 51.0,
        east_deg: 5.0,
    }
}

#[test]
fn chart_messages_round_trip() {
    round_trip(Request::ChartCheck {
        segments: vec![seg(0), seg(1)],
        options: opts(),
    });
    round_trip(Request::ChartMask {
        area: area(),
        cell_deg: 0.05,
        options: opts(),
    });
    round_trip(Request::ChartSafetyDepth);
    round_trip(Reply::ChartResults(vec![
        SegmentResult {
            class: SegmentClass::Land,
            first_fail: Some(ll(50.0, 4.5)),
            base_map_only: true,
        },
        SegmentResult {
            class: SegmentClass::Clear,
            first_fail: None,
            base_map_only: false,
        },
    ]));
    round_trip(Reply::ChartGrid(SafetyGrid {
        area: area(),
        cell_deg: 0.5,
        columns: 4,
        rows: 4,
        cells: vec![0b1110_0100, 0b0000_0011, 0, 0xff],
    }));
    round_trip(Reply::ChartDepth(3.0));
}

#[test]
fn a_full_call_fits_the_decode_cost() {
    // 10,000 segments, and a mask of the most cells.
    let segments: Vec<_> = (0..MAX_CHECK_SEGMENTS).map(seg).collect();
    round_trip(Request::ChartCheck {
        segments,
        options: opts(),
    });
    round_trip(Reply::ChartGrid(SafetyGrid {
        area: MaskArea {
            south_deg: 0.0,
            west_deg: 0.0,
            north_deg: 20.0,
            east_deg: 20.0,
        },
        cell_deg: 0.01,
        columns: 2000,
        rows: 2000,
        cells: vec![0x55; MAX_MASK_BYTES],
    }));
    // More than the rule allows still decodes (up to the wire cap), so the
    // engine can answer `too-large`; more than that does not.
    let wire: Vec<_> = (0..MAX_CHECK_SEGMENTS + 1).map(seg).collect();
    round_trip(Request::ChartCheck {
        segments: wire,
        options: opts(),
    });
    let mut buf = Vec::new();
    let way_over: Vec<_> = (0..MAX_CHECK_SEGMENTS_WIRE + 1).map(seg).collect();
    write_frame(
        &mut buf,
        &Request::ChartCheck {
            segments: way_over,
            options: opts(),
        },
    )
    .expect("write");
    assert!(read_frame::<_, Request>(&mut Cursor::new(buf)).is_err());
}

#[test]
fn the_rules_refuse_what_the_wit_says() {
    let bad = |r: Result<(), HostError>| matches!(r, Err(HostError::InvalidInput(_)));
    assert!(check_chart_options(&opts()).is_ok());
    for o in [
        ChartOptions {
            min_depth_m: -1.0,
            ..opts()
        },
        ChartOptions {
            clearance_m: f64::NAN,
            ..opts()
        },
        ChartOptions {
            clearance_m: f64::INFINITY,
            ..opts()
        },
    ] {
        assert!(bad(check_chart_options(&o)));
    }
    assert!(check_chart_position(&ll(90.0, -180.0), "p").is_ok());
    for p in [ll(90.1, 0.0), ll(0.0, 180.1), ll(f64::NAN, 0.0)] {
        assert!(bad(check_chart_position(&p, "p")));
    }
    let shape = check_mask_request(&area(), 0.5, &opts()).expect("ok");
    assert_eq!((shape.columns, shape.rows), (4, 4));
    // A box across 180 degrees is one call.
    let wrap = MaskArea {
        south_deg: 0.0,
        west_deg: 170.0,
        north_deg: 10.0,
        east_deg: -170.0,
    };
    let shape = check_mask_request(&wrap, 1.0, &opts()).expect("wraps");
    assert_eq!((shape.columns, shape.rows), (20, 10));
    for (a, c) in [
        (
            MaskArea {
                south_deg: 5.0,
                north_deg: 5.0,
                ..area()
            },
            0.5,
        ),
        (
            MaskArea {
                west_deg: 4.0,
                east_deg: 4.0,
                ..area()
            },
            0.5,
        ),
        (
            MaskArea {
                west_deg: 180.0,
                east_deg: -180.0,
                ..area()
            },
            0.5,
        ),
        (area(), 0.0),
        (area(), -1.0),
        (area(), f64::NAN),
    ] {
        assert!(matches!(
            check_mask_request(&a, c, &opts()),
            Err(HostError::InvalidInput(_))
        ));
    }
    assert_eq!(
        check_mask_request(&area(), 0.0009, &opts()).map(|_| ()),
        Err(HostError::TooLarge)
    );
}
