// SPDX-License-Identifier: GPL-3.0-or-later

//! A picture of the chart, stitched from the same tiles Dhruva draws. It
//! holds the charts only: no routes, marks, tracks or boat.

use std::io::Cursor;

use dhruva_core::{ColourMode, LatLon, lonlat_to_world_px, norm_lon, world_px_to_lonlat};
use image::imageops::{FilterType, resize};
use image::{ImageFormat, Rgba, RgbaImage, imageops};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Answer, Ctx, DEPTH_NOTE, Gaps, Point, Pos, ToolError, gaps, json, pos, round};

const WIDTH_PX: u32 = 1024;
const HEIGHT_PX: u32 = 768;
const MIN_WIDTH_NM: f64 = 0.5;
const MAX_WIDTH_NM: f64 = 200.0;
const MAX_TILES: i64 = 20;
const MAX_ZOOM: u8 = 22;
/// The Web Mercator limit.
const MAX_LAT: f64 = 85.0;
/// Nautical miles round the equator.
const EQUATOR_NM: f64 = 360.0 * 60.04;

/// The colours of the picture.
#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ImageMode {
    #[default]
    Day,
    Dusk,
    Night,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChartImageArgs {
    /// The centre of the picture, latitude -85 to 85.
    pub centre: Point,
    /// How wide the picture is, 0.5 to 200 nautical miles.
    pub width_nm: f64,
    /// day, dusk or night. Default day.
    #[serde(default)]
    pub mode: Option<ImageMode>,
}

/// The tiles of a picture: those at zoom `z` that hold the window, which
/// starts at `left`, `top` in world pixels and is `width` by `height`.
#[derive(Debug, Clone, Copy)]
struct Window {
    z: u8,
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

impl Window {
    fn new(centre: LatLon, width_nm: f64, z: u8) -> Window {
        let world = 256.0 * (1u64 << z) as f64;
        let width = width_nm * world / (EQUATOR_NM * centre.lat.to_radians().cos());
        let height = width * f64::from(HEIGHT_PX) / f64::from(WIDTH_PX);
        let (x, y) = lonlat_to_world_px(centre, z);
        Window {
            z,
            left: x - width / 2.0,
            top: y - height / 2.0,
            width,
            height,
        }
    }

    /// The first and last tile columns and rows.
    fn tiles(&self) -> (i64, i64, i64, i64) {
        let first = |v: f64| (v / 256.0).floor() as i64;
        let last = |v: f64| (v / 256.0).ceil() as i64 - 1;
        (
            first(self.left.floor()),
            last((self.left + self.width).ceil()),
            first(self.top.floor()),
            last((self.top + self.height).ceil()),
        )
    }

    fn count(&self) -> i64 {
        let (x0, x1, y0, y1) = self.tiles();
        (x1 - x0 + 1) * (y1 - y0 + 1)
    }

    /// The most detailed window of at most [`MAX_TILES`] tiles.
    fn choose(centre: LatLon, width_nm: f64) -> Window {
        (0..=MAX_ZOOM)
            .rev()
            .map(|z| Window::new(centre, width_nm, z))
            .find(|w| w.count() <= MAX_TILES)
            .unwrap_or_else(|| Window::new(centre, width_nm, 0))
    }
}

#[derive(Serialize)]
struct Picture {
    source: &'static str,
    centre: Pos,
    north_west: Pos,
    north_east: Pos,
    south_west: Pos,
    south_east: Pos,
    width_nm: f64,
    nm_per_pixel: f64,
    width_px: u32,
    height_px: u32,
    projection: &'static str,
    not_drawn: &'static str,
    left_out: &'static str,
    #[serde(flatten)]
    gaps: Gaps,
    note: &'static str,
}

pub fn chart_image(ctx: &Ctx, args: ChartImageArgs) -> Result<Answer, ToolError> {
    let centre = args.centre.check("centre")?;
    if centre.lat.abs() > MAX_LAT {
        return Err(ToolError::BadInput(format!(
            "centre: there is no picture beyond {MAX_LAT} degrees of latitude."
        )));
    }
    let width_nm = args.width_nm;
    if !(MIN_WIDTH_NM..=MAX_WIDTH_NM).contains(&width_nm) {
        return Err(ToolError::BadInput(format!(
            "width_nm must be {MIN_WIDTH_NM} to {MAX_WIDTH_NM}."
        )));
    }
    let mode = match args.mode.unwrap_or_default() {
        ImageMode::Day => ColourMode::Day,
        ImageMode::Dusk => ColourMode::Dusk,
        ImageMode::Night => ColourMode::Night,
    };

    let w = Window::choose(centre, width_nm);
    let engine = ctx.reader.engine_id();
    let png = draw(ctx, w, mode)?;
    let corner = |x: f64, y: f64| {
        let p = world_px_to_lonlat(x, y, w.z);
        pos(LatLon {
            lat: p.lat,
            lon: norm_lon(p.lon),
        })
    };
    let (right, bottom) = (w.left + w.width, w.top + w.height);
    let text = json(&Picture {
        source: "The charts on this computer, drawn by Dhruva.",
        centre: pos(centre),
        north_west: corner(w.left, w.top),
        north_east: corner(right, w.top),
        south_west: corner(w.left, bottom),
        south_east: corner(right, bottom),
        width_nm,
        nm_per_pixel: round(width_nm / f64::from(WIDTH_PX), 6),
        width_px: WIDTH_PX,
        height_px: HEIGHT_PX,
        projection: "Web Mercator, north up. The scale holds at the centre.",
        not_drawn: "Saved routes, marks, tracks and the boat are never drawn here, \
                    so this picture says nothing about them.",
        left_out: "Small dangers and soundings are left out of wide pictures. Ask for a \
                   narrower one, or use check_route. Places without a chart show only the \
                   base map.",
        gaps: gaps(ctx.reader, engine)?,
        note: DEPTH_NOTE,
    })?;
    Ok(Answer::Image { png, text })
}

fn draw(ctx: &Ctx, w: Window, mode: ColourMode) -> Result<Vec<u8>, ToolError> {
    let failed = |e: image::ImageError| ToolError::Failed(format!("no picture: {e}"));
    let (x0, x1, y0, y1) = w.tiles();
    let n = 1i64 << w.z;
    let side = |a: i64, b: i64| (b - a + 1) as u32 * 256;
    let mut canvas = RgbaImage::from_pixel(side(x0, x1), side(y0, y1), Rgba([0, 0, 0, 255]));
    for y in y0.max(0)..=y1.min(n - 1) {
        for x in x0..=x1 {
            // Columns go on round the world.
            let png = ctx
                .reader
                .tile_png(w.z, x.rem_euclid(n) as u32, y as u32, mode)?;
            let tile = image::load_from_memory(&png).map_err(failed)?.to_rgba8();
            imageops::replace(&mut canvas, &tile, (x - x0) * 256, (y - y0) * 256);
        }
    }
    let window = imageops::crop_imm(
        &canvas,
        (w.left - (x0 * 256) as f64).round().max(0.0) as u32,
        (w.top - (y0 * 256) as f64).round().max(0.0) as u32,
        w.width.round().max(1.0) as u32,
        w.height.round().max(1.0) as u32,
    )
    .to_image();
    let picture = resize(&window, WIDTH_PX, HEIGHT_PX, FilterType::Triangle);
    let mut out = Cursor::new(Vec::new());
    picture
        .write_to(&mut out, ImageFormat::Png)
        .map_err(failed)?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_more_than_twenty_tiles_and_as_sharp_as_that_allows() {
        for lat in [0.0, 40.0, 60.0, 84.9] {
            for lon in [0.0, 13.37, 179.99] {
                for width_nm in [0.5, 1.0, 7.3, 50.0, 200.0] {
                    let c = LatLon { lat, lon };
                    let w = Window::choose(c, width_nm);
                    assert!(w.count() <= MAX_TILES, "{lat} {lon} {width_nm}: {w:?}");
                    if w.z < MAX_ZOOM {
                        assert!(Window::new(c, width_nm, w.z + 1).count() > MAX_TILES);
                    }
                }
            }
        }
    }
}
