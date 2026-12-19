// SPDX-License-Identifier: GPL-3.0-or-later

use dhruva_charts::palette::land;
use dhruva_charts::{ChartError, ChartKind, ChartSource, ShapeBasemap};
use dhruva_core::{ColourMode, LatLon, TileId, lonlat_to_world_px};
use shapefile::{Point, Polygon, PolygonRing, ShapeWriter};
use std::path::Path;
use tempfile::TempDir;
use tiny_skia::Pixmap;

fn pt(lat: f64, lon: f64) -> Point {
    Point::new(lon, lat)
}

/// Clockwise (outer) square, as the shapefile writer requires.
fn square(s: f64, w: f64, n: f64, e: f64) -> Vec<Point> {
    vec![pt(s, w), pt(n, w), pt(n, e), pt(s, e), pt(s, w)]
}

fn write_level(dir: &Path, name: &str, polys: Vec<Polygon>) {
    let mut w = ShapeWriter::from_path(dir.join(format!("basemap_{name}.shp"))).unwrap();
    for p in &polys {
        w.write_shape(p).unwrap();
    }
    w.finalize().unwrap();
}

fn outer(s: f64, w: f64, n: f64, e: f64) -> Polygon {
    Polygon::new(PolygonRing::Outer(square(s, w, n, e)))
}

/// Tile containing a point, and the pixel of the point in it.
fn tile_at(lat: f64, lon: f64, z: u8) -> (TileId, u32, u32) {
    let (x, y) = lonlat_to_world_px(LatLon { lat, lon }, z);
    let t = TileId {
        z,
        x: (x / 256.0) as u32,
        y: (y / 256.0) as u32,
    };
    (
        t,
        (x - f64::from(t.x) * 256.0) as u32,
        (y - f64::from(t.y) * 256.0) as u32,
    )
}

fn render(bm: &ShapeBasemap, t: TileId, mode: ColourMode) -> Pixmap {
    let mut px = Pixmap::new(256, 256).unwrap();
    bm.render_into(t, mode, &mut px).unwrap();
    px
}

fn rgba(px: &Pixmap, x: u32, y: u32) -> [u8; 4] {
    let c = px.pixel(x, y).unwrap();
    [c.red(), c.green(), c.blue(), c.alpha()]
}

fn island_dir() -> TempDir {
    let d = TempDir::new().unwrap();
    write_level(d.path(), "low", vec![outer(10.0, 70.0, 11.0, 71.0)]);
    d
}

#[test]
fn island_centre_is_land() {
    let d = island_dir();
    let bm = ShapeBasemap::open(d.path()).unwrap();
    let (t, x, y) = tile_at(10.5, 70.5, 6);
    let px = render(&bm, t, ColourMode::Day);
    assert_eq!(rgba(&px, x, y), land(ColourMode::Day));
}

#[test]
fn open_sea_untouched() {
    let d = island_dir();
    let bm = ShapeBasemap::open(d.path()).unwrap();
    let (t, _, _) = tile_at(0.0, 60.0, 6);
    let px = render(&bm, t, ColourMode::Day);
    assert!(px.data().iter().all(|&b| b == 0));
    // A tile at the island's latitude but beside it: sea pixel stays clear.
    let (t, x, y) = tile_at(10.5, 69.0, 6);
    assert_eq!(rgba(&render(&bm, t, ColourMode::Day), x, y), [0; 4]);
}

#[test]
fn night_colours() {
    let d = island_dir();
    let bm = ShapeBasemap::open(d.path()).unwrap();
    let (t, x, y) = tile_at(10.5, 70.5, 6);
    let px = render(&bm, t, ColourMode::Night);
    assert_eq!(rgba(&px, x, y), land(ColourMode::Night));
}

#[test]
fn empty_dir_is_error() {
    let d = TempDir::new().unwrap();
    assert!(matches!(
        ShapeBasemap::open(d.path()),
        Err(ChartError::Unsupported(_))
    ));
}

#[test]
fn info_describes_world_basemap() {
    let d = island_dir();
    let bm = ShapeBasemap::open(d.path()).unwrap();
    let i = bm.info();
    assert_eq!(i.kind, ChartKind::Basemap);
    assert_eq!(i.scale, u32::MAX);
    assert!(i.bounds.south <= -90.0 && i.bounds.north >= 90.0);
    assert!(i.bounds.west <= -180.0 && i.bounds.east >= 180.0);
}

#[test]
fn hole_is_not_filled() {
    let d = TempDir::new().unwrap();
    let hole = vec![
        pt(10.4, 70.4),
        pt(10.6, 70.4),
        pt(10.6, 70.6),
        pt(10.4, 70.6),
        pt(10.4, 70.4),
    ];
    let poly = Polygon::with_rings(vec![
        PolygonRing::Outer(square(10.0, 70.0, 11.0, 71.0)),
        PolygonRing::Inner(hole),
    ]);
    write_level(d.path(), "low", vec![poly]);
    let bm = ShapeBasemap::open(d.path()).unwrap();
    let (t, x, y) = tile_at(10.5, 70.5, 8);
    let px = render(&bm, t, ColourMode::Day);
    assert_eq!(rgba(&px, x, y), [0; 4]);
    let (t, x, y) = tile_at(10.1, 70.1, 8);
    assert_eq!(
        rgba(&render(&bm, t, ColourMode::Day), x, y),
        land(ColourMode::Day)
    );
}

/// Coarse `low` is a big square; fine `high` is only the small square at its
/// centre. A zoom-12 tile at the centre uses `high`; a zoom-3 tile uses `low`.
#[test]
fn uses_finer_file_when_zoomed_in() {
    let d = TempDir::new().unwrap();
    write_level(d.path(), "low", vec![outer(10.0, 70.0, 12.0, 72.0)]);
    write_level(d.path(), "high", vec![outer(10.9, 70.9, 11.1, 71.1)]);
    let bm = ShapeBasemap::open(d.path()).unwrap();
    // 0.5 deg from the centre: land in `low`, sea in `high`.
    let (t, x, y) = tile_at(11.0, 70.3, 12);
    assert_eq!(rgba(&render(&bm, t, ColourMode::Day), x, y), [0; 4]);
    // Centre is land in both.
    let (t, x, y) = tile_at(11.0, 71.0, 12);
    assert_eq!(
        rgba(&render(&bm, t, ColourMode::Day), x, y),
        land(ColourMode::Day)
    );
    // Zoomed out: `low` is used, so the 0.5 deg point is land.
    let (t, x, y) = tile_at(11.0, 70.3, 5);
    assert_eq!(
        rgba(&render(&bm, t, ColourMode::Day), x, y),
        land(ColourMode::Day)
    );
}

#[test]
fn falls_back_to_nearest_available_file() {
    // Only `low` exists: any zoom uses it.
    let d = island_dir();
    let bm = ShapeBasemap::open(d.path()).unwrap();
    let (t, x, y) = tile_at(10.5, 70.5, 18);
    assert_eq!(
        rgba(&render(&bm, t, ColourMode::Day), x, y),
        land(ColourMode::Day)
    );
}

/// Two islands; the second record's body is damaged but its header bbox is
/// intact. A tile away from it renders; a tile over it reports corruption.
#[test]
fn does_not_read_records_outside_tile() {
    let d = TempDir::new().unwrap();
    write_level(
        d.path(),
        "low",
        vec![
            outer(10.0, 70.0, 11.0, 71.0),
            outer(-30.0, 20.0, -29.0, 21.0),
        ],
    );
    let shp = d.path().join("basemap_low.shp");
    let mut b = std::fs::read(&shp).unwrap();
    // Record 2 starts after record 1: header 8 + content (44 + 4 + 5*16).
    let r2 = 100 + 8 + 44 + 4 + 5 * 16;
    // content: type(4) bbox(32) numParts(4) numPoints(4) ...
    let num_points_at = r2 + 8 + 4 + 32 + 4;
    b[num_points_at..num_points_at + 4].copy_from_slice(&0x7fff_fff0i32.to_le_bytes());
    std::fs::write(&shp, b).unwrap();

    let bm = ShapeBasemap::open(d.path()).unwrap();
    let (t, x, y) = tile_at(10.5, 70.5, 6);
    assert_eq!(
        rgba(&render(&bm, t, ColourMode::Day), x, y),
        land(ColourMode::Day)
    );
    let (t, _, _) = tile_at(-29.5, 20.5, 6);
    let mut px = Pixmap::new(256, 256).unwrap();
    assert!(matches!(
        bm.render_into(t, ColourMode::Day, &mut px),
        Err(ChartError::Corrupt(_))
    ));
}

#[test]
fn garbage_file_is_error_not_panic() {
    let d = TempDir::new().unwrap();
    std::fs::write(d.path().join("basemap_low.shp"), b"not a shapefile at all").unwrap();
    std::fs::write(d.path().join("basemap_low.shx"), b"nope").unwrap();
    assert!(ShapeBasemap::open(d.path()).is_err());
}

#[test]
fn truncated_file_is_error_not_panic() {
    let d = island_dir();
    let shp = d.path().join("basemap_low.shp");
    let b = std::fs::read(&shp).unwrap();
    std::fs::write(&shp, &b[..b.len() - 20]).unwrap();
    match ShapeBasemap::open(d.path()) {
        Err(_) => {}
        Ok(bm) => {
            let (t, _, _) = tile_at(10.5, 70.5, 6);
            let mut px = Pixmap::new(256, 256).unwrap();
            assert!(bm.render_into(t, ColourMode::Day, &mut px).is_err());
        }
    }
}

#[test]
fn wrong_canvas_size_is_unsupported() {
    let d = island_dir();
    let bm = ShapeBasemap::open(d.path()).unwrap();
    let mut px = Pixmap::new(128, 128).unwrap();
    let t = TileId { z: 3, x: 0, y: 0 };
    assert!(matches!(
        bm.render_into(t, ColourMode::Day, &mut px),
        Err(ChartError::Unsupported(_))
    ));
}

/// Clockwise ring of `n` points round (lat, lon) with radius `r` degrees.
fn circle(lat: f64, lon: f64, r: f64, n: usize) -> Vec<Point> {
    let mut v: Vec<Point> = (0..n)
        .map(|i| {
            let a = -(i as f64) / n as f64 * std::f64::consts::TAU;
            pt(lat + r * a.sin(), lon + r * a.cos())
        })
        .collect();
    v.push(v[0]);
    v
}

#[test]
fn record_cache_is_bounded_by_bytes() {
    let d = TempDir::new().unwrap();
    // 100 records of 2000 points (about 32 KB each) all in one tile.
    let polys = (0..100)
        .map(|i| {
            Polygon::new(PolygonRing::Outer(circle(
                10.0 + f64::from(i) * 0.01,
                70.0,
                0.5,
                2000,
            )))
        })
        .collect();
    write_level(d.path(), "low", polys);
    let budget = 1 << 20;
    let bm = ShapeBasemap::open_with_cache_budget(d.path(), budget).unwrap();
    let (t, _, _) = tile_at(10.5, 70.0, 3);
    let first = render(&bm, t, ColourMode::Day);
    let held = bm.cached_record_bytes();
    assert!(held > 0);
    assert!(held <= budget, "{held} bytes of records cached");
    // Records dropped from the cache are read again: the tile draws the same.
    assert_eq!(render(&bm, t, ColourMode::Day).data(), first.data());
}
