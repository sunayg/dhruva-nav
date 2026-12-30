// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine painter: draws a [`DrawList`] into a `tiny-skia` pixmap, for
//! the engine's own tile images and for tests. It is the reference painter:
//! the app's painter follows the same rules, which are written down in the
//! "Painting" section of [`crate::drawlist`].
//!
//! The painter never panics on a list that `DrawList::decode` accepts. It
//! clips lines, areas and clip-out rings to the canvas (plus a small
//! margin) itself, in `f64`, before handing them to `tiny-skia`, so huge
//! coordinates cost no more than small ones.

use crate::build::sane_px_per_mm;
use crate::drawlist::{DrawItem, DrawList, LineKind};
use crate::{Library, UNKNOWN_COLOUR};
use dhruva_core::ColourMode;
use fontdue::{Font, FontSettings, Metrics};
use lru::LruCache;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use tiny_skia::{
    FillRule, FilterQuality, IntRect, IntSize, LineCap, LineJoin, Mask, Paint, PathBuilder, Pixmap,
    PixmapPaint, Stroke, StrokeDash, Transform,
};

/// Tile units across the canvas.
const TILE_UNITS: f64 = 4096.0;
/// Dash on and off lengths, in millimetres, as OpenCPN draws them: its GL
/// dash (`libs/s52plib/src/s52plib.cpp` lines 5208-5212,
/// `RenderLS_Dash_GLSL`, with the shader in `s52shaders.cpp` lines
/// 270-274): a 3 mm period, on for 0.66 of it. Its comment notes S-52 asks
/// for 3.6 mm on, 1.8 mm off, shortened because it "looks better".
const DASH_MM: [f32; 2] = [1.98, 1.02];
/// Dot on and off lengths, in millimetres: OpenCPN's 1 mm period, on for
/// half of it (same place, lines 5213-5216).
const DOT_MM: [f32; 2] = [0.5, 0.5];
/// Lines wider than this (pixels) are drawn this wide.
const MAX_LINE_PX: f32 = 128.0;
/// Text larger than this (pixels) is not drawn.
const MAX_TEXT_PX: f32 = 256.0;
/// Glyph bitmaps kept, in bytes of coverage.
const GLYPH_CACHE_BYTES: usize = 4 << 20;
/// Symbol bitmaps kept.
const SYMBOL_CACHE_ENTRIES: usize = 2048;
/// Decoded atlases kept (one per atlas PNG; the library has three).
const ATLAS_CACHE_ENTRIES: usize = 6;

/// The label font, DejaVu Sans (see `data/font/LICENSE`).
const FONT_TTF: &[u8] = include_bytes!("../data/font/DejaVuSans.ttf");

/// Paints `list` into `canvas`, which is one tile: tile units map to
/// pixels by `canvas.width() / 4096`. Colours come from `lib`'s table for
/// `mode` and symbols from that mode's atlas. `px_per_mm` sizes symbols
/// and dash patterns and must be the one the list was built with (line
/// widths, text sizes and text offsets are already pixels in the list).
/// A bad `px_per_mm` (not finite, not positive) becomes
/// [`crate::LOGICAL_PX_PER_MM`]; it is kept within 0.5 to 50.
pub fn paint(
    list: &DrawList,
    lib: &Library,
    mode: ColourMode,
    px_per_mm: f32,
    canvas: &mut Pixmap,
) {
    let palette: Vec<[u8; 4]> = lib
        .colour_tokens()
        .iter()
        .map(|t| lib.colour(t, mode))
        .collect();
    paint_with_palette(list, &palette, lib, mode, px_per_mm, canvas);
}

/// [`paint`] with the colour table given: a colour id is an index into
/// `palette` (an id past its end paints [`UNKNOWN_COLOUR`]). Plugin layers
/// use it with [`crate::plugin_palette`]; symbols still come from `lib`'s
/// atlas for `mode`.
pub fn paint_with_palette(
    list: &DrawList,
    palette: &[[u8; 4]],
    lib: &Library,
    mode: ColourMode,
    px_per_mm: f32,
    canvas: &mut Pixmap,
) {
    let (w, h) = (canvas.width(), canvas.height());
    if w == 0 || h == 0 {
        return;
    }
    let mut p = Painter {
        canvas,
        size: [f64::from(w), f64::from(h)],
        scale: f64::from(w) / TILE_UNITS,
        ppm: sane_px_per_mm(px_per_mm),
        colours: palette.to_vec(),
        lib,
        atlas_png: lib.atlas_png(mode),
        visible: None,
    };
    for item in &list.items {
        match item {
            DrawItem::Triangles {
                colour,
                alpha,
                vertices,
            } => p.triangles(*colour, *alpha, vertices),
            DrawItem::Line {
                colour,
                width_px,
                dash,
                points,
            } => p.line(*colour, *width_px, *dash, points),
            DrawItem::Symbol {
                id,
                at,
                rotation_deg,
                size,
            } => p.symbol(*id, *at, *rotation_deg, *size),
            DrawItem::Text {
                text,
                at,
                offset_px,
                size_px,
                colour,
                hjust,
                vjust,
                ..
            } => p.text(text, *at, *offset_px, *size_px, *colour, *hjust, *vjust),
            DrawItem::ClipOut { rings } => p.clip_out(rings),
            DrawItem::ClipReset => p.visible = None,
            DrawItem::Clear { .. } => {}
            // One tile: the canvas is the tile, so the mark is cut there.
            DrawItem::PatternMark { id, at } => p.symbol(*id, *at, 0.0, 1.0),
        }
    }
}

type Pt = [f64; 2];

struct Painter<'a> {
    canvas: &'a mut Pixmap,
    /// Canvas width and height in pixels.
    size: [f64; 2],
    /// Pixels per tile unit.
    scale: f64,
    ppm: f64,
    colours: Vec<[u8; 4]>,
    lib: &'a Library,
    atlas_png: &'static [u8],
    /// What later items may still paint: `None` is everything; else 255
    /// where visible, 0 where cut out (ruling R16).
    visible: Option<Mask>,
}

/// An axis-aligned box: x0, y0, x1, y1.
type Rect = [f64; 4];

impl Painter<'_> {
    fn paint_of(&self, colour: u16, alpha: u8) -> Paint<'static> {
        let c = self
            .colours
            .get(usize::from(colour))
            .copied()
            .unwrap_or(UNKNOWN_COLOUR);
        let a = (u32::from(c[3]) * u32::from(alpha) + 127) / 255;
        let mut paint = Paint::default();
        paint.set_color_rgba8(c[0], c[1], c[2], a as u8);
        paint.anti_alias = true;
        paint
    }

    fn px(&self, p: [f32; 2]) -> Pt {
        [f64::from(p[0]) * self.scale, f64::from(p[1]) * self.scale]
    }

    /// The canvas grown by `m` pixels on each side.
    fn bounds(&self, m: f64) -> Rect {
        [-m, -m, self.size[0] + m, self.size[1] + m]
    }

    fn triangles(&mut self, colour: u16, alpha: u8, vertices: &[[f32; 2]]) {
        let r = self.bounds(1.0);
        let mut pb = PathBuilder::new();
        for t in vertices.as_chunks::<3>().0 {
            let tri = [self.px(t[0]), self.px(t[1]), self.px(t[2])];
            let poly = if tri.iter().all(|p| inside(*p, r)) {
                tri.to_vec()
            } else {
                clip_polygon(&tri, r)
            };
            add_polygon(&mut pb, &poly, true);
        }
        if let Some(path) = pb.finish() {
            let paint = self.paint_of(colour, alpha);
            self.canvas.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                self.visible.as_ref(),
            );
        }
    }

    fn line(&mut self, colour: u16, width_px: f32, dash: LineKind, points: &[[f32; 2]]) {
        if width_px.is_nan() || width_px <= 0.0 {
            return;
        }
        let width = width_px.min(MAX_LINE_PX);
        let intervals = match dash {
            LineKind::Solid => None,
            LineKind::Dash => Some(DASH_MM),
            LineKind::Dot => Some(DOT_MM),
        }
        .map(|mm| mm.map(|v| (f64::from(v) * self.ppm) as f32));
        let period = intervals.map_or(0.0, |i| f64::from(i[0] + i[1]));
        let r = self.bounds(f64::from(width) / 2.0 + 2.0);
        let paint = self.paint_of(colour, 255);
        let mut runs: Vec<(PathBuilder, f64)> = Vec::new();
        let mut open = false;
        // Distance along the line from its first point, in pixels.
        let mut along = 0.0f64;
        for seg in points.windows(2) {
            let (a, b) = (self.px(seg[0]), self.px(seg[1]));
            let len = (b[0] - a[0]).hypot(b[1] - a[1]);
            match clip_segment(a, b, r) {
                None => open = false,
                Some((t0, t1)) => {
                    let lerp = |t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                    if t0 > 0.0 || !open {
                        let mut pb = PathBuilder::new();
                        let s = lerp(t0);
                        pb.move_to(s[0] as f32, s[1] as f32);
                        runs.push((pb, along + len * t0));
                    }
                    let e = lerp(t1);
                    if let Some((pb, _)) = runs.last_mut() {
                        pb.line_to(e[0] as f32, e[1] as f32);
                    }
                    open = t1 >= 1.0;
                }
            }
            along += len;
        }
        for (pb, start) in runs {
            let Some(path) = pb.finish() else { continue };
            let mut stroke = Stroke {
                width,
                line_cap: LineCap::Butt,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            if let Some(i) = intervals {
                let offset = if period > 0.0 && start.is_finite() {
                    start.rem_euclid(period) as f32
                } else {
                    0.0
                };
                match StrokeDash::new(i.to_vec(), offset) {
                    Some(d) => stroke.dash = Some(d),
                    None => continue,
                }
            }
            self.canvas.stroke_path(
                &path,
                &paint,
                &stroke,
                Transform::identity(),
                self.visible.as_ref(),
            );
        }
    }

    /// A symbol at `size` times its full size, about its pivot.
    fn symbol(&mut self, id: u16, at: [f32; 2], rotation_deg: f32, size: f32) {
        let Some(def) = self.lib.symbols().get(usize::from(id)) else {
            return;
        };
        let [ax, ay, aw, ah] = def.atlas_rect;
        if aw == 0 || ah == 0 {
            return;
        }
        let k = f64::from(def.size_mm[0]) * self.ppm / f64::from(aw) * f64::from(size);
        if !(k > 0.0 && k.is_finite()) {
            return;
        }
        let at = self.px(at);
        let [pvx, pvy] = def.pivot.map(f64::from);
        // Farthest a symbol pixel can be from its pivot.
        let reach = k * (f64::from(aw) + f64::from(ah) + pvx.abs() + pvy.abs());
        if !inside(at, self.bounds(reach)) {
            return;
        }
        let Some(bitmap) = symbol_bitmap(self.atlas_png, [ax, ay, aw, ah]) else {
            return;
        };
        let rot = rotation_deg.rem_euclid(360.0);
        let rot = if rot.is_finite() { rot } else { 0.0 };
        let t = Transform::from_translate(at[0] as f32, at[1] as f32)
            .pre_rotate(rot)
            .pre_scale(k as f32, k as f32)
            .pre_translate(-pvx as f32, -pvy as f32);
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..PixmapPaint::default()
        };
        self.canvas.draw_pixmap(
            0,
            0,
            Pixmap::as_ref(&bitmap),
            &paint,
            t,
            self.visible.as_ref(),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        text: &str,
        at: [f32; 2],
        offset_px: [f32; 2],
        size_px: f32,
        colour: u16,
        hjust: u8,
        vjust: u8,
    ) {
        if !(1.0..=MAX_TEXT_PX).contains(&size_px) {
            return;
        }
        let Some(font) = font() else { return };
        let glyphs: Vec<u16> = text
            .chars()
            .map(|c| font.lookup_glyph_index(c))
            .filter(|&g| g != 0)
            .collect();
        if glyphs.is_empty() {
            return;
        }
        let advance: f64 = glyphs
            .iter()
            .map(|&g| f64::from(font.metrics_indexed(g, size_px).advance_width))
            .sum();
        let (ascent, descent) = font
            .horizontal_line_metrics(size_px)
            .map_or((0.8 * size_px, -0.2 * size_px), |m| (m.ascent, m.descent));
        let (ascent, descent) = (f64::from(ascent), f64::from(descent));
        let at = self.px(at);
        let x = at[0] + f64::from(offset_px[0]);
        let y = at[1] + f64::from(offset_px[1]);
        let mut pen = match hjust {
            2 => x - advance,
            3 => x,
            _ => x - advance / 2.0,
        };
        let baseline = match vjust {
            1 => y + descent,
            3 => y + ascent,
            _ => y + (ascent + descent) / 2.0,
        };
        // The whole box is off the canvas: nothing to do.
        if !(pen + advance >= -1.0
            && pen <= self.size[0] + 1.0
            && baseline - ascent <= self.size[1] + 1.0
            && baseline - descent >= -1.0)
        {
            return;
        }
        let c = self
            .colours
            .get(usize::from(colour))
            .copied()
            .unwrap_or(UNKNOWN_COLOUR);
        for g in glyphs {
            let m = font.metrics_indexed(g, size_px);
            let gx = (pen + f64::from(m.xmin)).round();
            let gy = (baseline - f64::from(m.height as i32 + m.ymin)).round();
            pen += f64::from(m.advance_width);
            if m.width == 0
                || m.height == 0
                || gx > self.size[0]
                || gy > self.size[1]
                || gx + (m.width as f64) < 0.0
                || gy + (m.height as f64) < 0.0
            {
                continue;
            }
            let Some(bitmap) = glyph_bitmap(font, g, size_px, c) else {
                continue;
            };
            self.canvas.draw_pixmap(
                gx as i32,
                gy as i32,
                bitmap.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                self.visible.as_ref(),
            );
        }
    }

    fn clip_out(&mut self, rings: &[Vec<[f32; 2]>]) {
        let r = self.bounds(2.0);
        let mut pb = PathBuilder::new();
        for ring in rings {
            let poly: Vec<Pt> = ring.iter().map(|p| self.px(*p)).collect();
            let poly = if poly.iter().all(|p| inside(*p, r)) {
                poly
            } else {
                clip_polygon(&poly, r)
            };
            add_polygon(&mut pb, &poly, false);
        }
        let Some(path) = pb.finish() else { return };
        let (w, h) = (self.canvas.width(), self.canvas.height());
        let Some(mut cut) = Mask::new(w, h) else {
            return;
        };
        cut.fill_path(&path, FillRule::EvenOdd, true, Transform::identity());
        let vis = match &mut self.visible {
            Some(v) => v,
            None => {
                let Some(mut v) = Mask::new(w, h) else { return };
                v.data_mut().fill(255);
                self.visible.insert(v)
            }
        };
        // Union by adding cut coverage (capped): two ClipOuts that share an
        // edge mid-pixel each cut half that pixel, and together cut all of
        // it. Multiplying the visible parts left a quarter showing, and
        // max(old_cut, new_cut) half: both a faint seam.
        for (v, c) in vis.data_mut().iter_mut().zip(cut.data()) {
            *v = v.saturating_sub(*c);
        }
    }
}

fn inside(p: Pt, r: Rect) -> bool {
    p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3]
}

/// Adds a closed polygon. With `same_winding`, it is turned to one winding
/// first, so a set of touching triangles fills as one area (no seams), and
/// a polygon with no area is left out.
fn add_polygon(pb: &mut PathBuilder, poly: &[Pt], same_winding: bool) {
    if poly.len() < 3 {
        return;
    }
    let mut area = 0.0;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        area += a[0] * b[1] - b[0] * a[1];
    }
    if same_winding && (area.is_nan() || area.abs() <= 1e-12) {
        return;
    }
    let mut add = |p: &Pt, first: bool| {
        let (x, y) = (p[0] as f32, p[1] as f32);
        if first {
            pb.move_to(x, y)
        } else {
            pb.line_to(x, y)
        }
    };
    if same_winding && area < 0.0 {
        for (i, p) in poly.iter().rev().enumerate() {
            add(p, i == 0);
        }
    } else {
        for (i, p) in poly.iter().enumerate() {
            add(p, i == 0);
        }
    }
    pb.close();
}

/// The part of segment `a`..`b` inside `r`, as parameters `t0 <= t1` in
/// 0..=1 (Liang–Barsky).
fn clip_segment(a: Pt, b: Pt, r: Rect) -> Option<(f64, f64)> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [
        (-d[0], a[0] - r[0]),
        (d[0], r[2] - a[0]),
        (-d[1], a[1] - r[1]),
        (d[1], r[3] - a[1]),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if !t.is_finite() {
                // Overflow: a segment this long is never partly drawn.
                return None;
            }
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
        }
    }
    (t0 <= t1).then_some((t0, t1))
}

/// Cuts a closed polygon to `r` (Sutherland–Hodgman). Inside `r`, every
/// point keeps its winding number, so even-odd and non-zero fills are
/// unchanged there.
fn clip_polygon(poly: &[Pt], r: Rect) -> Vec<Pt> {
    let mut out = poly.to_vec();
    // (axis, bound, keep points >= bound?)
    for (axis, bound, keep_above) in [
        (0, r[0], true),
        (0, r[2], false),
        (1, r[1], true),
        (1, r[3], false),
    ] {
        if out.is_empty() {
            break;
        }
        let ins = |p: &Pt| {
            if keep_above {
                p[axis] >= bound
            } else {
                p[axis] <= bound
            }
        };
        let src = std::mem::take(&mut out);
        for i in 0..src.len() {
            let cur = src[i];
            let prev = src[(i + src.len() - 1) % src.len()];
            let (ci, pi) = (ins(&cur), ins(&prev));
            if ci != pi {
                let t = (bound - prev[axis]) / (cur[axis] - prev[axis]);
                let t = if t.is_finite() {
                    t.clamp(0.0, 1.0)
                } else {
                    0.5
                };
                let mut p = [
                    prev[0] + (cur[0] - prev[0]) * t,
                    prev[1] + (cur[1] - prev[1]) * t,
                ];
                p[axis] = bound;
                let other = 1 - axis;
                if !p[other].is_finite() {
                    p[other] = if cur[other].is_finite() {
                        cur[other]
                    } else {
                        0.0
                    };
                }
                out.push(p);
            }
            if ci {
                out.push(cur);
            }
        }
    }
    // Every point is now within `r` (up to rounding): keep it so.
    for p in &mut out {
        p[0] = p[0].clamp(r[0], r[2]);
        p[1] = p[1].clamp(r[1], r[3]);
    }
    out
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn font() -> Option<&'static Font> {
    static FONT: OnceLock<Option<Font>> = OnceLock::new();
    FONT.get_or_init(|| Font::from_bytes(FONT_TTF, FontSettings::default()).ok())
        .as_ref()
}

/// A decoded atlas, by the address of its PNG bytes (each mode has its
/// own embedded PNG, and they live as long as the program).
fn atlas(png: &'static [u8]) -> Option<Arc<Pixmap>> {
    type Entry = (usize, usize, Option<Arc<Pixmap>>);
    static ATLASES: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
    let key = (png.as_ptr() as usize, png.len());
    let mut a = lock(&ATLASES);
    if let Some(e) = a.iter().find(|e| (e.0, e.1) == key) {
        return e.2.clone();
    }
    let decoded = Pixmap::decode_png(png).ok().map(Arc::new);
    if decoded.is_none() {
        log::warn!("symbol atlas is not a readable PNG; symbols are not drawn");
    }
    if a.len() >= ATLAS_CACHE_ENTRIES {
        a.remove(0);
    }
    a.push((key.0, key.1, decoded.clone()));
    decoded
}

/// One symbol's bitmap cut from the atlas. `None` if the rect is not
/// inside the atlas.
fn symbol_bitmap(png: &'static [u8], rect: [u16; 4]) -> Option<Arc<Pixmap>> {
    type Key = (usize, [u16; 4]);
    static SYMBOLS: OnceLock<Mutex<LruCache<Key, Option<Arc<Pixmap>>>>> = OnceLock::new();
    let cache = SYMBOLS.get_or_init(|| {
        Mutex::new(LruCache::new(
            std::num::NonZeroUsize::new(SYMBOL_CACHE_ENTRIES).expect("non-zero"),
        ))
    });
    let key = (png.as_ptr() as usize, rect);
    if let Some(v) = lock(cache).get(&key) {
        return v.clone();
    }
    let atlas = atlas(png)?;
    let [x, y, w, h] = rect.map(u32::from);
    let cut = (x + w <= atlas.width() && y + h <= atlas.height())
        .then(|| IntRect::from_xywh(x as i32, y as i32, w, h))
        .flatten()
        .and_then(|r| atlas.clone_rect(r))
        .map(Arc::new);
    lock(cache).put(key, cut.clone());
    cut
}

fn glyph_cache() -> &'static Mutex<GlyphCache> {
    static GLYPHS: OnceLock<Mutex<GlyphCache>> = OnceLock::new();
    GLYPHS.get_or_init(|| {
        Mutex::new(GlyphCache {
            lru: LruCache::unbounded(),
            bytes: 0,
        })
    })
}

/// A glyph's metrics and coverage (one byte a pixel).
type Glyph = (Metrics, Vec<u8>);

struct GlyphCache {
    lru: LruCache<(u16, u32), Arc<Glyph>>,
    bytes: usize,
}

/// A glyph's coverage, rasterised once per glyph and size (the cache holds
/// at most [`GLYPH_CACHE_BYTES`]).
fn glyph_coverage(font: &Font, glyph: u16, size_px: f32) -> Arc<Glyph> {
    let cache = glyph_cache();
    let key = (glyph, size_px.to_bits());
    if let Some(v) = lock(cache).lru.get(&key) {
        return v.clone();
    }
    let g = Arc::new(font.rasterize_indexed(glyph, size_px));
    let mut c = lock(cache);
    if c.lru.put(key, g.clone()).is_none() {
        c.bytes += g.1.len();
    }
    while c.bytes > GLYPH_CACHE_BYTES {
        match c.lru.pop_lru() {
            Some((_, old)) => c.bytes -= old.1.len(),
            None => break,
        }
    }
    g
}

/// A glyph coloured `c`, premultiplied.
fn glyph_bitmap(font: &Font, glyph: u16, size_px: f32, c: [u8; 4]) -> Option<Pixmap> {
    let g = glyph_coverage(font, glyph, size_px);
    let (m, cov) = (&g.0, &g.1);
    let size = IntSize::from_wh(u32::try_from(m.width).ok()?, u32::try_from(m.height).ok()?)?;
    let mut data = Vec::with_capacity(cov.len() * 4);
    for &v in cov {
        let a = u32::from(c[3]) * u32::from(v) / 255;
        for ch in &c[..3] {
            data.push(((u32::from(*ch) * a + 127) / 255) as u8);
        }
        data.push(a as u8);
    }
    Pixmap::from_vec(data, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_cache_stays_bounded() {
        let font = font().unwrap();
        let g = font.lookup_glyph_index('W');
        for i in 0..400 {
            glyph_coverage(font, g, 100.0 + i as f32 * 0.25);
        }
        let c = lock(glyph_cache());
        assert!(c.bytes <= GLYPH_CACHE_BYTES);
        assert!(c.lru.len() < 400);
    }

    #[test]
    fn segment_clip() {
        let r = [0.0, 0.0, 10.0, 10.0];
        assert_eq!(
            clip_segment([-10.0, 5.0], [20.0, 5.0], r),
            Some((1.0 / 3.0, 2.0 / 3.0))
        );
        assert_eq!(clip_segment([-10.0, -5.0], [20.0, -5.0], r), None);
        assert_eq!(clip_segment([5.0, 5.0], [5.0, 5.0], r), Some((0.0, 1.0)));
        assert!(clip_segment([-3e38, 5.0], [3e38, 5.0], r).is_some());
    }

    #[test]
    fn polygon_clip_keeps_inside_part() {
        let r = [0.0, 0.0, 10.0, 10.0];
        let big = [
            [-1e300, -1e300],
            [1e300, -1e300],
            [1e300, 1e300],
            [-1e300, 1e300],
        ];
        let out = clip_polygon(&big, r);
        assert!(out.iter().all(|p| inside(*p, r)));
        let mut area = 0.0;
        for i in 0..out.len() {
            let (a, b) = (out[i], out[(i + 1) % out.len()]);
            area += a[0] * b[1] - b[0] * a[1];
        }
        assert!((area.abs() / 2.0 - 100.0).abs() < 1e-6, "{out:?}");
    }
}
