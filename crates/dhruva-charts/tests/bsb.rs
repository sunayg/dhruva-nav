// SPDX-License-Identifier: GPL-3.0-or-later

#[path = "support/bsb_writer.rs"]
mod bsb_writer;

use bsb_writer::{Lcg, Ref, Spec, bsb_bytes, write_bsb, write_bsb_spec};
use dhruva_charts::{BsbChart, ChartError, ChartKind, ChartSource};
use dhruva_core::{ColourMode, LatLon, TileId, lonlat_to_world_px, tile_bounds};
use std::path::Path;

fn palette(n: usize) -> Vec<[u8; 3]> {
    (0..n)
        .map(|i| {
            [
                (i * 30 + 5) as u8,
                (255 - (i * 20) % 250) as u8,
                (i * 7) as u8,
            ]
        })
        .collect()
}

/// Random pixel values with plenty of runs (some long).
fn random_pixels(w: u32, h: u32, depth: u8, seed: u64) -> Vec<u8> {
    let mut g = Lcg(seed);
    let mut px = Vec::new();
    while px.len() < (w * h) as usize {
        let v = (g.next() % (1 << depth)) as u8;
        let run = if g.next().is_multiple_of(4) {
            1 + g.next() % 300
        } else {
            1 + g.next() % 6
        };
        for _ in 0..run {
            if px.len() < (w * h) as usize {
                px.push(v);
            }
        }
    }
    px
}

/// Corner REFs for a chart whose pixels map linearly (in Web-Mercator) onto
/// the lat/lon box `b`.
fn corner_refs(w: u32, h: u32, b: dhruva_core::Bounds) -> Vec<Ref> {
    let (w, h) = (f64::from(w), f64::from(h));
    vec![
        (0.0, 0.0, b.north, b.west),
        (w, 0.0, b.north, b.east),
        (w, h, b.south, b.east),
        (0.0, h, b.south, b.west),
    ]
}

fn check_all_pixels(chart: &BsbChart, w: u32, h: u32, palette: &[[u8; 3]], px: &[u8]) {
    for y in 0..h {
        for x in 0..w {
            let c = palette[px[(y * w + x) as usize] as usize];
            assert_eq!(
                chart.pixel_rgba(x, y, ColourMode::Day),
                Some([c[0], c[1], c[2], 255]),
                "pixel {x},{y}"
            );
        }
    }
    assert_eq!(chart.pixel_rgba(w, 0, ColourMode::Day), None);
    assert_eq!(chart.pixel_rgba(0, h, ColourMode::Day), None);
}

#[test]
fn decodes_pixels_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.kap");
    let (w, h) = (40, 30);
    let pal = palette(8);
    let px = random_pixels(w, h, 3, 1);
    let b = dhruva_core::Bounds {
        south: 10.0,
        west: 70.0,
        north: 10.5,
        east: 70.5,
    };
    // The scale the picture says (40 pixels over half a degree).
    write_bsb(&path, w, h, 3, &pal, &px, &corner_refs(w, h, b), 5_000_000);
    let chart = BsbChart::open(&path).unwrap();
    check_all_pixels(&chart, w, h, &pal, &px);
    let info = chart.info();
    assert_eq!(info.kind, ChartKind::Bsb);
    assert_eq!(info.scale, 5_000_000);
    assert_eq!(info.name, "Test Chart");
}

#[test]
fn long_runs_use_continuation_bytes_at_every_depth() {
    let dir = tempfile::tempdir().unwrap();
    for depth in 1..=7u8 {
        let path = dir.path().join(format!("d{depth}.kap"));
        let (w, h) = (700, 9);
        let pal = palette(1 << depth.min(5));
        // All rows: one run longer than 127 then random noise.
        let mut px = random_pixels(w, h, depth.min(5), 7 + u64::from(depth));
        for y in 0..h {
            for x in 0..200 {
                px[(y * w + x) as usize] = (y % 2) as u8;
            }
        }
        let b = dhruva_core::Bounds {
            south: 1.0,
            west: 1.0,
            north: 2.0,
            east: 2.0,
        };
        let mut spec = Spec::new(w, h, depth, &pal, &px, &[]);
        let refs = corner_refs(w, h, b);
        spec.refs = &refs;
        write_bsb_spec(&path, &spec);
        let chart = BsbChart::open(&path).unwrap();
        check_all_pixels(&chart, w, h, &pal, &px);
    }
}

#[test]
fn mercator_refs_map_corners() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m.kap");
    let (w, h) = (400, 300);
    let pal = palette(4);
    let px = vec![1u8; (w * h) as usize];
    // Not the exact Mercator extent of a rectangle: REFs are the truth.
    let refs: Vec<Ref> = vec![
        (0.0, 0.0, 12.40, 74.10),
        (400.0, 0.0, 12.40, 74.50),
        (400.0, 300.0, 12.10, 74.50),
        (0.0, 300.0, 12.10, 74.10),
    ];
    write_bsb(&path, w, h, 2, &pal, &px, &refs, 500_000);
    let chart = BsbChart::open(&path).unwrap();
    for r in &refs {
        let (x, y) = chart
            .latlon_to_pixel(LatLon { lat: r.2, lon: r.3 })
            .unwrap();
        assert!(
            (x - r.0).abs() < 0.5 && (y - r.1).abs() < 0.5,
            "{r:?} -> {x},{y}"
        );
    }
    let (x, y) = chart
        .latlon_to_pixel(LatLon {
            lat: 12.25,
            lon: 74.30,
        })
        .unwrap();
    assert!(x > 150.0 && x < 250.0 && y > 100.0 && y < 200.0);
    // Outside the image.
    assert!(
        chart
            .latlon_to_pixel(LatLon {
                lat: 20.0,
                lon: 74.3
            })
            .is_none()
    );
    let b = chart.info().bounds;
    assert!(b.south < 12.11 && b.north > 12.39 && b.west < 74.11 && b.east > 74.49);
}

#[test]
fn mercator_fit_handles_rotation() {
    // Chart rotated by 10 degrees in world space, five refs.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("r.kap");
    let (w, h) = (500u32, 500u32);
    let pal = palette(2);
    let px = vec![0u8; (w * h) as usize];
    let (c, s) = (10f64.to_radians().cos(), 10f64.to_radians().sin());
    let scale = 4.0e-4; // world px (z0) per chart px
    let origin = lonlat_to_world_px(
        LatLon {
            lat: 30.0,
            lon: 60.0,
        },
        0,
    );
    let to_ll = |x: f64, y: f64| {
        let wx = origin.0 + (c * x - s * y) * scale;
        let wy = origin.1 + (s * x + c * y) * scale;
        dhruva_core::world_px_to_lonlat(wx, wy, 0)
    };
    let pts = [
        (0.0, 0.0),
        (500.0, 0.0),
        (500.0, 500.0),
        (0.0, 500.0),
        (250.0, 250.0),
    ];
    let refs: Vec<Ref> = pts
        .iter()
        .map(|&(x, y)| {
            let l = to_ll(x, y);
            (x, y, l.lat, l.lon)
        })
        .collect();
    write_bsb(&path, w, h, 1, &pal, &px, &refs, 100_000);
    let chart = BsbChart::open(&path).unwrap();
    let probe = to_ll(123.0, 321.0);
    let (x, y) = chart.latlon_to_pixel(probe).unwrap();
    assert!(
        (x - 123.0).abs() < 0.5 && (y - 321.0).abs() < 0.5,
        "{x},{y}"
    );
}

#[test]
fn dusk_and_night_palettes_used() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("n.kap");
    let (w, h) = (4, 2);
    let day = vec![[200, 100, 50], [10, 20, 30]];
    let dsk = vec![[1, 2, 3], [4, 5, 6]];
    let ngt = vec![[7, 8, 9], [11, 12, 13]];
    let px = vec![0, 1, 1, 0, 1, 0, 0, 1];
    let refs = corner_refs(
        w,
        h,
        dhruva_core::Bounds {
            south: 1.0,
            west: 1.0,
            north: 1.1,
            east: 1.1,
        },
    );
    let mut spec = Spec::new(w, h, 1, &day, &px, &refs);
    spec.dsk = Some(&dsk);
    spec.ngt = Some(&ngt);
    write_bsb_spec(&path, &spec);
    let chart = BsbChart::open(&path).unwrap();
    assert_eq!(
        chart.pixel_rgba(0, 0, ColourMode::Day),
        Some([200, 100, 50, 255])
    );
    assert_eq!(
        chart.pixel_rgba(1, 0, ColourMode::Dusk),
        Some([4, 5, 6, 255])
    );
    assert_eq!(
        chart.pixel_rgba(0, 0, ColourMode::Night),
        Some([7, 8, 9, 255])
    );
    assert_eq!(
        chart.pixel_rgba(1, 0, ColourMode::Night),
        Some([11, 12, 13, 255])
    );
}

#[test]
fn missing_dusk_and_night_palettes_are_derived() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("d.kap");
    let day = vec![[200, 100, 50], [255, 255, 255]];
    let px = vec![0, 1];
    let refs = corner_refs(
        2,
        1,
        dhruva_core::Bounds {
            south: 1.0,
            west: 1.0,
            north: 1.1,
            east: 1.1,
        },
    );
    write_bsb(&path, 2, 1, 1, &day, &px, &refs, 1000);
    let chart = BsbChart::open(&path).unwrap();
    assert_eq!(
        chart.pixel_rgba(0, 0, ColourMode::Dusk),
        Some([100, 50, 25, 255])
    );
    // Night: red only, luminance x 0.25.
    let lum = 0.299 * 255.0 + 0.587 * 255.0 + 0.114 * 255.0;
    let n = chart.pixel_rgba(1, 0, ColourMode::Night).unwrap();
    assert_eq!(n[1], 0);
    assert_eq!(n[2], 0);
    assert_eq!(n[3], 255);
    assert!((f64::from(n[0]) - lum * 0.25).abs() <= 1.0);
}

#[test]
fn truncated_file_is_corrupt_not_panic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.kap");
    let (w, h) = (40, 30);
    let pal = palette(8);
    let px = random_pixels(w, h, 3, 3);
    let refs = corner_refs(
        w,
        h,
        dhruva_core::Bounds {
            south: 1.0,
            west: 1.0,
            north: 1.1,
            east: 1.1,
        },
    );
    let spec = Spec::new(w, h, 3, &pal, &px, &refs);
    let full = bsb_bytes(&spec);
    // Half the file, a tiny stub, and a cut inside the header.
    for cut in [full.len() / 2, 40, 1] {
        std::fs::write(&path, &full[..cut]).unwrap();
        match BsbChart::open(&path) {
            Err(ChartError::Corrupt(_)) => {}
            other => panic!("cut {cut}: expected Corrupt, got {:?}", other.map(|_| ())),
        }
    }
}

#[test]
fn garbage_row_data_is_error_not_panic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("g.kap");
    let (w, h) = (40, 30);
    let pal = palette(8);
    let px = random_pixels(w, h, 3, 3);
    let refs = corner_refs(
        w,
        h,
        dhruva_core::Bounds {
            south: 1.0,
            west: 1.0,
            north: 1.1,
            east: 1.1,
        },
    );
    let spec = Spec::new(w, h, 3, &pal, &px, &refs);
    let mut bytes = bsb_bytes(&spec);
    // Overwrite the pixel data (not the header or index table) with 0xFF,
    // which is an endless continuation sequence.
    let table = u32::from_be_bytes(bytes[bytes.len() - 4..].try_into().unwrap()) as usize;
    let first_row = u32::from_be_bytes(bytes[table..table + 4].try_into().unwrap()) as usize;
    for b in &mut bytes[first_row..table] {
        *b = 0xFF;
    }
    std::fs::write(&path, &bytes).unwrap();
    if let Ok(chart) = BsbChart::open(&path) {
        assert_eq!(chart.pixel_rgba(0, 0, ColourMode::Day), None);
    }
}

#[test]
fn accepts_long_header_terminator() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("l.kap");
    let pal = palette(2);
    let px = vec![1u8; 6];
    let refs = corner_refs(
        3,
        2,
        dhruva_core::Bounds {
            south: 1.0,
            west: 1.0,
            north: 1.1,
            east: 1.1,
        },
    );
    let mut spec = Spec::new(3, 2, 1, &pal, &px, &refs);
    spec.long_terminator = true;
    write_bsb_spec(&path, &spec);
    let chart = BsbChart::open(&path).unwrap();
    assert!(chart.pixel_rgba(2, 1, ColourMode::Day).is_some());
}

#[test]
fn unsupported_projection_without_polynomials() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.kap");
    let pal = palette(2);
    let px = vec![1u8; 6];
    let refs = corner_refs(
        3,
        2,
        dhruva_core::Bounds {
            south: 1.0,
            west: 1.0,
            north: 1.1,
            east: 1.1,
        },
    );
    let mut spec = Spec::new(3, 2, 1, &pal, &px, &refs);
    spec.projection = "POLYCONIC";
    write_bsb_spec(&path, &spec);
    assert!(matches!(
        BsbChart::open(&path),
        Err(ChartError::UnsupportedProjection(_))
    ));
}

#[test]
fn polynomial_georef_used_for_other_projections() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("poly.kap");
    let (w, h) = (400, 300);
    let pal = palette(2);
    let px = vec![1u8; (w * h) as usize];
    // x = 100 * (lon - 10), y = 100 * (50 - lat)
    let refs: Vec<Ref> = vec![
        (0.0, 0.0, 50.0, 10.0),
        (400.0, 0.0, 50.0, 14.0),
        (400.0, 300.0, 47.0, 14.0),
        (0.0, 300.0, 47.0, 10.0),
    ];
    let mut spec = Spec::new(w, h, 1, &pal, &px, &refs);
    spec.projection = "POLYCONIC";
    spec.extra = vec![
        "WPX/1,-1000,100,0,0,0,0,0,0,0,0".into(),
        "WPY/1,5000,0,-100,0,0,0,0,0,0,0".into(),
        "PWX/1,10,0.01,0,0,0,0,0,0,0,0".into(),
        "PWY/1,50,0,-0.01,0,0,0,0,0,0,0".into(),
    ];
    write_bsb_spec(&path, &spec);
    let chart = BsbChart::open(&path).unwrap();
    let (x, y) = chart
        .latlon_to_pixel(LatLon {
            lat: 49.0,
            lon: 12.0,
        })
        .unwrap();
    assert!((x - 200.0).abs() < 1e-6 && (y - 100.0).abs() < 1e-6);
    assert!(chart.info().bounds.contains(LatLon {
        lat: 48.0,
        lon: 12.0
    }));
}

fn half_covered_chart(path: &Path, tile: TileId) -> (BsbChart, Vec<u8>, Vec<[u8; 3]>) {
    // Chart covers the left half of the tile 1:1 (128 x 256 chart pixels).
    let tb = tile_bounds(tile);
    let mid_lon = (tb.west + tb.east) / 2.0;
    let b = dhruva_core::Bounds {
        south: tb.south,
        west: tb.west,
        north: tb.north,
        east: mid_lon,
    };
    let (w, h) = (128u32, 256u32);
    let pal = palette(8);
    let px: Vec<u8> = (0..h)
        .flat_map(|y| (0..w).map(move |x| ((x + y) % 8) as u8))
        .collect();
    write_bsb(path, w, h, 3, &pal, &px, &corner_refs(w, h, b), 50_000);
    (BsbChart::open(path).unwrap(), px, pal)
}

#[test]
fn render_into_draws_only_covered_area() {
    let dir = tempfile::tempdir().unwrap();
    let tile = TileId { z: 5, x: 20, y: 12 };
    let (chart, px, pal) = half_covered_chart(&dir.path().join("r.kap"), tile);
    let mut canvas = tiny_skia::Pixmap::new(256, 256).unwrap();
    chart
        .render_into(tile, ColourMode::Day, &mut canvas)
        .unwrap();
    let at = |x: u32, y: u32| {
        let i = ((y * 256 + x) * 4) as usize;
        let d = canvas.data();
        [d[i], d[i + 1], d[i + 2], d[i + 3]]
    };
    // Covered centre of the left half.
    let c = pal[px[(128 * 128 + 64) as usize] as usize];
    assert_eq!(at(64, 128), [c[0], c[1], c[2], 255]);
    // Several more covered pixels map exactly.
    for &(x, y) in &[(0u32, 0u32), (127, 255), (10, 200), (100, 3)] {
        let c = pal[px[(y * 128 + x) as usize] as usize];
        assert_eq!(at(x, y), [c[0], c[1], c[2], 255], "{x},{y}");
    }
    // Uncovered right half stays transparent.
    assert_eq!(at(192, 128), [0, 0, 0, 0]);
    assert_eq!(at(255, 255), [0, 0, 0, 0]);
}

#[test]
fn render_into_leaves_existing_pixels_and_skips_far_tiles() {
    let dir = tempfile::tempdir().unwrap();
    let tile = TileId { z: 5, x: 20, y: 12 };
    let (chart, _, _) = half_covered_chart(&dir.path().join("r.kap"), tile);
    let mut canvas = tiny_skia::Pixmap::new(256, 256).unwrap();
    canvas.fill(tiny_skia::Color::from_rgba8(9, 8, 7, 255));
    let far = TileId { z: 5, x: 3, y: 12 };
    chart
        .render_into(far, ColourMode::Day, &mut canvas)
        .unwrap();
    assert!(canvas.data().chunks(4).all(|p| p == [9, 8, 7, 255]));
    // Uncovered part of the near tile keeps the background.
    chart
        .render_into(tile, ColourMode::Day, &mut canvas)
        .unwrap();
    let i = ((128 * 256 + 200) * 4) as usize;
    assert_eq!(&canvas.data()[i..i + 4], &[9, 8, 7, 255]);
    // Absurd zoom is harmless.
    let silly = TileId { z: 200, x: 1, y: 1 };
    chart
        .render_into(silly, ColourMode::Day, &mut canvas)
        .unwrap();
    // Wrong canvas size is an error, not a panic.
    let mut small = tiny_skia::Pixmap::new(64, 64).unwrap();
    assert!(
        chart
            .render_into(tile, ColourMode::Day, &mut small)
            .is_err()
    );
}

#[test]
fn ply_polygon_clips_drawing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ply.kap");
    let tile = TileId { z: 6, x: 41, y: 25 };
    let tb = tile_bounds(tile);
    let (w, h) = (256u32, 256u32);
    let pal = palette(2);
    let px = vec![1u8; (w * h) as usize];
    let refs = corner_refs(w, h, tb);
    let mut spec = Spec::new(w, h, 1, &pal, &px, &refs);
    // Triangle: top-left, top-right, bottom-left (lower-right half excluded).
    spec.ply = Some(vec![
        (tb.north, tb.west),
        (tb.north, tb.east),
        (tb.south, tb.west),
    ]);
    write_bsb_spec(&path, &spec);
    let chart = BsbChart::open(&path).unwrap();
    let mut canvas = tiny_skia::Pixmap::new(256, 256).unwrap();
    chart
        .render_into(tile, ColourMode::Day, &mut canvas)
        .unwrap();
    let alpha = |x: u32, y: u32| canvas.data()[((y * 256 + x) * 4 + 3) as usize];
    assert_eq!(alpha(20, 20), 255);
    assert_eq!(alpha(230, 230), 0);
}

#[test]
fn chart_crossing_antimeridian() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("idl.kap");
    let (w, h) = (200, 100);
    let pal = palette(2);
    let px = vec![1u8; (w * h) as usize];
    let refs: Vec<Ref> = vec![
        (0.0, 0.0, -16.0, 179.0),
        (200.0, 0.0, -16.0, -179.0),
        (200.0, 100.0, -17.0, -179.0),
        (0.0, 100.0, -17.0, 179.0),
    ];
    write_bsb(&path, w, h, 1, &pal, &px, &refs, 5_000_000);
    let chart = BsbChart::open(&path).unwrap();
    let b = chart.info().bounds;
    assert!(b.west > b.east, "{b:?}");
    let (x1, _) = chart
        .latlon_to_pixel(LatLon {
            lat: -16.5,
            lon: 179.5,
        })
        .unwrap();
    let (x2, _) = chart
        .latlon_to_pixel(LatLon {
            lat: -16.5,
            lon: -179.5,
        })
        .unwrap();
    assert!(
        (x1 - 50.0).abs() < 1.0 && (x2 - 150.0).abs() < 1.0,
        "{x1} {x2}"
    );
}

#[test]
#[ignore = "needs DHRUVA_TEST_CHARTS"]
fn real_chart_opens() {
    let Some(dir) = std::env::var_os("DHRUVA_TEST_CHARTS") else {
        eprintln!("DHRUVA_TEST_CHARTS not set; skipping");
        return;
    };
    let mut n = 0;
    let mut stack = vec![std::path::PathBuf::from(dir)];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("kap")) {
                let chart = BsbChart::open(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
                let b = chart.info().bounds;
                assert!(
                    b.north > b.south && b.east != b.west,
                    "{}: {b:?}",
                    p.display()
                );
                // Decode the middle row and a pixel from it.
                let mid = LatLon {
                    lat: (b.north + b.south) / 2.0,
                    lon: (b.east + b.west) / 2.0,
                };
                let (x, y) = chart.latlon_to_pixel(mid).unwrap();
                assert!(
                    chart
                        .pixel_rgba(x as u32, y as u32, ColourMode::Day)
                        .is_some()
                );
                n += 1;
            }
        }
    }
    assert!(n > 0, "no .kap files found");
    eprintln!("opened {n} charts");
}

/// A very wide chart of one colour: a few bytes a row on disk.
fn wide_chart(dir: &Path, name: &str, w: u32, h: u32) -> std::path::PathBuf {
    let pal = palette(2);
    let b = dhruva_core::Bounds {
        south: 10.0,
        west: 20.0,
        north: 11.0,
        east: 21.0,
    };
    let refs = corner_refs(w, h, b);
    let mut s = Spec::new(w, h, 1, &pal, &[], &refs);
    s.uniform = Some(1);
    let path = dir.join(name);
    write_bsb_spec(&path, &s);
    path
}

#[test]
fn row_cache_stays_within_its_byte_budget() {
    let dir = tempfile::TempDir::new().unwrap();
    let (w, h) = (1u32 << 17, 2048);
    let c = BsbChart::open(&wide_chart(dir.path(), "wide.kap", w, h)).unwrap();
    for y in 0..h {
        assert!(c.pixel_rgba(w - 1, y, ColourMode::Day).is_some());
    }
    let held = c.cached_row_bytes();
    assert!(
        held <= dhruva_charts::bsb::ROW_CACHE_BYTES,
        "{held} bytes of rows cached"
    );
}

#[test]
fn row_cache_budget_is_shared_by_all_charts() {
    let dir = tempfile::TempDir::new().unwrap();
    let (w, h) = (1u32 << 15, 2048);
    let charts: Vec<BsbChart> = (0..4)
        .map(|i| BsbChart::open(&wide_chart(dir.path(), &format!("c{i}.kap"), w, h)).unwrap())
        .collect();
    for c in &charts {
        for y in 0..h {
            assert!(c.pixel_rgba(0, y, ColourMode::Day).is_some());
        }
    }
    let held: usize = charts.iter().map(BsbChart::cached_row_bytes).sum();
    assert!(
        held <= dhruva_charts::bsb::ROW_CACHE_BYTES,
        "{held} bytes of rows cached"
    );
}

#[test]
fn image_wider_than_limit_is_rejected() {
    let dir = tempfile::TempDir::new().unwrap();
    let ok = wide_chart(dir.path(), "ok.kap", 1 << 17, 4);
    assert!(BsbChart::open(&ok).is_ok());
    for (w, h) in [((1u32 << 17) + 1, 4), (4, (1u32 << 17) + 1)] {
        let p = wide_chart(dir.path(), "big.kap", w, h);
        match BsbChart::open(&p) {
            Err(ChartError::Corrupt(m)) => assert!(m.contains("image size"), "{m}"),
            Err(e) => panic!("{w}x{h}: {e}"),
            Ok(_) => panic!("{w}x{h} accepted"),
        }
    }
}

/// A KAP whose picture is `m_per_dot` metres per pixel, with `scale` in its
/// header (`None`: no `SC` at all).
fn scale_of_kap(m_per_dot: f64, scale: Option<u32>) -> u32 {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.kap");
    let (w, h) = (200u32, 200u32);
    // At the equator a degree is 60 nm on both axes.
    let span = f64::from(w) * m_per_dot / (60.0 * 1852.0);
    let half = span / 2.0;
    let refs = corner_refs(
        w,
        h,
        dhruva_core::Bounds {
            south: -half,
            west: 10.0,
            north: half,
            east: 10.0 + span,
        },
    );
    let pal = palette(2);
    let mut spec = Spec::new(w, h, 1, &pal, &[], &refs);
    spec.uniform = Some(1);
    spec.scale = scale.unwrap_or(987_654);
    let mut bytes = bsb_bytes(&spec);
    if scale.is_none() {
        let at = bytes
            .windows(10)
            .position(|w| w == b"SC=987654,")
            .expect("SC record");
        // `XX` is not a key the reader knows.
        bytes[at..at + 2].copy_from_slice(b"XX");
    }
    std::fs::write(&path, bytes).unwrap();
    BsbChart::open(&path).unwrap().info().scale
}

/// `got` within 1 % of `want`.
fn about(got: u32, want: u32) -> bool {
    u64::from(got.abs_diff(want)) * 100 <= u64::from(want)
}

#[test]
fn a_kap_without_a_scale_takes_it_from_its_picture() {
    for header in [Some(0), None] {
        let s = scale_of_kap(10.0, header);
        assert!(about(s, 50_000), "{header:?}: {s}");
    }
}

#[test]
fn a_kap_keeps_a_scale_that_fits_its_picture() {
    assert_eq!(scale_of_kap(5.0, Some(25_000)), 25_000);
    assert_eq!(scale_of_kap(2.26, Some(25_000)), 25_000);
}

#[test]
fn a_kap_scale_far_from_its_picture_is_replaced() {
    let s = scale_of_kap(500.0, Some(1_000));
    assert!(about(s, 2_500_000), "{s}");
}

/// The scale of a 200 x 200 KAP of 5 m a pixel (1:25,000) with these corner
/// places, with `scale` in its header.
fn scale_of_placed_kap(corners: [(f64, f64); 4], scale: u32) -> u32 {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.kap");
    let px = [(0.0, 0.0), (200.0, 0.0), (200.0, 200.0), (0.0, 200.0)];
    let refs: Vec<Ref> = px
        .iter()
        .zip(corners)
        .map(|(&(x, y), (lat, lon))| (x, y, lat, lon))
        .collect();
    let pal = palette(2);
    let mut spec = Spec::new(200, 200, 1, &pal, &[], &refs);
    spec.uniform = Some(1);
    spec.scale = scale;
    std::fs::write(&path, bsb_bytes(&spec)).unwrap();
    BsbChart::open(&path).unwrap().info().scale
}

/// A header of 1:`good` (within ten times of 1:25,000 either way) is kept,
/// and with none the picture gives about 1:25,000.
fn keeps_a_good_header(corners: [(f64, f64); 4]) {
    for good in [3_000, 25_000, 240_000] {
        assert_eq!(scale_of_placed_kap(corners, good), good);
    }
    let s = scale_of_placed_kap(corners, 0);
    assert!(about(s, 25_000), "{s}");
}

/// Degrees of latitude of 200 pixels of 5 m.
const KAP_SPAN: f64 = 1000.0 / (60.0 * 1852.0);

#[test]
fn a_kap_at_70_north_keeps_a_good_header() {
    let lon = KAP_SPAN / 70f64.to_radians().cos();
    let (s, n) = (70.0 - KAP_SPAN / 2.0, 70.0 + KAP_SPAN / 2.0);
    keeps_a_good_header([(n, 20.0), (n, 20.0 + lon), (s, 20.0 + lon), (s, 20.0)]);
}

#[test]
fn a_kap_across_180_keeps_a_good_header() {
    let (s, n) = (-KAP_SPAN / 2.0, KAP_SPAN / 2.0);
    let (w, e) = (180.0 - KAP_SPAN / 2.0, -180.0 + KAP_SPAN / 2.0);
    keeps_a_good_header([(n, w), (n, e), (s, e), (s, w)]);
}

#[test]
fn a_rotated_kap_keeps_a_good_header() {
    // Turned 45 degrees, at 30 north.
    let origin = lonlat_to_world_px(
        LatLon {
            lat: 30.0,
            lon: 60.0,
        },
        0,
    );
    // World pixels (zoom 0) of one chart pixel of 5 m there.
    let k = 5.0 * 256.0 / (360.0 * 60.0 * 1852.0 * 30f64.to_radians().cos());
    let (c, s) = (45f64.to_radians().cos(), 45f64.to_radians().sin());
    let corners = [(0.0, 0.0), (200.0, 0.0), (200.0, 200.0), (0.0, 200.0)].map(|(x, y)| {
        let l = dhruva_core::world_px_to_lonlat(
            origin.0 + (c * x - s * y) * k,
            origin.1 + (s * x + c * y) * k,
            0,
        );
        (l.lat, l.lon)
    });
    keeps_a_good_header(corners);
}
