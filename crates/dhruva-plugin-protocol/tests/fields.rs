// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The field messages: they round-trip, a full part decodes under the
//! engine's per-message cost, and the shared rules refuse what the WIT says.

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

fn area() -> Bbox {
    Bbox {
        south_deg: 10.0,
        west_deg: -20.0,
        north_deg: 20.0,
        east_deg: -10.0,
    }
}

fn meta(steps: usize) -> FieldMeta {
    FieldMeta {
        dataset: "gfs.run1".into(),
        quantity: FieldQuantity::WindMps,
        level: FieldLevel::HeightM(10.0),
        part: 0,
        run_time_ms: 1_000,
        valid_times_ms: (0..steps as i64).map(|i| i * 3_600_000).collect(),
        source: "GFS 0.25°".into(),
    }
}

fn head(steps: usize) -> FieldHead {
    FieldHead {
        replaces: None,
        meta: meta(steps),
        area: area(),
        columns: 5,
        rows: 4,
    }
}

#[test]
fn protocol_version_is_9() {
    assert_eq!(PROTOCOL_VERSION, 10);
}

#[test]
fn field_messages_round_trip() {
    round_trip(Request::FieldPart(FieldPart {
        upload: 3,
        seq: 0,
        head: Some(head(2)),
        values_le: floats_to_le(&[1.0, f32::NAN.copysign(1.0).min(2.0), -3.5]),
    }));
    round_trip(Request::FieldPart(FieldPart {
        upload: 3,
        seq: 1,
        head: None,
        values_le: vec![],
    }));
    round_trip(Request::FieldAbort { upload: 9 });
    round_trip(Request::FieldCommit {
        upload: 3,
        parts: 2,
    });
    round_trip(Request::FieldsList);
    round_trip(Request::FieldsRead {
        id: "fld-1".into(),
        area: area(),
        from_ms: -5,
        to_ms: 7,
        part: 2,
        generation: 9,
    });
    round_trip(Request::FieldsSample {
        ids: vec!["a".into(), "b".into()],
        points: vec![LatLon {
            lat_deg: 1.0,
            lon_deg: 2.0,
        }],
        time_ms: 5,
    });
    round_trip(Request::FieldRemove("fld-1".into()));
    round_trip(Request::FieldRemoveDataset("gfs.run1".into()));
    round_trip(Reply::FieldId("fld-9".into()));
    round_trip(Reply::Fields(vec![FieldInfo {
        shown: true,
        id: "fld-1".into(),
        publisher: "org.a".into(),
        meta: meta(3),
        area: area(),
        columns: 5,
        rows: 4,
    }]));
    round_trip(Reply::GridPart(GridPart {
        parts: 4,
        generation: 11,
        head: Some(GridHead {
            run_time_ms: 1,
            valid_times_ms: vec![1, 2],
            area: area(),
            columns: 5,
            rows: 4,
        }),
        values_le: floats_to_le(&[0.5; 8]),
    }));
    round_trip(Reply::Samples(vec![
        SampleValues(floats_to_le(&[1.0, 2.0])),
        SampleValues(vec![]),
    ]));
}

#[test]
fn floats_survive_the_bytes_including_nan() {
    let v = [1.5f32, f32::NAN, -0.0, f32::INFINITY, 3.0e-7];
    let back = le_to_floats(&floats_to_le(&v)).unwrap();
    assert_eq!(back.len(), v.len());
    for (a, b) in v.iter().zip(&back) {
        assert_eq!(a.to_bits(), b.to_bits());
    }
    assert!(le_to_floats(&[1, 2, 3]).is_none());
}

/// A full part decodes under the cost the engine's reader allows for one
/// message from a host.
#[test]
fn a_full_field_part_decodes_within_the_engine_cost() {
    let msg = FromHost::Request {
        plugin: PluginId("org.a".into()),
        req: ReqId(1),
        request: Request::FieldPart(FieldPart {
            upload: 0,
            seq: 0,
            head: Some(head(1)),
            values_le: vec![7u8; MAX_FIELD_PART_BYTES],
        }),
    };
    let mut buf = Vec::new();
    write_frame(&mut buf, &msg).unwrap();
    assert!(buf.len() <= MAX_HOST_MSG_BODY, "{}", buf.len());
    let (mut tx, rx) = std::os::unix::net::UnixStream::pair().unwrap();
    let writer = std::thread::spawn(move || {
        use std::io::Write;
        tx.write_all(&buf).unwrap();
    });
    let (back, cost) =
        read_frame_no_fds_measured::<FromHost>(&rx, MAX_HOST_MSG_COST).expect("decodes");
    writer.join().unwrap();
    assert_eq!(back, msg);
    assert!(cost <= MAX_HOST_MSG_COST, "{cost}");
}

#[test]
fn a_part_over_the_cap_is_refused_by_the_decoder() {
    let msg = Request::FieldPart(FieldPart {
        upload: 0,
        seq: 1,
        head: None,
        values_le: vec![0u8; MAX_FIELD_PART_BYTES + 4],
    });
    let mut buf = Vec::new();
    write_frame(&mut buf, &msg).unwrap();
    assert!(read_frame::<_, Request>(&mut Cursor::new(buf)).is_err());
}

#[test]
fn good_head_passes() {
    check_field_head(&head(5), 1 << 20).unwrap();
}

#[test]
fn rules_refuse_what_the_wit_refuses() {
    let max = 128 << 20;
    let bad = |h: FieldHead| check_field_head(&h, max).unwrap_err();
    let invalid = |e: HostError| matches!(e, HostError::InvalidInput(_));

    for d in ["", "a b", "é", &"x".repeat(65), "a/b"] {
        let mut h = head(2);
        h.meta.dataset = d.into();
        assert!(invalid(bad(h)), "dataset {d:?}");
    }
    let mut h = head(2);
    h.meta.part = 2;
    assert!(invalid(bad(h)));
    for level in [
        FieldLevel::HeightM(f64::NAN),
        FieldLevel::HeightM(-1.0),
        FieldLevel::LevelHpa(f64::INFINITY),
        FieldLevel::LevelHpa(-500.0),
        FieldLevel::Sequence(0),
    ] {
        let mut h = head(2);
        h.meta.level = level;
        assert!(invalid(bad(h)), "{level:?}");
    }
    // Times: none, backwards, a duplicate.
    for t in [vec![], vec![2, 1], vec![1, 1]] {
        let mut h = head(2);
        h.meta.valid_times_ms = t;
        assert!(invalid(bad(h)));
    }
    // Areas.
    for a in [
        Bbox {
            north_deg: f64::NAN,
            ..area()
        },
        Bbox {
            east_deg: f64::INFINITY,
            ..area()
        },
        Bbox {
            north_deg: 91.0,
            ..area()
        },
        Bbox {
            west_deg: -181.0,
            ..area()
        },
        Bbox {
            east_deg: 200.0,
            ..area()
        },
        Bbox {
            south_deg: 30.0,
            ..area()
        },
        Bbox {
            west_deg: -10.0,
            ..area()
        },
    ] {
        let mut h = head(2);
        h.area = a;
        assert!(invalid(bad(h)), "{a:?}");
    }
    let mut h = head(2);
    h.columns = 1;
    assert!(invalid(bad(h)));
    // Part 1 starts at -180.
    let mut h = head(2);
    h.meta.part = 1;
    assert!(invalid(bad(h.clone())));
    h.area.west_deg = -180.0;
    h.area.east_deg = -170.0;
    check_field_head(&h, max).unwrap();
}

#[test]
fn times_outside_1970_to_9999_are_refused() {
    let max = 128 << 20;
    let invalid =
        |h: &FieldHead| matches!(check_field_head(h, max), Err(HostError::InvalidInput(_)));
    for run in [i64::MIN, -1, MAX_PANEL_TIME_MS + 1, i64::MAX] {
        let mut h = head(2);
        h.meta.run_time_ms = run;
        assert!(invalid(&h), "run time {run}");
    }
    for t in [
        vec![i64::MIN, 0],
        vec![-1, 0],
        vec![0, MAX_PANEL_TIME_MS + 1],
        vec![0, i64::MAX],
    ] {
        let mut h = head(2);
        h.meta.valid_times_ms = t.clone();
        assert!(invalid(&h), "valid times {t:?}");
    }
    // Both ends of the range are allowed.
    let mut h = head(2);
    h.meta.run_time_ms = MIN_PANEL_TIME_MS;
    h.meta.valid_times_ms = vec![MIN_PANEL_TIME_MS, MAX_PANEL_TIME_MS];
    check_field_head(&h, max).unwrap();
}

#[test]
fn limits_are_too_large() {
    let max = 128 << 20;
    assert_eq!(
        check_field_head(&head(MAX_FIELD_STEPS), max),
        Ok(()),
        "241 steps is allowed"
    );
    assert_eq!(
        check_field_head(&head(MAX_FIELD_STEPS + 1), max),
        Err(HostError::TooLarge)
    );
    let mut h = head(1);
    h.columns = 2001;
    h.rows = 2000; // 4,002,000 points
    assert_eq!(check_field_head(&h, max), Err(HostError::TooLarge));
    // A vector field has two planes: the byte total counts them.
    let mut h = head(1);
    h.columns = 100;
    h.rows = 100;
    assert_eq!(check_field_head(&h, 80_000), Ok(()));
    assert_eq!(check_field_head(&h, 79_999), Err(HostError::TooLarge));
}

#[test]
fn point_and_box_checks() {
    assert!(check_field_point(10.0, 180.0).is_ok());
    assert!(check_field_point(10.0, -180.0).is_ok());
    assert!(check_field_point(f64::NAN, 0.0).is_err());
    assert!(check_field_point(91.0, 0.0).is_err());
    assert!(check_field_point(0.0, 181.0).is_err());
    assert!(check_bbox(&area(), "area").is_ok());
}
