// SPDX-License-Identifier: GPL-3.0-or-later

//! The base map's coastline (wind look §3): the edge of its land, so land
//! and sea stay apart under the weather colours.
//!
//! The land polygons are cut into cells on whole degrees (every degree in
//! GSHHG, every ten in the crude shapefile), so a stretch that runs along a
//! whole degree is the cut and not a coast, and gets no line.

use crate::palette;
use dhruva_core::ColourMode;
use tiny_skia::{LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

/// Below this zoom the line is thin, so small islands do not turn to blots.
const WIDE_FROM_ZOOM: u8 = 6;
const WIDTH_PX: f32 = 1.25;
const THIN_PX: f32 = 0.75;

#[derive(Default)]
pub(crate) struct Coast {
    path: PathBuilder,
}

/// Both on one whole degree of this axis. At the date line the built-in data
/// is a little short of 180.
fn along(a: f64, b: f64) -> bool {
    let near = if a.abs() > 179.0 { 1e-4 } else { 1e-6 };
    (a - b).abs() < 1e-6 && (a - a.round()).abs() < near
}

/// Both ends off the same side of the 256 px tile, so nothing of the line
/// between them can show.
fn off_tile(a: (f32, f32), b: (f32, f32)) -> bool {
    let out = |u: f32, v: f32| (u < -2.0 && v < -2.0) || (u > 258.0 && v > 258.0);
    out(a.0, b.0) || out(a.1, b.1)
}

impl Coast {
    /// Add one closed contour of `[lon, lat]` points; `px` places a point on
    /// the tile.
    pub(crate) fn ring(&mut self, ring: &[[f64; 2]], px: impl Fn([f64; 2]) -> (f32, f32)) {
        // Where the pen is; `None` after a gap.
        let mut pen: Option<(f32, f32)> = None;
        // The last point placed, so each is placed once.
        let mut placed: Option<(usize, (f32, f32))> = None;
        for (i, &a) in ring.iter().enumerate() {
            let j = (i + 1) % ring.len();
            let b = ring[j];
            if along(a[0], b[0]) || along(a[1], b[1]) {
                pen = None;
                continue;
            }
            let at = match placed {
                Some((k, p)) if k == i => p,
                _ => px(a),
            };
            let to = px(b);
            placed = Some((j, to));
            let from = pen.unwrap_or(at);
            // Stroking only what shows keeps big cells quick to stroke.
            if off_tile(from, to) {
                pen = None;
                continue;
            }
            if pen.is_none() {
                self.path.move_to(from.0, from.1);
                pen = Some(from);
            }
            // Drop points that land on the same spot, as the fill does.
            if (from.0 - to.0).abs() >= 0.25 || (from.1 - to.1).abs() >= 0.25 {
                self.path.line_to(to.0, to.1);
                pen = Some(to);
            }
        }
    }

    pub(crate) fn paint(self, canvas: &mut Pixmap, mode: ColourMode, z: u8) {
        let Some(path) = self.path.finish() else {
            return;
        };
        let c = palette::coast(mode);
        let mut paint = Paint::default();
        paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: if z < WIDE_FROM_ZOOM {
                THIN_PX
            } else {
                WIDTH_PX
            },
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        canvas.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(p: [f64; 2]) -> (f32, f32) {
        (p[0] as f32 * 100.0, p[1] as f32 * 100.0)
    }

    fn drawn(ring: &[[f64; 2]]) -> bool {
        let mut c = Coast::default();
        c.ring(ring, flat);
        c.path.finish().is_some()
    }

    #[test]
    fn a_ring_far_off_the_tile_is_not_stroked() {
        assert!(drawn(&[[0.2, 0.2], [0.8, 0.3], [0.5, 0.9]]));
        assert!(!drawn(&[[9.2, 0.2], [9.8, 0.3], [9.5, 0.9]]));
        // Across the tile with both ends off it is still a coast.
        assert!(drawn(&[[-3.5, 1.2], [9.5, 1.3]]));
    }

    #[test]
    fn a_cut_just_short_of_the_date_line_is_not_a_coast() {
        // The built-in data has cuts at -179.999951.
        let x = -179.999_951;
        let mut c = Coast::default();
        c.ring(&[[x, 0.2], [x, 0.8]], |p| (10.0, flat(p).1));
        assert!(c.path.finish().is_none());
    }
}
