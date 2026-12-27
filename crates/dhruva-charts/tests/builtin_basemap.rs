// SPDX-License-Identifier: GPL-3.0-or-later

//! The world base map that ships inside the app (Natural Earth land).

use dhruva_charts::quilt::QuiltSettings;
use dhruva_charts::{Catalog, ChartError, ChartInfo, ChartKind, ChartSource, builtin_basemap};
use dhruva_core::{Bounds, ColourMode, TileId};
use std::sync::Arc;
use tempfile::TempDir;

/// Eurasia and Africa: lots of land.
const LAND_TILE: TileId = TileId { z: 2, x: 2, y: 1 };
/// South Pacific, far from any island.
const SEA_TILE: TileId = TileId { z: 3, x: 0, y: 5 };

/// Pixels with any coverage after drawing `tile`.
fn covered(src: &dyn ChartSource, tile: TileId, mode: ColourMode) -> Vec<[u8; 4]> {
    let mut px = tiny_skia::Pixmap::new(256, 256).unwrap();
    src.render_into(tile, mode, &mut px).unwrap();
    px.data()
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .filter(|c| c[3] > 0)
        .collect()
}

#[test]
fn draws_land_but_not_sea() {
    let dir = TempDir::new().unwrap();
    let b = builtin_basemap::open(&dir.path().join("base")).unwrap();
    assert_eq!(b.info().kind, ChartKind::Basemap);
    assert!(covered(&b, LAND_TILE, ColourMode::Day).len() > 10_000);
    assert!(covered(&b, SEA_TILE, ColourMode::Day).is_empty());
}

#[test]
fn night_land_is_red_on_black() {
    let dir = TempDir::new().unwrap();
    let b = builtin_basemap::open(&dir.path().join("base")).unwrap();
    let px = covered(&b, LAND_TILE, ColourMode::Night);
    assert!(!px.is_empty());
    // No blue, and never more green than red: nothing white or bright.
    assert!(px.iter().all(|c| c[2] == 0 && c[1] <= c[0]));
}

#[test]
fn damaged_extracted_file_is_replaced() {
    let dir = TempDir::new().unwrap();
    let base = dir.path().join("base");
    builtin_basemap::open(&base).unwrap();
    // A half-written file from a killed app.
    std::fs::write(base.join("basemap_low.shp"), b"junk").unwrap();
    std::fs::write(base.join("basemap_crude_10x10.shx"), b"").unwrap();
    let b = builtin_basemap::open(&base).unwrap();
    assert!(covered(&b, LAND_TILE, ColourMode::Day).len() > 10_000);
}

#[test]
fn unwritable_folder_is_an_error_not_a_panic() {
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("not-a-folder");
    std::fs::write(&file, b"x").unwrap();
    assert!(builtin_basemap::open(&file.join("base")).is_err());
}

/// A base map that draws nothing, standing in for one the user added.
struct UserBase(ChartInfo);

impl ChartSource for UserBase {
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

fn user_base() -> Arc<dyn ChartSource> {
    Arc::new(UserBase(ChartInfo {
        path: "/user/base".into(),
        name: "User base map".into(),
        kind: ChartKind::Basemap,
        bounds: Bounds {
            south: -90.0,
            west: -180.0,
            north: 90.0,
            east: 180.0,
        },
        scale: u32::MAX,
    }))
}

fn names(cat: &Catalog, tile: TileId) -> Vec<String> {
    cat.charts_for(tile, &cat.quilt(QuiltSettings::default()))
        .iter()
        .map(|c| c.info().name.clone())
        .collect()
}

#[test]
fn built_in_is_used_when_nothing_else_is() {
    let dir = TempDir::new().unwrap();
    let mut cat = Catalog::default();
    cat.add_builtin(Arc::new(
        builtin_basemap::open(&dir.path().join("base")).unwrap(),
    ));
    assert_eq!(names(&cat, LAND_TILE), ["Base map (Natural Earth)"]);
}

#[test]
fn a_base_map_the_user_adds_replaces_it() {
    let dir = TempDir::new().unwrap();
    let mut cat = Catalog::default();
    cat.add(user_base());
    cat.add_builtin(Arc::new(
        builtin_basemap::open(&dir.path().join("base")).unwrap(),
    ));
    assert_eq!(names(&cat, LAND_TILE), ["User base map"]);
}

#[test]
fn opens_at_the_same_time_all_succeed() {
    // The start shows the base map while a scan may open it too.
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("builtin");
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let dir = dir.clone();
            std::thread::spawn(move || builtin_basemap::open(&dir).map(|_| ()))
        })
        .collect();
    for t in threads {
        t.join().unwrap().unwrap();
    }
    let left: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .filter(|n| !n.to_string_lossy().starts_with("basemap_"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}
