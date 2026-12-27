// SPDX-License-Identifier: GPL-3.0-or-later

//! What plugin layers draw with: the colour table of the colour roles, and
//! two helpers that cut plugin shapes to a tile (plugin design §9.2).
//!
//! A plugin sends a colour *role*, never a colour. A plugin draw list's
//! colour ids index [`plugin_palette`]: primary, secondary, muted, good,
//! caution, danger, then ramp 0 to ramp 9 (the order of the protocol's
//! `ColourRole`). The painter gets this table in place of the chart's
//! ([`crate::paint_with_palette`]).
//!
//! Night: every role is a shade of red on black (green and blue at most a
//! quarter of red, red at most 230), so nothing can be white. Day and Dusk
//! take the app's role colours where it has one (`app/lib/theme.dart`:
//! primary is the accent, caution the warning, danger the MOB red, and the
//! tide marker's teal is the secondary) and fill in the rest.

use crate::tessellate::{Square, clip_line, clip_ring, tessellate};
use dhruva_core::ColourMode;

/// How many colour ids a plugin palette has.
pub const PLUGIN_COLOURS: usize = 16;

/// Tile units a shape may run past the tile before it is cut (as the chart
/// builder does for lines, so strokes meet across the seam).
const MARGIN: f64 = 64.0;

const fn rgb(r: u8, g: u8, b: u8) -> [u8; 4] {
    [r, g, b, 255]
}

const DAY: [[u8; 4]; PLUGIN_COLOURS] = [
    rgb(0x0B, 0x3D, 0x91), // primary: the accent
    rgb(0x0B, 0x6E, 0x8A), // secondary: the tide marker's teal
    rgb(0x6B, 0x6B, 0x66), // muted
    rgb(0x1B, 0x7F, 0x3B), // good
    rgb(0x8A, 0x53, 0x00), // caution: the warning colour
    rgb(0xC6, 0x28, 0x28), // danger: the MOB red
    rgb(0x44, 0x01, 0x54), // ramp 0..9: a dark-to-light ramp
    rgb(0x48, 0x28, 0x78),
    rgb(0x3E, 0x4A, 0x89),
    rgb(0x31, 0x68, 0x8E),
    rgb(0x26, 0x82, 0x8E),
    rgb(0x1F, 0x9E, 0x89),
    rgb(0x35, 0xB7, 0x79),
    rgb(0x6D, 0xCD, 0x59),
    rgb(0xB4, 0xDE, 0x2C),
    rgb(0xFD, 0xE7, 0x25),
];

const DUSK: [[u8; 4]; PLUGIN_COLOURS] = [
    rgb(0xE0, 0xC4, 0x8A), // primary: the accent
    rgb(0x7F, 0xB0, 0xA0), // secondary: the tide marker
    rgb(0x8A, 0x8F, 0x8F), // muted
    rgb(0x5F, 0xA8, 0x6A), // good
    rgb(0xFF, 0xB3, 0x00), // caution: the warning colour
    rgb(0xB7, 0x1C, 0x1C), // danger: the MOB red
    rgb(0x3A, 0x01, 0x47), // ramp 0..9: the day ramp, dimmer
    rgb(0x3D, 0x22, 0x66),
    rgb(0x35, 0x3F, 0x74),
    rgb(0x2A, 0x58, 0x78),
    rgb(0x21, 0x6E, 0x78),
    rgb(0x1A, 0x86, 0x74),
    rgb(0x2D, 0x9C, 0x67),
    rgb(0x5C, 0xAE, 0x4B),
    rgb(0x99, 0xBD, 0x26),
    rgb(0xD7, 0xC4, 0x1F),
];

/// Red on black: only the red channel is lit, from dark to bright.
const NIGHT: [[u8; 4]; PLUGIN_COLOURS] = [
    rgb(176, 0, 0), // primary: the app's night red
    rgb(140, 0, 0), // secondary
    rgb(90, 0, 0),  // muted
    rgb(120, 0, 0), // good
    rgb(230, 0, 0), // caution
    rgb(200, 0, 0), // danger
    rgb(50, 0, 0),  // ramp 0..9
    rgb(70, 0, 0),
    rgb(90, 0, 0),
    rgb(110, 0, 0),
    rgb(130, 0, 0),
    rgb(150, 0, 0),
    rgb(170, 0, 0),
    rgb(190, 0, 0),
    rgb(210, 0, 0),
    rgb(230, 0, 0),
];

/// The colour of each plugin colour id in `mode`, as RGBA.
pub fn plugin_palette(mode: ColourMode) -> Vec<[u8; 4]> {
    match mode {
        ColourMode::Day => DAY.to_vec(),
        ColourMode::Dusk => DUSK.to_vec(),
        ColourMode::Night => NIGHT.to_vec(),
    }
}

/// The parts of a polyline (tile units, y down) inside the tile with a
/// small margin. Points that are not finite break the line.
pub fn tile_clip_line(points: &[[f64; 2]]) -> Vec<Vec<[f32; 2]>> {
    let sq = Square {
        min: -MARGIN,
        max: 4096.0 + MARGIN,
    };
    clip_line(points, sq)
        .into_iter()
        .map(|part| {
            part.into_iter()
                .map(|p| [p[0] as f32, p[1] as f32])
                .collect()
        })
        .collect()
}

/// Past this many vertices (after simplifying to half a pixel) a ring is
/// too complex to fill within a tile's time: it is drawn as an outline.
pub const MAX_FILL_VERTICES: usize = 1000;

/// A ring that does not cross itself at all may have this many vertices
/// (a detailed coast); a lyon fill of it takes milliseconds.
pub const MAX_SIMPLE_FILL_VERTICES: usize = 10_000;

/// Half a pixel, in tile units (16 per pixel).
const SIMPLIFY_UNITS: f64 = 8.0;

/// Points of a ring with the ones within `tol` of the last kept point
/// dropped (so no step is shorter than `tol`, and no point of the original
/// is further than `tol` from the result's start of its run).
fn simplify(ring: &[[f64; 2]], tol: f64) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(ring.len().min(4096));
    for p in ring {
        match out.last() {
            Some(q) if (p[0] - q[0]).abs() < tol && (p[1] - q[1]).abs() < tol => {}
            _ => out.push(*p),
        }
    }
    // The ring closes on its own: the last point may sit on the first.
    while out.len() > 1 {
        let (a, b) = (out[0], out[out.len() - 1]);
        if (a[0] - b[0]).abs() < tol && (a[1] - b[1]).abs() < tol {
            out.pop();
        } else {
            break;
        }
    }
    out
}

/// Triangles (three points each) filling a closed ring (tile units, y
/// down) cut to the tile with a small margin; even-odd. The ring is
/// simplified to half a pixel first. `None` if what is left has more than
/// `MAX_FILL_VERTICES` vertices (too complex to fill in time: the caller
/// draws the outline only). An empty list: nothing is left in the tile, or
/// the shape cannot be filled.
pub fn tile_clip_polygon(ring: &[[f64; 2]]) -> Option<Vec<[f32; 2]>> {
    let clipped = tile_clip_ring(ring)?;
    if clipped.len() > MAX_FILL_VERTICES {
        return None;
    }
    Some(fill_ring(&clipped))
}

/// The ring cut to the tile and simplified (the step before filling).
/// `None` if more than `MAX_SIMPLE_FILL_VERTICES` are left. Over
/// `MAX_FILL_VERTICES` the caller must know the ring does not cross itself.
pub fn tile_clip_ring(ring: &[[f64; 2]]) -> Option<Vec<[f64; 2]>> {
    let sq = Square {
        min: -MARGIN,
        max: 4096.0 + MARGIN,
    };
    let clipped = simplify(&clip_ring(ring, sq), SIMPLIFY_UNITS);
    if clipped.len() > MAX_SIMPLE_FILL_VERTICES {
        return None;
    }
    Some(clipped)
}

/// Triangles filling a ring from `tile_clip_ring`; empty if it has no
/// area or cannot be filled.
pub fn fill_ring(ring: &[[f64; 2]]) -> Vec<[f32; 2]> {
    if ring.len() < 3 {
        return Vec::new();
    }
    tessellate(&[ring.to_vec()]).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_is_red_on_black() {
        for (i, c) in plugin_palette(ColourMode::Night).iter().enumerate() {
            assert!(c[0] <= 230, "role {i}: red {} is too bright", c[0]);
            assert!(c[1] <= c[0] / 4 && c[2] <= c[0] / 4, "role {i}: {c:?}");
            assert_eq!(c[3], 255);
        }
    }

    #[test]
    fn every_mode_has_every_role() {
        for m in [ColourMode::Day, ColourMode::Dusk, ColourMode::Night] {
            assert_eq!(plugin_palette(m).len(), PLUGIN_COLOURS);
        }
    }

    #[test]
    fn a_square_is_cut_to_the_tile() {
        let ring = [
            [-1000.0, -1000.0],
            [9000.0, -1000.0],
            [9000.0, 9000.0],
            [-1000.0, 9000.0],
        ];
        let t = tile_clip_polygon(&ring).unwrap();
        assert!(!t.is_empty() && t.len().is_multiple_of(3));
        assert!(
            t.iter()
                .all(|p| p[0] >= -64.0 && p[0] <= 4160.0 && p[1] >= -64.0 && p[1] <= 4160.0)
        );
        let line = tile_clip_line(&[[-500.0, 100.0], [5000.0, 100.0]]);
        assert_eq!(line.len(), 1);
        assert!(tile_clip_line(&[[f64::NAN, 0.0], [1.0, 1.0]]).is_empty());
    }

    #[test]
    fn a_ring_of_many_tiny_steps_is_simplified_and_filled() {
        // 5,000 points round a circle of 1,000 units: 1.3 units apart.
        let ring: Vec<[f64; 2]> = (0..5000)
            .map(|k| {
                let a = std::f64::consts::TAU * f64::from(k) / 5000.0;
                [2048.0 + 1000.0 * a.cos(), 2048.0 + 1000.0 * a.sin()]
            })
            .collect();
        let t = tile_clip_polygon(&ring).expect("simplified under the limit");
        assert!(!t.is_empty());
    }

    #[test]
    fn a_complex_ring_is_not_filled() {
        // A star: every step is a long chord, so nothing is simplified away.
        let n = 2001;
        let ring: Vec<[f64; 2]> = (0..n)
            .map(|k| {
                let a = std::f64::consts::TAU * f64::from((k * 1000) % n) / f64::from(n);
                [2048.0 + 1500.0 * a.cos(), 2048.0 + 1500.0 * a.sin()]
            })
            .collect();
        assert_eq!(tile_clip_polygon(&ring), None);
    }
}
