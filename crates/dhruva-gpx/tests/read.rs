// SPDX-License-Identifier: GPL-3.0-or-later
use chrono::{TimeZone, Utc};
use dhruva_gpx::*;
use std::io::{BufRead, Cursor, Read};
use std::path::PathBuf;
use uuid::Uuid;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn bytes(name: &str) -> Vec<u8> {
    std::fs::read(fixture(name)).unwrap()
}

fn read_str(s: &str) -> (Result<ReadSummary, GpxFileError>, Collect) {
    let mut c = Collect::default();
    let r = read(
        Cursor::new(s.as_bytes().to_vec()),
        &Limits::default(),
        &mut c,
    );
    (r, c)
}

fn read_fixture(name: &str) -> (Result<ReadSummary, GpxFileError>, Collect) {
    let mut c = Collect::default();
    let r = read(Cursor::new(bytes(name)), &Limits::default(), &mut c);
    (r, c)
}

fn problems(c: &Collect) -> Vec<&str> {
    c.problems.iter().map(|p| p.text.as_str()).collect()
}

fn gpx(body: &str) -> String {
    format!("<gpx version=\"1.1\">{body}</gpx>")
}

#[test]
fn opencpn_fixture_reads() {
    let (r, c) = read_fixture("opencpn.gpx");
    assert_eq!(r.unwrap().truncated, None);
    assert!(c.problems.is_empty(), "{:?}", problems(&c));
    assert_eq!(c.waypoints.len(), 3);
    let a = &c.waypoints[0];
    assert_eq!(a.name.as_deref(), Some("Test Anchorage"));
    assert_eq!(a.pos.lat, 35.1);
    assert_eq!(a.pos.lon, -40.2);
    assert_eq!(a.sym.as_deref(), Some("anchorage"));
    assert_eq!(a.desc.as_deref(), Some("Quiet in westerlies"));
    assert_eq!(a.cmt.as_deref(), Some("Sand, 6 m"));
    assert_eq!(
        a.guid.as_deref(),
        Some("3f2b8c1e-6d4a-4f0e-9b7a-1c2d3e4f5a6b")
    );
    assert_eq!(
        a.time,
        Some(Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap())
    );
    assert_eq!(c.waypoints[1].name.as_deref(), Some("R & D buoy"));
    assert_eq!(c.waypoints[1].guid.as_deref(), Some("buoy-one"));
    assert_eq!(c.waypoints[2].name, None);

    assert_eq!(c.routes.len(), 1);
    let route = &c.routes[0];
    assert_eq!(route.name.as_deref(), Some("Bay run"));
    assert_eq!(
        route.guid.as_deref(),
        Some("aaaaaaaa-1111-4222-8333-444444444444")
    );
    assert_eq!(route.points.len(), 3);
    assert_eq!(route.points[2].name.as_deref(), Some("003"));

    assert_eq!(c.tracks.len(), 1);
    let (head, pts) = &c.tracks[0];
    assert_eq!(head.name.as_deref(), Some("Trial run"));
    assert_eq!(
        head.guid.as_deref(),
        Some("bbbbbbbb-1111-4222-8333-444444444444")
    );
    let segs: Vec<u32> = pts.iter().map(|p| p.0).collect();
    assert_eq!(segs, vec![0, 0, 0, 1, 1]);
    assert_eq!(pts[3].1.lat, 35.1);
    assert_eq!(
        pts[3].2,
        Some(Utc.with_ymd_and_hms(2026, 1, 2, 4, 0, 0).unwrap())
    );
}

#[test]
fn basecamp_fixture_reads() {
    let (r, c) = read_fixture("basecamp.gpx");
    assert_eq!(r.unwrap().truncated, None);
    assert!(c.problems.is_empty(), "{:?}", problems(&c));
    // The metadata name is not a mark, route or track name.
    assert_eq!(c.waypoints.len(), 1);
    assert_eq!(c.waypoints[0].name.as_deref(), Some("Fuel dock"));
    assert_eq!(c.waypoints[0].sym.as_deref(), Some("Flag, Blue"));
    assert!(c.waypoints[0].time.is_some());
    assert_eq!(c.routes[0].name.as_deref(), Some("Day hop"));
    assert_eq!(c.routes[0].points.len(), 2);
    let (head, pts) = &c.tracks[0];
    assert_eq!(head.name.as_deref(), Some("Morning"));
    assert_eq!(pts.len(), 2);
    // +01:00 is converted to UTC.
    assert_eq!(
        pts[0].2,
        Some(Utc.with_ymd_and_hms(2026, 2, 3, 10, 0, 0).unwrap())
    );
}

#[test]
fn osm_trace_fixture_reads() {
    let (r, c) = read_fixture("osm_trace.gpx");
    assert_eq!(r.unwrap().truncated, None);
    assert!(c.problems.is_empty());
    assert_eq!(c.tracks.len(), 1);
    assert_eq!(c.tracks[0].0.name, None);
    assert_eq!(c.tracks[0].1.len(), 4);
    assert!(c.waypoints.is_empty() && c.routes.is_empty());
}

#[test]
fn gpx10_fixture_reads() {
    let (r, c) = read_fixture("gpx10.gpx");
    assert_eq!(r.unwrap().truncated, None);
    assert!(c.problems.is_empty(), "{:?}", problems(&c));
    assert_eq!(c.waypoints.len(), 1);
    assert_eq!(c.waypoints[0].name.as_deref(), Some("Equator mark"));
    assert_eq!(c.waypoints[0].cmt.as_deref(), Some("Comment text"));
    // Extension element in place, not inside <extensions>.
    assert_eq!(
        c.waypoints[0].guid.as_deref(),
        Some("11111111-2222-4333-8444-555555555555")
    );
    assert_eq!(c.routes[0].name.as_deref(), Some("Old route"));
    assert_eq!(c.routes[0].points.len(), 2);
    assert_eq!(c.tracks[0].0.name.as_deref(), Some("Old track"));
    assert_eq!(c.tracks[0].1.len(), 2);
}

#[test]
fn no_namespace_fixture_reads() {
    let (r, c) = read_fixture("no_namespace.gpx");
    assert_eq!(r.unwrap().truncated, None);
    assert_eq!(c.waypoints.len(), 1);
    assert_eq!(c.waypoints[0].guid.as_deref(), Some("plain-1"));
    assert_eq!(c.routes[0].points.len(), 2);
    assert_eq!(c.routes[0].points[0].name, None);
}

#[test]
fn opencpn_extensions_match_by_namespace_uri_with_any_prefix() {
    let s = r#"<gpx version="1.1" xmlns:oc="http://www.opencpn.org"><wpt lat="1" lon="1"><extensions><oc:guid>by-uri</oc:guid></extensions></wpt></gpx>"#;
    let (r, c) = read_str(s);
    r.unwrap();
    assert_eq!(c.waypoints[0].guid.as_deref(), Some("by-uri"));
    // A guid in some other namespace is not OpenCPN's.
    let s = r#"<gpx version="1.1"><wpt lat="1" lon="1"><extensions><other:guid xmlns:other="http://example.invalid/x">no</other:guid></extensions></wpt></gpx>"#;
    let (r, c) = read_str(s);
    r.unwrap();
    assert_eq!(c.waypoints[0].guid, None);
}

#[test]
fn billion_laughs_refused_small_memory() {
    let (r, c) = read_fixture("billion_laughs.gpx");
    assert_eq!(r.unwrap_err(), GpxFileError::Doctype);
    assert!(c.waypoints.is_empty());
}

#[test]
fn xxe_refused() {
    let (r, c) = read_fixture("xxe.gpx");
    assert_eq!(r.unwrap_err(), GpxFileError::Doctype);
    assert!(c.waypoints.is_empty());
}

#[test]
fn doctype_message_is_plain() {
    assert_eq!(
        GpxFileError::Doctype.to_string(),
        "GPX files never need a DTD"
    );
}

#[test]
fn only_predefined_and_numeric_entities_are_expanded() {
    let (r, c) = read_str(&gpx(
        r#"<wpt lat="1" lon="1"><name>a&lt;b&gt;c&amp;d&quot;e&apos;f&#65;&#x42;</name></wpt>"#,
    ));
    r.unwrap();
    assert_eq!(c.waypoints[0].name.as_deref(), Some("a<b>c&d\"e'fAB"));
}

#[test]
fn unknown_entity_is_malformed_not_a_panic() {
    let (r, _) = read_str(&gpx(r#"<wpt lat="1" lon="1"><name>&nope;</name></wpt>"#));
    assert!(matches!(r, Err(GpxFileError::Malformed(_))), "{r:?}");
    let (r, _) = read_str(&gpx(
        r#"<wpt lat="1" lon="1"><name>&#xFFFFFFFF;</name></wpt>"#,
    ));
    assert!(matches!(r, Err(GpxFileError::Malformed(_))), "{r:?}");
    let (r, _) = read_str(&gpx(r#"<wpt lat="1&nope;" lon="1"></wpt>"#));
    assert!(matches!(r, Err(GpxFileError::Malformed(_))), "{r:?}");
}

#[test]
fn truncated_fixture_offers_complete_items() {
    let (r, c) = read_fixture("truncated.gpx");
    assert_eq!(
        r.unwrap().truncated.as_deref(),
        Some("file ends early after track 2")
    );
    assert_eq!(c.waypoints.len(), 1);
    assert_eq!(c.routes.len(), 1);
    assert_eq!(c.tracks.len(), 2);
}

#[test]
fn truncated_inside_a_track_says_so() {
    let (r, c) = read_str(
        r#"<gpx version="1.1"><trk><name>Long</name><trkseg><trkpt lat="1" lon="1"/><trkpt lat="1.1" lon="1.1"/><trkpt lat="1.2" lo"#,
    );
    assert_eq!(
        r.unwrap().truncated.as_deref(),
        Some("file ends early in track 1")
    );
    assert_eq!(c.tracks[0].1.len(), 2);
}

#[test]
fn damaged_before_any_item_is_malformed() {
    let (r, _) = read_str(r#"<gpx version="1.1"><wpt lat="1" lon="1"><na"#);
    assert!(matches!(r, Err(GpxFileError::Malformed(_))), "{r:?}");
    let (r, _) = read_str(r#"<gpx version="1.1"></wpx>"#);
    assert!(matches!(r, Err(GpxFileError::Malformed(_))), "{r:?}");
}

#[test]
fn bad_points_fixture_skips_and_lists() {
    let (r, c) = read_fixture("bad_points.gpx");
    assert_eq!(r.unwrap().truncated, None);
    let p = problems(&c);
    assert_eq!(c.waypoints.len(), 1);
    assert_eq!(c.waypoints[0].name.as_deref(), Some("Good mark"));
    // A bad time is dropped and the point kept.
    assert_eq!(c.waypoints[0].time, None);
    assert!(
        p.contains(&"mark 1 \"No latitude\": latitude is missing"),
        "{p:?}"
    );
    assert!(
        p.contains(&"mark 2 \"Words\": latitude \"abc\" is not a number"),
        "{p:?}"
    );
    assert!(
        p.contains(&"mark 3 \"Not a number\": latitude is not a number"),
        "{p:?}"
    );
    assert!(
        p.contains(&"mark 4 \"Too far north\": latitude 91 out of range"),
        "{p:?}"
    );
    assert!(
        p.contains(&"mark 5 \"Good mark\": time \"yesterday\" not understood, dropped"),
        "{p:?}"
    );
    assert!(
        p.contains(&"route 3 \"Bay run\", point 12: longitude 200 out of range"),
        "{p:?}"
    );
    assert_eq!(c.routes.len(), 3);
    assert_eq!(c.routes[2].points.len(), 11);
    assert!(
        p.contains(&"track 1 \"T1\", point 1: time \"not a time\" not understood, dropped"),
        "{p:?}"
    );
    assert!(
        p.contains(&"track 1 \"T1\", point 3: longitude is missing"),
        "{p:?}"
    );
    let (_, pts) = &c.tracks[0];
    assert_eq!(pts.len(), 2);
    assert_eq!(pts[0].2, None);
    assert!(pts[1].2.is_some());
}

#[test]
fn lon_180_is_minus_180() {
    let (r, c) = read_str(&gpx(
        r#"<wpt lat="1" lon="180"/><wpt lat="1" lon="-180"/><wpt lat="1" lon="180.5"/>"#,
    ));
    r.unwrap();
    assert_eq!(c.waypoints.len(), 2);
    assert_eq!(c.waypoints[0].pos.lon, -180.0);
    assert_eq!(c.waypoints[1].pos.lon, -180.0);
    assert_eq!(c.problems.len(), 1);
}

#[test]
fn bom_crlf_reads() {
    let (r, c) = read_fixture("bom_crlf.gpx");
    assert_eq!(r.unwrap().truncated, None);
    assert_eq!(c.waypoints.len(), 1);
    assert_eq!(c.waypoints[0].name.as_deref(), Some("Plain mark"));
    assert_eq!(c.routes[0].name.as_deref(), Some("Plain route"));
}

#[test]
fn utf16_is_a_clear_error() {
    let (r, c) = read_fixture("utf16.gpx");
    assert_eq!(r.unwrap_err(), GpxFileError::Utf16);
    assert!(c.waypoints.is_empty());
    // Big-endian BOM and BOM-less UTF-16 too.
    let mut c = Collect::default();
    let r = read(
        Cursor::new(vec![0xFE, 0xFF, 0, b'<', 0, b'g']),
        &Limits::default(),
        &mut c,
    );
    assert_eq!(r.unwrap_err(), GpxFileError::Utf16);
    let r = read(
        Cursor::new(vec![b'<', 0, b'g', 0, b'p', 0]),
        &Limits::default(),
        &mut c,
    );
    assert_eq!(r.unwrap_err(), GpxFileError::Utf16);
}

#[test]
fn not_gpx_and_not_xml() {
    let (r, _) = read_str("<html><body/></html>");
    assert_eq!(r.unwrap_err(), GpxFileError::NotGpx);
    let (r, _) = read_str("hello there");
    assert!(matches!(r, Err(GpxFileError::NotXml(_))), "{r:?}");
    let (r, _) = read_str("");
    assert!(matches!(r, Err(GpxFileError::NotXml(_))), "{r:?}");
    let mut c = Collect::default();
    let r = read(
        Cursor::new(vec![0u8, 159, 146, 150, 255, 60, 0]),
        &Limits::default(),
        &mut c,
    );
    assert!(matches!(r, Err(GpxFileError::NotXml(_))), "{r:?}");
}

#[test]
fn empty_gpx_is_fine() {
    let (r, c) = read_str(&gpx(""));
    assert_eq!(r.unwrap().truncated, None);
    assert!(c.waypoints.is_empty() && c.routes.is_empty() && c.tracks.is_empty());
}

#[test]
fn limits_fail_fast() {
    let marks: String = (0..5)
        .map(|i| format!("<wpt lat=\"1\" lon=\"{i}\"/>"))
        .collect();
    let limits = Limits {
        marks: 3,
        ..Limits::default()
    };
    let mut c = Collect::default();
    let r = read(Cursor::new(gpx(&marks).into_bytes()), &limits, &mut c);
    assert!(matches!(r, Err(GpxFileError::TooLarge(_))), "{r:?}");
    // It stops at the 4th mark: the 5th is never read.
    assert!(c.waypoints.len() <= 3, "{}", c.waypoints.len());

    let routes = "<rte/><rte/><rte/>";
    let limits = Limits {
        routes: 2,
        ..Limits::default()
    };
    let r = read(
        Cursor::new(gpx(routes).into_bytes()),
        &limits,
        &mut Collect::default(),
    );
    assert!(matches!(r, Err(GpxFileError::TooLarge(_))));

    let pts = "<rte><rtept lat=\"1\" lon=\"1\"/><rtept lat=\"1\" lon=\"1\"/><rtept lat=\"1\" lon=\"1\"/></rte>";
    let limits = Limits {
        route_points: 2,
        ..Limits::default()
    };
    let r = read(
        Cursor::new(gpx(pts).into_bytes()),
        &limits,
        &mut Collect::default(),
    );
    assert!(matches!(r, Err(GpxFileError::TooLarge(_))));

    let tp = "<trk><trkseg><trkpt lat=\"1\" lon=\"1\"/><trkpt lat=\"1\" lon=\"1\"/><trkpt lat=\"1\" lon=\"1\"/></trkseg></trk>";
    let limits = Limits {
        track_points: 2,
        ..Limits::default()
    };
    let mut c = Collect::default();
    let r = read(Cursor::new(gpx(tp).into_bytes()), &limits, &mut c);
    assert!(matches!(r, Err(GpxFileError::TooLarge(_))));
    assert_eq!(c.tracks[0].1.len(), 2);

    let limits = Limits {
        file_bytes: 20,
        ..Limits::default()
    };
    let r = read(
        Cursor::new(gpx(&marks).into_bytes()),
        &limits,
        &mut Collect::default(),
    );
    assert!(matches!(r, Err(GpxFileError::TooLarge(_))));
}

#[test]
fn read_file_checks_size_before_reading() {
    let limits = Limits {
        file_bytes: 10,
        ..Limits::default()
    };
    let mut c = Collect::default();
    let r = read_file(&fixture("opencpn.gpx"), &limits, &mut c);
    assert!(matches!(r, Err(GpxFileError::TooLarge(_))), "{r:?}");
    let r = read_file(&fixture("opencpn.gpx"), &Limits::default(), &mut c);
    r.unwrap();
    assert_eq!(c.waypoints.len(), 3);
    let r = read_file(&fixture("no-such-file.gpx"), &Limits::default(), &mut c);
    assert!(matches!(r, Err(GpxFileError::Io(_))), "{r:?}");
}

#[test]
fn depth_over_limit_is_malformed() {
    let deep = |n: usize| {
        let mut s = String::from("<gpx version=\"1.1\"><wpt lat=\"1\" lon=\"1\"><extensions>");
        for _ in 0..n {
            s.push_str("<x>");
        }
        for _ in 0..n {
            s.push_str("</x>");
        }
        s.push_str("</extensions></wpt></gpx>");
        s
    };
    // gpx, wpt and extensions are 3 deep; 61 more makes 64.
    let (r, c) = read_str(&deep(61));
    r.unwrap();
    assert_eq!(c.waypoints.len(), 1);
    let (r, _) = read_str(&deep(62));
    assert!(matches!(r, Err(GpxFileError::Malformed(_))), "{r:?}");
    // Absurdly deep: no stack overflow, no unbounded memory.
    let (r, _) = read_str(&deep(100_000));
    assert!(matches!(r, Err(GpxFileError::Malformed(_))), "{r:?}");
}

#[test]
fn long_text_is_cut_on_a_char_boundary_with_a_problem() {
    // 'é' is 2 bytes; 3000 of them is 6000 bytes, cut to 4096 (2048 chars).
    let name = "é".repeat(3000);
    let (r, c) = read_str(&gpx(&format!(
        r#"<wpt lat="1" lon="1"><name>{name}</name></wpt>"#
    )));
    r.unwrap();
    let got = c.waypoints[0].name.as_deref().unwrap();
    assert_eq!(got.len(), 4096);
    assert!(got.chars().all(|ch| ch == 'é'));
    assert_eq!(c.problems.len(), 1);
    assert_eq!(
        c.problems[0].text,
        "mark 1: name is longer than 4096 bytes, cut"
    );
    // An odd cut: 3-byte chars cannot end exactly on 4096 (4096 = 3*1365 + 1).
    let name = "€".repeat(2000);
    let (r, c) = read_str(&gpx(&format!(
        r#"<wpt lat="1" lon="1"><desc>{name}</desc></wpt>"#
    )));
    r.unwrap();
    assert_eq!(c.waypoints[0].desc.as_deref().unwrap().len(), 4095);
}

/// A reader that never ends: `<gpx><wpt><name>aaaa…` with no `<`.
struct Endless {
    head: Vec<u8>,
    pos: usize,
    chunk: Vec<u8>,
    served: std::rc::Rc<std::cell::Cell<u64>>,
}

impl Read for Endless {
    fn read(&mut self, _b: &mut [u8]) -> std::io::Result<usize> {
        unimplemented!("only BufRead is used")
    }
}

impl BufRead for Endless {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.pos < self.head.len() {
            Ok(&self.head[self.pos..])
        } else {
            Ok(&self.chunk)
        }
    }
    fn consume(&mut self, n: usize) {
        if self.pos < self.head.len() {
            self.pos += n;
        }
        self.served.set(self.served.get() + n as u64);
    }
}

#[test]
fn endless_text_node_stops_with_bounded_memory() {
    let served = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut r = Endless {
        head: br#"<gpx version="1.1"><wpt lat="1" lon="1"><name>"#.to_vec(),
        pos: 0,
        chunk: vec![b'a'; 8192],
        served: served.clone(),
    };
    let mut c = Collect::default();
    let res = read(&mut r, &Limits::default(), &mut c);
    assert!(
        matches!(
            res,
            Err(GpxFileError::Malformed(_)) | Err(GpxFileError::TooLarge(_))
        ),
        "{res:?}"
    );
    // The reader gave up after a small, fixed amount (well under 4 MiB),
    // not after the 1 GiB file limit.
    assert!(served.get() < 4 << 20, "read {} bytes", served.get());
}

fn endless_stops(head: &[u8], chunk: Vec<u8>) -> (Result<ReadSummary, GpxFileError>, u64) {
    let served = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut r = Endless {
        head: head.to_vec(),
        pos: 0,
        chunk,
        served: served.clone(),
    };
    let res = read(&mut r, &Limits::default(), &mut Collect::default());
    (res, served.get())
}

/// 8 KiB of `a`, with `sep` after every 64 bytes.
fn filler(sep: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    while v.len() < 8192 {
        v.extend_from_slice(&[b'a'; 64]);
        v.extend_from_slice(sep);
    }
    v
}

#[test]
fn endless_attribute_and_comment_stop_too() {
    for head in [
        &br#"<gpx version="1.1"><wpt lat="1" lon="1" x=""#[..],
        &br#"<gpx version="1.1"><!-- "#[..],
        &br#"<gpx version="1.1"><![CDATA["#[..],
    ] {
        let (res, served) = endless_stops(head, vec![b'a'; 8192]);
        assert!(res.is_err(), "{res:?}");
        assert!(served < 4 << 20);
    }
}

/// The bound is per event, not per run without markup: `<` and `>` are
/// legal inside text, attribute values, comments, PIs, CDATA and a DTD.
#[test]
fn endless_events_with_angle_brackets_stop_too() {
    let cases: [(&str, &[u8], &[u8]); 7] = [
        (
            "text",
            br#"<gpx version="1.1"><wpt lat="1" lon="1"><name>"#,
            b">",
        ),
        (
            "attribute",
            br#"<gpx version="1.1"><wpt lat="1" lon="1" x=""#,
            b">",
        ),
        ("comment", br#"<gpx version="1.1"><!-- "#, b">"),
        ("pi", br#"<gpx version="1.1"><?pi "#, b">"),
        ("cdata gt", br#"<gpx version="1.1"><name><![CDATA["#, b">"),
        (
            "cdata lt gt",
            br#"<gpx version="1.1"><name><![CDATA["#,
            b"<>",
        ),
        ("doctype", br#"<?xml version="1.0"?><!DOCTYPE gpx [ "#, b">"),
    ];
    for (what, head, sep) in cases {
        let (res, served) = endless_stops(head, filler(sep));
        assert!(
            matches!(
                res,
                Err(GpxFileError::TooLarge(_)) | Err(GpxFileError::Doctype)
            ),
            "{what}: {res:?}"
        );
        assert!(served < 4 << 20, "{what}: read {served} bytes");
    }
}

#[test]
fn guid_rules() {
    let u = "3f2b8c1e-6d4a-4f0e-9b7a-1c2d3e4f5a6b";
    assert_eq!(id_for(Some(u)), Uuid::parse_str(u).unwrap());
    // Braces and upper case still parse as the same UUID.
    assert_eq!(id_for(Some(&u.to_uppercase())), Uuid::parse_str(u).unwrap());
    let a = id_for(Some("abc"));
    assert_eq!(a, id_for(Some("abc")));
    assert_ne!(a, id_for(Some("abd")));
    assert_eq!(a.get_version_num(), 5);
    assert_eq!(a, Uuid::new_v5(&DHRUVA_GPX_NAMESPACE, b"abc"));
    assert_ne!(id_for(None), id_for(None));
    assert_eq!(id_for(None).get_version_num(), 4);
    assert_eq!(
        DHRUVA_GPX_NAMESPACE.to_string(),
        "3b8c9933-3a31-4954-9271-ab6232429486"
    );
}

struct StopAtFirst;
impl GpxSink for StopAtFirst {
    fn waypoint(&mut self, _: usize, _: GpxPoint) -> Result<(), SinkStop> {
        Err(SinkStop("disk full".into()))
    }
    fn route(&mut self, _: usize, _: GpxRoute) -> Result<(), SinkStop> {
        Ok(())
    }
    fn track_start(&mut self, _: usize, _: GpxTrackHead) -> Result<(), SinkStop> {
        Ok(())
    }
    fn track_point(
        &mut self,
        _: u32,
        _: dhruva_core::LatLon,
        _: Option<chrono::DateTime<Utc>>,
    ) -> Result<(), SinkStop> {
        Ok(())
    }
    fn track_end(&mut self) -> Result<(), SinkStop> {
        Ok(())
    }
    fn problem(&mut self, _: Problem) {}
}

#[test]
fn sink_can_stop_the_read() {
    let r = read(
        Cursor::new(bytes("opencpn.gpx")),
        &Limits::default(),
        &mut StopAtFirst,
    );
    assert_eq!(r.unwrap_err(), GpxFileError::Stopped("disk full".into()));
}

#[test]
fn item_indexes_count_from_zero_per_kind() {
    #[derive(Default)]
    struct Idx(Vec<String>);
    impl GpxSink for Idx {
        fn waypoint(&mut self, i: usize, _: GpxPoint) -> Result<(), SinkStop> {
            self.0.push(format!("w{i}"));
            Ok(())
        }
        fn route(&mut self, i: usize, _: GpxRoute) -> Result<(), SinkStop> {
            self.0.push(format!("r{i}"));
            Ok(())
        }
        fn track_start(&mut self, i: usize, _: GpxTrackHead) -> Result<(), SinkStop> {
            self.0.push(format!("t{i}"));
            Ok(())
        }
        fn track_point(
            &mut self,
            _: u32,
            _: dhruva_core::LatLon,
            _: Option<chrono::DateTime<Utc>>,
        ) -> Result<(), SinkStop> {
            Ok(())
        }
        fn track_end(&mut self) -> Result<(), SinkStop> {
            self.0.push("end".into());
            Ok(())
        }
        fn problem(&mut self, _: Problem) {}
    }
    let mut s = Idx::default();
    read(
        Cursor::new(bytes("truncated.gpx")),
        &Limits::default(),
        &mut s,
    )
    .unwrap();
    assert_eq!(s.0, vec!["w0", "r0", "t0", "end", "t1", "end"]);
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

#[test]
fn fuzz_random_bytes_never_panics() {
    let mut rng = Lcg(0x5eed_1234);
    let limits = Limits::default();
    for _ in 0..10_000 {
        let len = (rng.next() % 4097) as usize;
        let buf: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        let _ = read(Cursor::new(buf), &limits, &mut Collect::default());
    }
    // XML-ish soup: random picks from tokens, so the parser gets further.
    let toks: [&str; 24] = [
        "<gpx>",
        "</gpx>",
        "<wpt lat=\"1\" lon=\"2\">",
        "</wpt>",
        "<rte>",
        "</rte>",
        "<rtept lat=\"3\" lon=\"4\"/>",
        "<trk>",
        "</trk>",
        "<trkseg>",
        "</trkseg>",
        "<trkpt lat=\"5\" lon=\"6\">",
        "</trkpt>",
        "<name>",
        "</name>",
        "<time>",
        "</time>",
        "&amp;",
        "&bad;",
        "<![CDATA[x]]>",
        "<!-- c -->",
        "<opencpn:guid>",
        "</opencpn:guid>",
        "text",
    ];
    for _ in 0..5_000 {
        let n = (rng.next() % 40) as usize;
        let mut s = String::from("<gpx version=\"1.1\">");
        for _ in 0..n {
            s.push_str(toks[(rng.next() % toks.len() as u64) as usize]);
        }
        let _ = read(
            Cursor::new(s.into_bytes()),
            &limits,
            &mut Collect::default(),
        );
    }
    // Every prefix cut of a real file.
    let full = bytes("opencpn.gpx");
    for cut in 0..=full.len() {
        let mut c = Collect::default();
        let _ = read(Cursor::new(full[..cut].to_vec()), &limits, &mut c);
    }
    // Every single-byte corruption of it.
    for i in 0..full.len() {
        let mut b = full.clone();
        b[i] = rng.next() as u8;
        let _ = read(Cursor::new(b), &limits, &mut Collect::default());
    }
}

#[test]
fn malformed_attribute_after_items_is_a_cut_file() {
    let s = r#"<gpx version="1.1"><wpt lat="1" lon="1"/><wpt lat=1 lon=2/></gpx>"#;
    let (r, c) = read_str(s);
    assert_eq!(
        r.unwrap().truncated.as_deref(),
        Some("file ends early after mark 1")
    );
    assert_eq!(c.waypoints.len(), 1);
    // The same bad attribute before any item fails the file.
    let (r, _) = read_str(r#"<gpx version="1.1"><wpt lat=1 lon=2/></gpx>"#);
    assert!(matches!(r, Err(GpxFileError::Malformed(_))), "{r:?}");
}

#[test]
fn long_element_name_after_items_is_a_cut_file() {
    let long = "n".repeat(300);
    let s = format!(r#"<gpx version="1.1"><wpt lat="1" lon="1"/><{long}/></gpx>"#);
    let (r, c) = read_str(&s);
    assert!(r.unwrap().truncated.is_some());
    assert_eq!(c.waypoints.len(), 1);
    let s = format!(r#"<gpx version="1.1"><{long}/></gpx>"#);
    let (r, _) = read_str(&s);
    assert!(matches!(r, Err(GpxFileError::Malformed(_))), "{r:?}");
}

#[test]
fn problem_cap_says_how_many_were_left_out() {
    let marks: String = (0..1005).map(|_| "<wpt lon=\"1\"/>").collect();
    let (r, c) = read_str(&gpx(&marks));
    r.unwrap();
    assert_eq!(c.problems.len(), 1001);
    assert_eq!(c.problems[1000].text, "5 more problems not listed");
}

#[test]
fn late_track_name_is_reported_not_dropped_silently() {
    let s = gpx(r#"<trk><trkseg><trkpt lat="1" lon="1"/></trkseg><name>Late</name></trk>"#);
    let (r, c) = read_str(&s);
    r.unwrap();
    assert_eq!(c.tracks[0].0.name, None);
    assert_eq!(
        problems(&c),
        vec!["track 1: name comes after the first point and is ignored"]
    );
}

#[test]
fn hostile_route_keeps_at_most_4_mib_of_text() {
    // 10,000 route points with 4 KiB in every text field: the reader keeps
    // names and ids only, and only up to a budget per route.
    let big = "x".repeat(4096);
    let mut body = String::from("<rte><name>R</name>");
    for i in 0..10_000 {
        body.push_str(&format!(
            "<rtept lat=\"1\" lon=\"{}\"><name>{big}</name><desc>{big}</desc><cmt>{big}</cmt><sym>{big}</sym></rtept>",
            (i % 100) as f64 * 0.01
        ));
    }
    body.push_str("</rte>");
    let (r, c) = read_str(&gpx(&body));
    r.unwrap();
    assert_eq!(c.routes.len(), 1);
    let pts = &c.routes[0].points;
    assert_eq!(pts.len(), 10_000, "the points are still read");
    let text: usize = pts
        .iter()
        .map(|p| {
            [&p.name, &p.guid, &p.sym, &p.desc, &p.cmt]
                .iter()
                .map(|f| f.as_ref().map_or(0, |s| s.len()))
                .sum::<usize>()
        })
        .sum();
    assert!(text <= 4 << 20, "{text} bytes of text kept");
    assert!(
        pts.iter()
            .all(|p| p.sym.is_none() && p.desc.is_none() && p.cmt.is_none())
    );
    let notes: Vec<_> = problems(&c)
        .into_iter()
        .filter(|p| p.contains("names"))
        .collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
}
