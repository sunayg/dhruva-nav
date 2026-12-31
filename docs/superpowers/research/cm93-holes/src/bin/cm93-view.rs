// SPDX-License-Identifier: GPL-3.0-or-later

//! A picture of a CM93 set as Dhruva draws it: 1280 x 900 at the desktop
//! density, drawn 2x. It uses only what `main` had before issue 359, so it
//! can draw the "before" pictures too.
//! Usage: `cm93-view <CM93 root> <lat> <lon> <zoom> <standard|all>
//! <day|dusk|night> <out.png>`.

use dhruva_charts::{palette, Cm93Set, PreparedCache, PREPARED_CACHE_BYTES};
use dhruva_cm93::Dictionary;
use dhruva_core::{lonlat_to_world_px, ColourMode, LatLon, TileId};
use dhruva_s52::{
    build_draw_list_ranked, paint, DisplayCategory, DrawItem, DrawList, Library, S52Settings,
    VectorRequest, LOGICAL_PX_PER_MM,
};
use std::path::Path;
use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};

/// The picture in logical pixels.
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 900;
const SCALE: u32 = 2;
/// A tile in pixels of the picture.
const TILE_PX: u32 = 256 * SCALE;
/// Tile units across a tile.
const UNITS: f64 = 4096.0;

fn usage() -> ! {
    eprintln!(
        "usage: cm93-view <CM93 root> <lat> <lon> <zoom> <standard|all> <day|dusk|night> <out.png>"
    );
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root, lat, lon, zoom, detail, mode, out] = &args[..] else {
        usage();
    };
    let (Ok(lat), Ok(lon), Ok(z)) = (lat.parse(), lon.parse(), zoom.parse::<u8>()) else {
        usage();
    };
    let category = match detail.as_str() {
        "standard" => DisplayCategory::Standard,
        "all" => DisplayCategory::Other,
        _ => usage(),
    };
    let mode = match mode.as_str() {
        "day" => ColourMode::Day,
        "dusk" => ColourMode::Dusk,
        "night" => ColourMode::Night,
        _ => usage(),
    };
    if z > 22 {
        usage();
    }
    let root = Path::new(root);
    let dicts = Dictionary::find(root, root.parent().unwrap_or(root)).expect("no CM93 dictionary");
    let cache = PreparedCache::new(std::env::temp_dir().join("cm93-view"), PREPARED_CACHE_BYTES);
    let set = Cm93Set::open(root, &dicts, &cache).expect("CM93 set");
    let settings = S52Settings {
        category,
        ..S52Settings::default()
    };
    let picture = draw(&set, LatLon { lat, lon }, z, &settings, mode);
    picture.save_png(out).expect("write the picture");
}

/// The world map's sea, then the tiles, then their symbols and text over
/// all of them (a label may reach into the next tile).
fn draw(set: &Cm93Set, at: LatLon, z: u8, settings: &S52Settings, mode: ColourMode) -> Pixmap {
    let lib = Library::builtin();
    let (w, h) = (WIDTH * SCALE, HEIGHT * SCALE);
    let mut picture = Pixmap::new(w, h).expect("canvas");
    let sea = palette::sea(mode);
    let sea = Color::from_rgba8(sea[0], sea[1], sea[2], sea[3]);
    picture.fill(sea);
    // The picture's top left corner, in its own pixels from the world's.
    let (cx, cy) = lonlat_to_world_px(at, z);
    let left = (cx * f64::from(SCALE) - f64::from(w) / 2.0).round();
    let top = (cy * f64::from(SCALE) - f64::from(h) / 2.0).round();
    let last = (1u64 << z) as f64 - 1.0;
    let tiles = |from: f64, size: u32| {
        let first = (from / f64::from(TILE_PX)).floor().clamp(0.0, last) as u32;
        let end = ((from + f64::from(size)) / f64::from(TILE_PX))
            .floor()
            .clamp(0.0, last) as u32;
        first..=end
    };
    let mut labels = Vec::new();
    for y in tiles(top, h) {
        for x in tiles(left, w) {
            let tile = TileId { z, x, y };
            let got = set.cells_for(tile, 0);
            if got.cells.is_empty() {
                continue;
            }
            let req = VectorRequest {
                tile,
                settings: settings.clone(),
                px_per_mm: LOGICAL_PX_PER_MM,
                clip_out: Vec::new(),
                cell_scales: got.scales.clone(),
            };
            let cells: Vec<_> = got.cells.iter().map(|(_, c)| c.as_ref()).collect();
            let ranks = vec![0; cells.len()];
            let list = build_draw_list_ranked(&cells, &ranks, &req, lib);
            let dx = f64::from(x * TILE_PX) - left;
            let dy = f64::from(y * TILE_PX) - top;
            // Where a point of this tile lies, in the units of a list
            // painted over the whole picture.
            let place = |p: [f32; 2]| {
                let unit = UNITS / f64::from(w);
                let px = |v: f32| f64::from(v) * f64::from(TILE_PX) / UNITS;
                [
                    ((dx + px(p[0])) * unit) as f32,
                    ((dy + px(p[1])) * unit) as f32,
                ]
            };
            let mut shapes = Vec::new();
            for mut item in list.items {
                match &mut item {
                    DrawItem::Symbol { at, .. } => {
                        *at = place(*at);
                        labels.push(item);
                    }
                    DrawItem::Text {
                        at,
                        offset_px,
                        size_px,
                        ..
                    } => {
                        *at = place(*at);
                        *offset_px = offset_px.map(|v| v * SCALE as f32);
                        *size_px *= SCALE as f32;
                        labels.push(item);
                    }
                    DrawItem::Line { width_px, .. } => {
                        *width_px *= SCALE as f32;
                        shapes.push(item);
                    }
                    _ => shapes.push(item),
                }
            }
            let mut canvas = Pixmap::new(TILE_PX, TILE_PX).expect("tile");
            canvas.fill(sea);
            let ppm = LOGICAL_PX_PER_MM * SCALE as f32;
            paint(&DrawList { items: shapes }, lib, mode, ppm, &mut canvas);
            picture.draw_pixmap(
                dx as i32,
                dy as i32,
                canvas.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }
    let ppm = LOGICAL_PX_PER_MM * SCALE as f32;
    paint(&DrawList { items: labels }, lib, mode, ppm, &mut picture);
    picture
}
