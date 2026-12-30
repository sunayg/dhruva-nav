// SPDX-License-Identifier: GPL-3.0-or-later

//! The shading tile: an RGBA PNG of 256 × 256 pixels, transparent where
//! there is no data, with each colour step at the plugin fill opacity cap
//! (stage 4 §9.2, 35 % in Night). The engine's own PNG encoder
//! (`tiny_skia::Pixmap::encode_png`, the one the chart tiles use) writes it.

use dhruva_core::ColourMode;
use tiny_skia::{Pixmap, PremultipliedColorU8};

use super::ramps::Ramp;
use crate::plugins::layers::{FILL_ALPHA_CAP, FILL_ALPHA_CAP_NIGHT};

/// Pixels along a tile's side.
pub const TILE_PX: u32 = 256;
/// Pixels along the side of a sampled block (one value for 2 × 2 pixels).
pub const BLOCK_PX: u32 = 2;
/// Blocks along a tile's side.
pub const BLOCKS: usize = (TILE_PX / BLOCK_PX) as usize;

/// The opacity of shading in `mode`.
pub fn alpha_cap(mode: ColourMode) -> u8 {
    if mode == ColourMode::Night {
        FILL_ALPHA_CAP_NIGHT
    } else {
        FILL_ALPHA_CAP
    }
}

/// Blocks along the side of what a washed tile is made from: the tile's
/// own, and one beyond each side.
pub const WASH_SIDE: usize = BLOCKS + 2;

/// The PNG of a washed tile. `values` (row-major, `WASH_SIDE` ×
/// `WASH_SIDE`, NaN for no data) are at block centres. The value is blended
/// between them first and the step picked after, so an edge between two
/// steps is a smooth line at every pixel and not a stair of blocks. Four
/// points to a pixel soften it by that pixel.
pub fn shade_wash(values: &[f32], wash: &super::wash::Wash) -> Result<Option<Vec<u8>>, String> {
    debug_assert_eq!(values.len(), WASH_SIDE * WASH_SIDE);
    let mut pix = Pixmap::new(TILE_PX, TILE_PX).ok_or("no room for a tile")?;
    let mut any = false;
    // Each step's colour, premultiplied: rounded down, so that undoing it
    // in the PNG never gives a channel above the table's.
    let steps: [[u16; 4]; super::wash::STEPS] = std::array::from_fn(|i| {
        let [r, g, b, a] = wash.step(i).map(u16::from);
        [r * a / 255, g * a / 255, b * a / 255, a]
    });
    // For each of the eight points along a block: the value to the left of
    // it, and how far it is towards the next.
    let along = |half: usize| {
        let u = (half as f32 + 0.5) / (2 * BLOCK_PX) as f32 + 0.5;
        (u as usize, u.fract())
    };
    let width = TILE_PX as usize;
    let data = pix.pixels_mut();
    let block = BLOCK_PX as usize;
    for by in 0..BLOCKS {
        for bx in 0..BLOCKS {
            // A pixel has data where its own block has.
            let own = values[(by + 1) * WASH_SIDE + bx + 1];
            if own.is_nan() {
                continue;
            }
            // What a pixel of this block is blended from lies between the
            // least and the most of the nine blocks around it. Where those
            // are in one step, so is the whole block: the common case.
            let (mut least, mut most) = (own, own);
            for row in by..by + 3 {
                for &v in &values[row * WASH_SIDE + bx..row * WASH_SIDE + bx + 3] {
                    // `min` and `max` pass over a NaN.
                    (least, most) = (least.min(v), most.max(v));
                }
            }
            let flat = wash.step_of(least) == wash.step_of(most);
            for py in by * block..(by + 1) * block {
                for px in bx * block..(bx + 1) * block {
                    let [r, g, b, a] = if flat {
                        wash.step_of(own).map_or([0; 4], |step| steps[step])
                    } else {
                        let mut sum = [0u16; 4];
                        for half in 0..4 {
                            let (i, tx) = along(px * 2 + half % 2);
                            let (j, ty) = along(py * 2 + half / 2);
                            let at = |i: usize, j: usize| {
                                let v = values[j * WASH_SIDE + i];
                                if v.is_nan() { own } else { v }
                            };
                            let top = at(i, j) + (at(i + 1, j) - at(i, j)) * tx;
                            let bottom = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * tx;
                            if let Some(step) = wash.step_of(top + (bottom - top) * ty) {
                                for (s, c) in sum.iter_mut().zip(steps[step]) {
                                    *s += c;
                                }
                            }
                        }
                        sum.map(|c| c / 4)
                    };
                    if a == 0 {
                        continue;
                    }
                    any = true;
                    data[py * width + px] =
                        PremultipliedColorU8::from_rgba(r as u8, g as u8, b as u8, a as u8)
                            .ok_or("a colour above its alpha")?;
                }
            }
        }
    }
    if !any {
        return Ok(None);
    }
    pix.encode_png().map(Some).map_err(|e| e.to_string())
}

/// The PNG of a tile whose blocks (row-major, `BLOCKS` × `BLOCKS`) hold
/// values in display units, NaN for no data. `None`: nothing is drawn.
pub fn shade(blocks: &[f32], ramp: &Ramp, mode: ColourMode) -> Result<Option<Vec<u8>>, String> {
    let palette = dhruva_s52::plugin_palette(mode);
    let alpha = alpha_cap(mode);
    let mut off = false;
    let png = png_of(blocks, |v| {
        let id = ramp.colour_of(v)?;
        let rgb = palette.get(usize::from(id));
        off |= rgb.is_none();
        rgb.map(|c| ([c[0], c[1], c[2]], alpha))
    })?;
    if off {
        return Err("a colour id off the palette".into());
    }
    Ok(png)
}

/// The PNG of blocks coloured by `colour_of`: RGB and alpha, or nothing.
fn png_of(
    blocks: &[f32],
    mut colour_of: impl FnMut(f32) -> Option<([u8; 3], u8)>,
) -> Result<Option<Vec<u8>>, String> {
    debug_assert_eq!(blocks.len(), BLOCKS * BLOCKS);
    let mut pix = Pixmap::new(TILE_PX, TILE_PX).ok_or("no room for a tile")?;
    let mut any = false;
    let width = TILE_PX as usize;
    let data = pix.pixels_mut();
    for by in 0..BLOCKS {
        for bx in 0..BLOCKS {
            let Some((rgb, alpha)) = colour_of(blocks[by * BLOCKS + bx]) else {
                continue;
            };
            let alpha = u16::from(alpha);
            // Rounded down, so that undoing the premultiplication in the
            // PNG never gives a channel above the palette's.
            let p = |c: u8| ((u16::from(c) * alpha) / 255) as u8;
            let px = PremultipliedColorU8::from_rgba(p(rgb[0]), p(rgb[1]), p(rgb[2]), alpha as u8)
                .ok_or("a colour above its alpha")?;
            any = true;
            for dy in 0..BLOCK_PX as usize {
                let row = (by * BLOCK_PX as usize + dy) * width + bx * BLOCK_PX as usize;
                data[row..row + BLOCK_PX as usize].fill(px);
            }
        }
    }
    if !any {
        return Ok(None);
    }
    pix.encode_png().map(Some).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::field_render::wash::wash;
    use dhruva_plugin_protocol::FieldQuantity as Q;

    /// A washed tile of wind that is `kn(x, y)` at tile pixel `(x, y)`,
    /// sampled at the block centres and one block beyond each side.
    fn washed(mode: ColourMode, kn: impl Fn(f32, f32) -> f32) -> tiny_skia::Pixmap {
        let at = |i: usize| (i as f32 - 0.5) * BLOCK_PX as f32;
        let v: Vec<f32> = (0..WASH_SIDE * WASH_SIDE)
            .map(|i| kn(at(i % WASH_SIDE), at(i / WASH_SIDE)))
            .collect();
        let png = shade_wash(&v, &wash(Q::WindMps, mode).unwrap())
            .unwrap()
            .expect("a wash");
        tiny_skia::Pixmap::decode_png(&png).unwrap()
    }

    fn rgba(p: &tiny_skia::Pixmap, x: u32, y: u32) -> [u8; 4] {
        let c = p.pixel(x, y).unwrap();
        [c.red(), c.green(), c.blue(), c.alpha()]
    }

    #[test]
    fn the_edge_between_two_steps_follows_the_wind_to_a_pixel() {
        // 10 kn where x + y/3 = 101: a slanted edge.
        let tile = washed(ColourMode::Day, |x, y| 10.0 + (x + y / 3.0 - 101.0) * 0.02);
        let (slow, fast) = (rgba(&tile, 2, 0), rgba(&tile, 250, 0));
        assert_ne!(slow, fast);
        for y in 0..TILE_PX {
            let edge = 101.0 - (y as f32 + 0.5) / 3.0;
            let mixed: Vec<u32> = (0..TILE_PX)
                .filter(|&x| ![slow, fast].contains(&rgba(&tile, x, y)))
                .collect();
            // Softened by a pixel, no more, and flat on both sides.
            assert!(mixed.len() <= 1, "row {y}: {mixed:?}");
            for x in 0..TILE_PX {
                let at = x as f32 + 0.5;
                if at < edge - 1.0 {
                    assert_eq!(rgba(&tile, x, y), slow, "{x},{y}");
                } else if at > edge + 1.0 {
                    assert_eq!(rgba(&tile, x, y), fast, "{x},{y}");
                }
            }
        }
    }

    #[test]
    fn no_data_is_not_washed_and_does_not_spread() {
        let tile = washed(
            ColourMode::Night,
            |x, _| {
                if x < 100.0 { f32::NAN } else { 20.0 }
            },
        );
        assert_eq!(rgba(&tile, 99, 9), [0; 4]);
        let c = rgba(&tile, 100, 9);
        assert_eq!(c[3], 54);
        assert!(c[0] > 0 && c[1] == 0 && c[2] == 0, "{c:?}");
        assert_eq!(rgba(&tile, 255, 9), c);
    }

    #[test]
    fn calm_alone_draws_no_tile() {
        let v = vec![4.9; WASH_SIDE * WASH_SIDE];
        let w = wash(Q::WindMps, ColourMode::Day).unwrap();
        assert_eq!(shade_wash(&v, &w).unwrap(), None);
    }
}
