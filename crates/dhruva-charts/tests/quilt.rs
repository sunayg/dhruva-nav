// SPDX-License-Identifier: GPL-3.0-or-later

//! Quilt selection: which charts a tile draws at a zoom (OpenCPN scale ranges).

use dhruva_charts::quilt::{QuiltSettings, select, view_scale};
use dhruva_charts::{ChartError, ChartInfo, ChartKind, ChartSource};
use dhruva_core::{Bounds, ColourMode, TileId};
use std::path::PathBuf;
use std::sync::Arc;

struct Fake {
    info: ChartInfo,
    min_zoom: u8,
    tiles: Option<u64>,
    coarsest: u32,
}

impl ChartSource for Fake {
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

fn chart(name: &str, kind: ChartKind, scale: u32) -> Fake {
    Fake {
        info: ChartInfo {
            path: PathBuf::from(format!("/charts/{name}")),
            name: name.into(),
            kind,
            bounds: world(),
            scale,
        },
        min_zoom: 0,
        tiles: None,
        coarsest: scale,
    }
}

fn bsb(scale: u32) -> Arc<dyn ChartSource> {
    Arc::new(chart(&format!("{scale}.kap"), ChartKind::Bsb, scale))
}

fn pack(scale: u32, min_zoom: u8, tiles: u64) -> Arc<dyn ChartSource> {
    let mut f = chart(&format!("{scale}.mbtiles"), ChartKind::MbTiles, scale);
    f.min_zoom = min_zoom;
    f.tiles = Some(tiles);
    Arc::new(f)
}

fn basemap(name: &str) -> Arc<dyn ChartSource> {
    Arc::new(chart(name, ChartKind::Basemap, u32::MAX))
}

/// What a catalog passes: charts that can draw at `z`.
fn drawable(all: &[Arc<dyn ChartSource>], z: u8) -> Vec<Arc<dyn ChartSource>> {
    all.iter()
        .filter(|c| z >= c.min_draw_zoom())
        .cloned()
        .collect()
}

fn scales(all: &[Arc<dyn ChartSource>], z: u8, detail: i8) -> Vec<u32> {
    let s = QuiltSettings {
        detail,
        ..QuiltSettings::default()
    };
    select(&drawable(all, z), z, &s)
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
                let s = QuiltSettings {
                    detail,
                    ..QuiltSettings::default()
                };
                let cands = drawable(set, z);
                // "Can draw": its usable range reaches out this far.
                let can = cands.iter().any(|c| {
                    let k = if c.info().kind == ChartKind::MbTiles {
                        4.0
                    } else {
                        16f64.powf(f64::from(detail) / 5.0).clamp(0.2, 16.0)
                    };
                    view_scale(z) < f64::from(c.info().scale) * k * 24.0
                });
                if can {
                    assert!(
                        !select(&cands, z, &s).is_empty(),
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
    let all = [pack(8_530, 12, 100), bsb(350_000)];
    assert_eq!(scales(&all, 11, 0), vec![350_000]);
    assert!(scales(&all, 12, 0).contains(&8_530));
}

#[test]
fn big_mbtiles_pack_cut_off_far_out() {
    assert!(scales(&[pack(8_530, 8, 8_710)], 10, 0).is_empty());
    assert_eq!(scales(&[pack(8_530, 8, 300)], 10, 0), vec![8_530]);
}

#[test]
fn cut_off_uses_packs_coarsest_level() {
    // A z12..z16 pack: z10 is within 20x of its z12 level, so it is kept.
    let mut f = chart("multi.mbtiles", ChartKind::MbTiles, 8_530);
    f.tiles = Some(8_710);
    f.coarsest = 8_530 << 4;
    let p: Arc<dyn ChartSource> = Arc::new(f);
    assert_eq!(scales(&[p], 10, 0), vec![8_530]);
}

#[test]
fn basemap_always_first() {
    let all = [bsb(20_000), basemap("shp"), bsb(350_000)];
    for z in [2u8, 11, 15, 20] {
        let s = select(&drawable(&all, z), z, &QuiltSettings::default());
        assert_eq!(s[0].info().kind, ChartKind::Basemap, "z{z}");
        assert!(s[1..].iter().all(|c| c.info().kind != ChartKind::Basemap));
    }
    // Far out, the base map alone.
    assert_eq!(scales(&all, 2, 0), vec![u32::MAX]);
}

#[test]
fn mbtiles_with_bsb_kept_only_in_own_range() {
    // BSB list gives the reference; a z16 pack shows only where its own
    // range (here min 8530*4*24) holds the view.
    let all = [bsb(350_000), pack(8_530, 0, 100)];
    assert!(scales(&all, 14, 0).contains(&8_530));
    assert!(!scales(&all, 9, 0).contains(&8_530));
    assert!(scales(&all, 9, 0).contains(&350_000));
}

#[test]
fn default_settings() {
    let s = QuiltSettings::default();
    assert_eq!(s.detail, 0);
    assert!(s.group.is_none() && s.hidden.is_empty());
}
