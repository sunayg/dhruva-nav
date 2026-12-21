// SPDX-License-Identifier: GPL-3.0-or-later
use chrono::{TimeZone, Utc};
use dhruva_core::LatLon;
use dhruva_gpx::*;
use std::io::{self, Cursor};

fn ll(lat: f64, lon: f64) -> LatLon {
    LatLon { lat, lon }
}

fn pt(name: &str, lat: f64, lon: f64) -> GpxPoint {
    GpxPoint {
        pos: ll(lat, lon),
        name: Some(name.to_string()),
        time: None,
        sym: None,
        desc: None,
        cmt: None,
        guid: None,
    }
}

fn read_back(bytes: &[u8]) -> (Result<ReadSummary, GpxFileError>, Collect) {
    let mut c = Collect::default();
    let r = read(Cursor::new(bytes.to_vec()), &Limits::default(), &mut c);
    (r, c)
}

fn new_writer() -> GpxWriter<Vec<u8>> {
    GpxWriter::new(Vec::new(), "Dhruva test").unwrap()
}

fn text(w: GpxWriter<Vec<u8>>) -> String {
    String::from_utf8(w.finish().unwrap()).unwrap()
}

fn t(h: u32) -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 21, h, 30, 5).unwrap()
}

#[test]
fn round_trip_items_and_ids() {
    let mut full = pt("Anchorage", 50.12345678, -4.5);
    full.time = Some(t(8));
    full.sym = Some("anchor".into());
    full.desc = Some("Good holding".into());
    full.cmt = Some("Sand".into());
    full.guid = Some("3b8c9933-3a31-4954-9271-ab6232429487".into());
    let plain = pt("Plain", -33.5, 151.25);

    let mut rp = pt("WP1", 50.0, -4.0);
    rp.guid = Some("not-a-uuid-guid".into());
    let route = GpxRoute {
        name: Some("Bay run".into()),
        guid: Some("3b8c9933-3a31-4954-9271-ab6232429488".into()),
        points: vec![rp, pt("WP2", 50.1, -4.1)],
    };
    let head = GpxTrackHead {
        name: Some("Sunday".into()),
        guid: Some("3b8c9933-3a31-4954-9271-ab6232429489".into()),
    };

    let mut w = new_writer();
    w.waypoint(&full).unwrap();
    w.waypoint(&plain).unwrap();
    w.route(&route).unwrap();
    w.begin_track(&head).unwrap();
    w.track_point(0, ll(50.0, -4.0), Some(t(9))).unwrap();
    w.track_point(0, ll(50.001, -4.001), None).unwrap();
    w.track_point(1, ll(50.002, -4.002), Some(t(10))).unwrap();
    w.end_track().unwrap();
    let bytes = w.finish().unwrap();

    let (r, c) = read_back(&bytes);
    r.unwrap();
    assert!(c.problems.is_empty(), "{:?}", c.problems);
    assert_eq!(c.waypoints, vec![full.clone(), plain.clone()]);
    assert_eq!(
        id_for(c.waypoints[0].guid.as_deref()),
        id_for(full.guid.as_deref())
    );
    assert_eq!(c.routes, vec![route.clone()]);
    assert_eq!(
        id_for(c.routes[0].points[0].guid.as_deref()),
        id_for(Some("not-a-uuid-guid"))
    );
    assert_eq!(c.tracks.len(), 1);
    assert_eq!(c.tracks[0].0, head);
    assert_eq!(
        c.tracks[0].1,
        vec![
            (0, ll(50.0, -4.0), Some(t(9))),
            (0, ll(50.001, -4.001), None),
            (1, ll(50.002, -4.002), Some(t(10))),
        ]
    );
}

#[test]
fn xsd_child_order() {
    let mut p = pt("Mark", 1.0, 2.0);
    p.time = Some(t(8));
    p.sym = Some("anchor".into());
    p.desc = Some("d".into());
    p.cmt = Some("c".into());
    p.guid = Some("3b8c9933-3a31-4954-9271-ab6232429487".into());
    let mut w = new_writer();
    w.waypoint(&p).unwrap();
    let s = text(w);
    let pos = |needle: &str| {
        s.find(needle)
            .unwrap_or_else(|| panic!("no {needle} in {s}"))
    };
    assert!(pos("<time>") < pos("<name>"));
    assert!(pos("<name>") < pos("<cmt>"));
    assert!(pos("<cmt>") < pos("<desc>"));
    assert!(pos("<desc>") < pos("<sym>"));
    assert!(pos("<sym>") < pos("<extensions>"));
    assert!(s.contains("<time>2026-12-21T08:30:05Z</time>"), "{s}");
    assert!(s.contains("lat=\"1.00000000\""), "{s}");
    assert!(s.contains("lon=\"2.00000000\""), "{s}");
}

#[test]
fn opencpn_prefix_literal() {
    let mut p = pt("Mark", 1.0, 2.0);
    p.guid = Some("abc".into());
    let mut w = new_writer();
    w.waypoint(&p).unwrap();
    let s = text(w);
    assert!(
        s.contains("xmlns:opencpn=\"http://www.opencpn.org\""),
        "{s}"
    );
    assert!(
        s.contains("xmlns=\"http://www.topografix.com/GPX/1/1\""),
        "{s}"
    );
    assert!(s.contains("version=\"1.1\""), "{s}");
    assert!(s.contains("creator=\"Dhruva test\""), "{s}");
    assert!(s.contains("<opencpn:guid>abc</opencpn:guid>"), "{s}");
}

#[test]
fn unicode_and_long_names_round_trip() {
    let name = "Côte d'Ørø 🚤";
    let long = "é".repeat(2500); // 5000 bytes
    let mut w = new_writer();
    w.waypoint(&pt(name, 1.0, 2.0)).unwrap();
    w.waypoint(&pt(&long, 3.0, 4.0)).unwrap();
    let (r, c) = read_back(&w.finish().unwrap());
    r.unwrap();
    assert_eq!(c.waypoints[0].name.as_deref(), Some(name));
    let got = c.waypoints[1].name.as_deref().unwrap();
    assert!(got.len() <= 4096);
    assert!(long.starts_with(got));
    assert_eq!(c.problems.len(), 1, "{:?}", c.problems);
}

#[test]
fn escapes_markup() {
    let nasty = "<&>\"' end";
    let mut p = pt(nasty, 1.0, 2.0);
    p.desc = Some("a & b < c".into());
    p.guid = Some("g<&>\"'".into());
    let mut w = new_writer();
    w.waypoint(&p).unwrap();
    w.begin_track(&GpxTrackHead {
        name: Some(nasty.into()),
        guid: None,
    })
    .unwrap();
    w.end_track().unwrap();
    let bytes = w.finish().unwrap();
    let s = String::from_utf8(bytes.clone()).unwrap();
    assert!(!s.contains("<&>"), "{s}");
    let (r, c) = read_back(&bytes);
    r.unwrap();
    assert_eq!(c.waypoints[0].name.as_deref(), Some(nasty));
    assert_eq!(c.waypoints[0].desc.as_deref(), Some("a & b < c"));
    assert_eq!(c.waypoints[0].guid.as_deref(), Some("g<&>\"'"));
    assert_eq!(c.tracks[0].0.name.as_deref(), Some(nasty));
}

#[test]
fn creator_is_escaped() {
    let w = GpxWriter::new(Vec::new(), "A \"b\" <c> & d").unwrap();
    let (r, _) = read_back(&w.finish().unwrap());
    r.unwrap();
}

#[test]
fn control_characters_are_dropped_not_fatal() {
    let mut p = pt("a\u{0001}b\u{FFFE}c\u{FFFF}d\u{000B}e", 1.0, 2.0);
    p.desc = Some("\u{0000}x".into());
    let mut w = new_writer();
    w.waypoint(&p).unwrap();
    let (r, c) = read_back(&w.finish().unwrap());
    r.unwrap();
    assert!(c.problems.is_empty(), "{:?}", c.problems);
    assert_eq!(c.waypoints[0].name.as_deref(), Some("abcde"));
    assert_eq!(c.waypoints[0].desc.as_deref(), Some("x"));
}

#[test]
fn tab_lf_cr_survive_as_valid_xml() {
    let mut w = new_writer();
    w.waypoint(&pt("a\tb", 1.0, 2.0)).unwrap();
    let (r, c) = read_back(&w.finish().unwrap());
    r.unwrap();
    assert_eq!(c.waypoints.len(), 1);
}

fn kind(e: io::Error) -> io::ErrorKind {
    e.kind()
}

#[test]
fn non_finite_and_out_of_range_positions_are_invalid_input() {
    for (lat, lon) in [
        (f64::NAN, 1.0),
        (1.0, f64::NAN),
        (f64::INFINITY, 1.0),
        (1.0, f64::NEG_INFINITY),
        (91.0, 0.0),
        (0.0, 181.0),
    ] {
        let mut w = new_writer();
        let e = w.waypoint(&pt("x", lat, lon)).unwrap_err();
        assert_eq!(kind(e), io::ErrorKind::InvalidInput, "{lat} {lon}");

        let r = GpxRoute {
            name: None,
            guid: None,
            points: vec![pt("ok", 1.0, 1.0), pt("bad", lat, lon)],
        };
        let e = w.route(&r).unwrap_err();
        assert_eq!(kind(e), io::ErrorKind::InvalidInput);

        w.begin_track(&GpxTrackHead {
            name: None,
            guid: None,
        })
        .unwrap();
        let e = w.track_point(0, ll(lat, lon), None).unwrap_err();
        assert_eq!(kind(e), io::ErrorKind::InvalidInput);
        w.end_track().unwrap();

        // The refused items left nothing behind: the file still reads.
        let (res, c) = read_back(&w.finish().unwrap());
        res.unwrap();
        assert!(c.waypoints.is_empty());
        assert!(c.routes.is_empty());
        assert!(c.tracks[0].1.is_empty());
    }
}

#[test]
fn longitude_is_written_as_given() {
    let mut w = new_writer();
    w.waypoint(&pt("w", 0.0, -179.99999999)).unwrap();
    w.waypoint(&pt("e", 0.0, 179.5)).unwrap();
    let s = text(w);
    assert!(s.contains("lon=\"-179.99999999\""), "{s}");
    assert!(s.contains("lon=\"179.50000000\""), "{s}");
}

#[test]
fn empty_track_and_empty_file_are_valid() {
    let mut w = new_writer();
    w.begin_track(&GpxTrackHead {
        name: Some("Empty".into()),
        guid: None,
    })
    .unwrap();
    w.end_track().unwrap();
    let bytes = w.finish().unwrap();
    let s = String::from_utf8(bytes.clone()).unwrap();
    assert!(s.contains("<trk>") && !s.contains("<trkseg>"), "{s}");
    let (r, c) = read_back(&bytes);
    r.unwrap();
    assert_eq!(c.tracks.len(), 1);
    assert!(c.tracks[0].1.is_empty());

    let (r, c) = read_back(&new_writer().finish().unwrap());
    r.unwrap();
    assert!(c.waypoints.is_empty() && c.routes.is_empty() && c.tracks.is_empty());
}

#[test]
fn time_is_omitted_when_none() {
    let mut w = new_writer();
    w.waypoint(&pt("x", 1.0, 2.0)).unwrap();
    w.begin_track(&GpxTrackHead {
        name: None,
        guid: None,
    })
    .unwrap();
    w.track_point(0, ll(1.0, 2.0), None).unwrap();
    w.end_track().unwrap();
    assert!(!text(w).contains("<time>"));
}

#[test]
fn out_of_order_is_an_error() {
    let head = GpxTrackHead {
        name: None,
        guid: None,
    };
    let route = GpxRoute {
        name: None,
        guid: None,
        points: vec![],
    };

    // waypoint after route
    let mut w = new_writer();
    w.route(&route).unwrap();
    assert!(w.waypoint(&pt("x", 1.0, 1.0)).is_err());
    // waypoint after track
    let mut w = new_writer();
    w.begin_track(&head).unwrap();
    w.end_track().unwrap();
    assert!(w.waypoint(&pt("x", 1.0, 1.0)).is_err());
    // route after track
    assert!(w.route(&route).is_err());
    // track_point outside a track
    let mut w = new_writer();
    assert!(w.track_point(0, ll(1.0, 1.0), None).is_err());
    // end_track outside a track
    assert!(w.end_track().is_err());
    // nested begin_track
    w.begin_track(&head).unwrap();
    assert!(w.begin_track(&head).is_err());
    // waypoint/route inside a track
    assert!(w.waypoint(&pt("x", 1.0, 1.0)).is_err());
    assert!(w.route(&route).is_err());
    // finish while a track is open
    assert!(w.finish().is_err());
    // track_point after end_track
    let mut w = new_writer();
    w.begin_track(&head).unwrap();
    w.end_track().unwrap();
    assert!(w.track_point(0, ll(1.0, 1.0), None).is_err());
    // a track after a track is fine
    w.begin_track(&head).unwrap();
}

#[test]
fn errors_say_what_went_wrong_in_plain_english() {
    let mut w = new_writer();
    let e = w.track_point(0, ll(1.0, 1.0), None).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
    assert!(e.to_string().contains("begin_track"), "{e}");
}

#[test]
fn a_long_track_streams_in_order() {
    // 50,000 points through a counting writer that never holds the file.
    struct Count(usize);
    impl io::Write for Count {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0 += b.len();
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut w = GpxWriter::new(Count(0), "t").unwrap();
    w.begin_track(&GpxTrackHead {
        name: None,
        guid: None,
    })
    .unwrap();
    for i in 0..50_000u32 {
        w.track_point(i / 10_000, ll(1.0, 2.0), Some(t(1))).unwrap();
    }
    w.end_track().unwrap();
    let c = w.finish().unwrap();
    assert!(c.0 > 50_000 * 40);
}

#[test]
fn write_errors_come_back() {
    struct Fail;
    impl io::Write for Fail {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("disk full"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    assert!(GpxWriter::new(Fail, "t").is_err());
}
