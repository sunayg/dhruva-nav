// SPDX-License-Identifier: GPL-3.0-or-later

//! Quilt selection: which charts a tile draws at a zoom (OpenCPN scale ranges).

use dhruva_charts::quilt::{
    ChartGroup, GroupElement, Quilt, QuiltSettings, in_group, too_rough, view_scale,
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

// CM93 sets: under every other chart, never a reference chart.

/// A CM93 set in `dir/name` (an empty folder: opening reads no cell).
fn cm93(dir: &tempfile::TempDir, name: &str) -> Arc<dyn ChartSource> {
    let root = dir.path().join(name);
    std::fs::create_dir_all(&root).unwrap();
    let dict = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dhruva-cm93/tests/data/dict");
    let cache = dhruva_charts::PreparedCache::new(dir.path().join("prep"), 1 << 20);
    Arc::new(dhruva_charts::Cm93Set::open(&root, &dict, &cache).unwrap())
}

fn paths(v: &[Arc<dyn ChartSource>]) -> Vec<PathBuf> {
    v.iter().map(|c| c.info().path.clone()).collect()
}

#[test]
fn quilt_ranges_same_with_and_without_cm93() {
    let d = tempfile::tempdir().unwrap();
    let base = vec![
        basemap("base"),
        bsb(20_000),
        bsb(100_000),
        bsb(1_000_000),
        pack(8_000, 3, 100),
    ];
    let mut with = base.clone();
    with.push(cm93(&d, "set"));
    for detail in [-5, 0, 5] {
        for z in 0..=20u8 {
            let a = quilt(&base, detail).select(&drawable(&base, z), z);
            let b = quilt(&with, detail).select(&drawable(&with, z), z);
            let b: Vec<_> = b
                .into_iter()
                .filter(|c| c.info().kind != ChartKind::Cm93)
                .collect();
            assert_eq!(paths(&a), paths(&b), "z{z} detail {detail}");
        }
    }
}

#[test]
fn cm93_selected_after_basemaps() {
    let d = tempfile::tempdir().unwrap();
    let all = vec![
        bsb(20_000),
        cm93(&d, "set"),
        basemap("base"),
        pack(8_000, 3, 100),
    ];
    for z in [3u8, 8, 14] {
        let got = quilt(&all, 0).select(&drawable(&all, z), z);
        let kinds: Vec<ChartKind> = got.iter().map(|c| c.info().kind).collect();
        assert_eq!(kinds[0], ChartKind::Basemap, "z{z}");
        assert_eq!(kinds[1], ChartKind::Cm93, "z{z}: {kinds:?}");
        assert_eq!(
            kinds.iter().filter(|k| **k == ChartKind::Cm93).count(),
            1,
            "z{z}"
        );
    }
}

#[test]
fn cm93_alone_is_selected_and_never_a_reference() {
    let d = tempfile::tempdir().unwrap();
    let all = vec![cm93(&d, "set")];
    let got = quilt(&all, 0).select(&drawable(&all, 5), 5);
    assert_eq!(got.len(), 1);
    // A set is not a quilt chart: it does not count as one.
    assert!(!quilt(&all, 0).has_charts());
}

#[test]
fn hidden_cm93_not_selected() {
    let d = tempfile::tempdir().unwrap();
    let set = cm93(&d, "set");
    let all = vec![bsb(20_000), set.clone()];
    let q = Quilt::new(
        &all,
        QuiltSettings {
            hidden: HashSet::from([set.info().path.clone()]),
            ..QuiltSettings::default()
        },
    );
    let got = q.select(&drawable(&all, 10), 10);
    assert!(got.iter().all(|c| c.info().kind != ChartKind::Cm93));
}

#[test]
fn cm93_outside_group_not_selected() {
    let d = tempfile::tempdir().unwrap();
    let inside = cm93(&d, "inside");
    let outside = cm93(&d, "outside");
    let all = vec![inside.clone(), outside.clone()];
    let q = Quilt::new(
        &all,
        QuiltSettings {
            group: Some(ChartGroup {
                id: "g".into(),
                name: "g".into(),
                elements: vec![GroupElement {
                    path: inside.info().path.clone(),
                    excluded: vec![],
                }],
            }),
            ..QuiltSettings::default()
        },
    );
    let got = q.select(&drawable(&all, 10), 10);
    assert_eq!(paths(&got), vec![inside.info().path.clone()]);
}

// Folder rank: 0 draws on top; within a rank, CM93, packs, then KAP/ENC,
// coarse to fine.

fn ranked(all: &[Arc<dyn ChartSource>], ranks: &[(&Arc<dyn ChartSource>, u32)], z: u8) -> Quilt {
    let _ = z;
    Quilt::new(
        all,
        QuiltSettings {
            rank: ranks
                .iter()
                .map(|(c, r)| (c.info().path.clone(), *r))
                .collect(),
            ..QuiltSettings::default()
        },
    )
}

#[test]
fn select_default_rank_keeps_scale_order() {
    let all = vec![bsb(10_000), bsb(80_000), pack(40_000, 3, 100)];
    let q = quilt(&all, 0);
    assert_eq!(q.rank_of(&all[0].info().path), u32::MAX);
    let got = q.select(&drawable(&all, 15), 15);
    assert_eq!(
        paths(&got),
        vec![
            all[2].info().path.clone(),
            all[1].info().path.clone(),
            all[0].info().path.clone()
        ]
    );
}

#[test]
fn select_orders_by_rank_then_detail() {
    let a = bsb(10_000);
    let b = bsb(80_000);
    let p = pack(40_000, 3, 100);
    let all = vec![a.clone(), b.clone(), p.clone()];
    let q = ranked(&all, &[(&a, 1), (&b, 0), (&p, 2)], 15);
    assert_eq!(q.rank_of(&b.info().path), 0);
    let got = q.select(&drawable(&all, 15), 15);
    assert_eq!(
        paths(&got),
        vec![
            p.info().path.clone(),
            a.info().path.clone(),
            b.info().path.clone()
        ]
    );
}

#[test]
fn select_keeps_base_maps_first() {
    let base = basemap("base");
    let a = bsb(10_000);
    let all = vec![a.clone(), base.clone()];
    let q = ranked(&all, &[(&a, 0), (&base, 5)], 12);
    let got = q.select(&drawable(&all, 12), 12);
    assert_eq!(got[0].info().kind, ChartKind::Basemap);
}

#[test]
fn select_ranks_cm93_like_other_charts() {
    let d = tempfile::tempdir().unwrap();
    let k = bsb(20_000);
    let c = cm93(&d, "set");
    let all = vec![k.clone(), c.clone()];
    let got = quilt(&all, 0).select(&drawable(&all, 12), 12);
    assert_eq!(
        paths(&got),
        vec![c.info().path.clone(), k.info().path.clone()]
    );
    let q = ranked(&all, &[(&c, 0), (&k, 1)], 12);
    let got = q.select(&drawable(&all, 12), 12);
    assert_eq!(
        paths(&got),
        vec![k.info().path.clone(), c.info().path.clone()]
    );
}

#[test]
fn select_picks_same_charts_whatever_rank() {
    let d = tempfile::tempdir().unwrap();
    let all = vec![
        basemap("base"),
        bsb(20_000),
        bsb(100_000),
        pack(8_000, 3, 100),
        cm93(&d, "set"),
    ];
    let ranks: Vec<(&Arc<dyn ChartSource>, u32)> = all
        .iter()
        .enumerate()
        .map(|(i, c)| (c, (4 - i) as u32))
        .collect();
    for z in [8u8, 12, 15] {
        let mut a = paths(&quilt(&all, 0).select(&drawable(&all, z), z));
        let mut b = paths(&ranked(&all, &ranks, z).select(&drawable(&all, z), z));
        a.sort();
        b.sort();
        assert_eq!(a, b, "z{z}");
    }
}

// Charts that only touch, or barely overlap, do not take over from each
// other (#297).

fn area(south: f64, west: f64, north: f64, east: f64) -> Bounds {
    Bounds {
        south,
        west,
        north,
        east,
    }
}

fn chart(name: &str, kind: ChartKind, scale: u32, bounds: Bounds) -> Arc<dyn ChartSource> {
    Arc::new(Fake(info(name, kind, scale, bounds)))
}

fn catalog(all: &[Arc<dyn ChartSource>]) -> Catalog {
    let mut cat = Catalog::default();
    all.iter().for_each(|c| cat.add(c.clone()));
    cat
}

/// Names of the charts the tile at `(lat, lon)` draws at `z`.
fn names_at(cat: &Catalog, q: &Quilt, lat: f64, lon: f64, z: u8) -> Vec<String> {
    cat.charts_for(tile_at(lat, lon, z), q)
        .iter()
        .map(|c| c.info().name.clone())
        .collect()
}

#[test]
fn detailed_charts_edge_to_edge_all_reach_far_out() {
    // Like a lake in seven charts: three north, four south, exact shared
    // edges, a hair apart in scale with latitude.
    let lat = [47.4, 47.6, 47.8];
    let mut boxes = Vec::new();
    for (row, cols, scales) in [
        (0, 4, [4567, 4565, 4563, 4561]),
        (1, 3, [4550, 4548, 4546, 0]),
    ] {
        let w = 0.84 / f64::from(cols);
        for c in 0..cols {
            let west = 9.0 + w * f64::from(c);
            let east = 9.0 + w * f64::from(c + 1);
            boxes.push((area(lat[row], west, lat[row + 1], east), scales[c as usize]));
        }
    }
    let all: Vec<_> = boxes
        .iter()
        .enumerate()
        .map(|(i, &(b, s))| chart(&format!("{i}"), ChartKind::Bsb, s, b))
        .collect();
    let cat = catalog(&all);
    let q = cat.quilt(QuiltSettings::default());
    for (i, (b, s)) in boxes.iter().enumerate() {
        let (la, lo) = ((b.south + b.north) / 2.0, (b.west + b.east) / 2.0);
        for z in 13..=17u8 {
            assert!(
                names_at(&cat, &q, la, lo, z).contains(&format!("{i}")),
                "1:{s} at z{z}"
            );
        }
        assert!(names_at(&cat, &q, la, lo, 12).is_empty(), "1:{s} at z12");
    }
}

#[test]
fn a_shared_edge_or_a_sliver_keeps_the_far_reach() {
    // 1:80k from lon 1; the 1:20k ends at it, or 1 % inside it.
    for east in [1.0, 1.01] {
        let all = [
            chart("fine", ChartKind::Bsb, 20_000, area(0.0, 0.0, 1.0, east)),
            chart("coarse", ChartKind::Bsb, 80_000, area(0.0, 1.0, 1.0, 2.0)),
        ];
        let cat = catalog(&all);
        let q = cat.quilt(QuiltSettings::default());
        // x24: 480k, so from z11 (view 273k).
        assert_eq!(names_at(&cat, &q, 0.5, 0.5, 11), ["fine"], "east {east}");
        assert!(names_at(&cat, &q, 0.5, 0.5, 10).is_empty(), "east {east}");
    }
}

#[test]
fn near_equal_twins_wait_together_for_a_coarser_chart() {
    let inside = area(0.2, 0.2, 0.8, 0.8);
    let all = [
        chart("a", ChartKind::Bsb, 20_000, inside),
        chart("b", ChartKind::Bsb, 20_100, inside),
        chart("big", ChartKind::Bsb, 350_000, area(0.0, 0.0, 1.0, 1.0)),
    ];
    let cat = catalog(&all);
    let q = cat.quilt(QuiltSettings::default());
    assert_eq!(names_at(&cat, &q, 0.5, 0.5, 13), ["big"]);
    // Both stretch towards the 1:350k (reach about 40k), not each other.
    assert_eq!(names_at(&cat, &q, 0.5, 0.5, 14), ["big", "b", "a"]);
}

#[test]
fn pack_that_only_touches_a_kap_keeps_its_far_reach() {
    let pack = FakePack {
        info: info("p", ChartKind::MbTiles, 8_530, area(0.0, 0.0, 1.0, 1.0)),
        min_zoom: 0,
        tiles: Some(100),
        coarsest: 8_530,
    };
    let all: [Arc<dyn ChartSource>; 2] = [
        Arc::new(pack),
        chart("kap", ChartKind::Bsb, 350_000, area(0.0, 1.0, 1.0, 2.0)),
    ];
    let cat = catalog(&all);
    let q = cat.quilt(QuiltSettings::default());
    assert_eq!(names_at(&cat, &q, 0.5, 0.5, 12), ["p"]);
}

#[test]
fn small_kap_inside_a_large_pack_still_takes_the_far_reach_from_it() {
    // The KAP covers little of the pack, but the pack covers all the KAP.
    let all = [
        pack(8_530, 0, 100),
        chart("kap", ChartKind::Bsb, 350_000, area(0.0, 0.0, 1.0, 1.0)),
    ];
    let cat = catalog(&all);
    let q = cat.quilt(QuiltSettings::default());
    assert_eq!(names_at(&cat, &q, 0.5, 0.5, 12), ["kap"]);
}

#[test]
fn coarser_chart_beside_does_not_drop_a_detailed_one_zoomed_in() {
    // B has a finer chart over another part of it; C, beside B, has none.
    // Zoomed in where B and C share a tile, B must still be drawn.
    let all = [
        chart("f", ChartKind::Bsb, 20_000, area(0.0, 0.0, 0.3, 0.3)),
        chart("b", ChartKind::Bsb, 160_000, area(0.0, 0.0, 1.0, 1.0)),
        chart("c", ChartKind::Bsb, 320_000, area(0.0, 1.001, 1.0, 2.0)),
    ];
    let cat = catalog(&all);
    let q = cat.quilt(QuiltSettings::default());
    for z in 14..=18u8 {
        assert!(
            names_at(&cat, &q, 0.5, 0.9999, z).contains(&"b".into()),
            "z{z}"
        );
    }
    assert_eq!(names_at(&cat, &q, 0.5, 1.0005, 14), ["c", "b"]);
}

#[test]
fn far_reaching_chart_does_not_drag_in_one_past_its_reach() {
    // At z11 A (x24) draws; F, coarser, is past its reach and lies over E.
    // F shrunk that far would hide E.
    let all = [
        chart("a", ChartKind::Bsb, 50_000, area(0.0, 0.0, 1.0, 1.0)),
        chart("f", ChartKind::Bsb, 80_000, area(0.0, 1.001, 1.0, 2.0)),
        chart("e", ChartKind::Bsb, 1_500_000, area(-5.0, 1.02, 5.0, 10.0)),
    ];
    let cat = catalog(&all);
    let q = cat.quilt(QuiltSettings::default());
    assert_eq!(names_at(&cat, &q, 0.5, 1.0005, 11), ["e", "a"]);
}

#[test]
fn bands_of_cells_never_hide_detail_or_leave_holes() {
    // Cells as NOAA ENCs lie: side by side within a band, bands stacked.
    // Each with its reach (1:N): the 1:700k x24; the others stretched to
    // the band under them, at most doubled.
    let cells = [
        (12_000, 20_001.0, area(41.2, -72.6, 41.4, -72.4)),
        (10_000, 20_000.0, area(41.2, -72.4, 41.4, -72.2)),
        (80_000, 160_000.0, area(41.0, -73.0, 42.0, -72.0)),
        (90_000, 175_001.0, area(41.0, -72.0, 42.0, -71.0)),
        (700_000, 16_800_000.0, area(40.0, -74.0, 44.0, -70.0)),
    ];
    let (enc, bsb) = (ChartKind::Enc, ChartKind::Bsb);
    for kinds in [[enc; 5], [enc, bsb, enc, bsb, enc], [bsb; 5]] {
        let all: Vec<_> = cells
            .iter()
            .zip(kinds)
            .map(|(&(s, _, b), k)| chart(&s.to_string(), k, s, b))
            .collect();
        let cat = catalog(&all);
        let q = cat.quilt(QuiltSettings::default());
        // A grid of points, and points just either side of shared edges.
        let lats = [40.5, 41.1, 41.25, 41.3999, 41.4001, 41.9, 43.0];
        let lons = [
            -73.5, -72.9, -72.5, -72.4001, -72.3999, -72.3, -72.0001, -71.9999, -71.5, -70.5,
        ];
        for z in 6..=18u8 {
            for lat in lats {
                for lon in lons {
                    let got = names_at(&cat, &q, lat, lon, z);
                    let at = LatLon { lat, lon };
                    // The most detailed chart here that reaches this far.
                    let finest = cells
                        .iter()
                        .filter(|(_, reach, b)| b.contains(at) && view_scale(z) < reach * 1.05)
                        .map(|c| c.0)
                        .min();
                    let at = format!("{kinds:?} z{z} at {lat}, {lon}: {got:?}");
                    assert!(!got.is_empty(), "hole: {at}");
                    if let Some(s) = finest {
                        assert!(got.contains(&s.to_string()), "1:{s} missing: {at}");
                    }
                }
            }
        }
    }
}

#[test]
fn first_zoom_is_where_a_chart_starts_to_reach() {
    let all = [bsb(4_550), bsb(350_000)];
    let q = quilt(&all, 0);
    // Stretched to 1:9100 only (there is a coarser chart over it).
    assert_eq!(q.first_zoom(Path::new("/charts/4550.kap")), Some(16));
    assert_eq!(q.first_zoom(Path::new("/charts/350000.kap")), Some(6));
    assert_eq!(q.first_zoom(Path::new("/charts/none.kap")), None);
    let alone = quilt(&[bsb(4_550)], 0);
    assert_eq!(alone.first_zoom(Path::new("/charts/4550.kap")), Some(13));
    // Past the last zoom.
    let tiny = quilt(&[bsb(1)], 0);
    assert_eq!(tiny.first_zoom(Path::new("/charts/1.kap")), None);
}

#[test]
fn first_zoom_of_a_cm93_set_is_zero() {
    let d = tempfile::tempdir().unwrap();
    let set = cm93(&d, "set");
    let q = quilt(std::slice::from_ref(&set), 0);
    assert_eq!(q.first_zoom(&set.info().path), Some(0));
}

// The order of charts of one scale, and charts too rough for the zoom.

#[test]
fn a_chart_stretched_more_than_8_times_is_too_rough() {
    assert!(too_rough(10_000_000, 9));
    assert!(!too_rough(10_000_000, 8));
    assert!(too_rough(100_000, 16));
    assert!(!too_rough(100_000, 15));
}

fn names_of(v: &[Arc<dyn ChartSource>]) -> Vec<String> {
    v.iter().map(|c| c.info().name.clone()).collect()
}

/// The order `q` gives `all`, whatever order they come in.
fn drawn_in_order(all: &[Arc<dyn ChartSource>], z: u8) -> Vec<String> {
    let q = quilt(all, 0);
    let got = names_of(&q.select(&drawable(all, z), z));
    let mut back = all.to_vec();
    back.reverse();
    assert_eq!(names_of(&q.select(&drawable(&back, z), z)), got, "z{z}");
    got
}

#[test]
fn of_one_scale_the_smaller_area_is_drawn_last() {
    for (big, small) in [
        (area(0.0, 0.0, 4.0, 4.0), area(1.0, 1.0, 2.0, 2.0)),
        // Both over 180 degrees.
        (area(0.0, 178.0, 4.0, -178.0), area(1.0, 179.5, 2.0, -179.5)),
    ] {
        // By path, "a" would come first: area decides before it.
        let all = vec![
            chart("a_small", ChartKind::MbTiles, 8_530, small),
            chart("b_big", ChartKind::MbTiles, 8_530, big),
        ];
        assert_eq!(drawn_in_order(&all, 16), ["b_big", "a_small"]);
    }
}

#[test]
fn equal_in_all_the_order_is_by_path() {
    let b = area(0.0, 0.0, 1.0, 1.0);
    let all = vec![
        chart("b", ChartKind::Bsb, 20_000, b),
        chart("a", ChartKind::Bsb, 20_000, b),
    ];
    assert_eq!(drawn_in_order(&all, 15), ["a", "b"]);
}

#[test]
fn a_too_rough_chart_goes_under_cm93_and_finer_packs() {
    let d = tempfile::tempdir().unwrap();
    let b = area(0.0, 0.0, 1.0, 1.0);
    let all = vec![
        chart("kap", ChartKind::Bsb, 100_000, b),
        chart("enc", ChartKind::Enc, 90_000, b),
        chart("pack", ChartKind::MbTiles, 8_000, b),
        cm93(&d, "set"),
    ];
    // Zoom 15: nothing is too rough.
    assert_eq!(
        drawn_in_order(&all, 15),
        ["CM93: set", "pack", "kap", "enc"]
    );
    // Zoom 16: the KAP is; the ENC (1:90 000) is too.
    assert_eq!(
        drawn_in_order(&all, 16),
        ["CM93: set", "kap", "enc", "pack"]
    );
}

#[test]
fn every_tile_of_one_zoom_has_the_same_order() {
    for lat in [0.0, 45.0, 70.0] {
        let b = area(lat - 1.0, 0.0, lat + 1.0, 2.0);
        let all = vec![
            chart("kap", ChartKind::Bsb, 100_000, b),
            chart("pack", ChartKind::MbTiles, 8_000, b),
        ];
        let cat = catalog(&all);
        let q = cat.quilt(QuiltSettings::default());
        for (z, want) in [(15, ["pack", "kap"]), (16, ["kap", "pack"])] {
            let (x, y) = lonlat_to_world_px(LatLon { lat, lon: 1.0 }, z);
            let (x, y) = ((x / 256.0) as u32, (y / 256.0) as u32);
            for dy in 0..3 {
                for dx in 0..3 {
                    let t = TileId {
                        z,
                        x: x + dx - 1,
                        y: y + dy - 1,
                    };
                    let got = names_of(&cat.charts_for(t, &q));
                    assert_eq!(got, want, "lat {lat} z{z} {dx},{dy}");
                }
            }
        }
    }
}
