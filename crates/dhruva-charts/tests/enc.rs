// SPDX-License-Identifier: GPL-3.0-or-later

//! ENC (S-57 base cell) charts in the catalog, the quilt and the raster
//! tile renderer.

#[path = "support/bsb_writer.rs"]
mod bsb_writer;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use bsb_writer::{Ref, Spec, write_bsb, write_bsb_spec};
use dhruva_charts::palette::sea;
use dhruva_charts::quilt::{Quilt, QuiltSettings};
use dhruva_charts::{
    BsbChart, Catalog, ChartError, ChartInfo, ChartKind, ChartSource, EncChart, ScanOptions,
    TileRenderer,
};
use dhruva_core::{Bounds, ColourMode, LatLon, TileId, lonlat_to_world_px, tile_bounds};
use s57_writer::{
    BOYLAT_RCID, CellSpec, UpdateRecord, UpdateSpec, cell_bytes, write_cell, write_update,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The test cell's M_COVR square (see `s57_writer::SQUARE`).
const ENC_SOUTH: f64 = 40.0;
const ENC_NORTH: f64 = 40.1;
const ENC_WEST: f64 = -74.0;
const ENC_EAST: f64 = -73.9;

fn corner_refs(w: u32, h: u32, b: Bounds) -> Vec<Ref> {
    let (w, h) = (f64::from(w), f64::from(h));
    vec![
        (0.0, 0.0, b.north, b.west),
        (w, 0.0, b.north, b.east),
        (w, h, b.south, b.east),
        (0.0, h, b.south, b.west),
    ]
}

/// One-colour KAP covering `b`.
fn solid_kap(path: &Path, b: Bounds, rgb: [u8; 3], scale: u32) {
    let pal = [[0, 0, 0], rgb];
    let px = vec![1u8; 16];
    write_bsb(path, 4, 4, 1, &pal, &px, &corner_refs(4, 4, b), scale);
}

fn enc(path: &Path, name: &str, scale: u32) {
    write_cell(
        path,
        CellSpec {
            name: name.into(),
            compilation_scale: scale,
            ..CellSpec::default()
        },
    );
}

fn decode(png: &[u8]) -> image::RgbaImage {
    image::load_from_memory(png).unwrap().to_rgba8()
}

fn scan(dir: &Path) -> dhruva_charts::ScanReport {
    Catalog::scan(&[dir.to_path_buf()])
}

/// A z16 tile the ENC square's east edge (-73.9) crosses, and the pixel
/// column of that edge in it.
fn edge_tile() -> (TileId, u32) {
    edge_tile_at(LatLon {
        lat: 40.05,
        lon: ENC_EAST,
    })
}

/// The z16 tile holding `p`, and the pixel column of `p.lon` in it.
fn edge_tile_at(p: LatLon) -> (TileId, u32) {
    let (wx, wy) = lonlat_to_world_px(p, 16);
    let tile = TileId {
        z: 16,
        x: (wx / 256.0) as u32,
        y: (wy / 256.0) as u32,
    };
    let col = (wx - f64::from(tile.x) * 256.0) as u32;
    assert!(
        (8..248).contains(&col),
        "edge too near the tile side: {col}"
    );
    (tile, col)
}

fn ring_bounds(ring: &[LatLon]) -> Bounds {
    ring.iter().fold(
        Bounds {
            south: f64::MAX,
            west: f64::MAX,
            north: f64::MIN,
            east: f64::MIN,
        },
        |b, p| Bounds {
            south: b.south.min(p.lat),
            west: b.west.min(p.lon),
            north: b.north.max(p.lat),
            east: b.east.max(p.lon),
        },
    )
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn scan_finds_enc() {
    let d = tempfile::tempdir().unwrap();
    let charts = d.path().join("charts");
    let sub = charts.join("ENC_ROOT").join("DH5TEST1");
    fs::create_dir_all(&sub).unwrap();
    enc(&sub.join("DH5TEST1.000"), "DH5TEST1", 22_000);
    // Update files are applied to the cell, not opened as charts.
    update(&sub.join("DH5TEST1.001"), 7, 1, Vec::new());
    update(&sub.join("DH5TEST1.002"), 7, 2, Vec::new());
    fs::write(charts.join("ENC_ROOT").join("CATALOG.031"), b"x").unwrap();
    let prepared = d.path().join("prepared");

    let rep = Catalog::scan_with_options(
        std::slice::from_ref(&charts),
        &ScanOptions::new(prepared.clone()),
    );
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let infos = rep.catalog.charts();
    assert_eq!(infos.len(), 1);
    let i = infos[0];
    assert_eq!(i.kind, ChartKind::Enc);
    assert_eq!(i.name, "DH5TEST1");
    assert_eq!(i.scale, 22_000);
    assert!(close(i.bounds.south, ENC_SOUTH) && close(i.bounds.east, ENC_EAST));
    // The prepared copy went to the folder asked for.
    let dpc = fs::read_dir(&prepared)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "dpc")
        })
        .count();
    assert_eq!(dpc, 1);

    // `scan` alone finds it too.
    let rep = scan(&charts);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.catalog.charts().len(), 1);

    // A tile over the cell offers it as a vector chart, with its coverage.
    let (tile, _) = edge_tile();
    let r = TileRenderer::new(Arc::new(rep.catalog), QuiltSettings::default());
    let (cells, clip_out) = r.vector_cells_for(tile);
    assert!(clip_out.is_empty());
    assert_eq!(cells.len(), 1);
    let v = cells[0].as_vector().expect("an ENC is a vector chart");
    assert_eq!(v.prepared().unwrap().cell.name, "DH5TEST1");
    let cov = cells[0].coverage();
    assert_eq!(cov.len(), 1);
    let cb = ring_bounds(&cov[0]);
    assert!(close(cb.south, ENC_SOUTH) && close(cb.north, ENC_NORTH));
    assert!(close(cb.west, ENC_WEST) && close(cb.east, ENC_EAST));
    // An ENC draws nothing into a raster tile.
    let img = decode(&r.render_png(tile, ColourMode::Day).unwrap());
    assert_eq!(img.get_pixel(1, 1).0, sea(ColourMode::Day));
}

#[test]
fn bad_enc_is_reported_and_others_load() {
    let d = tempfile::tempdir().unwrap();
    let full = cell_bytes(&CellSpec::default());
    fs::write(d.path().join("bad.000"), &full[..full.len() / 3]).unwrap();
    fs::write(d.path().join("junk.000"), b"not an ISO 8211 file").unwrap();
    enc(&d.path().join("good.000"), "GOOD", 22_000);
    let (tile, _) = edge_tile();
    solid_kap(
        &d.path().join("k.kap"),
        tile_bounds(tile),
        [0, 0, 255],
        50_000,
    );

    let rep = scan(d.path());
    let mut names: Vec<_> = rep.catalog.charts().iter().map(|c| c.kind).collect();
    names.sort_by_key(|k| format!("{k:?}"));
    assert_eq!(names, vec![ChartKind::Bsb, ChartKind::Enc]);
    let mut bad: Vec<String> = rep
        .errors
        .iter()
        .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    bad.sort();
    assert_eq!(bad, vec!["bad.000", "junk.000"]);
    assert!(
        rep.errors
            .iter()
            .all(|(_, e)| !matches!(e, ChartError::Panicked(_)))
    );
}

#[test]
fn enc_open_error_names_no_panic() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("empty.000");
    fs::write(&p, b"").unwrap();
    assert!(EncChart::open(&p, d.path()).is_err());
    assert!(EncChart::open(&d.path().join("missing.000"), d.path()).is_err());
}

#[test]
fn finer_kap_wins_over_enc() {
    let d = tempfile::tempdir().unwrap();
    let (tile, _) = edge_tile();
    let tb = tile_bounds(tile);
    // The KAP covers the west half of the tile, all inside the ENC square.
    let mid_lon = (tb.west + tb.east) / 2.0;
    let kap_b = Bounds {
        south: tb.south - 0.01,
        west: tb.west - 0.01,
        north: tb.north + 0.01,
        east: mid_lon.min(ENC_EAST - 0.001),
    };
    solid_kap(&d.path().join("fine.kap"), kap_b, [0, 0, 255], 10_000);
    enc(&d.path().join("cell.000"), "CELL", 20_000);
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let r = TileRenderer::new(Arc::new(rep.catalog), QuiltSettings::default());

    let (cells, clip_out) = r.vector_cells_for(tile);
    assert_eq!(cells.len(), 1, "the ENC is drawn beside the finer KAP");
    assert_eq!(clip_out.len(), 1, "the KAP's area is cut from the ENC");
    assert_eq!(clip_out[0].scale, 10_000);
    assert_eq!(clip_out[0].rings.len(), 1);
    let cb = ring_bounds(&clip_out[0].rings[0]);
    assert!((cb.west - kap_b.west).abs() < 1e-3 && (cb.east - kap_b.east).abs() < 1e-3);

    // The KAP draws in its area: it is not clipped by a coarser ENC.
    let img = decode(&r.render_png(tile, ColourMode::Day).unwrap());
    assert_eq!(img.get_pixel(4, 128).0, [0, 0, 255, 255]);
}

#[test]
fn equal_scale_enc_wins() {
    let d = tempfile::tempdir().unwrap();
    let (tile, col) = edge_tile();
    let tb = tile_bounds(tile);
    let kap_b = Bounds {
        south: tb.south - 0.01,
        west: tb.west - 0.01,
        north: tb.north + 0.01,
        east: tb.east + 0.01,
    };
    solid_kap(&d.path().join("same.kap"), kap_b, [0, 0, 255], 20_000);
    enc(&d.path().join("cell.000"), "CELL", 20_000);
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let r = TileRenderer::new(Arc::new(rep.catalog), QuiltSettings::default());

    let (cells, clip_out) = r.vector_cells_for(tile);
    assert_eq!(cells.len(), 1);
    assert!(
        clip_out.is_empty(),
        "an equal-scale KAP does not cut the ENC"
    );

    let img = decode(&r.render_png(tile, ColourMode::Day).unwrap());
    // West of the edge the ENC covers: the KAP is clipped out to sea.
    assert_eq!(img.get_pixel(col - 4, 128).0, sea(ColourMode::Day));
    assert_eq!(img.get_pixel(2, 2).0, sea(ColourMode::Day));
    // East of it the KAP still draws.
    assert_eq!(img.get_pixel(col + 4, 128).0, [0, 0, 255, 255]);
    assert_eq!(img.get_pixel(253, 253).0, [0, 0, 255, 255]);
}

#[test]
fn coarser_kap_is_clipped_by_finer_enc_and_base_map_too() {
    let d = tempfile::tempdir().unwrap();
    let (tile, col) = edge_tile();
    let tb = tile_bounds(tile);
    let kap_b = Bounds {
        south: tb.south - 0.01,
        west: tb.west - 0.01,
        north: tb.north + 0.01,
        east: tb.east + 0.01,
    };
    solid_kap(&d.path().join("coarse.kap"), kap_b, [0, 0, 255], 80_000);
    enc(&d.path().join("cell.000"), "CELL", 20_000);
    let rep = scan(d.path());
    let r = TileRenderer::new(Arc::new(rep.catalog), QuiltSettings::default());
    let img = decode(&r.render_png(tile, ColourMode::Day).unwrap());
    assert_eq!(img.get_pixel(col - 4, 128).0, sea(ColourMode::Day));
    assert_eq!(img.get_pixel(col + 4, 128).0, [0, 0, 255, 255]);
}

#[test]
fn raster_shows_through_coverage_hole() {
    // The hole's west side (-73.93) crosses this tile: west of it the ENC
    // covers, east of it (in the hole) the coarser KAP shows.
    let (tile, col) = edge_tile_at(LatLon {
        lat: 40.02,
        lon: -73.93,
    });
    let tb = tile_bounds(tile);
    let kap_b = Bounds {
        south: tb.south - 0.01,
        west: tb.west - 0.01,
        north: tb.north + 0.01,
        east: tb.east + 0.01,
    };
    let d = tempfile::tempdir().unwrap();
    solid_kap(&d.path().join("coarse.kap"), kap_b, [0, 0, 255], 50_000);
    write_cell(
        &d.path().join("cell.000"),
        CellSpec {
            name: "CELL".into(),
            compilation_scale: 20_000,
            coverage_hole: true,
            ..CellSpec::default()
        },
    );
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let r = TileRenderer::new(Arc::new(rep.catalog), QuiltSettings::default());
    let img = decode(&r.render_png(tile, ColourMode::Day).unwrap());
    assert_eq!(img.get_pixel(col - 4, 128).0, sea(ColourMode::Day));
    assert_eq!(img.get_pixel(col + 4, 128).0, [0, 0, 255, 255]);
}

/// A chart of any kind that draws nothing (quilt choice only).
struct Fake(ChartInfo);

impl ChartSource for Fake {
    fn info(&self) -> &ChartInfo {
        &self.0
    }
    fn render_into(
        &self,
        _: TileId,
        _: ColourMode,
        _: &mut tiny_skia::Pixmap,
    ) -> Result<(), ChartError> {
        Ok(())
    }
}

fn fake(kind: ChartKind, scale: u32) -> Arc<dyn ChartSource> {
    Arc::new(Fake(ChartInfo {
        path: PathBuf::from(format!("/charts/{scale}.{kind:?}")),
        name: format!("{scale}"),
        kind,
        bounds: Bounds {
            south: -80.0,
            west: -180.0,
            north: 80.0,
            east: 180.0,
        },
        scale,
    }))
}

#[test]
fn enc_takes_part_in_reference_choice() {
    let all = [
        fake(ChartKind::Bsb, 80_000),
        fake(ChartKind::Enc, 20_000),
        fake(ChartKind::Bsb, 5_000),
    ];
    let q = Quilt::new(&all, QuiltSettings::default());
    let at = |z: u8| -> Vec<u32> {
        q.select(&all, z)
            .iter()
            .map(|c| c.info().scale)
            .collect::<Vec<_>>()
    };
    // Zoomed out: the 1:80k KAP is the reference; the finer ENC waits.
    assert_eq!(at(13), vec![80_000]);
    // In the ENC's range it is the reference, drawn over the coarser KAP.
    assert_eq!(at(15), vec![80_000, 20_000]);
    // The finer KAP then takes over, over both.
    assert_eq!(at(17), vec![80_000, 20_000, 5_000]);
    // Alone, the least detailed ENC gets the x24 zoom-out, as a KAP does.
    let lone = [fake(ChartKind::Enc, 20_000)];
    let q = Quilt::new(&lone, QuiltSettings::default());
    assert_eq!(q.select(&lone, 11).len(), 1);
    assert_eq!(q.select(&lone, 10).len(), 0);
}

#[test]
fn bsb_coverage_is_its_ply_polygon() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("ply.kap");
    let b = Bounds {
        south: 40.0,
        west: -74.0,
        north: 40.1,
        east: -73.9,
    };
    let pal = [[0, 0, 0], [0, 0, 255]];
    let px = vec![1u8; 16];
    let refs = corner_refs(4, 4, b);
    let mut s = Spec::new(4, 4, 1, &pal, &px, &refs);
    let ply = vec![(40.0, -74.0), (40.1, -74.0), (40.05, -73.9)];
    s.ply = Some(ply.clone());
    write_bsb_spec(&p, &s);
    let c = BsbChart::open(&p).unwrap();
    let cov = c.coverage();
    assert_eq!(cov.len(), 1);
    let got: Vec<(f64, f64)> = cov[0].iter().map(|q| (q.lat, q.lon)).collect();
    assert_eq!(got, ply);
}

#[test]
fn default_coverage_is_the_bounds_rectangle() {
    let f = fake(ChartKind::MbTiles, 50_000);
    let cov = f.coverage();
    assert_eq!(cov.len(), 1);
    assert_eq!(cov[0].len(), 4);
    let b = ring_bounds(&cov[0]);
    assert_eq!(b, f.info().bounds);
    assert!(f.as_vector().is_none());
}

/// Real NOAA cells: `DHRUVA_TEST_ENC` points at a folder holding
/// US3NY1AE, US4NY1AQ, US5NY1BE and US5NY1DE (any depth).
#[test]
#[ignore = "needs DHRUVA_TEST_ENC"]
fn real_cells_are_picked_per_zoom() {
    let dir = PathBuf::from(std::env::var("DHRUVA_TEST_ENC").expect("DHRUVA_TEST_ENC"));
    let prepared = tempfile::tempdir().unwrap();
    let rep = Catalog::scan_with_options(&[dir], &ScanOptions::new(prepared.path().to_path_buf()));
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let mut names: Vec<(String, u32)> = rep
        .catalog
        .charts()
        .iter()
        .filter(|c| c.kind == ChartKind::Enc)
        .map(|c| (c.name.clone(), c.scale))
        .collect();
    names.sort();
    println!("cells: {names:?}");
    assert_eq!(names.len(), 4);
    let r = TileRenderer::new(Arc::new(rep.catalog), QuiltSettings::default());
    // Inside US5NY1BE (Jamaica Bay), US4NY1AQ and US3NY1AE.
    let at = LatLon {
        lat: 40.61,
        lon: -73.91,
    };
    let mut picked = Vec::new();
    for z in [10u8, 12, 14, 16] {
        let (wx, wy) = lonlat_to_world_px(at, z);
        let tile = TileId {
            z,
            x: (wx / 256.0) as u32,
            y: (wy / 256.0) as u32,
        };
        let (cells, clip) = r.vector_cells_for(tile);
        let got: Vec<String> = cells.iter().map(|c| c.info().name.clone()).collect();
        println!(
            "z{z} {tile:?} view 1:{:.0}: {got:?} clip_out {:?}",
            dhruva_charts::quilt::view_scale(z),
            clip.iter()
                .map(|c| (c.scale, c.rings.len()))
                .collect::<Vec<_>>()
        );
        picked.push(got);
    }
    assert!(picked[3].iter().any(|n| n == "US5NY1BE"), "{picked:?}");
    assert!(picked.iter().all(|p| !p.is_empty()), "{picked:?}");
}

#[test]
fn middle_kap_between_two_encs_leaves_no_hole() {
    let d = tempfile::tempdir().unwrap();
    // Coarse cell on the test square; fine cell moved 0.05 deg north-east,
    // so its west edge (-73.95) crosses this tile.
    enc(&d.path().join("coarse.000"), "COARSE", 80_000);
    write_cell(
        &d.path().join("fine.000"),
        CellSpec {
            name: "FINE".into(),
            compilation_scale: 10_000,
            shift_deg: (0.05, 0.05),
            ..CellSpec::default()
        },
    );
    let (tile, col) = edge_tile_at(LatLon {
        lat: 40.07,
        lon: -73.95,
    });
    let tb = tile_bounds(tile);
    let kap_b = Bounds {
        south: tb.south - 0.01,
        west: tb.west - 0.01,
        north: tb.north + 0.01,
        east: tb.east + 0.01,
    };
    solid_kap(&d.path().join("middle.kap"), kap_b, [0, 0, 255], 20_000);
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let r = TileRenderer::new(Arc::new(rep.catalog), QuiltSettings::default());

    let (cells, clip_out) = r.vector_cells_for(tile);
    let names: Vec<&str> = cells.iter().map(|c| c.info().name.as_str()).collect();
    assert_eq!(names, ["COARSE", "FINE"]);
    // The KAP cuts only cells coarser than 1:20 000.
    assert_eq!(clip_out.len(), 1);
    assert_eq!(clip_out[0].scale, 20_000);

    // The raster tile: the KAP where the fine cell does not cover, sea
    // (the fine cell's place) where it does.
    let img = decode(&r.render_png(tile, ColourMode::Day).unwrap());
    assert_eq!(img.get_pixel(col - 4, 128).0, [0, 0, 255, 255]);
    assert_eq!(img.get_pixel(col + 4, 128).0, sea(ColourMode::Day));
}

fn many_cells(dir: &Path, n: usize) {
    for i in 0..n {
        write_cell(
            &dir.join(format!("C{i}.000")),
            CellSpec {
                name: format!("C{i}"),
                shift_deg: (i as f64 * 0.2, 0.0),
                ..CellSpec::default()
            },
        );
    }
}

/// The z14 tile over cell `i` of [`many_cells`].
fn cell_tile(i: usize) -> TileId {
    let at = LatLon {
        lat: 40.05 + i as f64 * 0.2,
        lon: -73.95,
    };
    let (wx, wy) = lonlat_to_world_px(at, 14);
    TileId {
        z: 14,
        x: (wx / 256.0) as u32,
        y: (wy / 256.0) as u32,
    }
}

#[test]
fn prepared_cell_cache_is_bounded() {
    let d = tempfile::tempdir().unwrap();
    let charts = d.path().join("charts");
    fs::create_dir(&charts).unwrap();
    many_cells(&charts, 8);
    // Find the size of one cell first.
    let one = EncChart::open(&charts.join("C0.000"), &d.path().join("p0")).unwrap();
    let cell_bytes = one.prepared().unwrap().estimated_bytes();
    assert!(cell_bytes > 0);
    let budget = cell_bytes * 5 / 2;

    let mut opts = ScanOptions::new(d.path().join("prepared"));
    opts.cell_cache_bytes = budget;
    let rep = Catalog::scan_with_options(std::slice::from_ref(&charts), &opts);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.catalog.charts().len(), 8);
    let r = TileRenderer::new(Arc::new(rep.catalog), QuiltSettings::default());
    let mut cache = None;
    for i in 0..8 {
        let (cells, _) = r.vector_cells_for(cell_tile(i));
        assert_eq!(cells.len(), 1, "cell {i}");
        let v = cells[0].as_vector().unwrap();
        assert_eq!(v.prepared().unwrap().cell.name, format!("C{i}"));
        let c = v.cache();
        assert!(c.held_bytes() <= budget, "{} > {budget}", c.held_bytes());
        assert!(c.held_bytes() >= cell_bytes);
        cache = Some(c.clone());
    }
    let cache = cache.unwrap();
    assert_eq!(cache.budget_bytes(), budget);
    assert!(cache.held_cells() <= 2);
}

#[test]
fn evicted_cell_reloads() {
    let d = tempfile::tempdir().unwrap();
    let charts = d.path().join("charts");
    fs::create_dir(&charts).unwrap();
    many_cells(&charts, 2);
    let one = EncChart::open(&charts.join("C0.000"), &d.path().join("p0")).unwrap();
    let cell_bytes = one.prepared().unwrap().estimated_bytes();
    // Room for one cell only.
    let mut opts = ScanOptions::new(d.path().join("prepared"));
    opts.cell_cache_bytes = cell_bytes * 3 / 2;
    let rep = Catalog::scan_with_options(std::slice::from_ref(&charts), &opts);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let r = TileRenderer::new(Arc::new(rep.catalog), QuiltSettings::default());
    let chart = |i: usize| r.vector_cells_for(cell_tile(i)).0[0].clone();
    let (a, b) = (chart(0), chart(1));
    let (a, b) = (a.as_vector().unwrap(), b.as_vector().unwrap());
    let a1 = a.prepared().unwrap();
    let b1 = b.prepared().unwrap();
    assert_eq!(b1.cell.name, "C1");
    assert_eq!(a.cache().held_cells(), 1, "loading C1 evicted C0");
    let a2 = a.prepared().unwrap();
    assert!(!Arc::ptr_eq(&a1, &a2), "C0 was loaded again");
    assert_eq!(a1.cell, a2.cell);
    // A cell that can no longer be loaded is an error naming the file, not
    // a panic; the other cell still loads.
    fs::remove_file(charts.join("C1.000")).unwrap();
    let Err(err) = b.prepared() else {
        panic!("C1 loaded without its file");
    };
    assert!(err.to_string().contains("C1.000"), "{err}");
    assert!(a.prepared().is_ok());
}

/// A z16-only MBTiles pack with no bounds metadata (so it claims the whole
/// world) and one tile, at the world's top left corner.
fn sparse_pack(path: &Path) {
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE metadata (name TEXT, value TEXT);
         CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);",
    )
    .unwrap();
    let img = image::RgbaImage::from_pixel(256, 256, image::Rgba([0, 255, 0, 255]));
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let row = (1u32 << 16) - 1; // TMS row of XYZ y = 0
    db.execute(
        "INSERT INTO tiles VALUES (16, 0, ?1, ?2)",
        rusqlite::params![row, png.into_inner()],
    )
    .unwrap();
}

#[test]
fn sparse_tile_pack_does_not_cut_enc() {
    let d = tempfile::tempdir().unwrap();
    enc(&d.path().join("cell.000"), "CELL", 20_000);
    sparse_pack(&d.path().join("sparse.mbtiles"));
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let r = TileRenderer::new(Arc::new(rep.catalog), QuiltSettings::default());
    let (tile, _) = edge_tile();
    // The pack (1:8 530) is finer than the ENC, but a tile pack is an
    // underlay (ruling R22): it never cuts the vector layer.
    let (cells, clip_out) = r.vector_cells_for(tile);
    let kinds: Vec<ChartKind> = cells.iter().map(|c| c.info().kind).collect();
    assert_eq!(kinds, [ChartKind::Enc]);
    assert!(clip_out.is_empty(), "{clip_out:?}");
}

// Scanning from metadata, update files.

/// The `.dpc` files in `dir`.
fn dpc_files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "dpc"))
        .collect()
}

/// Keep the `.dpc`'s prefix (magic, version, meta length, meta) and put
/// garbage where the cell was.
fn garble_cell_part(dpc: &Path) {
    let bytes = fs::read(dpc).unwrap();
    let meta_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut out = bytes[..16 + meta_len].to_vec();
    assert!(out.len() < bytes.len());
    out.extend_from_slice(b"not a cell at all");
    fs::write(dpc, out).unwrap();
}

/// Replace `path` with zeros of the same size and mtime: it no longer
/// parses, but looks unchanged to a size + mtime check.
fn blank_keeping_stat(path: &Path) {
    let meta = fs::metadata(path).unwrap();
    fs::write(path, vec![0u8; meta.len() as usize]).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(meta.modified().unwrap())
        .unwrap();
}

fn update(path: &Path, edition: u32, update: u32, records: Vec<UpdateRecord>) {
    write_update(
        path,
        &UpdateSpec {
            name: "DH5TEST1".into(),
            edition,
            update,
            records,
        },
    );
}

#[test]
fn scan_does_not_decode_features() {
    let d = tempfile::tempdir().unwrap();
    let charts = d.path().join("charts");
    fs::create_dir(&charts).unwrap();
    let base = charts.join("DH5TEST1.000");
    enc(&base, "DH5TEST1", 22_000);
    let opts = ScanOptions::new(d.path().join("prepared"));
    let rep = Catalog::scan_with_options(std::slice::from_ref(&charts), &opts);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    // Neither the cell part of the `.dpc` nor the source can be decoded
    // now; only the metadata at the head of the `.dpc` is still good.
    for dpc in dpc_files(&opts.prepared_dir) {
        garble_cell_part(&dpc);
    }
    blank_keeping_stat(&base);

    let rep = Catalog::scan_with_options(std::slice::from_ref(&charts), &opts);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let infos = rep.catalog.charts();
    assert_eq!(infos.len(), 1);
    assert_eq!(infos[0].kind, ChartKind::Enc);
    assert_eq!(infos[0].name, "DH5TEST1");
    assert_eq!(infos[0].scale, 22_000);
}

#[test]
fn update_issue_reported_and_cell_loaded() {
    let d = tempfile::tempdir().unwrap();
    enc(&d.path().join("DH5TEST1.000"), "DH5TEST1", 22_000);
    fs::write(d.path().join("DH5TEST1.001"), b"not an update file").unwrap();

    let rep = scan(d.path());
    assert_eq!(rep.catalog.charts().len(), 1);
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    let (path, err) = &rep.errors[0];
    assert_eq!(path, &d.path().join("DH5TEST1.001"));
    assert!(matches!(err, ChartError::Corrupt(_)), "{err:?}");
    let msg = err.to_string();
    assert!(msg.contains("DH5TEST1.001"), "{msg}");
    assert!(msg.contains("may be out of date"), "{msg}");
    let v = rep.catalog.charts()[0].clone();
    assert_eq!(v.kind, ChartKind::Enc);
}

#[test]
fn new_edition_ignores_old_updates() {
    let d = tempfile::tempdir().unwrap();
    write_cell(
        &d.path().join("DH5TEST1.000"),
        CellSpec {
            edition: 8,
            ..CellSpec::default()
        },
    );
    update(&d.path().join("DH5TEST1.001"), 7, 1, Vec::new());

    let opts = ScanOptions::new(d.path().join("prepared"));
    let rep = Catalog::scan_with_options(&[d.path().to_path_buf()], &opts);
    assert_eq!(rep.catalog.charts().len(), 1);
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    assert_eq!(rep.errors[0].0, d.path().join("DH5TEST1.001"));
    let r = TileRenderer::new(Arc::new(rep.catalog), QuiltSettings::default());
    let (cells, _) = r.vector_cells_for(edge_tile().0);
    let v = cells[0].as_vector().unwrap();
    assert_eq!(v.meta().edition, 8);
    assert_eq!(v.prepared().unwrap().cell.edition, 8);
}

#[test]
fn scan_applies_updates() {
    let d = tempfile::tempdir().unwrap();
    enc(&d.path().join("DH5TEST1.000"), "DH5TEST1", 22_000);
    update(
        &d.path().join("DH5TEST1.001"),
        7,
        1,
        vec![UpdateRecord::DeleteFeature {
            rcid: BOYLAT_RCID,
            rver: 2,
        }],
    );

    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let r = TileRenderer::new(Arc::new(rep.catalog), QuiltSettings::default());
    let (cells, _) = r.vector_cells_for(edge_tile().0);
    let v = cells[0].as_vector().unwrap();
    assert_eq!(v.meta().update, 1);
    let p = v.prepared().unwrap();
    assert_eq!(p.cell.update, 1);
    assert!(p.cell.features.iter().all(|f| f.class != "BOYLAT"));
    assert!(p.cell.features.iter().any(|f| f.class == "DEPARE"));
}

/// A chart folder that cannot be read leaves the scan incomplete; a scan
/// that reads every folder is complete.
#[test]
fn unreadable_folder_marks_scan_incomplete() {
    let d = tempfile::tempdir().unwrap();
    enc(&d.path().join("DH5TEST1.000"), "DH5TEST1", 22_000);
    assert!(scan(d.path()).complete);
    let missing = d.path().join("not-there");
    let rep = Catalog::scan(&[d.path().to_path_buf(), missing]);
    assert!(!rep.complete);
    assert_eq!(rep.catalog.charts().len(), 1);
}

#[test]
fn covers_nothing_cell_has_no_coverage_but_is_selected() {
    let d = tempfile::tempdir().unwrap();
    write_cell(
        &d.path().join("WIDE.000"),
        CellSpec {
            name: "WIDE".into(),
            compilation_scale: 20_000,
            coverage_override: Some(vec![
                (10.0, -170.0),
                (10.0, -50.0),
                (11.0, 70.0),
                (10.0, -170.0),
            ]),
            ..CellSpec::default()
        },
    );
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let infos = rep.catalog.charts();
    assert_eq!(infos.len(), 1);
    assert_eq!(
        (infos[0].bounds.west, infos[0].bounds.east),
        (-180.0, 180.0)
    );
    let r = TileRenderer::new(Arc::new(rep.catalog), QuiltSettings::default());
    let (cells, _) = r.vector_cells_for(tile_at_lonlat(10.5, 20.0, 16));
    assert_eq!(cells.len(), 1, "the wide cell is chosen in its band");
    let (cells, _) = r.vector_cells_for(tile_at_lonlat(-40.0, 20.0, 16));
    assert!(cells.is_empty(), "not outside its band");
    // Its coverage is empty (no raster mask), not its bounds rectangle.
    let chart = EncChart::open(&d.path().join("WIDE.000"), &d.path().join("cache")).unwrap();
    assert!(chart.coverage().is_empty());
}

fn tile_at_lonlat(lat: f64, lon: f64, z: u8) -> TileId {
    let (x, y) = lonlat_to_world_px(LatLon { lat, lon }, z);
    TileId {
        z,
        x: (x / 256.0) as u32,
        y: (y / 256.0) as u32,
    }
}

#[test]
fn enc_across_180_is_chosen_on_both_sides() {
    let d = tempfile::tempdir().unwrap();
    write_cell(
        &d.path().join("X180.000"),
        CellSpec {
            name: "X180".into(),
            shift_deg: (-57.0, 253.95),
            ..CellSpec::default()
        },
    );
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let quilt = rep.catalog.quilt(QuiltSettings::default());
    for lon in [179.97, -179.97] {
        let at = LatLon { lat: -16.95, lon };
        let (x, y) = lonlat_to_world_px(at, 12);
        let tile = TileId {
            z: 12,
            x: (x / 256.0) as u32,
            y: (y / 256.0) as u32,
        };
        let names: Vec<String> = rep
            .catalog
            .charts_for(tile, &quilt)
            .iter()
            .map(|c| c.info().name.clone())
            .collect();
        assert!(names.iter().any(|n| n == "X180"), "lon {lon}: {names:?}");
    }
}

fn counted_load<'a>(
    path: &'a Path,
    dir: &'a Path,
    calls: &'a std::sync::atomic::AtomicUsize,
) -> impl FnOnce() -> Result<dhruva_s57::PreparedCell, ChartError> + 'a {
    move || {
        calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        dhruva_s57::open_prepared(path, dir).map_err(ChartError::from)
    }
}

#[test]
fn version_is_part_of_key() {
    use std::sync::atomic::AtomicUsize;
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("A.000");
    enc(&p, "A", 50_000);
    let prep = d.path().join("prep");
    let cache = dhruva_charts::PreparedCache::new(prep.clone(), 64 << 20);
    let calls = AtomicUsize::new(0);
    let n = || calls.load(std::sync::atomic::Ordering::SeqCst);
    let a1 = cache
        .get_or_load(&p, 1, counted_load(&p, &prep, &calls))
        .unwrap();
    assert_eq!(n(), 1);
    let a2 = cache
        .get_or_load(&p, 2, counted_load(&p, &prep, &calls))
        .unwrap();
    assert_eq!(n(), 2, "a new version loads again");
    assert!(!Arc::ptr_eq(&a1, &a2));
    let a2b = cache
        .get_or_load(&p, 2, counted_load(&p, &prep, &calls))
        .unwrap();
    assert_eq!(n(), 2, "the same version is served from memory");
    assert!(Arc::ptr_eq(&a2, &a2b));
    // `get` is version 0, a key of its own.
    cache.get(&p).unwrap();
    assert_eq!(cache.held_cells(), 3);
}

#[test]
fn old_version_ages_out_by_bytes() {
    use std::sync::atomic::AtomicUsize;
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("A.000");
    enc(&p, "A", 50_000);
    let prep = d.path().join("prep");
    let cell_bytes = dhruva_s57::open_prepared(&p, &prep)
        .unwrap()
        .estimated_bytes();
    // Room for one cell only.
    let budget = cell_bytes * 3 / 2;
    let cache = dhruva_charts::PreparedCache::new(prep.clone(), budget);
    let calls = AtomicUsize::new(0);
    let n = || calls.load(std::sync::atomic::Ordering::SeqCst);
    cache
        .get_or_load(&p, 1, counted_load(&p, &prep, &calls))
        .unwrap();
    assert_eq!(cache.held_cells(), 1);
    // Version 1 stays until the budget needs the room.
    cache
        .get_or_load(&p, 1, counted_load(&p, &prep, &calls))
        .unwrap();
    assert_eq!(n(), 1);
    cache
        .get_or_load(&p, 2, counted_load(&p, &prep, &calls))
        .unwrap();
    assert_eq!(cache.held_cells(), 1, "version 1 aged out");
    assert!(cache.held_bytes() <= budget);
    cache
        .get_or_load(&p, 1, counted_load(&p, &prep, &calls))
        .unwrap();
    assert_eq!(n(), 3, "version 1 had to be loaded again");
}

#[test]
fn loader_panic_is_error_named() {
    let d = tempfile::tempdir().unwrap();
    let cache = dhruva_charts::PreparedCache::new(d.path().join("prep"), 64 << 20);
    let p = d.path().join("W.000");
    let Err(err) = cache.get_or_load(&p, 3, || panic!("bad cell")) else {
        panic!("a panicking loader gave a cell");
    };
    assert!(matches!(err, ChartError::Panicked(_)), "{err:?}");
    assert!(err.to_string().contains("W.000"), "{err}");
    assert_eq!(cache.held_cells(), 0);
    // A loader error is named too, and nothing is kept.
    let Err(err) = cache.get_or_load(&p, 3, || Err(ChartError::Corrupt("x".into()))) else {
        panic!("a failing loader gave a cell");
    };
    assert!(err.to_string().contains("W.000"), "{err}");
}

// CM93 under every chart: what cuts it.

/// An empty CM93 set in `dir/cm93set` (opening reads no cell).
fn cm93_set(dir: &Path) -> Arc<dyn ChartSource> {
    let root = dir.join("cm93set");
    fs::create_dir_all(&root).unwrap();
    let dict = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dhruva-cm93/tests/data/dict");
    let cache = dhruva_charts::PreparedCache::new(dir.join("cm93prep"), 1 << 20);
    Arc::new(dhruva_charts::Cm93Set::open(&root, &dict, &cache).unwrap())
}

/// A renderer over `charts` plus, when `with_cm93`, a CM93 set.
fn renderer_with(charts: &Path, with_cm93: bool, set_dir: &Path) -> TileRenderer {
    let rep = scan(charts);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let mut cat = rep.catalog;
    if with_cm93 {
        cat.add(cm93_set(set_dir));
    }
    TileRenderer::new(Arc::new(cat), QuiltSettings::default())
}

fn kinds(cells: &[Arc<dyn ChartSource>]) -> Vec<ChartKind> {
    cells.iter().map(|c| c.info().kind).collect()
}

#[test]
fn pack_in_clip_out_only_with_cm93() {
    let d = tempfile::tempdir().unwrap();
    let charts = d.path().join("charts");
    fs::create_dir(&charts).unwrap();
    enc(&charts.join("cell.000"), "CELL", 20_000);
    sparse_pack(&charts.join("sparse.mbtiles"));
    let (tile, _) = edge_tile();

    let r = renderer_with(&charts, false, d.path());
    let (cells, clip_out) = r.vector_cells_for(tile);
    assert_eq!(kinds(&cells), [ChartKind::Enc]);
    assert!(clip_out.is_empty(), "no CM93: no pack cuts: {clip_out:?}");

    let r = renderer_with(&charts, true, d.path());
    let (cells, clip_out) = r.vector_cells_for(tile);
    assert_eq!(kinds(&cells), [ChartKind::Cm93, ChartKind::Enc]);
    assert_eq!(clip_out.len(), 1, "{clip_out:?}");
    assert_eq!(clip_out[0].scale, dhruva_s57::PACK_OVER_CM93_RANK);
    // Rank: the pack cuts CM93 but sits under the ENC.
    assert!(clip_out[0].scale > 20_000 && clip_out[0].scale < dhruva_s57::CM93_RANK);
}

#[test]
fn cm93_alone_with_a_pack_and_a_kap() {
    let d = tempfile::tempdir().unwrap();
    let charts = d.path().join("charts");
    fs::create_dir(&charts).unwrap();
    let (tile, _) = edge_tile();
    let tb = tile_bounds(tile);
    let kap_b = Bounds {
        south: tb.south - 0.01,
        west: tb.west - 0.01,
        north: tb.north + 0.01,
        east: tb.east + 0.01,
    };
    solid_kap(&charts.join("k.kap"), kap_b, [0, 0, 255], 20_000);
    sparse_pack(&charts.join("sparse.mbtiles"));
    let r = renderer_with(&charts, true, d.path());
    let (cells, clip_out) = r.vector_cells_for(tile);
    assert_eq!(kinds(&cells), [ChartKind::Cm93]);
    let mut scales: Vec<u32> = clip_out.iter().map(|c| c.scale).collect();
    scales.sort_unstable();
    assert_eq!(scales, [20_000, dhruva_s57::PACK_OVER_CM93_RANK]);
    // Without the set there is no vector layer at all.
    let r = renderer_with(&charts, false, d.path());
    let (cells, clip_out) = r.vector_cells_for(tile);
    assert!(cells.is_empty() && clip_out.is_empty());
}

#[test]
fn kap_coarser_than_every_enc_cuts_cm93() {
    let d = tempfile::tempdir().unwrap();
    let charts = d.path().join("charts");
    fs::create_dir(&charts).unwrap();
    let (tile, _) = edge_tile();
    let tb = tile_bounds(tile);
    let kap_b = Bounds {
        south: tb.south - 0.01,
        west: tb.west - 0.01,
        north: tb.north + 0.01,
        east: tb.east + 0.01,
    };
    solid_kap(&charts.join("coarse.kap"), kap_b, [0, 0, 255], 50_000);
    enc(&charts.join("cell.000"), "CELL", 20_000);

    let r = renderer_with(&charts, false, d.path());
    let (_, clip_out) = r.vector_cells_for(tile);
    assert!(clip_out.is_empty(), "coarser than the ENC: no cut");

    let r = renderer_with(&charts, true, d.path());
    let (cells, clip_out) = r.vector_cells_for(tile);
    assert_eq!(kinds(&cells), [ChartKind::Cm93, ChartKind::Enc]);
    // The KAP cuts CM93; the builder cuts only cells coarser than 1:50 000,
    // so the finer ENC is untouched.
    assert_eq!(clip_out.len(), 1, "{clip_out:?}");
    assert_eq!(clip_out[0].scale, 50_000);
}

#[test]
fn overlay_pack_does_not_cut_cm93() {
    let d = tempfile::tempdir().unwrap();
    let charts = d.path().join("charts");
    fs::create_dir(&charts).unwrap();
    enc(&charts.join("cell.000"), "CELL", 20_000);
    let db = rusqlite::Connection::open(charts.join("over.mbtiles")).unwrap();
    db.execute_batch(
        "CREATE TABLE metadata (name TEXT, value TEXT);
         CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);
         INSERT INTO metadata VALUES ('type', 'overlay');",
    )
    .unwrap();
    drop(db);
    let (tile, _) = edge_tile();
    let r = renderer_with(&charts, true, d.path());
    assert!(r.has_overlay_packs());
    let (cells, clip_out) = r.vector_cells_for(tile);
    assert_eq!(kinds(&cells), [ChartKind::Cm93, ChartKind::Enc]);
    assert!(clip_out.is_empty(), "{clip_out:?}");
}

#[test]
fn raster_tile_identical_with_cm93() {
    let d = tempfile::tempdir().unwrap();
    let charts = d.path().join("charts");
    fs::create_dir(&charts).unwrap();
    let (tile, _) = edge_tile();
    let tb = tile_bounds(tile);
    let kap_b = Bounds {
        south: tb.south - 0.01,
        west: tb.west - 0.01,
        north: tb.north + 0.01,
        east: (tb.west + tb.east) / 2.0,
    };
    solid_kap(&charts.join("k.kap"), kap_b, [0, 0, 255], 30_000);
    enc(&charts.join("cell.000"), "CELL", 20_000);
    sparse_pack(&charts.join("sparse.mbtiles"));
    for mode in [ColourMode::Day, ColourMode::Night] {
        let a = renderer_with(&charts, false, d.path())
            .render_png(tile, mode)
            .unwrap();
        let b = renderer_with(&charts, true, d.path())
            .render_png(tile, mode)
            .unwrap();
        assert_eq!(a, b);
    }
}

#[test]
fn hidden_cm93_is_not_a_vector_cell() {
    let d = tempfile::tempdir().unwrap();
    let charts = d.path().join("charts");
    fs::create_dir(&charts).unwrap();
    enc(&charts.join("cell.000"), "CELL", 20_000);
    sparse_pack(&charts.join("sparse.mbtiles"));
    let rep = scan(&charts);
    let mut cat = rep.catalog;
    let set = cm93_set(d.path());
    cat.add(set.clone());
    let r = TileRenderer::new(
        Arc::new(cat),
        QuiltSettings {
            hidden: std::collections::HashSet::from([set.info().path.clone()]),
            ..QuiltSettings::default()
        },
    );
    let (cells, clip_out) = r.vector_cells_for(edge_tile().0);
    assert_eq!(kinds(&cells), [ChartKind::Enc]);
    assert!(clip_out.is_empty());
}
