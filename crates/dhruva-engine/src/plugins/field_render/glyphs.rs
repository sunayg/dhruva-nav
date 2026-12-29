// SPDX-License-Identifier: GPL-3.0-or-later

//! The marks drawn on field tiles: barbs, calm rings and arrows (wind look
//! design, 2026-12-29 §3).
//!
//! A mark is a symbol: the draw list names it by id and place, and whoever
//! paints it draws the sprite at its own size, so it is the same size at
//! every zoom. The app takes the sprites from [`atlas`]; the headless
//! renderer draws the same shapes with [`paint`]. Sizes are logical pixels
//! and come from the app's theme ([`MarkSizes`]).
//!
//! Every mark has an outline [`OUTLINE_PX`] wide on each side. It does not
//! adapt to what lies beneath.

use dhruva_core::ColourMode;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};

/// The outline on each side of a mark, in logical pixels.
pub const OUTLINE_PX: f32 = 1.3;
/// From this many knots a barb's line is [`GALE_WIDTH`] times as thick.
pub const GALE_KN: f32 = 34.0;
/// How much thicker a gale's barb is.
pub const GALE_WIDTH: f32 = 1.35;
/// The length of a current's arrow, in logical pixels.
pub const CURRENT_ARROW_PX: u16 = 18;
/// The shortest and longest arrow.
pub const ARROW_MIN_PX: u16 = 12;
pub const ARROW_MAX_PX: u16 = 36;
/// How far a barb leans toward the staff's outer end, as a part of its length.
const LEAN: f32 = 0.35;
/// The most 5 kn steps a barb has (300 kn).
const MAX_STEPS: u16 = 60;

/// Symbol ids. They start far above the chart symbols'.
const BARB_NORTH: u16 = 40_000;
const BARB_SOUTH: u16 = 40_100;
const ARROW: u16 = 40_200;

/// The palette ids a field draw list uses after the plugin palette's 16.
pub const INK: u16 = 16;
pub const OUTLINE: u16 = 17;

/// The ink and the outline of the marks in `mode`, RGB.
pub fn inks(mode: ColourMode) -> ([u8; 3], [u8; 3]) {
    match mode {
        ColourMode::Day => ([0x0E, 0x18, 0x26], [0xFF, 0xFF, 0xFF]),
        ColourMode::Dusk => ([0xE0, 0xC4, 0x8A], [0x07, 0x07, 0x0A]),
        ColourMode::Night => ([0xC8, 0x00, 0x00], [0x00, 0x00, 0x00]),
    }
}

/// The palette of a field draw list: the plugin palette, then [`INK`] and
/// [`OUTLINE`].
pub fn palette(mode: ColourMode) -> Vec<[u8; 4]> {
    let (ink, outline) = inks(mode);
    let mut p = dhruva_s52::plugin_palette(mode);
    p.push([ink[0], ink[1], ink[2], 255]);
    p.push([outline[0], outline[1], outline[2], 255]);
    p
}

/// The sizes of the marks, in logical pixels (the app's theme values).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarkSizes {
    pub staff: f32,
    /// A full barb; a half barb is half of it.
    pub barb: f32,
    /// Between barbs along the staff.
    pub gap: f32,
    /// A pennant along the staff.
    pub pennant: f32,
    /// The ring of a calm.
    pub calm: f32,
    pub line: f32,
    /// Between barbs or arrows on the chart, at a whole zoom.
    pub spacing: f32,
}

impl MarkSizes {
    pub const COMFORTABLE: MarkSizes = MarkSizes {
        staff: 26.0,
        barb: 10.5,
        gap: 4.2,
        pennant: 5.0,
        calm: 4.0,
        line: 1.7,
        spacing: 54.0,
    };
    pub const COMPACT: MarkSizes = MarkSizes {
        staff: 24.0,
        barb: 9.5,
        gap: 3.8,
        pennant: 4.6,
        calm: 3.5,
        line: 1.5,
        spacing: 56.0,
    };

    /// These sizes with anything unusable replaced by Comfortable's.
    pub fn sane(self) -> MarkSizes {
        let d = MarkSizes::COMFORTABLE;
        let f = |v: f32, d: f32, lo: f32, hi: f32| {
            if v.is_finite() { v.clamp(lo, hi) } else { d }
        };
        MarkSizes {
            staff: f(self.staff, d.staff, 8.0, 80.0),
            barb: f(self.barb, d.barb, 3.0, 40.0),
            gap: f(self.gap, d.gap, 1.0, 20.0),
            pennant: f(self.pennant, d.pennant, 1.0, 20.0),
            calm: f(self.calm, d.calm, 1.0, 20.0),
            line: f(self.line, d.line, 0.5, 6.0),
            spacing: f(self.spacing, d.spacing, 24.0, 200.0),
        }
    }

    /// For cache keys.
    pub(super) fn bits(&self) -> [u32; 7] {
        [
            self.staff,
            self.barb,
            self.gap,
            self.pennant,
            self.calm,
            self.line,
            self.spacing,
        ]
        .map(f32::to_bits)
    }
}

/// The pennants, full barbs and half barbs of a speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarbCounts {
    pub pennants: u32,
    pub full: u32,
    pub half: u32,
}

/// The 5 kn steps of a speed: 0 is calm (under 2.5 kn). `None` for a speed
/// that is not a number.
fn steps_of(kn: f32) -> Option<u16> {
    if !kn.is_finite() {
        return None;
    }
    if kn < 2.5 {
        return Some(0);
    }
    Some(((kn / 5.0).round() as u32).min(u32::from(MAX_STEPS)) as u16)
}

/// The pennants, full barbs and half barbs of a speed in knots; `None` for
/// calm (under 2.5 kn) and for a speed that is not a number.
pub fn barb_counts(kn: f32) -> Option<BarbCounts> {
    let n = u32::from(steps_of(kn)?) * 5;
    if n == 0 {
        return None;
    }
    let rest = n % 50;
    Some(BarbCounts {
        pennants: n / 50,
        full: rest / 10,
        half: (rest % 10) / 5,
    })
}

/// The symbol of the barb of a speed (a ring for a calm); `north` whether
/// the barbs sit on the left. `None` for a speed that is not a number.
pub fn barb_id(kn: f32, north: bool) -> Option<u16> {
    let n = steps_of(kn)?;
    // A calm has no side.
    let base = if north || n == 0 {
        BARB_NORTH
    } else {
        BARB_SOUTH
    };
    Some(base + n)
}

/// The symbol of an arrow about `len_px` long.
pub fn arrow_id(len_px: f32) -> u16 {
    let len = if len_px.is_finite() {
        len_px.round() as i64
    } else {
        i64::from(CURRENT_ARROW_PX)
    };
    ARROW + len.clamp(i64::from(ARROW_MIN_PX), i64::from(ARROW_MAX_PX)) as u16
}

/// Every symbol id.
pub fn ids() -> impl Iterator<Item = u16> {
    (BARB_NORTH..=BARB_NORTH + MAX_STEPS)
        .chain(BARB_SOUTH + 1..=BARB_SOUTH + MAX_STEPS)
        .chain(ARROW + ARROW_MIN_PX..=ARROW + ARROW_MAX_PX)
}

/// The lines and filled triangles of a mark, in logical pixels from its
/// place, pointing up (a wind from the north, or an arrow going north).
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub lines: Vec<Vec<[f32; 2]>>,
    pub fills: Vec<[[f32; 2]; 3]>,
    /// The width of the lines, without the outline.
    pub width: f32,
}

impl Shape {
    /// The box of the mark with its outline: left, top, right, bottom.
    pub fn bounds(&self) -> [f32; 4] {
        let m = self.width / 2.0 + OUTLINE_PX + 1.0;
        let points = self
            .lines
            .iter()
            .flatten()
            .chain(self.fills.iter().flatten());
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for p in points {
            b = [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ];
        }
        [b[0] - m, b[1] - m, b[2] + m, b[3] + m]
    }
}

/// The shape of a symbol; `None` for an id that is not one of these.
pub fn shape(id: u16, sizes: &MarkSizes) -> Option<Shape> {
    let barb = |n: u16, north: bool| {
        if n == 0 {
            let mut ring: Vec<[f32; 2]> = (0..16)
                .map(|i| {
                    let a = i as f32 / 16.0 * std::f32::consts::TAU;
                    [a.cos() * sizes.calm, a.sin() * sizes.calm]
                })
                .collect();
            ring.push(ring[0]);
            return Shape {
                lines: vec![ring],
                fills: vec![],
                width: sizes.line,
            };
        }
        let kn = u32::from(n) * 5;
        let c = barb_counts(kn as f32).unwrap_or(BarbCounts {
            pennants: 0,
            full: 0,
            half: 0,
        });
        // Looking along the staff from its outer end (down the screen), the
        // left is the screen's right.
        let side = if north { 1.0 } else { -1.0 };
        // A point `along` the staff from the station, `out` to the side and
        // leaning toward the outer end.
        let at = |along: f32, out: f32| [side * out, -(along + out * LEAN)];
        let mut lines = vec![vec![[0.0, 0.0], [0.0, -sizes.staff]]];
        let mut fills = Vec::new();
        let mut t = sizes.staff;
        for _ in 0..c.pennants {
            fills.push([at(t, 0.0), at(t - sizes.pennant, 0.0), at(t, sizes.barb)]);
            t -= sizes.pennant + sizes.gap;
        }
        for _ in 0..c.full {
            lines.push(vec![at(t, 0.0), at(t, sizes.barb)]);
            t -= sizes.gap;
        }
        if c.half > 0 {
            // A lone half barb is set in from the end, so it is not taken
            // for the start of a full one.
            if c.pennants == 0 && c.full == 0 {
                t -= sizes.gap;
            }
            lines.push(vec![at(t, 0.0), at(t, sizes.barb / 2.0)]);
        }
        let width = if kn as f32 >= GALE_KN {
            sizes.line * GALE_WIDTH
        } else {
            sizes.line
        };
        Shape {
            lines,
            fills,
            width,
        }
    };
    if (BARB_NORTH..=BARB_NORTH + MAX_STEPS).contains(&id) {
        return Some(barb(id - BARB_NORTH, true));
    }
    if (BARB_SOUTH + 1..=BARB_SOUTH + MAX_STEPS).contains(&id) {
        return Some(barb(id - BARB_SOUTH, false));
    }
    if (ARROW + ARROW_MIN_PX..=ARROW + ARROW_MAX_PX).contains(&id) {
        let len = f32::from(id - ARROW);
        let (half, head) = (len / 2.0, (len * 0.4).min(8.0));
        return Some(Shape {
            lines: vec![
                vec![[0.0, half], [0.0, -half]],
                vec![
                    [-head / 2.0, -half + head],
                    [0.0, -half],
                    [head / 2.0, -half + head],
                ],
            ],
            fills: vec![],
            width: sizes.line,
        });
    }
    None
}

/// Draw `shape` at `(x, y)` canvas pixels, turned `rotation_deg` clockwise,
/// `scale` canvas pixels to a logical one.
pub fn paint(
    canvas: &mut Pixmap,
    shape: &Shape,
    (x, y): (f32, f32),
    rotation_deg: f32,
    scale: f32,
    mode: ColourMode,
) {
    let (ink, outline) = inks(mode);
    let mut lines = PathBuilder::new();
    for l in &shape.lines {
        let Some(first) = l.first() else { continue };
        lines.move_to(first[0], first[1]);
        for p in &l[1..] {
            lines.line_to(p[0], p[1]);
        }
        if l.len() > 2 && l.first() == l.last() {
            lines.close();
        }
    }
    let mut fills = PathBuilder::new();
    for t in &shape.fills {
        fills.move_to(t[0][0], t[0][1]);
        fills.line_to(t[1][0], t[1][1]);
        fills.line_to(t[2][0], t[2][1]);
        fills.close();
    }
    let (lines, fills) = (lines.finish(), fills.finish());
    let at = Transform::from_translate(x, y)
        .pre_concat(Transform::from_rotate(rotation_deg))
        .pre_concat(Transform::from_scale(scale, scale));
    let mut pass = |colour: [u8; 3], extra: f32| {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(colour[0], colour[1], colour[2], 255));
        paint.anti_alias = true;
        let stroke = |width: f32| Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        if let Some(p) = &lines {
            canvas.stroke_path(p, &paint, &stroke(shape.width + extra), at, None);
        }
        if let Some(p) = &fills {
            canvas.fill_path(p, &paint, FillRule::Winding, at, None);
            if extra > 0.0 {
                canvas.stroke_path(p, &paint, &stroke(extra), at, None);
            }
        }
    };
    pass(outline, 2.0 * OUTLINE_PX);
    pass(ink, 0.0);
}

/// Where one sprite is in the atlas, and its place in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sprite {
    pub id: u16,
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    pub pivot_x: i16,
    pub pivot_y: i16,
}

/// The widest the atlas is, in pixels.
const ATLAS_WIDTH: u32 = 1024;

/// Every mark of `mode` and `sizes` as one PNG, `scale` pixels to a logical
/// one (the screen's device pixel ratio).
pub fn atlas(mode: ColourMode, sizes: &MarkSizes, scale: f32) -> (Vec<u8>, Vec<Sprite>) {
    let sizes = sizes.sane();
    let scale = if scale.is_finite() {
        scale.clamp(0.5, 4.0)
    } else {
        1.0
    };
    let mut sprites = Vec::new();
    let mut shapes = Vec::new();
    let (mut x, mut y, mut row) = (0u32, 0u32, 0u32);
    for id in ids() {
        let Some(s) = shape(id, &sizes) else { continue };
        let [l, t, r, b] = s.bounds();
        let (px, py) = ((-l * scale).ceil(), (-t * scale).ceil());
        let w = (px + (r * scale).ceil()).max(1.0) as u32;
        let h = (py + (b * scale).ceil()).max(1.0) as u32;
        if x + w > ATLAS_WIDTH {
            (x, y, row) = (0, y + row, 0);
        }
        sprites.push(Sprite {
            id,
            x: x as u16,
            y: y as u16,
            w: w as u16,
            h: h as u16,
            pivot_x: px as i16,
            pivot_y: py as i16,
        });
        shapes.push(s);
        x += w;
        row = row.max(h);
    }
    let Some(mut canvas) = Pixmap::new(ATLAS_WIDTH, (y + row).max(1)) else {
        return (Vec::new(), Vec::new());
    };
    // Each sprite on its own canvas, so none paints into its neighbour.
    for (sprite, s) in sprites.iter().zip(&shapes) {
        let Some(mut cell) = Pixmap::new(u32::from(sprite.w), u32::from(sprite.h)) else {
            continue;
        };
        let pivot = (f32::from(sprite.pivot_x), f32::from(sprite.pivot_y));
        paint(&mut cell, s, pivot, 0.0, scale, mode);
        canvas.draw_pixmap(
            i32::from(sprite.x),
            i32::from(sprite.y),
            cell.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    (canvas.encode_png().unwrap_or_default(), sprites)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: MarkSizes = MarkSizes::COMFORTABLE;

    fn barb(kn: f32, north: bool) -> Shape {
        shape(barb_id(kn, north).unwrap(), &S).unwrap()
    }

    /// (lines besides the staff, pennants)
    fn parts(s: &Shape) -> (usize, usize) {
        (s.lines.len() - 1, s.fills.len())
    }

    #[test]
    fn barb_parts_and_side_at_each_speed() {
        for kn in [0.0, 2.0] {
            let ring = barb(kn, true);
            assert!(ring.fills.is_empty());
            assert_eq!(ring.lines.len(), 1);
            assert_eq!(ring.lines[0].first(), ring.lines[0].last());
            assert_eq!(ring, barb(kn, false), "a calm has no side");
        }
        for (kn, want) in [
            (5.0, (1, 0)),
            (15.0, (2, 0)),
            (34.0, (4, 0)),
            (50.0, (0, 1)),
            (65.0, (2, 1)),
        ] {
            for north in [true, false] {
                let s = barb(kn, north);
                assert_eq!(parts(&s), want, "{kn} {north}");
                // The staff points up; the barbs are on one side of it.
                assert_eq!(s.lines[0], vec![[0.0, 0.0], [0.0, -26.0]]);
                let side = if north { 1.0 } else { -1.0 };
                let tips = s.lines[1..].iter().map(|l| l[1][0]);
                let tips = tips.chain(s.fills.iter().map(|f| f[2][0]));
                for x in tips {
                    assert!(x * side > 0.0, "{kn} {north}: {x}");
                }
            }
        }
        // A half is half a full barb.
        assert_eq!(barb(15.0, true).lines[2][1][0], S.barb / 2.0);
        // From 34 kn the line is thicker.
        assert_eq!(barb(30.0, true).width, S.line);
        assert_eq!(barb(35.0, true).width, S.line * GALE_WIDTH);
        assert!(barb_id(f32::NAN, true).is_none(), "no data is no ring");
    }

    #[test]
    fn night_marks_have_no_green_or_blue_and_each_is_outlined() {
        for (mode, night) in [(ColourMode::Night, true), (ColourMode::Day, false)] {
            let (png, sprites) = atlas(mode, &S, 2.0);
            let img = Pixmap::decode_png(&png).unwrap();
            assert_eq!(sprites.len(), ids().count());
            let colours: Vec<_> = img
                .pixels()
                .iter()
                .filter(|p| p.alpha() == 255)
                .map(|p| (p.red(), p.green(), p.blue()))
                .collect();
            let (ink, outline) = inks(mode);
            assert!(colours.contains(&(ink[0], ink[1], ink[2])));
            assert!(colours.contains(&(outline[0], outline[1], outline[2])));
            if night {
                assert!(img.pixels().iter().all(|p| p.green() == 0 && p.blue() == 0));
            }
        }
    }

    #[test]
    fn sprites_stay_inside_the_atlas_apart_and_hold_their_place() {
        for sizes in [MarkSizes::COMFORTABLE, MarkSizes::COMPACT] {
            let (png, sprites) = atlas(ColourMode::Day, &sizes, 3.0);
            let img = Pixmap::decode_png(&png).unwrap();
            for (n, a) in sprites.iter().enumerate() {
                assert!(u32::from(a.x + a.w) <= img.width());
                assert!(u32::from(a.y + a.h) <= img.height());
                assert!(a.pivot_x >= 0 && (a.pivot_x as u16) < a.w);
                assert!(a.pivot_y >= 0 && (a.pivot_y as u16) < a.h);
                for b in &sprites[n + 1..] {
                    let apart = a.x + a.w <= b.x
                        || b.x + b.w <= a.x
                        || a.y + a.h <= b.y
                        || b.y + b.h <= a.y;
                    assert!(apart, "{a:?} {b:?}");
                }
            }
            // Small enough to keep one for each colour mode.
            assert!(img.width() * img.height() * 4 < 12 << 20);
        }
    }

    #[test]
    fn the_palette_adds_ink_and_outline() {
        for mode in [ColourMode::Day, ColourMode::Dusk, ColourMode::Night] {
            let p = palette(mode);
            assert_eq!(p.len(), 18);
            let (ink, outline) = inks(mode);
            assert_eq!(p[usize::from(INK)][..3], ink);
            assert_eq!(p[usize::from(OUTLINE)][..3], outline);
        }
    }
}
