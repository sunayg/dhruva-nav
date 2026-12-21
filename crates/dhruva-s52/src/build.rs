// SPDX-License-Identifier: GPL-3.0-or-later

//! The draw-list builder: S-57 cells to the draw list of one tile.
//!
//! # What goes in, in what order
//!
//! `cells` run coarse to fine (by compilation scale). The list is built
//! finest first (rulings R15, R16, R20):
//! 1. For each cell, finest first: one `ClipOut` per ring of each raster in
//!    `req.clip_out` that is more detailed than this cell (smaller scale)
//!    and was not cut before a finer cell; then the cell's geometry, in
//!    S-52 display-priority order (within a priority: area fills, pattern
//!    symbols, lines, complex-line symbols); then one `ClipOut` with all
//!    the rings of its coverage (read even-odd, so a hole in it is not
//!    cut) if a coarser cell follows. A `ClipOut` cuts every later item,
//!    so a raster only cuts the cells coarser than it, a coarser cell
//!    never shows where a finer one has data, and a cell is never cut by
//!    its own coverage. A cell is skipped outright when the tile lies
//!    wholly inside one finer cell's coverage (no ring of its holes in the
//!    tile) or one ring of a finer raster already drawn.
//! 2. If any `ClipOut` came before: a `ClipReset`. No raster `ClipOut`
//!    comes again.
//! 3. Every label (point symbols and text) of every cell, in priority
//!    order, after all geometry, so no coarse area paints over a finer
//!    cell's label that sticks out past its coverage. A cell's label whose
//!    anchor lies under a finer cell's coverage (each finer cell tested on
//!    its own, even-odd), or under a raster more detailed than the cell,
//!    is left out.
//!
//! # Geometry
//!
//! All positions are worked out in world units (tile units over the whole
//! world at the tile's zoom, `f64`) from the unclipped geometry, then made
//! relative to the tile. Areas are clipped to the tile itself (0..4096) and
//! cut into triangles (even-odd), so two tiles' triangles meet without gap
//! or overlap. Lines are clipped to the tile plus 64 units, so a stroke's
//! end lies past the edge and meets the neighbour's without a notch; the
//! painter clips both to the tile rect (see the painter contract in
//! [`crate::drawlist`]). Points closer than a quarter pixel to the
//! previous one are dropped.
//!
//! # Labels
//!
//! Point symbols and texts are labels. A label belongs to the tile that
//! holds its anchor (half-open: `0 <= x < 4096`), worked out in world
//! units so two tiles never both claim it. Labels with an anchor within 64
//! units outside the tile still take part in placement, so this tile's
//! labels give way to them, but are not drawn here. Ruling R17: only text
//! is de-cluttered. Every symbol label (buoys, beacons, lights, flares,
//! soundings, isolated dangers, ...) is placed, first and never dropped;
//! SCAMIN and the display category still thin symbols. Text is then placed
//! important first (S-52 text group under 20, ruling R35), then by display
//! priority, highest first; then finer cells first, then file
//! order. A text whose box overlaps a box placed before (a symbol, or a
//! text of another feature) is dropped. Each sounding is one label, and
//! its own feature for placement, so a text gives way to it. Area
//! patterns, complex-line symbols and light arcs are not labels.
//!
//! # Symbol angles (ruling R18)
//!
//! A symbol OpenCPN marks `definition V` is turned by the instruction's
//! angle (fixed, or `ORIENT`), less the angle its bitmap is already drawn
//! at ([`crate::SymbolDef::bitmap_angle_deg`]: the light flares). A
//! `definition R` symbol is drawn upright, as OpenCPN draws raster
//! symbols. See `symbol_rotation`.
//!
//! # Sizes
//!
//! S-52 sizes are millimetres: `px_per_mm` turns them into pixels, and a
//! pixel is 16 tile units. Sizes follow OpenCPN (ruling R30):
//! - A raster symbol bitmap pixel and an S-52 line width unit are one
//!   logical pixel, kept in millimetres as [`RASTER_MM_PER_PX`] (25.4/96):
//!   `width_px = max(1, width × 25.4/96 × px_per_mm)`, so `width` logical
//!   px at the app's density, never under 1 px.
//! - Light sector arcs are 20 mm (less for a short VALNMR) and their legs
//!   25 mm, as OpenCPN's `s52cnsy.cpp` 1216-1217 and 1519-1520.
//! - Text (ruling R31): from the CHARS body size `b` in points,
//!   `pt = max(10, 10 + min(20, b) / 20 × 4)` as OpenCPN's
//!   `s52plib.cpp` 2531-2551 with its default 10 pt base font, drawn at
//!   `pt × 25.4/72 × px_per_mm` px. Offsets are in those text sizes. See
//!   `text_px`.

use crate::csp;
use crate::drawlist::{self, DrawItem, DrawList};
use crate::instruction::{self, Instruction, LineKind, Parsed, Rotation};
use crate::labels::{Placer, Rect};
use crate::tessellate::{self, P, Square};
use crate::{
    CellContext, Library, Lookup, RASTER_MM_PER_PX, S52Settings, SymbolDef, portray,
    portray_lookup, scamin_exempt, select_lookup,
};
use dhruva_core::{
    Bounds, LatLon, RasterClip, TileId, lonlat_to_world_px, world_px_to_lonlat, wrap_offsets,
};
use dhruva_s57::{Feature, Geometry, PreparedCell};
use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

/// Logical pixels per millimetre on desktop, and the default for a bad
/// `px_per_mm` and for headless images: Flutter's logical pixel, "roughly
/// 38 logical pixels per centimeter, or about 96 logical pixels per inch"
/// (sky_engine `ui/window.dart` 119), ruling R29. The app picks its
/// density per platform (ruling R34): on Android a logical pixel is the
/// display density's 1/160 inch, so it passes 160 / 25.4 there.
pub const LOGICAL_PX_PER_MM: f32 = 96.0 / 25.4;

/// Tile units across a tile.
const TILE: f64 = 4096.0;
/// Tile units per pixel (4096 / 256).
pub(crate) const UNITS_PER_PX: f64 = 16.0;
/// Margin, in tile units, for symbols and labels that straddle the edge.
const BUFFER: f64 = 64.0;
/// Points closer than this (tile units, a quarter pixel) to the previous
/// one are dropped.
const SIMPLIFY: f64 = 4.0;
/// ClipOut rings are clipped to the tile and this much around it.
pub(crate) const CLIP_MARGIN: f64 = 4096.0;
/// How far past the tile a world copy of a feature still counts, in units:
/// as far as its strokes run.
pub(crate) const WRAP_MARGIN: f64 = BUFFER;
/// How far from its light an arc or sector leg can reach, in millimetres
/// (the largest all-round circle is 25 mm, the legs 25 mm).
const LIGHT_REACH_MM: f64 = 26.0;
/// Arc segments are at most this many degrees.
const ARC_STEP_DEG: f64 = 3.0;
/// A sector limit beyond this (in degrees) is bad data.
const MAX_SECTOR_DEG: f64 = 720.0;
/// Most pattern symbols one area gives in one tile.
const MAX_GRID_ANCHORS: usize = 4096;
/// Most complex-line symbols one line gives in one tile.
const MAX_REPEATS: usize = 4096;
/// Pattern and line-style repeats shorter than this (mm) are not drawn.
const MIN_REPEAT_MM: f64 = 1.0;
/// S-52 text groups under this are important text (OpenCPN's "important
/// text only" keeps them, `s52plib.cpp` 2460): clearances, depths and the
/// like (ruling R35).
const IMPORTANT_TEXT_GROUP: u32 = 20;
/// Millimetres per point.
const MM_PER_PT: f64 = 25.4 / 72.0;
/// OpenCPN's chart text base size in points: its default chart font.
const TEXT_BASE_PT: f64 = 10.0;
/// Estimated width of a character, as a part of the body size.
const TEXT_WIDTH_PER_CHAR: f64 = 0.6;
/// Metres per pixel at zoom 0 on the equator (256 px tiles).
const M_PER_PX_Z0: f64 = 156_543.033_928_040_97;
/// `px_per_mm` is kept in this range (a bad value becomes the app's).
const PX_PER_MM_RANGE: (f32, f32) = (0.5, 50.0);
/// Set in a sounding's label owner, so each sounding is its own feature
/// for placement (a text gives way to every sounding).
const SOUNDING_OWNER: u64 = 1 << 63;

// Drawing order within one display priority.
const RANK_AREA: u8 = 0;
const RANK_PATTERN: u8 = 1;
const RANK_LINE: u8 = 2;
const RANK_SYMBOL: u8 = 3;
const RANK_TEXT: u8 = 4;

/// One tile to build.
#[derive(Clone, Debug, PartialEq)]
pub struct VectorRequest {
    pub tile: TileId,
    pub settings: S52Settings,
    /// Pixels per millimetre. Not finite or not positive: the app's
    /// [`LOGICAL_PX_PER_MM`]; otherwise kept within 0.5..=50.
    pub px_per_mm: f32,
    /// Where raster charts win, each with its scale: nothing of a cell
    /// strictly coarser than a raster shows inside its rings (ruling R20).
    pub clip_out: Vec<RasterClip>,
}

/// The scale denominator a tile is seen at: ground metres per pixel at the
/// tile's middle latitude, over the pixel's size (`1 / px_per_mm` mm).
/// SCAMIN hides a feature when this is above its value.
pub fn view_scale(tile: TileId, px_per_mm: f32) -> f64 {
    let n = 2f64.powi(i32::from(tile.z));
    let y = (f64::from(tile.y) + 0.5) / n;
    let lat = (PI * (1.0 - 2.0 * y)).sinh().atan();
    M_PER_PX_Z0 * lat.cos() / n * 1000.0 * f64::from(px_per_mm)
}

/// Opacity (0..=255) of an area fill with `transparency_pct` percent
/// transparency (S-52's codes 1..=4 are 25, 50, 75, 100 %).
pub fn fill_alpha(transparency_pct: u8) -> u8 {
    let pct = f64::from(transparency_pct.min(100));
    (255.0 * (100.0 - pct) / 100.0).round() as u8
}

pub(crate) fn sane_px_per_mm(v: f32) -> f64 {
    let v = if v.is_finite() && v > 0.0 {
        v
    } else {
        LOGICAL_PX_PER_MM
    };
    f64::from(v.clamp(PX_PER_MM_RANGE.0, PX_PER_MM_RANGE.1))
}

/// How the builder draws a feature, when it does.
pub(crate) enum Shown<'l> {
    /// A SOUNDG feature: each sounding is drawn, at this display priority.
    Soundings { priority: u8 },
    /// Any other feature: its lookup and what it draws.
    Drawn {
        lookup: &'l Lookup,
        instructions: Vec<(Instruction, u8)>,
    },
}

impl Shown<'_> {
    /// The S-52 display priority it is drawn at.
    pub(crate) fn priority(&self) -> u8 {
        match self {
            Shown::Soundings { priority } => *priority,
            Shown::Drawn { lookup, .. } => lookup.priority,
        }
    }
}

/// Whether `f` is drawn at view scale `scale` ([`view_scale`]), and how:
/// it has a lookup, its display category is shown (or a conditional
/// procedure promotes it), SCAMIN does not hide it, and it gives at least
/// one instruction. The one rule for the draw lists and for pick.
pub(crate) fn shown<'l>(
    f: &Feature,
    lib: &'l Library,
    s: &S52Settings,
    ctx: &CellContext,
    scale: f64,
) -> Option<Shown<'l>> {
    // Beyond SCAMIN: the view is less detailed than `f` allows.
    let beyond_scamin = f.scamin.is_some_and(|m| scale > f64::from(m));
    if let Geometry::Soundings(_) = f.geometry {
        // Soundings are never Display Base: SCAMIN applies. The lookup's
        // CS(SOUNDG02) cannot place digits per sounding (ruling R7b), so
        // its output only tells whether the feature shows and at what
        // priority.
        if beyond_scamin {
            return None;
        }
        let &(_, priority) = portray(f, lib, s, ctx).first()?;
        return Some(Shown::Soundings { priority });
    }
    let lookup = select_lookup(f, lib)?;
    // SCAMIN is decided after the lookup: it never hides Display Base,
    // group 1, meta objects, or a feature promoted to Display Base.
    if beyond_scamin && !scamin_exempt(f, lookup, s, ctx) {
        return None;
    }
    let instructions = portray_lookup(f, lookup, s, ctx);
    if instructions.is_empty() {
        return None;
    }
    Some(Shown::Drawn {
        lookup,
        instructions,
    })
}

/// The index in `cell.cell.features` of `f`, one of its features (as
/// [`PreparedCell::features_in`] gives them).
pub(crate) fn feature_index(cell: &PreparedCell, f: &Feature) -> usize {
    let base = cell.cell.features.as_ptr() as usize;
    let size = std::mem::size_of::<Feature>().max(1);
    (f as *const Feature as usize).wrapping_sub(base) / size
}

/// The tile in world units.
pub(crate) struct Frame {
    tile: TileId,
    /// World units of the tile's top-left corner.
    origin: P,
    /// World size in units.
    world: f64,
    px_per_mm: f64,
    units_per_mm: f64,
}

impl Frame {
    pub(crate) fn new(tile: TileId, px_per_mm: f64) -> Frame {
        Frame {
            tile,
            origin: [f64::from(tile.x) * TILE, f64::from(tile.y) * TILE],
            world: TILE * 2f64.powi(i32::from(tile.z)),
            px_per_mm,
            units_per_mm: px_per_mm * UNITS_PER_PX,
        }
    }

    /// World units of `p`, its longitude taken within half a world of the
    /// tile (so features across 180 degrees stay whole). None if not finite.
    pub(crate) fn world_of(&self, p: LatLon) -> Option<P> {
        if !p.lat.is_finite() || !p.lon.is_finite() {
            return None;
        }
        let (x, y) = lonlat_to_world_px(p, self.tile.z);
        let (mut x, y) = (x * UNITS_PER_PX, y * UNITS_PER_PX);
        let centre = self.origin[0] + TILE / 2.0;
        if x - centre > self.world / 2.0 {
            x -= self.world;
        } else if x - centre < -self.world / 2.0 {
            x += self.world;
        }
        Some([x, y])
    }

    fn local(&self, w: P) -> P {
        [w[0] - self.origin[0], w[1] - self.origin[1]]
    }

    /// A ring of world points in tile units.
    fn local_ring(&self, ring: &[P]) -> Vec<P> {
        ring.iter().map(|p| self.local(*p)).collect()
    }

    /// Whether this tile holds the world point (half-open on each axis).
    fn owns(&self, w: P) -> bool {
        let l = self.local(w);
        (0.0..TILE).contains(&l[0]) && (0.0..TILE).contains(&l[1])
    }

    /// The tile and `margin` units around it, in degrees.
    fn bounds(&self, margin: f64) -> Bounds {
        let z = self.tile.z;
        let px = |v: f64| v / UNITS_PER_PX;
        let nw = world_px_to_lonlat(px(self.origin[0] - margin), px(self.origin[1] - margin), z);
        let se = world_px_to_lonlat(
            px(self.origin[0] + TILE + margin),
            px(self.origin[1] + TILE + margin),
            z,
        );
        let (mut west, mut east) = (nw.lon, se.lon);
        if east - west >= 360.0 {
            (west, east) = (-180.0, 180.0);
        } else {
            if west < -180.0 {
                west += 360.0;
            }
            if east > 180.0 {
                east -= 360.0;
            }
        }
        Bounds {
            south: se.lat,
            west,
            north: nw.lat,
            east,
        }
    }

    /// `p` with its x moved by whole worlds into the half world round the
    /// tile's centre (`centre - world/2 <= x < centre + world/2`). x is
    /// first rounded to a thousandth of a unit, so a point on the seam
    /// (180 degrees) comes out the same whichever copy of it a tile worked
    /// out: exactly one tile owns it.
    pub(crate) fn fold(&self, mut p: P) -> P {
        let centre = self.origin[0] + TILE / 2.0;
        let x = (p[0] * 1e3).round() / 1e3;
        let turns = ((x - centre + self.world / 2.0) / self.world).floor();
        if turns.is_finite() {
            p[0] = x - turns * self.world;
        }
        p
    }

    /// The longitude at the tile's centre.
    fn centre_lon(&self) -> f64 {
        (self.origin[0] + TILE / 2.0) / self.world * 360.0 - 180.0
    }

    /// Paths of one feature (or cell) in world units, in one phase: the
    /// first point of the first path is taken within half a world of the
    /// tile's centre, every other point within half a world of the one
    /// before, and later paths start near the first path's start (so the
    /// holes of an area stay with its outer ring). Points that are not
    /// finite are dropped, and so are points within [`SIMPLIFY`] of the
    /// one before (the last point is always kept, so rings stay closed).
    /// A closed ring that would be left with fewer than four points (it is
    /// under a few units wide) keeps its corners up to [`MAX_KEPT_RING`],
    /// else its extreme points: a bounded stand-in that still has its
    /// size, so a box a quarter pixel wide still fills.
    ///
    /// The result holds the paths once per world copy that reaches the
    /// tile and `margin` units round it: a feature across 180 degrees
    /// shows at both ends of a tile as wide as the world. The copy that
    /// needs no shift (if it reaches the tile) comes first. A shape whose
    /// longitude span reaches half the world (180 degrees) is never drawn:
    /// the result is empty.
    pub(crate) fn world_copies<T: AsRef<[LatLon]>>(
        &self,
        paths: &[T],
        margin: f64,
    ) -> Vec<Vec<Vec<P>>> {
        let mut start: Option<f64> = None;
        let mut base: Vec<Vec<P>> = Vec::with_capacity(paths.len());
        let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
        for pts in paths {
            let pts = pts.as_ref();
            let mut prev = start.unwrap_or_else(|| self.centre_lon());
            let mut raw: Vec<P> = Vec::with_capacity(pts.len());
            for p in pts {
                if !p.lat.is_finite() || !p.lon.is_finite() {
                    continue;
                }
                // As `unwrap_lons`: to within half a turn of the point before.
                let d = p.lon - prev;
                let lon = if d.is_finite() {
                    p.lon - 360.0 * (d / 360.0).round()
                } else {
                    p.lon
                };
                prev = lon;
                if start.is_none() {
                    start = Some(lon);
                }
                let (x, y) = lonlat_to_world_px(LatLon { lat: p.lat, lon }, self.tile.z);
                raw.push([x * UNITS_PER_PX, y * UNITS_PER_PX]);
            }
            let n = raw.len();
            let mut out: Vec<P> = Vec::with_capacity(n);
            for (i, w) in raw.iter().enumerate() {
                let kept = out.len();
                if let Some(last) = out.last_mut() {
                    let close =
                        (w[0] - last[0]).abs() < SIMPLIFY && (w[1] - last[1]).abs() < SIMPLIFY;
                    if close {
                        if i == n - 1 && kept > 1 {
                            *last = *w;
                        }
                        continue;
                    }
                }
                out.push(*w);
            }
            if out.len() < 4 && n >= 4 && raw.first() == raw.last() {
                out = stand_in(&raw);
            }
            for w in &out {
                min_x = min_x.min(w[0]);
                max_x = max_x.max(w[0]);
            }
            base.push(out);
        }
        if !min_x.is_finite() || !max_x.is_finite() {
            return Vec::new();
        }
        if max_x - min_x >= self.world / 2.0 {
            log::debug!("a shape {} units wide is not drawn", max_x - min_x);
            return Vec::new();
        }
        let mut offsets = wrap_offsets(
            min_x,
            max_x,
            self.world,
            self.origin[0] - margin,
            self.origin[0] + TILE + margin,
        );
        offsets.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
        let shift = |paths: &mut Vec<Vec<P>>, o: f64| {
            if o != 0.0 {
                for p in paths.iter_mut().flatten() {
                    p[0] += o;
                }
            }
        };
        let mut copies: Vec<Vec<Vec<P>>> = Vec::with_capacity(offsets.len());
        let last = offsets.pop();
        for o in offsets {
            let mut copy = base.clone();
            shift(&mut copy, o);
            copies.push(copy);
        }
        // The last copy reuses the paths.
        if let Some(o) = last {
            shift(&mut base, o);
            copies.push(base);
        }
        copies
    }

    /// [`Frame::world_copies`], all in one list.
    pub(crate) fn world_paths<T: AsRef<[LatLon]>>(&self, paths: &[T], margin: f64) -> Vec<Vec<P>> {
        self.world_copies(paths, margin)
            .into_iter()
            .flatten()
            .collect()
    }
}

/// Most corners a ring too small to thin keeps.
const MAX_KEPT_RING: usize = 16;

/// A closed ring (`raw`, last point = first) that thinning would reduce to
/// a line: all its points if there are few, else its extreme points
/// (lowest and highest x and y) in ring order, closed.
fn stand_in(raw: &[P]) -> Vec<P> {
    if raw.len() <= MAX_KEPT_RING {
        return raw.to_vec();
    }
    let body = &raw[..raw.len() - 1];
    let pick = |key: &dyn Fn(&P) -> f64, high: bool| -> usize {
        let mut best = 0;
        for (i, p) in body.iter().enumerate() {
            let better = if high {
                key(p) > key(&body[best])
            } else {
                key(p) < key(&body[best])
            };
            if better {
                best = i;
            }
        }
        best
    };
    let mut idx = [
        pick(&|p| p[0], false),
        pick(&|p| p[0], true),
        pick(&|p| p[1], false),
        pick(&|p| p[1], true),
    ];
    idx.sort_unstable();
    let mut out: Vec<P> = Vec::with_capacity(5);
    let mut last = usize::MAX;
    for i in idx {
        if i != last {
            out.push(body[i]);
            last = i;
        }
    }
    if let Some(first) = out.first().copied() {
        out.push(first);
    }
    out
}

const TILE_SQUARE: Square = Square {
    min: 0.0,
    max: TILE,
};
/// Lines run this far past the tile, so their ends meet the neighbour's.
const STROKE_SQUARE: Square = Square {
    min: -BUFFER,
    max: TILE + BUFFER,
};
const CLIP_SQUARE: Square = Square {
    min: -CLIP_MARGIN,
    max: TILE + CLIP_MARGIN,
};

fn f32s(p: P) -> [f32; 2] {
    [p[0] as f32, p[1] as f32]
}

/// A feature's geometry in world units.
enum Shape {
    None,
    Point(P),
    /// Line parts (once per world copy that reaches the tile) and where a
    /// label goes.
    Lines(Vec<Vec<P>>, Option<P>),
    /// Rings (once per world copy that reaches the tile) and where a
    /// label goes.
    Area(Vec<Vec<P>>, Option<P>),
}

impl Shape {
    fn new(f: &Feature, fr: &Frame) -> Shape {
        match &f.geometry {
            Geometry::Point(p) => fr.world_of(*p).map_or(Shape::None, Shape::Point),
            Geometry::Soundings(_) => Shape::None,
            Geometry::Line(parts) => {
                let copies = fr.world_copies(parts, WRAP_MARGIN);
                // The label goes on the first copy, in the tile's own turn.
                let anchor = copies.first().and_then(|c| {
                    let first = c.iter().find(|p| p.len() >= 2)?;
                    midpoint(first).map(|a| fr.fold(a))
                });
                Shape::Lines(
                    copies
                        .into_iter()
                        .flatten()
                        .filter(|p| p.len() >= 2)
                        .collect(),
                    anchor,
                )
            }
            Geometry::Area(rings) => {
                let copies = fr.world_copies(rings, WRAP_MARGIN);
                // Borrowed: a ring with under three points adds no crossing
                // pair that does not cancel.
                let anchor = copies
                    .first()
                    .and_then(|c| tessellate::inside_point(c).map(|a| fr.fold(a)));
                Shape::Area(
                    copies
                        .into_iter()
                        .flatten()
                        .filter(|r| r.len() >= 3)
                        .collect(),
                    anchor,
                )
            }
        }
    }

    /// Where a point symbol or text goes: the point; the middle (by
    /// length) of a line's first part; a point inside an area.
    fn anchor(&self) -> Option<P> {
        match self {
            Shape::None => None,
            Shape::Point(p) => Some(*p),
            Shape::Lines(_, a) | Shape::Area(_, a) => *a,
        }
    }

    /// The paths a line instruction strokes: line parts or area rings.
    fn strokes(&self) -> &[Vec<P>] {
        match self {
            Shape::Lines(v, _) | Shape::Area(v, _) => v,
            _ => &[],
        }
    }
}

fn midpoint(path: &[P]) -> Option<P> {
    let len: f64 = path.windows(2).map(|w| dist(w[0], w[1])).sum();
    let mut left = len / 2.0;
    for w in path.windows(2) {
        let d = dist(w[0], w[1]);
        if d >= left && d > 0.0 {
            let t = left / d;
            return Some([
                w[0][0] + t * (w[1][0] - w[0][0]),
                w[0][1] + t * (w[1][1] - w[0][1]),
            ]);
        }
        left -= d;
    }
    path.first().copied()
}

fn dist(a: P, b: P) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// The bearing at which a light sector arc starts (clockwise from north,
/// as seen from the light) and its sweep, both in degrees, from the
/// charted limits (bearings from seaward). None for bad values or no
/// sweep. A sweep past 360 degrees is a full circle; `from > to` sweeps
/// through north.
fn sector(from_deg: f32, to_deg: f32) -> Option<(f64, f64)> {
    let (from, to) = (f64::from(from_deg), f64::from(to_deg));
    if !from.is_finite()
        || !to.is_finite()
        || from.abs() > MAX_SECTOR_DEG
        || to.abs() > MAX_SECTOR_DEG
    {
        return None;
    }
    let mut sweep = to - from;
    if sweep > 360.0 {
        sweep = 360.0;
    } else if sweep <= 0.0 {
        sweep = sweep.rem_euclid(360.0);
    }
    if sweep <= 0.0 {
        return None;
    }
    Some(((from + 180.0).rem_euclid(360.0), sweep))
}

/// The point `r` units from `c` at `bearing_deg` (clockwise from north,
/// y down).
fn polar(c: P, r: f64, bearing_deg: f64) -> P {
    let b = bearing_deg.to_radians();
    [c[0] + r * b.sin(), c[1] - r * b.cos()]
}

/// Colour token to draw-list colour index. An unknown token draws as
/// CHMGD (magenta), as an unknown colour does in the library.
struct Colours<'a> {
    index: HashMap<&'a str, u16>,
    fallback: u16,
}

impl<'a> Colours<'a> {
    fn new(lib: &'a Library) -> Colours<'a> {
        let index: HashMap<&str, u16> = lib
            .colour_tokens()
            .iter()
            .enumerate()
            .map(|(i, t)| (t.as_str(), u16::try_from(i).unwrap_or(u16::MAX)))
            .collect();
        let fallback = index.get("CHMGD").copied().unwrap_or(0);
        Colours { index, fallback }
    }

    fn get(&self, token: &str) -> u16 {
        self.index.get(token).copied().unwrap_or_else(|| {
            log::debug!("unknown colour {token:?}");
            self.fallback
        })
    }
}

/// A label waiting for placement.
struct Label {
    section: usize,
    priority: u8,
    rank: u8,
    force: bool,
    /// Text of an S-52 group under 20: placed before other text.
    important: bool,
    seq: u64,
    owned: bool,
    owner: u64,
    boxes: Vec<Rect>,
    items: Vec<DrawItem>,
}

/// One cell's items, with the coverage drawn after them.
#[derive(Default)]
struct Section {
    /// Raster rings (indices) whose `ClipOut` comes just before the items:
    /// those of rasters finer than this cell and no finer cell.
    rasters_before: Vec<usize>,
    items: Vec<(u8, u8, u64, DrawItem)>,
    /// The cell's coverage rings (tile-relative), read even-odd.
    coverage: Cover,
}

/// Rings (tile-relative) read even-odd: one cell's coverage, or one ring
/// of a raster. A list of them is their union.
type Cover = Vec<Vec<P>>;

struct Builder<'a> {
    lib: &'a Library,
    s: &'a S52Settings,
    fr: Frame,
    colours: Colours<'a>,
    scale: f64,
    question_mark: Option<u16>,
    labels: Vec<Label>,
    sections: Vec<Section>,
    seq: u64,
    /// Positions (latitude, longitude bits) of the lights whose text is
    /// drawn: only the first light at a position gets text.
    lit_texts: HashSet<(u64, u64)>,
}

/// What kind of aid to navigation a feature is, for the text switches.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Aton {
    /// A LIGHTS feature at this point.
    Light(LatLon),
    /// Any other aid to navigation: a buoy, beacon, light float or light
    /// vessel.
    Other,
}

/// OpenCPN's aids to navigation (`s57chart.cpp` 4277-4284): point
/// features whose class starts with `LIT` (LIGHTS, LITFLT, LITVES), `BCN`
/// or `BOY`. Of those, LIGHTS is a light (`s52plib.cpp` 2378).
fn aton(f: &Feature) -> Option<Aton> {
    let Geometry::Point(p) = f.geometry else {
        return None;
    };
    let c = f.class.to_ascii_uppercase();
    if c.starts_with("LIGHTS") {
        Some(Aton::Light(p))
    } else if c.starts_with("LIT") || c.starts_with("BCN") || c.starts_with("BOY") {
        Some(Aton::Other)
    } else {
        None
    }
}

/// The draw list of `req.tile` from `cells` (coarse to fine). Never panics
/// on bad geometry or values; what cannot be drawn is left out.
pub fn build_draw_list(cells: &[&PreparedCell], req: &VectorRequest, lib: &Library) -> DrawList {
    let fr = Frame::new(req.tile, sane_px_per_mm(req.px_per_mm));
    let mut b = Builder {
        lib,
        s: &req.settings,
        scale: view_scale(req.tile, fr.px_per_mm as f32),
        fr,
        colours: Colours::new(lib),
        question_mark: lib.symbol("QUESMRK1").map(|d| d.id),
        labels: Vec::new(),
        sections: Vec::new(),
        seq: 0,
        lit_texts: HashSet::new(),
    };
    // One entry per raster ring: its chart's scale and the ring.
    let raster: Vec<(u32, Vec<P>)> = req
        .clip_out
        .iter()
        .flat_map(|c| c.rings.iter().map(move |r| (c.scale, r)))
        .flat_map(|(scale, r)| {
            // Each ring alone, once per world copy that reaches the tile.
            let fr = &b.fr;
            fr.world_paths(std::slice::from_ref(r), CLIP_MARGIN)
                .into_iter()
                .map(|w| {
                    (
                        scale,
                        tessellate::clip_ring(&fr.local_ring(&w), CLIP_SQUARE),
                    )
                })
                .collect::<Vec<_>>()
        })
        .filter(|(_, r)| !r.is_empty())
        .collect();
    let mut emitted = vec![false; raster.len()];
    // Coverage of the finer cells drawn so far, one entry per cell.
    let mut finer: Vec<Cover> = Vec::new();
    for cell in cells.iter().rev() {
        // Scale 0 (not given) ranks as S57Cell::NO_SCALE, as in the quilt.
        let scale = cell.cell.scale();
        // Rasters more detailed than this cell win over it.
        let wins = |s: u32| s < scale;
        let mut covered = finer.clone();
        covered.extend(
            raster
                .iter()
                .filter(|(s, _)| wins(*s))
                .map(|(_, r)| vec![r.clone()]),
        );
        if tile_covered(&covered) {
            continue;
        }
        let section = b.sections.len();
        b.sections.push(Section::default());
        for (k, (s, _)) in raster.iter().enumerate() {
            if wins(*s) && !emitted[k] {
                emitted[k] = true;
                b.sections[section].rasters_before.push(k);
            }
        }
        b.cell(cell, section, &covered);
        // All rings in one phase, once per world copy that reaches the tile.
        let coverage: Cover =
            b.fr.world_paths(&cell.cell.coverage, CLIP_MARGIN)
                .iter()
                .map(|r| tessellate::clip_ring(&b.fr.local_ring(r), CLIP_SQUARE))
                .filter(|r| !r.is_empty())
                .collect();
        if !coverage.is_empty() {
            finer.push(coverage.clone());
        }
        b.sections[section].coverage = coverage;
    }
    let mut labels = b.place_labels();

    let mut items: Vec<DrawItem> = Vec::new();
    let n = b.sections.len();
    for (i, mut sec) in b.sections.into_iter().enumerate() {
        items.extend(
            sec.rasters_before
                .iter()
                .map(|&k| clip_out(std::slice::from_ref(&raster[k].1))),
        );
        sec.items.sort_by_key(|(p, r, seq, _)| (*p, *r, *seq));
        items.extend(sec.items.into_iter().map(|(_, _, _, item)| item));
        if i + 1 < n && !sec.coverage.is_empty() {
            items.push(clip_out(&sec.coverage));
        }
    }
    if items.iter().any(|i| matches!(i, DrawItem::ClipOut { .. })) {
        items.push(DrawItem::ClipReset);
    }
    labels.sort_by_key(|(p, r, seq, _)| (*p, *r, *seq));
    items.extend(labels.into_iter().map(|(_, _, _, item)| item));
    DrawList {
        items: merge_triangles(items),
    }
}

/// A `ClipOut` of `rings`, read even-odd.
fn clip_out(rings: &[Vec<P>]) -> DrawItem {
    DrawItem::ClipOut {
        rings: rings
            .iter()
            .map(|r| r.iter().map(|p| f32s(*p)).collect())
            .collect(),
    }
}

/// Whether one entry of `covered` covers the whole tile: one of its rings
/// covers the tile and no other ring of it (a hole) reaches into the
/// tile. Rings that only together cover the tile do not count: the cell
/// is then drawn and cut, which costs time only.
fn tile_covered(covered: &[Cover]) -> bool {
    covered.iter().any(|rings| {
        let mut parts = rings
            .iter()
            .map(|r| tessellate::clip_ring(r, TILE_SQUARE))
            .filter(|c| !c.is_empty() && tessellate::area(c) > TILE * TILE * 1e-9);
        match (parts.next(), parts.next()) {
            (Some(c), None) => tessellate::area(&c) >= TILE * TILE * (1.0 - 1e-9),
            _ => false,
        }
    })
}

/// Joins neighbouring Triangles items of one colour and opacity.
fn merge_triangles(items: Vec<DrawItem>) -> Vec<DrawItem> {
    let mut out: Vec<DrawItem> = Vec::with_capacity(items.len());
    for item in items {
        if let (
            Some(DrawItem::Triangles {
                colour: c0,
                alpha: a0,
                vertices: v0,
            }),
            DrawItem::Triangles {
                colour,
                alpha,
                vertices,
            },
        ) = (out.last_mut(), &item)
            && c0 == colour
            && a0 == alpha
        {
            v0.extend_from_slice(vertices);
            continue;
        }
        out.push(item);
    }
    out
}

impl Builder<'_> {
    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    fn push(&mut self, section: usize, priority: u8, rank: u8, item: DrawItem) {
        let seq = self.next_seq();
        self.sections[section]
            .items
            .push((priority, rank, seq, item));
    }

    /// A line `units` S-52 width units wide, in pixels: `units` logical
    /// px at the app's density, scaled with `px_per_mm`, never under 1 px
    /// (OpenCPN, `s52plib.cpp` 4371-4385).
    fn width_px(&self, units: f32) -> f32 {
        let px = f64::from(units) * f64::from(RASTER_MM_PER_PX) * self.fr.px_per_mm;
        px.max(1.0) as f32
    }

    fn symbol_id(&self, name: &str) -> Option<u16> {
        match self.lib.symbol(name) {
            Some(d) => Some(d.id),
            None => {
                log::debug!("no symbol {name:?}; drawn as QUESMRK1");
                self.question_mark
            }
        }
    }

    fn cell(&mut self, cell: &PreparedCell, section: usize, covered: &[Cover]) {
        let ctx = CellContext::new(cell);
        let near = self.fr.bounds(BUFFER);
        let reach = (LIGHT_REACH_MM * self.fr.units_per_mm).max(BUFFER);
        let wide = self.fr.bounds(reach);
        let cell_key = (section as u64) << 32;
        for f in cell.features_in(&wide) {
            // Arcs reach far from their light; everything else must be near.
            if f.class != "LIGHTS" && !f.bounds.intersects(&near) {
                continue;
            }
            let index = feature_index(cell, f) as u64;
            let owner = cell_key | (index & 0xffff_ffff);
            self.feature(f, &ctx, section, owner, covered);
        }
    }

    /// The reader's strokes of `f` in world units, with each one's QUAPOS:
    /// all parts in one phase, once per world copy that reaches the tile.
    fn stroke_paths(&self, f: &Feature) -> Vec<(Option<u8>, Vec<P>)> {
        let parts: Vec<&dhruva_s57::StrokePart> = f.strokes.iter().flatten().collect();
        let points: Vec<&[LatLon]> = parts.iter().map(|p| p.points.as_slice()).collect();
        self.fr
            .world_copies(&points, WRAP_MARGIN)
            .into_iter()
            .flat_map(|copy| {
                copy.into_iter()
                    .zip(parts.iter().map(|p| p.quapos))
                    .map(|(path, quapos)| (quapos, path))
            })
            .filter(|(_, path)| path.len() >= 2)
            .collect()
    }

    fn feature(
        &mut self,
        f: &Feature,
        ctx: &CellContext,
        section: usize,
        owner: u64,
        covered: &[Cover],
    ) {
        let (lookup, instructions) = match shown(f, self.lib, self.s, ctx, self.scale) {
            None => return,
            Some(Shown::Soundings { priority }) => {
                if let Geometry::Soundings(soundings) = &f.geometry {
                    self.soundings(f, soundings, priority, section, covered);
                }
                return;
            }
            Some(Shown::Drawn {
                lookup,
                instructions,
            }) => (lookup, instructions),
        };
        let shape = Shape::new(f, &self.fr);
        let anchor = shape.anchor();
        // The reader's strokes (edges without cell-limit and masked ones,
        // split by QUAPOS), else the geometry.
        let (stroke_quapos, stroke_paths): (Vec<Option<u8>>, Vec<Vec<P>>) =
            self.stroke_paths(f).into_iter().unzip();
        // Edges with QUAPOS: the line instructions are portrayed once per
        // QUAPOS value, after the rest.
        let by_quapos = stroke_quapos.iter().any(Option::is_some);
        let line_paths: &[Vec<P>] = if f.strokes.is_some() {
            &stroke_paths
        } else {
            shape.strokes()
        };
        let mut lines: Vec<(Instruction, u8)> = Vec::new();
        // Area rings clipped to the tile, made once.
        let mut clipped: Option<Vec<Vec<P>>> = None;
        let mut clipped_rings = |fr: &Frame, shape: &Shape| -> Vec<Vec<P>> {
            clipped
                .get_or_insert_with(|| match shape {
                    Shape::Area(rings, _) => rings
                        .iter()
                        .map(|r| {
                            let local: Vec<P> = r.iter().map(|p| fr.local(*p)).collect();
                            tessellate::clip_ring(&local, TILE_SQUARE)
                        })
                        .filter(|r| !r.is_empty())
                        .collect(),
                    _ => Vec::new(),
                })
                .clone()
        };
        let mut group: Vec<(u16, f32)> = Vec::new();
        let mut group_priority = 0;
        for (ins, priority) in instructions {
            if matches!(
                ins,
                Instruction::Line { .. } | Instruction::ComplexLine { .. }
            ) {
                if by_quapos {
                    lines.push((ins, priority));
                } else {
                    self.line(ins, line_paths, anchor, priority, section, owner, covered);
                }
                continue;
            }
            match ins {
                Instruction::AreaFill {
                    colour,
                    transparency,
                } => {
                    if !matches!(shape, Shape::Area(..)) {
                        continue;
                    }
                    let rings = clipped_rings(&self.fr, &shape);
                    if rings.is_empty() {
                        continue;
                    }
                    if let Some(vertices) = tessellate::tessellate(&rings)
                        && !vertices.is_empty()
                    {
                        let item = DrawItem::Triangles {
                            colour: self.colours.get(&colour),
                            alpha: fill_alpha(transparency),
                            vertices,
                        };
                        self.push(section, priority, RANK_AREA, item);
                    }
                }
                Instruction::AreaPattern { name } => {
                    if !matches!(shape, Shape::Area(..)) {
                        continue;
                    }
                    let rings = clipped_rings(&self.fr, &shape);
                    self.pattern(&name, &rings, anchor, priority, section, owner, covered);
                }
                // Drawn above.
                Instruction::Line { .. } | Instruction::ComplexLine { .. } => {}
                Instruction::Symbol { name, rotation } => {
                    if let Some(id) = self.symbol_id(&name) {
                        let r = self
                            .lib
                            .symbols()
                            .get(usize::from(id))
                            .map_or(0.0, |d| symbol_rotation(d, &rotation));
                        group.push((id, r));
                        group_priority = group_priority.max(priority);
                    }
                }
                Instruction::Text {
                    text,
                    hjust,
                    vjust,
                    body_pt,
                    colour,
                    offset_body,
                    group,
                    ..
                } => {
                    let Some(a) = anchor else { continue };
                    if !self.text_shown(aton(f)) {
                        continue;
                    }
                    self.text(
                        a,
                        text,
                        hjust,
                        vjust,
                        body_pt,
                        &colour,
                        offset_body,
                        group,
                        priority,
                        section,
                        owner,
                        covered,
                    );
                }
                Instruction::Arc {
                    radius_mm,
                    from_deg,
                    to_deg,
                    colour,
                    width_units,
                    leg_mm,
                } => {
                    if let Shape::Point(c) = shape {
                        let colour = self.colours.get(&colour);
                        let width = self.width_px(width_units);
                        self.arc(
                            c, radius_mm, from_deg, to_deg, colour, width, leg_mm, priority,
                            section,
                        );
                    }
                }
            }
        }
        if !group.is_empty()
            && let Some(a) = anchor
        {
            self.symbol_label(a, &group, group_priority, section, owner, covered);
        }
        if by_quapos {
            self.lines_by_quapos(
                f,
                lookup,
                ctx,
                lines,
                (&stroke_quapos, &stroke_paths),
                anchor,
                section,
                owner,
                covered,
            );
        }
    }

    /// The line instructions of a feature whose edges carry QUAPOS (ruling
    /// R10): for each QUAPOS value, the feature is portrayed again with
    /// that value set, and its line instructions stroke only the parts
    /// with that value. Parts without QUAPOS take `plain`, the feature's
    /// own line instructions.
    #[allow(clippy::too_many_arguments)]
    fn lines_by_quapos(
        &mut self,
        f: &Feature,
        lookup: &Lookup,
        ctx: &CellContext,
        mut plain: Vec<(Instruction, u8)>,
        (quapos, paths): (&[Option<u8>], &[Vec<P>]),
        anchor: Option<P>,
        section: usize,
        owner: u64,
        covered: &[Cover],
    ) {
        let mut values: Vec<Option<u8>> = Vec::new();
        for q in quapos {
            if !values.contains(q) {
                values.push(*q);
            }
        }
        for value in values {
            let mine: Vec<Vec<P>> = quapos
                .iter()
                .zip(paths)
                .filter(|(q, _)| **q == value)
                .map(|(_, p)| p.clone())
                .collect();
            let instructions = match value {
                // Each value comes once.
                None => std::mem::take(&mut plain),
                Some(q) => {
                    // Only the attributes are read: no geometry is copied.
                    let mut attrs = f.attrs.clone();
                    attrs.insert("QUAPOS".to_string(), q.to_string());
                    let geometry = match f.geometry {
                        Geometry::Line(_) => Geometry::Line(Vec::new()),
                        _ => Geometry::Area(Vec::new()),
                    };
                    let part = Feature {
                        class: f.class.clone(),
                        prim: f.prim,
                        attrs,
                        geometry,
                        bounds: f.bounds,
                        scamin: f.scamin,
                        strokes: None,
                    };
                    portray_lookup(&part, lookup, self.s, ctx)
                }
            };
            for (ins, priority) in instructions {
                if matches!(
                    ins,
                    Instruction::Line { .. } | Instruction::ComplexLine { .. }
                ) {
                    self.line(ins, &mine, anchor, priority, section, owner, covered);
                }
            }
        }
    }

    /// An LS or LC instruction along `paths`. Any other instruction is
    /// ignored.
    #[allow(clippy::too_many_arguments)]
    fn line(
        &mut self,
        ins: Instruction,
        paths: &[Vec<P>],
        anchor: Option<P>,
        priority: u8,
        section: usize,
        owner: u64,
        covered: &[Cover],
    ) {
        match ins {
            Instruction::Line {
                style,
                width_units,
                colour,
            } => {
                let dash = match style {
                    LineKind::Solid => drawlist::LineKind::Solid,
                    LineKind::Dashed => drawlist::LineKind::Dash,
                    LineKind::Dotted => drawlist::LineKind::Dot,
                };
                let colour = self.colours.get(&colour);
                let width = self.width_px(width_units);
                self.stroke(paths, colour, width, dash, priority, section);
            }
            Instruction::ComplexLine { style } => {
                self.complex_line(&style, paths, anchor, priority, section, owner, covered);
            }
            _ => {}
        }
    }

    /// Whether a text of a feature that is `aton` is drawn (ruling R32),
    /// as OpenCPN's `TextRenderCheck` (`s52plib.cpp` 2375-2394): no text
    /// with the Text switch off; a light's only with light descriptions
    /// on, another aid to navigation's only with names on. Only the first
    /// light at a position gets text: OpenCPN compares with the last light
    /// drawn, this with every light drawn in the tile, so the order of
    /// features does not matter.
    ///
    /// A light's position is marked here, before placement, even when the
    /// label is then dropped (under finer coverage, or by de-overlap). So
    /// a second light at that spot never shows its text instead: as in
    /// OpenCPN, whose check also runs before its text is placed, one
    /// light's text stands for all the lights of one structure, and if it
    /// cannot be drawn none is.
    fn text_shown(&mut self, aton: Option<Aton>) -> bool {
        if !self.s.text {
            return false;
        }
        match aton {
            None => true,
            Some(Aton::Other) => self.s.show_names,
            Some(Aton::Light(p)) => {
                self.s.show_light_descriptions
                    && self.lit_texts.insert((p.lat.to_bits(), p.lon.to_bits()))
            }
        }
    }

    /// Each sounding drawn with its own depth (ruling R7b), at
    /// `priority` (see [`shown`]).
    fn soundings(
        &mut self,
        f: &Feature,
        soundings: &[(LatLon, f64)],
        priority: u8,
        section: usize,
        covered: &[Cover],
    ) {
        for (p, depth_m) in soundings {
            let Some(w) = self.fr.world_of(*p) else {
                continue;
            };
            if !self.near_tile(w) {
                continue;
            }
            let group: Vec<(u16, f32)> = csp::sounding(f, *depth_m, self.s)
                .iter()
                .flat_map(|s| instruction::parse(s))
                .filter_map(|p| match p {
                    Parsed::Instr(Instruction::Symbol { name, .. }) => self.symbol_id(&name),
                    _ => None,
                })
                .map(|id| (id, 0.0))
                .collect();
            if !group.is_empty() {
                // Its own owner: soundings of one feature must not all
                // be exempt from each other.
                let own = SOUNDING_OWNER | self.next_seq();
                self.symbol_label(w, &group, priority, section, own, covered);
            }
        }
    }

    /// Whether a world point lies in the tile or its label buffer.
    fn near_tile(&self, w: P) -> bool {
        let l = self.fr.local(w);
        (-BUFFER..TILE + BUFFER).contains(&l[0]) && (-BUFFER..TILE + BUFFER).contains(&l[1])
    }

    /// Whether a label at world point `w` may take part here: near the
    /// tile and not under finer coverage.
    fn label_anchor_ok(&self, w: P, covered: &[Cover]) -> bool {
        if !self.near_tile(w) {
            return false;
        }
        let l = self.fr.local(w);
        !covered.iter().any(|c| tessellate::inside(c, l))
    }

    /// The box of a symbol drawn with its pivot at `at` (tile units).
    fn symbol_box(&self, id: u16, at: P) -> Option<Rect> {
        let d = self.lib.symbols().get(usize::from(id))?;
        let w = f64::from(d.size_mm[0]) * self.fr.units_per_mm;
        let h = f64::from(d.size_mm[1]) * self.fr.units_per_mm;
        let [rw, rh] = [d.atlas_rect[2], d.atlas_rect[3]].map(f64::from);
        let (fx, fy) = if rw > 0.0 && rh > 0.0 {
            (f64::from(d.pivot[0]) / rw, f64::from(d.pivot[1]) / rh)
        } else {
            (0.5, 0.5)
        };
        Some(Rect {
            x0: at[0] - fx * w,
            y0: at[1] - fy * h,
            x1: at[0] + (1.0 - fx) * w,
            y1: at[1] + (1.0 - fy) * h,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn symbol_label(
        &mut self,
        w: P,
        group: &[(u16, f32)],
        priority: u8,
        section: usize,
        owner: u64,
        covered: &[Cover],
    ) {
        if !self.label_anchor_ok(w, covered) {
            return;
        }
        let at = self.fr.local(w);
        let boxes = group
            .iter()
            .filter_map(|(id, _)| self.symbol_box(*id, at))
            .collect();
        let items = group
            .iter()
            .map(|(id, r)| DrawItem::Symbol {
                id: *id,
                at: f32s(at),
                rotation_deg: *r,
            })
            .collect();
        let seq = self.next_seq();
        self.labels.push(Label {
            section,
            priority,
            rank: RANK_SYMBOL,
            // Ruling R17: a symbol is never dropped by placement.
            force: true,
            important: false,
            seq,
            owned: self.fr.owns(w),
            owner,
            boxes,
            items,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        w: P,
        text: String,
        hjust: u8,
        vjust: u8,
        body_pt: f32,
        colour: &str,
        offset_body: [f32; 2],
        group: u32,
        priority: u8,
        section: usize,
        owner: u64,
        covered: &[Cover],
    ) {
        if !self.label_anchor_ok(w, covered) {
            return;
        }
        let at = self.fr.local(w);
        let size_px = text_px(body_pt, self.fr.px_per_mm);
        let offset_px = offset_body.map(|v| f64::from(v) * size_px);
        if !size_px.is_finite() || offset_px.iter().any(|v| !v.is_finite()) {
            return;
        }
        // The box: body size high, an estimated width per character.
        let h = size_px * UNITS_PER_PX;
        let wd = TEXT_WIDTH_PER_CHAR * h * text.chars().count() as f64;
        let x = at[0] + offset_px[0] * UNITS_PER_PX;
        let y = at[1] + offset_px[1] * UNITS_PER_PX;
        let x0 = match hjust {
            2 => x - wd,
            3 => x,
            _ => x - wd / 2.0,
        };
        let y0 = match vjust {
            1 => y - h,
            3 => y,
            _ => y - h / 2.0,
        };
        let item = DrawItem::Text {
            text,
            at: f32s(at),
            offset_px: [offset_px[0] as f32, offset_px[1] as f32],
            size_px: size_px as f32,
            colour: self.colours.get(colour),
            hjust,
            vjust,
            important: group < IMPORTANT_TEXT_GROUP,
        };
        let seq = self.next_seq();
        self.labels.push(Label {
            section,
            priority,
            rank: RANK_TEXT,
            force: false,
            important: group < IMPORTANT_TEXT_GROUP,
            seq,
            owned: self.fr.owns(w),
            owner,
            boxes: vec![Rect {
                x0,
                y0,
                x1: x0 + wd,
                y1: y0 + h,
            }],
            items: vec![item],
        });
    }

    /// A QUESMRK1 label at the anchor, for a pattern or line style the
    /// library does not have.
    fn question_mark_at(
        &mut self,
        anchor: Option<P>,
        priority: u8,
        section: usize,
        owner: u64,
        covered: &[Cover],
    ) {
        if let (Some(a), Some(q)) = (anchor, self.question_mark) {
            self.symbol_label(a, &[(q, 0.0)], priority, section, owner, covered);
        }
    }

    /// Lines along world paths, clipped to the tile.
    fn stroke(
        &mut self,
        paths: &[Vec<P>],
        colour: u16,
        width_px: f32,
        dash: drawlist::LineKind,
        priority: u8,
        section: usize,
    ) {
        if !width_px.is_finite() {
            return;
        }
        for path in paths {
            let local: Vec<P> = path.iter().map(|p| self.fr.local(*p)).collect();
            for part in tessellate::clip_line(&local, STROKE_SQUARE) {
                let item = DrawItem::Line {
                    colour,
                    width_px,
                    dash,
                    points: part.into_iter().map(f32s).collect(),
                };
                self.push(section, priority, RANK_LINE, item);
            }
        }
    }

    /// AP(name): the pattern's symbol (a library symbol of the same name)
    /// on a grid fixed to the world, so tiles line up: columns every size
    /// plus minimum spacing, rows likewise, every other row moved half a step
    /// for a staggered pattern. Only anchors inside the area and inside
    /// this tile. A pattern with no such symbol draws no fill.
    #[allow(clippy::too_many_arguments)]
    fn pattern(
        &mut self,
        name: &str,
        rings: &[Vec<P>],
        anchor: Option<P>,
        priority: u8,
        section: usize,
        owner: u64,
        covered: &[Cover],
    ) {
        let Some(def) = self.lib.pattern(name) else {
            log::debug!("no pattern {name:?}; drawn as QUESMRK1");
            self.question_mark_at(anchor, priority, section, owner, covered);
            return;
        };
        let Some(sym) = self.lib.symbol(name) else {
            log::debug!("pattern {name:?} has no symbol; no fill");
            return;
        };
        if rings.is_empty() {
            return;
        }
        let step_mm = [
            f64::from(def.size_mm[0] + def.distance_mm[0]),
            f64::from(def.size_mm[1] + def.distance_mm[0]),
        ];
        if !step_mm.iter().all(|s| s.is_finite() && *s >= MIN_REPEAT_MM) {
            return;
        }
        let step = step_mm.map(|s| s * self.fr.units_per_mm);
        let o = self.fr.origin;
        let rows = (o[1] / step[1]).ceil() as i64..=((o[1] + TILE) / step[1]).floor() as i64;
        let mut count = 0;
        for j in rows {
            let shift = if def.staggered && j.rem_euclid(2) == 1 {
                step[0] / 2.0
            } else {
                0.0
            };
            let y = j as f64 * step[1];
            let first = ((o[0] - shift) / step[0]).ceil() as i64;
            let last = ((o[0] + TILE - shift) / step[0]).floor() as i64;
            for i in first..=last {
                let w = [i as f64 * step[0] + shift, y];
                if !self.fr.owns(w) {
                    continue;
                }
                let l = self.fr.local(w);
                if !tessellate::inside(rings, l) {
                    continue;
                }
                count += 1;
                if count > MAX_GRID_ANCHORS {
                    return;
                }
                let item = DrawItem::Symbol {
                    id: sym.id,
                    at: f32s(l),
                    rotation_deg: 0.0,
                };
                self.push(section, priority, RANK_PATTERN, item);
            }
        }
    }

    /// LC(name): a solid line in the style's colour and pen width, and the
    /// style's symbol (a library symbol of the same name, if any) every
    /// repeat length along each path, turned with the path. Repeats are
    /// measured from each path's start, so they continue across tiles; a
    /// tile draws the ones it holds.
    #[allow(clippy::too_many_arguments)]
    fn complex_line(
        &mut self,
        name: &str,
        paths: &[Vec<P>],
        anchor: Option<P>,
        priority: u8,
        section: usize,
        owner: u64,
        covered: &[Cover],
    ) {
        let Some(def) = self.lib.line_style(name) else {
            log::debug!("no line style {name:?}; drawn as QUESMRK1");
            self.question_mark_at(anchor, priority, section, owner, covered);
            return;
        };
        // The colour reference is a pen letter and a token: "ACHMGD".
        let token = def.colour_ref.get(1..).filter(|t| !t.is_empty());
        let colour = token.map_or(self.colours.fallback, |t| self.colours.get(t));
        let width = self.width_px(pen_width(&def.hpgl));
        self.stroke(
            paths,
            colour,
            width,
            drawlist::LineKind::Solid,
            priority,
            section,
        );
        let Some(sym) = self.lib.symbol(name) else {
            return;
        };
        let repeat_mm = f64::from(def.size_mm[0]);
        if !(repeat_mm.is_finite() && repeat_mm >= MIN_REPEAT_MM) {
            return;
        }
        let repeat = repeat_mm * self.fr.units_per_mm;
        let mut count = 0;
        for path in paths {
            let mut along = 0.0;
            let mut next = repeat / 2.0;
            for w in path.windows(2) {
                let (a, b) = (w[0], w[1]);
                let d = dist(a, b);
                let end = along + d;
                let la = self.fr.local(a);
                let lb = self.fr.local(b);
                let misses = la[0].max(lb[0]) < 0.0
                    || la[0].min(lb[0]) >= TILE
                    || la[1].max(lb[1]) < 0.0
                    || la[1].min(lb[1]) >= TILE;
                if misses || d <= 0.0 {
                    if next <= end {
                        next += ((end - next) / repeat).floor() * repeat + repeat;
                    }
                    along = end;
                    continue;
                }
                let rotation = (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees() as f32;
                while next <= end {
                    let t = (next - along) / d;
                    let p = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
                    next += repeat;
                    if !self.fr.owns(p) {
                        continue;
                    }
                    count += 1;
                    if count > MAX_REPEATS {
                        return;
                    }
                    let item = DrawItem::Symbol {
                        id: sym.id,
                        at: f32s(self.fr.local(p)),
                        rotation_deg: rotation,
                    };
                    self.push(section, priority, RANK_SYMBOL, item);
                }
                along = end;
            }
        }
    }

    /// A light sector arc around world point `c` (ruling R7a): the charted
    /// limits are bearings from seaward, so the arc is drawn at those
    /// bearings plus 180 degrees, clockwise. With `leg_mm`, two dashed
    /// CHBLK legs of that length run from the light along the sector
    /// limits (OpenCPN's LIGHTS06 legs, `LS(DASH,1,CHBLK)`); a full circle
    /// has none.
    #[allow(clippy::too_many_arguments)]
    fn arc(
        &mut self,
        c: P,
        radius_mm: f32,
        from_deg: f32,
        to_deg: f32,
        colour: u16,
        width_px: f32,
        leg_mm: f32,
        priority: u8,
        section: usize,
    ) {
        let Some((start, sweep)) = sector(from_deg, to_deg) else {
            log::debug!("light sector {from_deg}..{to_deg} not drawn");
            return;
        };
        let r = f64::from(radius_mm) * self.fr.units_per_mm;
        if r.is_finite() && r > 0.0 {
            let steps = (sweep / ARC_STEP_DEG).ceil().max(1.0) as usize;
            let points: Vec<P> = (0..=steps)
                .map(|i| polar(c, r, start + sweep * i as f64 / steps as f64))
                .collect();
            self.stroke(
                &[points],
                colour,
                width_px,
                drawlist::LineKind::Solid,
                priority,
                section,
            );
        }
        let leg = f64::from(leg_mm) * self.fr.units_per_mm;
        if leg.is_finite() && leg > 0.0 && sweep < 360.0 {
            let black = self.colours.get("CHBLK");
            let width = self.width_px(1.0);
            let legs: Vec<Vec<P>> = [start, start + sweep]
                .iter()
                .map(|b| vec![c, polar(c, leg, *b)])
                .collect();
            self.stroke(
                &legs,
                black,
                width,
                drawlist::LineKind::Dash,
                priority,
                section,
            );
        }
    }

    /// Places every label; the placed ones this tile holds, each with its
    /// priority, rank and sequence for drawing order.
    fn place_labels(&mut self) -> Vec<(u8, u8, u64, DrawItem)> {
        let mut labels = std::mem::take(&mut self.labels);
        labels.sort_by_key(|l| {
            (
                !l.force,
                !l.important,
                std::cmp::Reverse(l.priority),
                l.rank,
                l.section,
                l.seq,
            )
        });
        let mut placer = Placer::default();
        let mut out = Vec::new();
        for l in labels {
            if placer.place(&l.boxes, l.owner, l.force) && l.owned {
                for item in l.items {
                    out.push((l.priority, l.rank, l.seq, item));
                }
            }
        }
        out
    }
}

/// The clockwise angle to draw a symbol at, for an instruction's
/// rotation (ruling R18, following OpenCPN's `RenderSY`, `s52plib.cpp`
/// 3602-3653). A `definition V` symbol turns by the angle, less the angle
/// its bitmap is already drawn at (the light flares' 135). A
/// `definition R` symbol is drawn upright: OpenCPN's `RenderRasterSymbol`
/// never reads the angle, `ORIENT` included.
fn symbol_rotation(def: &SymbolDef, rotation: &Rotation) -> f32 {
    if !def.rotates {
        return 0.0;
    }
    let r = match rotation {
        Rotation::Degrees(d) if d.is_finite() => *d,
        _ => 0.0,
    };
    r - def.bitmap_angle_deg
}

/// The size text is drawn at, in pixels at `px_per_mm`, from the CHARS
/// body size in points (ruling R31). OpenCPN does not draw S-52's body
/// sizes as they are ("NOAA's requested sizes look very disproportioned"):
/// it adds `min(20, body) / 20 × 4` points to its 10 pt chart font, and
/// never goes under 10 pt (`s52plib.cpp` 2531-2551). OpenCPN keeps the
/// added part a whole number of points; this keeps the fraction.
fn text_px(body_pt: f32, px_per_mm: f64) -> f64 {
    let body = f64::from(body_pt);
    let body = if body.is_finite() {
        body.clamp(0.0, 20.0)
    } else {
        0.0
    };
    let pt = (TEXT_BASE_PT + body / 20.0 * 4.0).max(TEXT_BASE_PT);
    pt * MM_PER_PT * px_per_mm
}

/// The pen width of a line style: its first `SWn`, else 1.
fn pen_width(hpgl: &str) -> f32 {
    hpgl.split(';')
        .find_map(|c| c.trim().strip_prefix("SW")?.trim().parse::<f32>().ok())
        .filter(|w| w.is_finite() && *w > 0.0)
        .unwrap_or(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dhruva_s57::Prim;
    use std::collections::BTreeMap;

    fn area(ring: &[(f64, f64)]) -> Feature {
        let ring: Vec<LatLon> = ring.iter().map(|&(lat, lon)| LatLon { lat, lon }).collect();
        Feature {
            class: "LNDARE".into(),
            prim: Prim::Area,
            attrs: BTreeMap::new(),
            bounds: Bounds {
                south: -1.0,
                west: -1.0,
                north: 1.0,
                east: 1.0,
            },
            geometry: Geometry::Area(vec![ring]),
            scamin: None,
            strokes: None,
        }
    }

    fn rings_of(shape: &Shape) -> usize {
        match shape {
            Shape::Area(r, _) | Shape::Lines(r, _) => r.len(),
            _ => 0,
        }
    }

    #[test]
    fn z0_feature_far_from_180_has_one_copy() {
        let fr = Frame::new(TileId { z: 0, x: 0, y: 0 }, 6.0);
        let f = area(&[
            (-1.0, -1.0),
            (1.0, -1.0),
            (1.0, 1.0),
            (-1.0, 1.0),
            (-1.0, -1.0),
        ]);
        assert_eq!(rings_of(&Shape::new(&f, &fr)), 1);
    }

    #[test]
    fn z0_feature_across_180_has_two_copies() {
        let fr = Frame::new(TileId { z: 0, x: 0, y: 0 }, 6.0);
        let f = area(&[
            (-17.0, 179.0),
            (-16.0, 179.0),
            (-16.0, -179.0),
            (-17.0, -179.0),
            (-17.0, 179.0),
        ]);
        assert_eq!(rings_of(&Shape::new(&f, &fr)), 2);
    }

    #[test]
    fn sector_is_drawn_from_the_light() {
        // From seaward 0..90: from the light 180..270.
        assert_eq!(sector(0.0, 90.0), Some((180.0, 90.0)));
        // Across north (from > to).
        assert_eq!(sector(300.0, 30.0), Some((120.0, 90.0)));
        assert_eq!(sector(300.0, 390.0), Some((120.0, 90.0)));
        // A full circle, and more than one.
        assert_eq!(sector(0.0, 360.0), Some((180.0, 360.0)));
        assert_eq!(sector(10.0, 700.0), Some((190.0, 360.0)));
        // Nothing to draw, or bad values.
        assert_eq!(sector(10.0, 10.0), None);
        assert_eq!(sector(f32::NAN, 90.0), None);
        assert_eq!(sector(0.0, f32::INFINITY), None);
        assert_eq!(sector(0.0, 1e30), None);
        assert_eq!(sector(-1e30, 0.0), None);
    }

    #[test]
    fn raster_symbol_with_orient_is_upright() {
        // NMKPRH14 and NMKINF40 are definition R, used as SY(name,ORIENT)
        // (only from the Paper point table, which Dhruva does not use yet).
        // OpenCPN's RenderRasterSymbol never reads the angle: upright.
        let lib = Library::builtin();
        for name in ["NMKPRH14", "NMKINF40"] {
            let d = lib.symbol(name).unwrap();
            assert_eq!(symbol_rotation(d, &Rotation::Degrees(90.0)), 0.0, "{name}");
        }
        // A V symbol turns by the angle; a pre-rotated flare by the angle
        // less its built-in 135 degrees.
        let lane = lib.symbol("TSSLPT51").unwrap();
        assert_eq!(symbol_rotation(lane, &Rotation::Degrees(90.0)), 90.0);
        assert_eq!(symbol_rotation(lane, &Rotation::None), 0.0);
        let flare = lib.symbol("LIGHTS11").unwrap();
        assert_eq!(symbol_rotation(flare, &Rotation::Degrees(135.0)), 0.0);
        assert_eq!(symbol_rotation(flare, &Rotation::None), -135.0);
        assert_eq!(symbol_rotation(lane, &Rotation::Degrees(f32::NAN)), 0.0);
    }

    #[test]
    fn polar_bearings() {
        let p = polar([0.0, 0.0], 10.0, 90.0);
        assert!((p[0] - 10.0).abs() < 1e-9 && p[1].abs() < 1e-9);
        let p = polar([0.0, 0.0], 10.0, 180.0);
        assert!(p[0].abs() < 1e-9 && (p[1] - 10.0).abs() < 1e-9);
    }

    #[test]
    fn pen_width_from_hpgl() {
        assert_eq!(pen_width("SPA;SW2;PU1,1;PD2,2;"), 2.0);
        assert_eq!(pen_width("SPA;PU1,1;"), 1.0);
        assert_eq!(pen_width("SW-3;"), 1.0);
    }

    #[test]
    fn text_size_follows_opencpn() {
        let ppm = f64::from(LOGICAL_PX_PER_MM);
        let pt = |body: f32| text_px(body, ppm) / (MM_PER_PT * ppm);
        assert!((pt(10.0) - 12.0).abs() < 1e-9);
        assert!((pt(8.0) - 11.6).abs() < 1e-9);
        assert!((pt(20.0) - 14.0).abs() < 1e-9);
        // Over 20 counts as 20; nothing goes under 10 pt.
        assert!((pt(35.0) - 14.0).abs() < 1e-9);
        assert!((pt(0.0) - 10.0).abs() < 1e-9);
        assert!((pt(-5.0) - 10.0).abs() < 1e-9);
        assert!((pt(f32::NAN) - 10.0).abs() < 1e-9);
        // 12 pt at the app's 96 dpi is 16 px, and it scales with density.
        assert!((text_px(10.0, ppm) - 16.0).abs() < 1e-4);
        assert!((text_px(10.0, 2.0 * ppm) - 32.0).abs() < 1e-4);
    }

    #[test]
    fn logical_px_per_mm_is_96_dpi() {
        // Flutter's logical pixel: about 96 per inch (ruling R29).
        assert!((f64::from(LOGICAL_PX_PER_MM) - 96.0 / 25.4).abs() < 1e-6);
    }

    #[test]
    fn bad_density_is_the_apps() {
        assert_eq!(sane_px_per_mm(f32::NAN), f64::from(LOGICAL_PX_PER_MM));
        assert_eq!(sane_px_per_mm(0.0), f64::from(LOGICAL_PX_PER_MM));
        assert_eq!(sane_px_per_mm(1e9), 50.0);
        assert_eq!(sane_px_per_mm(2.0), 2.0);
    }
}
