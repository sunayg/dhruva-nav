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

/// Both on one whole degree of this axis.
fn along(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6 && (a - a.round()).abs() < 1e-6
}

impl Coast {
    /// Add one closed contour of `[lon, lat]` points; `px` places a point on
    /// the tile.
    pub(crate) fn ring(&mut self, ring: &[[f64; 2]], px: impl Fn([f64; 2]) -> (f32, f32)) {
        // Where the pen is; `None` after a cut.
        let mut pen: Option<(f32, f32)> = None;
        for (i, &a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            if along(a[0], b[0]) || along(a[1], b[1]) {
                pen = None;
                continue;
            }
            let from = *pen.get_or_insert_with(|| {
                let p = px(a);
                self.path.move_to(p.0, p.1);
                p
            });
            let to = px(b);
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
