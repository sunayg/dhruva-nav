// SPDX-License-Identifier: GPL-3.0-or-later

//! Golden draw lists: the encoded draw lists of S-57 sample cells at zooms
//! 8, 12 and 16, kept in `tests/golden/`. They were written before the CM93
//! changes and must not change with them: S-57-only drawing is unchanged.
//! `DHRUVA_WRITE_GOLDEN=1` writes them; do that only for a deliberate change.
//! Rewritten for #87: area fills now reach 64 units past the tile (ruling
//! R47).

#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use dhruva_core::{Bounds, LatLon, TileId, lonlat_to_world_px};
use dhruva_s52::{
    DisplayCategory, LOGICAL_PX_PER_MM, Library, S52Settings, VectorRequest, build_draw_list,
};
use dhruva_s57::{Feature, Geometry, PreparedCell, Prim, S57Cell, open_prepared};
use s57_writer::{BUOY, CellSpec, write_cell};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn ll(lat: f64, lon: f64) -> LatLon {
    LatLon { lat, lon }
}

fn tile_at(p: LatLon, z: u8) -> TileId {
    let (x, y) = lonlat_to_world_px(p, z);
    TileId {
        z,
        x: (x / 256.0).floor() as u32,
        y: (y / 256.0).floor() as u32,
    }
}

fn feature(class: &str, geometry: Geometry, attrs: &[(&str, &str)]) -> Feature {
    let (prim, points): (Prim, Vec<LatLon>) = match &geometry {
        Geometry::Point(p) => (Prim::Point, vec![*p]),
        Geometry::Soundings(s) => (Prim::Point, s.iter().map(|(p, _)| *p).collect()),
        Geometry::Line(l) => (Prim::Line, l.concat()),
        Geometry::Area(a) => (Prim::Area, a.concat()),
    };
    let mut b = Bounds {
        south: f64::MAX,
        west: f64::MAX,
        north: f64::MIN,
        east: f64::MIN,
    };
    for p in &points {
        b.south = b.south.min(p.lat);
        b.north = b.north.max(p.lat);
        b.west = b.west.min(p.lon);
        b.east = b.east.max(p.lon);
    }
    Feature {
        class: class.to_string(),
        prim,
        attrs: attrs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<BTreeMap<_, _>>(),
        bounds: b,
        geometry,
        scamin: None,
        strokes: None,
        area: None,
    }
}

/// A hand-built cell: a land area with a name, a built-up area, a sea
/// area, a tower and a few lights (all-round and sector).
fn hand_cell() -> PreparedCell {
    let c = ll(40.07, -73.95);
    let sq = |lat: f64, lon: f64, h: f64| {
        vec![
            ll(lat - h, lon - h),
            ll(lat + h, lon - h),
            ll(lat + h, lon + h),
            ll(lat - h, lon + h),
            ll(lat - h, lon - h),
        ]
    };
    let area = |class: &str, ring: Vec<LatLon>, attrs: &[(&str, &str)]| {
        feature(class, Geometry::Area(vec![ring]), attrs)
    };
    let features = vec![
        area(
            "LNDARE",
            sq(40.07, -73.95, 0.02),
            &[("OBJNAM", "Hand Land")],
        ),
        area(
            "BUAARE",
            sq(40.07, -73.97, 0.005),
            &[("OBJNAM", "Hand Town")],
        ),
        area("SEAARE", sq(40.07, -73.93, 0.01), &[("OBJNAM", "Hand Sea")]),
        feature(
            "LNDMRK",
            Geometry::Point(ll(40.075, -73.955)),
            &[("CATLMK", "17"), ("OBJNAM", "Tower")],
        ),
        area(
            "LNDRGN",
            sq(40.075, -73.935, 0.003),
            &[("OBJNAM", "Hand Point")],
        ),
        feature(
            "LIGHTS",
            Geometry::Point(c),
            &[
                ("COLOUR", "3"),
                ("VALNMR", "20"),
                ("LITCHR", "2"),
                ("SIGPER", "4"),
            ],
        ),
        feature(
            "LIGHTS",
            Geometry::Point(ll(40.065, -73.945)),
            &[("SECTR1", "0"), ("SECTR2", "90"), ("COLOUR", "3")],
        ),
        feature(
            "LIGHTS",
            Geometry::Point(ll(40.06, -73.955)),
            &[
                ("SECTR1", "90"),
                ("SECTR2", "200"),
                ("COLOUR", "1"),
                ("VALNMR", "5"),
            ],
        ),
    ];
    PreparedCell::new(S57Cell {
        name: "DH5HAND1".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: 22_000,
        bounds: Bounds {
            south: 40.05,
            west: -73.97,
            north: 40.09,
            east: -73.93,
        },
        coverage: vec![sq(40.07, -73.95, 0.04)],
        features,
        covers_nothing: false,
        update_issues: Vec::new(),
        source: dhruva_s57::CellSource::S57,
        areas: Vec::new(),
    })
}

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name)
}

fn check(name: &str, bytes: Vec<u8>) {
    let path = golden_path(name);
    if std::env::var("DHRUVA_WRITE_GOLDEN").as_deref() == Ok("1") {
        std::fs::write(&path, &bytes).unwrap();
        return;
    }
    let want = std::fs::read(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (run with DHRUVA_WRITE_GOLDEN=1)", path.display()));
    assert!(
        want == bytes,
        "{name}: draw list changed ({} bytes, was {})",
        bytes.len(),
        want.len()
    );
}

#[test]
fn s57_only_draw_list_unchanged() {
    let lib = Library::builtin();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("DH5TEST1.000");
    write_cell(&path, CellSpec::default());
    let written = open_prepared(&path, &dir.path().join("cache")).unwrap();
    let hand = hand_cell();
    for (name, cell, at) in [
        ("written", &written, ll(BUOY.0, BUOY.1)),
        ("hand", &hand, ll(40.07, -73.95)),
    ] {
        for z in [8u8, 12, 16] {
            for full in [false, true] {
                let req = VectorRequest {
                    tile: tile_at(at, z),
                    settings: S52Settings {
                        category: if full {
                            DisplayCategory::Other
                        } else {
                            DisplayCategory::Standard
                        },
                        show_names: full,
                        show_light_descriptions: full,
                        ..S52Settings::default()
                    },
                    px_per_mm: LOGICAL_PX_PER_MM,
                    clip_out: Vec::new(),
                    cell_scales: Vec::new(),
                };
                let list = build_draw_list(&[cell], &req, lib);
                check(
                    &format!("{name}_z{z}{}.bin", if full { "_full" } else { "" }),
                    list.encode(),
                );
            }
        }
    }
}
