// SPDX-License-Identifier: GPL-3.0-or-later

//! The base map's own coastline (wind look §3): it keeps land and sea apart
//! under the weather colours.

#[path = "support/gshhs_writer.rs"]
mod gshhs_writer;

use dhruva_charts::palette::{coast, land};
use dhruva_charts::{ChartSource, GshhsBasemap, ShapeBasemap};
use dhruva_core::{ColourMode, LatLon, TileId, lonlat_to_world_px};
use gshhs_writer::{land_square, write_gshhs};
use shapefile::{Point, Polygon, PolygonRing, ShapeWriter};
use tempfile::TempDir;
use tiny_skia::Pixmap;

/// An island clear of every cell edge, as south, west, north, east.
const ISLAND: [f64; 4] = [10.2, 70.2, 10.8, 70.8];

fn shp(polys: &[[f64; 4]]) -> (TempDir, ShapeBasemap) {
    let d = TempDir::new().unwrap();
    let mut w = ShapeWriter::from_path(d.path().join("basemap_low.shp")).unwrap();
    for &[s, west, n, e] in polys {
        let p = |lat, lon| Point::new(lon, lat);
        let ring = vec![p(s, west), p(n, west), p(n, e), p(s, e), p(s, west)];
        w.write_shape(&Polygon::new(PolygonRing::Outer(ring)))
            .unwrap();
    }
    w.finalize().unwrap();
    let bm = ShapeBasemap::open(d.path()).unwrap();
    (d, bm)
}

fn gshhs([s, w, n, e]: [f64; 4]) -> (TempDir, GshhsBasemap) {
    let d = TempDir::new().unwrap();
    write_gshhs(&d.path().join("poly-c-1.dat"), &land_square(s, w, n, e));
    let bm = GshhsBasemap::open(d.path()).unwrap();
    (d, bm)
}

/// The pixels along the parallel through `lat`, `half` each side of `lon`,
/// as straight (not premultiplied) colour and alpha.
fn across(bm: &dyn ChartSource, mode: ColourMode, lat: f64, lon: f64, z: u8) -> Vec<[u8; 4]> {
    let (x, y) = lonlat_to_world_px(LatLon { lat, lon }, z);
    let t = TileId {
        z,
        x: (x / 256.0) as u32,
        y: (y / 256.0) as u32,
    };
    let mut px = Pixmap::new(256, 256).unwrap();
    bm.render_into(t, mode, &mut px).unwrap();
    let cx = (x - f64::from(t.x) * 256.0) as i32;
    let cy = (y - f64::from(t.y) * 256.0) as u32;
    (cx - 4..=cx + 4)
        .map(|i| {
            let c = px.pixel(i as u32, cy).unwrap().demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect()
}

/// The width of the line in a day scan, in pixels: how much of the coast
/// colour is there, by its red.
fn line_px(scan: &[[u8; 4]]) -> f32 {
    let (l, c) = (
        f32::from(land(ColourMode::Day)[0]),
        f32::from(coast(ColourMode::Day)[0]),
    );
    scan.iter()
        .map(|p| f32::from(p[3]) / 255.0 * ((l - f32::from(p[0])) / (l - c)).clamp(0.0, 1.0))
        .sum()
}

#[test]
fn the_coast_colours_are_the_designs() {
    assert_eq!(coast(ColourMode::Day), [0x1E, 0x28, 0x2E, 0xFF]);
    assert_eq!(coast(ColourMode::Dusk), [0x0A, 0x0E, 0x10, 0xFF]);
    assert_eq!(coast(ColourMode::Night), [0x96, 0x00, 0x00, 0xFF]);
}

#[test]
fn both_base_maps_draw_a_coast_in_every_mode() {
    let (_a, shp) = shp(&[ISLAND]);
    let (_b, gshhs) = gshhs(ISLAND);
    let maps: [&dyn ChartSource; 2] = [&shp, &gshhs];
    for bm in maps {
        for mode in [ColourMode::Day, ColourMode::Dusk, ColourMode::Night] {
            let scan = across(bm, mode, 10.5, ISLAND[1], 9);
            let want = i32::from(coast(mode)[0]);
            assert!(
                scan.iter()
                    .any(|p| p[3] > 200 && (i32::from(p[0]) - want).abs() < 70),
                "{mode:?}: {scan:?}"
            );
            assert_eq!(scan[8], land(mode), "{mode:?}: inland");
            assert_eq!(scan[0][3], 0, "{mode:?}: open sea");
            if mode == ColourMode::Night {
                assert!(scan.iter().all(|p| p[1] <= 12 && p[2] == 0), "{scan:?}");
            }
        }
    }
}

#[test]
fn the_line_is_thinner_below_zoom_six() {
    let (_a, shp) = shp(&[ISLAND]);
    for (z, want) in [(5, 0.75), (6, 1.25), (12, 1.25)] {
        let got = line_px(&across(&shp, ColourMode::Day, 10.5, ISLAND[1], z));
        assert!((got - want).abs() < 0.2, "z{z}: {got} px, want {want}");
    }
}

#[test]
fn no_line_where_land_is_cut_into_cells() {
    // GSHHG cuts at every degree, the crude shapefile every ten.
    let (_a, gshhs) = gshhs([10.2, 70.2, 10.8, 72.8]);
    let (_b, shp) = shp(&[[10.2, 70.2, 10.8, 80.0], [10.2, 80.0, 10.8, 89.8]]);
    let cuts: [(&dyn ChartSource, f64); 3] = [(&gshhs, 71.0), (&gshhs, 72.0), (&shp, 80.0)];
    for (bm, lon) in cuts {
        for z in [5, 9] {
            let scan = across(bm, ColourMode::Day, 10.5, lon, z);
            assert!(
                scan.iter().all(|&p| p == land(ColourMode::Day)),
                "{lon} at z{z}: {scan:?}"
            );
        }
    }
}
