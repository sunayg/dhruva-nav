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

/// The PNG of a tile whose blocks (row-major, `BLOCKS` × `BLOCKS`) hold
/// values in display units, NaN for no data. `None`: nothing is drawn.
pub fn shade(blocks: &[f32], ramp: &Ramp, mode: ColourMode) -> Result<Option<Vec<u8>>, String> {
    debug_assert_eq!(blocks.len(), BLOCKS * BLOCKS);
    let palette = dhruva_s52::plugin_palette(mode);
    let alpha = u16::from(alpha_cap(mode));
    let mut pix = Pixmap::new(TILE_PX, TILE_PX).ok_or("no room for a tile")?;
    let mut any = false;
    let width = TILE_PX as usize;
    let data = pix.pixels_mut();
    for by in 0..BLOCKS {
        for bx in 0..BLOCKS {
            let Some(id) = ramp.colour_of(blocks[by * BLOCKS + bx]) else {
                continue;
            };
            let rgb = palette
                .get(usize::from(id))
                .ok_or("a colour id off the palette")?;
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
