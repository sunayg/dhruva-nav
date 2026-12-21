// SPDX-License-Identifier: GPL-3.0-or-later

//! Quilt selection: which charts a tile draws at a zoom (OpenCPN scale ranges).

use dhruva_charts::quilt::{
    ChartGroup, GroupElement, Quilt, QuiltSettings, in_group, pack_starts_on, starting_off,
    view_scale,
};
use dhruva_charts::{Catalog, ChartError, ChartInfo, ChartKind, ChartSource};
use dhruva_core::{Bounds, ColourMode, LatLon, TileId, lonlat_to_world_px};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A KAP or base map: uses the trait's default `min_draw_zoom`.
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

/// A tile pack with its own draw limit, tile count and coarsest level.
struct FakePack {
    info: ChartInfo,
    min_zoom: u8,
    tiles: Option<u64>,
    coarsest: u32,
}

impl ChartSource for FakePack {
    fn info(&self) -> &ChartInfo {
        &self.info
    }
    fn min_draw_zoom(&self) -> u8 {
        self.min_zoom
    }
    fn tile_count(&self) -> Option<u64> {
        self.tiles
    }
    fn coarsest_scale(&self) -> u32 {
        self.coarsest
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

fn world() -> Bounds {
    Bounds {
        south: -80.0,
        west: -180.0,
        north: 80.0,
        east: 180.0,
    }
}

fn info(name: &str, kind: ChartKind, scale: u32, bounds: Bounds) -> ChartInfo {
    ChartInfo {
        path: PathBuf::from(format!("/charts/{name}")),
        name: name.into(),
        kind,
        bounds,
        scale,
    }
}

fn bsb(scale: u32) -> Arc<dyn ChartSource> {
    bsb_at(scale, world())
}

fn bsb_at(scale: u32, bounds: Bounds) -> Arc<dyn ChartSource> {
    Arc::new(Fake(info(
        &format!("{scale}.kap"),
        ChartKind::Bsb,
        scale,
        bounds,
    )))
}

fn fake_pack(name: &str, scale: u32, min_zoom: u8, tiles: u64) -> FakePack {
    FakePack {
        info: info(name, ChartKind::MbTiles, scale, world()),
        min_zoom,
        tiles: Some(tiles),
        coarsest: scale,
    }
}

fn pack(scale: u32, min_zoom: u8, tiles: u64) -> Arc<dyn ChartSource> {
    Arc::new(fake_pack(
        &format!("{scale}.mbtiles"),
        scale,
        min_zoom,
        tiles,
    ))
}

fn basemap(name: &str) -> Arc<dyn ChartSource> {
    Arc::new(Fake(info(name, ChartKind::Basemap, u32::MAX, world())))
}

/// What a catalog passes: charts that can draw at `z`.
fn drawable(all: &[Arc<dyn ChartSource>], z: u8) -> Vec<Arc<dyn ChartSource>> {
    all.iter()
        .filter(|c| z >= c.min_draw_zoom())
        .cloned()
        .collect()
}

fn quilt(all: &[Arc<dyn ChartSource>], detail: i8) -> Quilt {
    Quilt::new(
        all,
        QuiltSettings {
            detail,
            ..QuiltSettings::default()
        },
    )
}

fn scales(all: &[Arc<dyn ChartSource>], z: u8, detail: i8) -> Vec<u32> {
    quilt(all, detail)
        .select(&drawable(all, z), z)
        .iter()
        .map(|c| c.info().scale)
        .collect()
}

#[test]
fn view_scale_halves_per_zoom() {
    assert_eq!(view_scale(0), 559_082_264.0);
    assert_eq!(view_scale(10), 559_082_264.0 / 1024.0);
}

#[test]
fn most_detailed_fitting_chart_is_reference() {
    let all = [bsb(20_000), bsb(80_000), bsb(350_000)];
    assert_eq!(scales(&all, 15, 0), vec![350_000, 80_000, 20_000]);
    assert_eq!(scales(&all, 13, 0), vec![350_000, 80_000]);
    assert_eq!(scales(&all, 11, 0), vec![350_000]);
}

#[test]
fn detailed_chart_hidden_until_in_range() {
    let all = [bsb(12_000)];
    assert!(scales(&all, 10, 0).is_empty());
    assert_eq!(scales(&all, 15, 0), vec![12_000]);
}

#[test]
fn least_detailed_kept_far_out() {
    // No integer zoom gives exactly 23x a round scale, so pick the scale
    // that is 1/23 of the z8 view scale.
    let s = (view_scale(8) / 23.0) as u32;
    let all = [bsb(s)];
    assert_eq!(scales(&all, 8, 0), vec![s]);
    // ...but not past 24x (+5 %).
    assert!(scales(&all, 7, 0).is_empty());
}

#[test]
fn hole_falls_back_to_coarser_chart_overzoomed() {
    // 1:20k inside 1:350k: at z13 (view ~68k) neither range holds the view
    // (20k only from ~21k, 350k only down to 87.5k); the coarser chart is
    // drawn overzoomed instead of nothing, and the 20k is not shown early.
    let all = [bsb(20_000), bsb(350_000)];
    assert_eq!(scales(&all, 13, 0), vec![350_000]);
    assert_eq!(scales(&all, 15, 0), vec![350_000, 20_000]);
}

#[test]
fn no_hole_at_detail_extremes() {
    let sets: Vec<Vec<Arc<dyn ChartSource>>> = vec![
        vec![bsb(20_000), bsb(80_000), bsb(350_000)],
        vec![bsb(20_000), bsb(40_000), bsb(80_000)],
        vec![bsb(12_000), bsb(1_500_000)],
        vec![bsb(20_000), pack(8_530, 0, 100)],
        vec![pack(8_530, 0, 100), pack(34_120, 0, 100)],
    ];
    for detail in [-5i8, 0, 5] {
        for set in &sets {
            for z in 6..=18u8 {
                let q = quilt(set, detail);
                let kaps = set.iter().any(|c| c.info().kind == ChartKind::Bsb);
                let cands = drawable(set, z);
                // "Can draw": its usable range reaches out this far.
                let can = cands.iter().any(|c| {
                    // Packs beside KAPs get no x24.
                    let k = if c.info().kind == ChartKind::MbTiles {
                        if kaps { 4.0 } else { 96.0 }
                    } else {
                        16f64.powf(f64::from(detail) / 5.0).clamp(0.2, 16.0) * 24.0
                    };
                    view_scale(z) < f64::from(c.info().scale) * k
                });
                if can {
                    assert!(
                        !q.select(&cands, z).is_empty(),
                        "hole at z{z}, detail {detail}, set {:?}",
                        set.iter().map(|c| c.info().scale).collect::<Vec<_>>()
                    );
                }
            }
        }
    }
}

#[test]
fn mbtiles_never_selected_below_min_draw_zoom() {
    // Alone, its range (x24) would reach z10.
    let all = [pack(8_530, 12, 100)];
    assert!(scales(&all, 11, 0).is_empty());
    assert_eq!(scales(&all, 12, 0), vec![8_530]);
}

#[test]
fn big_mbtiles_pack_cut_off_far_out() {
    assert!(scales(&[pack(8_530, 8, 8_710)], 10, 0).is_empty());
    assert_eq!(scales(&[pack(8_530, 8, 300)], 10, 0), vec![8_530]);
}

#[test]
fn cut_off_uses_packs_coarsest_level() {
    // A z12..z16 pack: z10 is within 20x of its z12 level, so it is kept.
    let mut f = fake_pack("multi.mbtiles", 8_530, 0, 8_710);
    f.coarsest = 8_530 << 4;
    let p: Arc<dyn ChartSource> = Arc::new(f);
    assert_eq!(scales(&[p], 10, 0), vec![8_530]);
}

#[test]
fn basemap_always_first() {
    let all = [bsb(20_000), basemap("shp"), bsb(350_000)];
    for z in [2u8, 11, 15, 20] {
        let s = quilt(&all, 0).select(&drawable(&all, z), z);
        assert_eq!(s[0].info().kind, ChartKind::Basemap, "z{z}");
        assert!(s[1..].iter().all(|c| c.info().kind != ChartKind::Basemap));
    }
    // Far out, the base map alone.
    assert_eq!(scales(&all, 2, 0), vec![u32::MAX]);
}

#[test]
fn pack_beside_kap_has_no_far_reach() {
    // Beside a KAP only the KAP gets x24: the z16 pack shows from
    // 8530 x 4 (+5 %), i.e. z14, not from z10.
    let all = [bsb(350_000), pack(8_530, 0, 100)];
    assert!(scales(&all, 14, 0).contains(&8_530));
    assert!(!scales(&all, 13, 0).contains(&8_530));
    assert!(scales(&all, 13, 0).contains(&350_000));
}

#[test]
fn packs_beside_kap_stay_when_zoomed_far_in() {
    // Four 1:8530 packs and a more detailed KAP: zooming in past the packs'
    // own max (2132) must not drop any of them.
    let mut all: Vec<Arc<dyn ChartSource>> = (1..=4)
        .map(|i| Arc::new(fake_pack(&format!("p{i}.mbtiles"), 8_530, 0, 100)) as _)
        .collect();
    all.push(bsb(5_000));
    for z in [19u8, 20] {
        assert_eq!(
            scales(&all, z, 0),
            vec![8_530, 8_530, 8_530, 8_530, 5_000],
            "z{z}"
        );
    }
}

#[test]
fn kap_has_no_zoom_gap_limit() {
    // The x24 range alone bounds how far out a KAP draws.
    let s = (view_scale(8) / 23.0) as u32;
    let kap = bsb(s);
    assert_eq!(kap.min_draw_zoom(), 0);
    let mut cat = Catalog::default();
    cat.add(kap);
    let q = cat.quilt(QuiltSettings::default());
    assert_eq!(cat.charts_for(tile_at(1.0, 1.0, 8), &q).len(), 1);
}

fn tile_at(lat: f64, lon: f64, z: u8) -> TileId {
    let (x, y) = lonlat_to_world_px(LatLon { lat, lon }, z);
    TileId {
        z,
        x: (x / 256.0) as u32,
        y: (y / 256.0) as u32,
    }
}

#[test]
fn coarsest_of_kind_is_decided_per_chart_not_per_tile() {
    // A 1:80k chart partly under a 1:1.5M chart: whether it is drawn must
    // not depend on whether the tile also holds the 1.5M (no seams).
    let b80 = Bounds {
        south: 0.0,
        west: 0.0,
        north: 2.0,
        east: 2.0,
    };
    let b1500 = Bounds {
        south: -5.0,
        west: 1.0,
        north: 5.0,
        east: 10.0,
    };
    let mut cat = Catalog::default();
    cat.add(bsb_at(80_000, b80));
    cat.add(bsb_at(1_500_000, b1500));
    let q = cat.quilt(QuiltSettings::default());
    let has80 = |t: TileId| {
        cat.charts_for(t, &q)
            .iter()
            .any(|c| c.info().scale == 80_000)
    };
    for z in 9..=16u8 {
        let alone = tile_at(1.0, 0.2, z);
        let shared = tile_at(1.0, 1.8, z);
        assert!(
            !cat.charts_for(alone, &q)
                .iter()
                .any(|c| c.info().scale == 1_500_000),
            "z{z}"
        );
        assert!(
            cat.charts_for(shared, &q)
                .iter()
                .any(|c| c.info().scale == 1_500_000),
            "z{z}"
        );
        assert_eq!(has80(alone), has80(shared), "z{z}");
        // Not the coarsest of its kind, so no x24; hole filling against the
        // 1.5M doubles its reach (160k), so from z12 (view 136k).
        assert_eq!(has80(alone), z >= 12, "z{z}");
    }
}

#[test]
fn default_settings() {
    let s = QuiltSettings::default();
    assert_eq!(s.detail, 0);
    assert!(s.group.is_none() && s.hidden.is_empty());
}

fn group(elements: Vec<(&str, Vec<&str>)>) -> ChartGroup {
    ChartGroup {
        id: "g".into(),
        name: "g".into(),
        elements: elements
            .into_iter()
            .map(|(p, ex)| GroupElement {
                path: PathBuf::from(p),
                excluded: ex.into_iter().map(PathBuf::from).collect(),
            })
            .collect(),
    }
}

#[test]
fn chart_under_folder_element_is_in_group() {
    let g = group(vec![("/x/CMAP", vec![])]);
    assert!(in_group(Path::new("/x/CMAP/a.mbtiles"), &g));
    assert!(in_group(Path::new("/x/CMAP/deep/b.kap"), &g));
    assert!(!in_group(Path::new("/x/other/a.kap"), &g));
}

#[test]
fn single_chart_element() {
    let g = group(vec![("/x/one.kap", vec![])]);
    assert!(in_group(Path::new("/x/one.kap"), &g));
    assert!(!in_group(Path::new("/x/two.kap"), &g));
}

#[test]
fn excluded_subfolder_left_out() {
    let g = group(vec![("/x/CMAP", vec!["/x/CMAP/old", "/x/CMAP/skip.kap"])]);
    assert!(in_group(Path::new("/x/CMAP/a.kap"), &g));
    assert!(!in_group(Path::new("/x/CMAP/old/a.kap"), &g));
    assert!(!in_group(Path::new("/x/CMAP/skip.kap"), &g));
}

#[test]
fn prefix_lookalike_folder_not_included() {
    let g = group(vec![("/x/CMAP", vec![])]);
    assert!(!in_group(Path::new("/x/CMAP2/a.mbtiles"), &g));
    let g = group(vec![("/x/CMAP", vec!["/x/CMAP/old"])]);
    assert!(in_group(Path::new("/x/CMAP/older/a.kap"), &g));
}

#[test]
fn group_filters_selection_but_keeps_basemap() {
    let mut cat = Catalog::default();
    cat.add(basemap("shp"));
    cat.add(bsb(20_000));
    cat.add(bsb(350_000));
    let q = cat.quilt(QuiltSettings {
        group: Some(group(vec![("/charts/350000.kap", vec![])])),
        ..QuiltSettings::default()
    });
    let t = tile_at(1.0, 1.0, 15);
    let got: Vec<u32> = cat
        .charts_for(t, &q)
        .iter()
        .map(|c| c.info().scale)
        .collect();
    assert_eq!(got, vec![u32::MAX, 350_000]);
}

#[test]
fn hidden_chart_not_drawn() {
    let mut cat = Catalog::default();
    cat.add(bsb(20_000));
    cat.add(bsb(350_000));
    let q = cat.quilt(QuiltSettings {
        hidden: HashSet::from([PathBuf::from("/charts/20000.kap")]),
        ..QuiltSettings::default()
    });
    let got: Vec<u32> = cat
        .charts_for(tile_at(1.0, 1.0, 15), &q)
        .iter()
        .map(|c| c.info().scale)
        .collect();
    assert_eq!(got, vec![350_000]);
}

#[test]
fn equal_scale_packs_choose_by_group() {
    let mut cat = Catalog::default();
    for n in ["a.mbtiles", "b.mbtiles"] {
        cat.add(Arc::new(fake_pack(n, 8_530, 0, 100)));
    }
    let t = tile_at(1.0, 1.0, 16);
    let names = |s: QuiltSettings| -> Vec<String> {
        let q = cat.quilt(s);
        cat.charts_for(t, &q)
            .iter()
            .map(|c| c.info().name.clone())
            .collect()
    };
    assert_eq!(names(QuiltSettings::default()).len(), 2);
    for (keep, other) in [("a.mbtiles", "b.mbtiles"), ("b.mbtiles", "a.mbtiles")] {
        let got = names(QuiltSettings {
            group: Some(group(vec![(&format!("/charts/{keep}"), vec![])])),
            ..QuiltSettings::default()
        });
        assert_eq!(got, vec![keep.to_string()], "not {other}");
    }
}

// ---- When a pack starts on; the basemap cut ----

/// A tile pack at a given path, bounds and file size.
struct SizedPack {
    info: ChartInfo,
    bytes: Option<u64>,
}

impl ChartSource for SizedPack {
    fn info(&self) -> &ChartInfo {
        &self.info
    }
    fn file_bytes(&self) -> Option<u64> {
        self.bytes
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

fn sized_pack(path: &str, scale: u32, bounds: Bounds, bytes: Option<u64>) -> Arc<dyn ChartSource> {
    Arc::new(SizedPack {
        info: ChartInfo {
            path: PathBuf::from(path),
            name: path.into(),
            kind: ChartKind::MbTiles,
            bounds,
            scale,
        },
        bytes,
    })
}

fn box_at(south: f64, west: f64, north: f64, east: f64) -> Bounds {
    Bounds {
        south,
        west,
        north,
        east,
    }
}

fn pack_info(path: &str) -> ChartInfo {
    sized_pack(path, 50_000, world(), None).info().clone()
}

#[test]
fn pack_alone_starts_on_in_mixed_group() {
    // The KAP is far from the pack.
    let kap = bsb_at(25_000, box_at(10.0, 10.0, 11.0, 11.0));
    let p = sized_pack(
        "/p/sat.mbtiles",
        50_000,
        box_at(40.0, 40.0, 41.0, 41.0),
        None,
    );
    let off = starting_off(&[kap, p], None, &HashSet::new());
    assert!(off.is_empty(), "{off:?}");
}

#[test]
fn pack_over_kap_starts_off() {
    let kap = bsb_at(25_000, box_at(10.0, 10.0, 11.0, 11.0));
    let p = sized_pack(
        "/p/sat.mbtiles",
        50_000,
        box_at(10.5, 10.5, 12.0, 12.0),
        None,
    );
    let off = starting_off(&[kap, p], None, &HashSet::new());
    assert_eq!(off, HashSet::from([PathBuf::from("/p/sat.mbtiles")]));
}

#[test]
fn pack_starts_on_in_packs_only_group() {
    let a = sized_pack("/p/a.mbtiles", 50_000, world(), Some(10 << 20));
    let b = sized_pack("/p/b.mbtiles", 50_000, world(), Some(10 << 20));
    assert!(starting_off(&[a, b], None, &HashSet::new()).is_empty());
    // The rule itself: packs only, a small pack, even with a chart under.
    assert!(pack_starts_on(
        &pack_info("/p/a.mbtiles"),
        Some(10 << 20),
        true,
        true
    ));
    assert!(pack_starts_on(&pack_info("/p/a.mbtiles"), None, true, true));
    // Mixed group, chart under: off.
    assert!(!pack_starts_on(
        &pack_info("/p/a.mbtiles"),
        Some(10 << 20),
        false,
        true
    ));
}

#[test]
fn big_pack_starts_off_even_in_packs_only_group() {
    let i = pack_info("/p/big.mbtiles");
    assert!(!pack_starts_on(&i, Some(5001 << 20), true, true));
    assert!(pack_starts_on(&i, Some(5000 << 20), true, true));
}

#[test]
fn basemap_path_starts_on_any_case() {
    let i = pack_info("/c/BaseMap/x.mbtiles");
    assert!(pack_starts_on(&i, Some(9000 << 20), false, true));
    let kap = bsb(25_000);
    let p = sized_pack("/c/BaseMap/x.mbtiles", 50_000, world(), Some(9000 << 20));
    assert!(starting_off(&[kap, p], None, &HashSet::new()).is_empty());
}

#[test]
fn starting_off_ignores_hidden_charts_and_other_groups() {
    let kap = bsb_at(25_000, box_at(10.0, 10.0, 11.0, 11.0));
    let p = sized_pack(
        "/p/sat.mbtiles",
        50_000,
        box_at(10.5, 10.5, 12.0, 12.0),
        None,
    );
    // The KAP the pack would sit on is hidden: the pack is alone.
    let hidden = HashSet::from([kap.info().path.clone()]);
    assert!(starting_off(&[kap.clone(), p.clone()], None, &hidden).is_empty());
    // The KAP is outside the group: also alone.
    let g = ChartGroup {
        id: "g".into(),
        name: "g".into(),
        elements: vec![GroupElement {
            path: PathBuf::from("/p"),
            excluded: vec![],
        }],
    };
    assert!(starting_off(&[kap, p], Some(&g), &HashSet::new()).is_empty());
}

#[test]
fn basemap_pack_cut_past_four_times_only_over_charts() {
    // Pack scale 50 000: cut when view < 12 500, i.e. zoom 15 (17 066).
    // zoom 16 -> 8 533 < 12 500.
    let zc = 16u8;
    assert!(view_scale(zc) < 12_500.0 && view_scale(zc - 1) > 12_500.0);
    let kap = bsb(10_000);
    let bm = sized_pack("/c/basemap/x.mbtiles", 50_000, world(), None);
    let all = vec![kap.clone(), bm.clone()];
    let q = Quilt::new(&all, QuiltSettings::default());
    let names = |v: Vec<Arc<dyn ChartSource>>| -> Vec<String> {
        v.iter().map(|c| c.info().name.clone()).collect()
    };
    // Past the cut, over a KAP: pack gone.
    let out = names(q.select(&all, zc));
    assert!(
        !out.contains(&"/c/basemap/x.mbtiles".to_string()),
        "{out:?}"
    );
    assert!(out.contains(&"10000.kap".to_string()), "{out:?}");
    // Not yet past the cut: pack still there.
    let out = names(q.select(&all, zc - 1));
    assert!(out.contains(&"/c/basemap/x.mbtiles".to_string()), "{out:?}");
    // No KAP: still selected past the cut.
    let only = vec![bm];
    let q = Quilt::new(&only, QuiltSettings::default());
    let out = names(q.select(&only, zc));
    assert!(out.contains(&"/c/basemap/x.mbtiles".to_string()), "{out:?}");
    // A pack without "basemap" in its path is not cut.
    let sat = sized_pack("/c/sat.mbtiles", 50_000, world(), None);
    let all = vec![kap, sat];
    let q = Quilt::new(&all, QuiltSettings::default());
    let out = names(q.select(&all, zc));
    assert!(out.contains(&"/c/sat.mbtiles".to_string()), "{out:?}");
}

#[test]
fn basemap_in_file_name_only_is_not_a_basemap() {
    // Only the folder counts, as OpenCPN tests the pack's folder.
    let i = pack_info("/c/basemap.mbtiles");
    assert!(!pack_starts_on(&i, Some(10 << 20), false, true));
    let kap = bsb_at(25_000, box_at(10.0, 10.0, 11.0, 11.0));
    let p = sized_pack("/c/basemap.mbtiles", 50_000, world(), None);
    let off = starting_off(&[kap, p], None, &HashSet::new());
    assert_eq!(off, HashSet::from([PathBuf::from("/c/basemap.mbtiles")]));
    // Not cut past four times its scale either.
    let kap = bsb(10_000);
    let all = vec![kap, p_clone(&i)];
    let q = Quilt::new(&all, QuiltSettings::default());
    let out = q.select(&all, 16);
    assert!(out.iter().any(|c| c.info().path == i.path), "cut");
}

fn p_clone(i: &ChartInfo) -> Arc<dyn ChartSource> {
    sized_pack(i.path.to_str().unwrap(), 50_000, world(), None)
}
