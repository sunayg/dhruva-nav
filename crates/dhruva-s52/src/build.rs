// SPDX-License-Identifier: GPL-3.0-or-later

//! The draw-list builder: S-57 cells to the draw list of one tile.
//!
//! # What goes in, in what order
//!
//! `cells` run coarse to fine (by scale, `cell_scales`) within one chart
//! folder, and folder by folder (top folder last, as the engine passes
//! them): the cells of one folder stay together. The list is built finest
//! first (rulings R15, R16, R20). Under everything else of a CM93 cell
//! lies an opaque "no data" (NODTA) fill of its coverage, cut to the tile:
//! CM93 leaves gaps in its areas, which must not show a coarser cell's
//! water, a raster or the world map (issue 359). The cell's own `ClipOut`s
//! cut it as its other items. An ENC cell has none. With `cell_ranks` (see
//! [`build_draw_list_ranked`]) a raster clip cuts only the cells of its own
//! folder or of folders below it; without them every raster may cut:
//! 1. For each cell, finest first: one `ClipOut` per ring of each raster in
//!    `req.clip_out` that wins over this cell (a smaller scale; a too rough
//!    one must also be finer than a CM93 cell's level) and is not cut
//!    already; if one that is cut does not win over this cell, a
//!    `ClipReset` comes first and the clips are made again. Then the cell's
//!    geometry, in
//!    S-52 display-priority order (within a priority: area fills, pattern
//!    symbols, lines, complex-line repeats); then one `ClipOut` with all
//!    the rings of its coverage (read even-odd, so a hole in it is not
//!    cut) if a coarser cell follows. A `ClipOut` cuts every later item,
//!    so a raster only cuts the cells coarser than it, a coarser cell
//!    never shows where a finer one has data, and a cell is never cut by
//!    its own coverage. A cell is skipped outright when the tile lies
//!    wholly inside one finer cell's coverage (no ring of its holes in the
//!    tile) or one ring of a finer raster already drawn.
//! 2. If any `ClipOut` came before: a `ClipReset`. No raster `ClipOut`
//!    comes after it.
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
//! patterns, complex-line repeats and light arcs are not labels.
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
use crate::hpgl::HpglDrawing;
use crate::instruction::{self, Instruction, LineKind, Parsed, Rotation};
use crate::labels::{GivesWay, Placer, Rect};
use crate::portray::lookup_for;
use crate::tessellate::{self, P, Square};
use crate::thin::{Lighthouse, is_lighthouse_part, is_major_light, symbol_size, thin};
use crate::{
    CellContext, Library, Lookup, RASTER_MM_PER_PX, S52Settings, SymbolDef, portray,
    portray_lookup, scamin_exempt,
};
use dhruva_core::{
    Bounds, LatLon, RasterClip, TileId, lonlat_to_world_px, world_px_to_lonlat, wrap_offsets,
};
use dhruva_s57::{CellSource, Feature, Geometry, PACK_OVER_CM93_RANK, PreparedCell};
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
/// Most repeats one line is tried for in one tile, drawn or not.
const MAX_REPEAT_STEPS: usize = 4 * MAX_REPEATS;
/// Pattern and line-style repeats shorter than this (mm) are not drawn.
const MIN_REPEAT_MM: f64 = 1.0;
/// The widest an HPGL stroke of a line style is drawn, in pixels. The
/// real styles are 1 to 2 units wide (about 1 to 3 px); a hostile style
/// file can say `SW1000000000`.
const MAX_LC_STROKE_WIDTH_PX: f32 = 16.0;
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
/// The fill of a CM93 danger area, over the depth areas.
const RANK_DANGER_FILL: u8 = 1;
/// Islets and drying ground within a CM93 danger area, over its fill.
const RANK_OVER_DANGER: u8 = 2;
const RANK_PATTERN: u8 = 3;
const RANK_LINE: u8 = 4;
const RANK_SYMBOL: u8 = 5;
const RANK_TEXT: u8 = 6;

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
    /// The scale of each cell (parallel to the cells), for a too rough
    /// raster: a CM93 cell's is its level's. A missing one is the cell's
    /// own rank.
    pub cell_scales: Vec<u32>,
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

/// The id, pivot and size of an item drawn with a sprite.
fn symbol_at(item: &DrawItem) -> Option<(u16, [f32; 2], f32)> {
    match item {
        DrawItem::Symbol { id, at, size, .. } => Some((*id, *at, *size)),
        DrawItem::PatternMark { id, at } => Some((*id, *at, 1.0)),
        _ => None,
    }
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
    let lookup = lookup_for(f, lib, ctx)?;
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

/// The display priority of a drawn feature's LS and LC instructions, if
/// it has any.
fn line_priority(shown: &Shown) -> Option<u8> {
    match shown {
        Shown::Soundings { .. } => None,
        Shown::Drawn { instructions, .. } => instructions
            .iter()
            .filter(|(i, _)| {
                matches!(
                    i,
                    Instruction::Line { .. } | Instruction::ComplexLine { .. }
                )
            })
            .map(|&(_, p)| p)
            .max(),
    }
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
/// Area fills run this far past the tile (#87). The painter cuts each
/// tile at its edge rounded to a whole pixel, which may lie up to half a
/// pixel beyond the true edge, and a GPU may shade a fill's own edge
/// partly: a fill that stopped exactly at the tile edge left a hairline of
/// background between tiles at a fractional zoom or pixel ratio.
const FILL_SQUARE: Square = Square {
    min: -BUFFER,
    max: TILE + BUFFER,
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
    /// Rings (once per world copy that reaches the tile), where a label
    /// goes, and for each ring the world shift of its copy: the multiple
    /// of the world width that puts the copy's first point into 0..world
    /// (the anchor of a pattern grid, which is the same on every copy).
    Area(Vec<Vec<P>>, Option<P>, Vec<f64>),
}

impl Shape {
    fn new(f: &Feature, fr: &Frame, margin: f64) -> Shape {
        match &f.geometry {
            Geometry::Point(p) => fr.world_of(*p).map_or(Shape::None, Shape::Point),
            Geometry::Soundings(_) => Shape::None,
            Geometry::Line(parts) => {
                let copies = fr.world_copies(parts, margin);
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
                let copies = fr.world_copies(rings, margin);
                // Borrowed: a ring with under three points adds no crossing
                // pair that does not cancel.
                let anchor = copies
                    .first()
                    .and_then(|c| tessellate::inside_point(c).map(|a| fr.fold(a)));
                let mut rings: Vec<Vec<P>> = Vec::new();
                let mut shifts: Vec<f64> = Vec::new();
                for copy in copies {
                    let first = copy.iter().flatten().find(|p| p[0].is_finite());
                    let shift = first.map_or(0.0, |p| (p[0] / fr.world).floor() * fr.world);
                    for r in copy.into_iter().filter(|r| r.len() >= 3) {
                        rings.push(r);
                        shifts.push(shift);
                    }
                }
                Shape::Area(rings, anchor, shifts)
            }
        }
    }

    /// Where a point symbol or text goes: the point; the middle (by
    /// length) of a line's first part; a point inside an area.
    fn anchor(&self) -> Option<P> {
        match self {
            Shape::None => None,
            Shape::Point(p) => Some(*p),
            Shape::Lines(_, a) | Shape::Area(_, a, _) => *a,
        }
    }

    /// The paths a line instruction strokes: line parts or area rings.
    fn strokes(&self) -> &[Vec<P>] {
        match self {
            Shape::Lines(v, _) | Shape::Area(v, _, _) => v,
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
    gives_way: GivesWay,
    /// The symbol of a wreck, rock or obstruction.
    danger: bool,
    /// Text of an S-52 group under 20: placed before other text.
    important: bool,
    seq: u64,
    owned: bool,
    owner: u64,
    boxes: Vec<Rect>,
    items: Vec<DrawItem>,
}

/// One cell's items, and what is cut from them.
#[derive(Default)]
struct Section {
    /// Raster rings (indices) that win over this cell.
    rasters: Vec<usize>,
    /// How many of the finer cells cut this cell.
    finer: usize,
    /// An ENC cell: a pack never cuts it, nor does a finer CM93 cell where
    /// a pack hides that one (see [`Finer`]).
    enc: bool,
    items: Vec<(u8, u8, u64, DrawItem)>,
}

/// What a cell already drawn cuts from the cells under it.
struct Finer {
    /// Its coverage.
    all: Cover,
    /// For an ENC cell under it: the coverage less the tile packs that hide
    /// this cell, in pieces; `None` when no pack does. Without it an ENC
    /// would show nowhere the pack's outline reaches, tiles or none.
    less_packs: Option<Vec<Cover>>,
}

impl Finer {
    /// The covers that cut an ENC cell (`enc`) or another one.
    fn covers(&self, enc: bool) -> &[Cover] {
        match &self.less_packs {
            Some(pieces) if enc => pieces,
            _ => std::slice::from_ref(&self.all),
        }
    }
}

/// `cover` less the box of `ring` (a tile pack's coverage is a lat/lon box,
/// so it is a box in the tile too), as pieces that only touch.
fn less_box(cover: &[Vec<P>], ring: &[P]) -> Vec<Cover> {
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in ring {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    // Left and right of the box, then above and below it between them.
    let sides: [&[(usize, f64, bool)]; 4] = [
        &[(0, lo[0], true)],
        &[(0, hi[0], false)],
        &[(0, lo[0], false), (0, hi[0], true), (1, lo[1], true)],
        &[(0, lo[0], false), (0, hi[0], true), (1, hi[1], false)],
    ];
    sides
        .iter()
        .map(|cuts| {
            cover
                .iter()
                .map(|r| {
                    cuts.iter().fold(r.clone(), |r, &(axis, at, below)| {
                        half_plane(&r, axis, at, below)
                    })
                })
                .filter(|r| r.len() >= 3 && tessellate::area(r) > 0.0)
                .collect::<Cover>()
        })
        .filter(|c| !c.is_empty())
        .collect()
}

/// The part of `ring` whose `axis` value is below `at` (`below`) or above.
fn half_plane(ring: &[P], axis: usize, at: f64, below: bool) -> Vec<P> {
    let inside = |p: P| {
        if below { p[axis] <= at } else { p[axis] >= at }
    };
    let cross = |a: P, b: P| {
        let t = (at - a[axis]) / (b[axis] - a[axis]);
        let mut p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        p[axis] = at;
        p
    };
    let Some(&last) = ring.last() else {
        return Vec::new();
    };
    let mut prev = last;
    let mut out = Vec::new();
    for &p in ring {
        if inside(p) != inside(prev) {
            out.push(cross(prev, p));
        }
        if inside(p) {
            out.push(p);
        }
        prev = p;
    }
    out
}

/// Rings (tile-relative) read even-odd: one cell's coverage, or one ring
/// of a raster. A list of them is their union.
type Cover = Vec<Vec<P>>;

/// The classes that mark a danger to the hull. A `LNDARE` point, an islet
/// drawn as a dot, is one too.
const DANGER_CLASSES: [&str; 3] = ["OBSTRN", "UWTROC", "WRECKS"];
/// How far to each side of a danger's lines nothing may be laid over the
/// chart. Round a symbol it is the symbol's own box.
const CLEAR_LINE_MM: f64 = 1.5;

/// The position of a point feature, to compare: S-57 and CM93 put a light
/// on the same point as its tower.
fn place(f: &Feature) -> Option<(u64, u64)> {
    match f.geometry {
        Geometry::Point(p) => Some((p.lat.to_bits(), p.lon.to_bits())),
        _ => None,
    }
}

struct Builder<'a> {
    /// The [`DrawItem::Clear`] items, which end the list.
    clears: Vec<DrawItem>,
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
    /// Where the cell being built came from.
    source: CellSource,
    /// How far from its line a complex-line repeat can reach, in tile
    /// units: the library's largest distance of a drawing's point from
    /// its pivot.
    lc_reach: f64,
    /// For each shared edge of the cell being built (its VE id), the
    /// highest display priority at which a drawn feature strokes it.
    edge_top: HashMap<u32, u8>,
    /// Positions of the major lights of the cell being built.
    major_lights: HashSet<(u64, u64)>,
    /// Those of them with a tower or other structure to mark the place.
    towered: HashSet<(u64, u64)>,
    /// The bounds of the CM93 danger areas of the cell being built.
    danger_areas: Vec<Bounds>,
}

/// The classes `cm93.cpp` 2300-2316 marks as aids to navigation besides
/// `LIT*`, `BCN*` and `BOY*` (case as written: they are CM93's own).
const CM93_ATONS: [&str; 5] = ["TOWERS", "_slgto", "_boygn", "_bcngn", "_extgn"];

/// Classes whose text OpenCPN leaves out for CM93 (`s52plib.cpp`
/// 2397-2414): the CM93 database has its own `_texto` objects.
const CM93_NO_TEXT: [&str; 4] = ["BUAARE", "SEAARE", "LNDRGN", "LNDARE"];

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
/// or `BOY`. Of those, LIGHTS is a light (`s52plib.cpp` 2378). In a CM93
/// cell `TOWERS`, `_slgto`, `_boygn`, `_bcngn` and `_extgn` are aids too
/// (`cm93.cpp` 2300-2316).
fn aton(f: &Feature, source: CellSource) -> Option<Aton> {
    let Geometry::Point(p) = f.geometry else {
        return None;
    };
    let c = f.class.to_ascii_uppercase();
    if c.starts_with("LIGHTS") {
        Some(Aton::Light(p))
    } else if c.starts_with("LIT")
        || c.starts_with("BCN")
        || c.starts_with("BOY")
        || (source == CellSource::Cm93 && CM93_ATONS.iter().any(|a| f.class.starts_with(a)))
    {
        Some(Aton::Other)
    } else {
        None
    }
}

/// The draw list of `req.tile` from `cells` (coarse to fine). Never panics
/// on bad geometry or values; what cannot be drawn is left out.
pub fn build_draw_list(cells: &[&PreparedCell], req: &VectorRequest, lib: &Library) -> DrawList {
    build_draw_list_ranked(cells, &[], req, lib)
}

/// [`build_draw_list`] where cell `i` has folder rank `cell_ranks[i]` (0 is
/// the top folder; a missing one is `u32::MAX`): a raster clip cuts a cell
/// only if the clip is finer than the cell and the clip's rank is not
/// greater than the cell's. The cells run folder by folder and each
/// folder's cells must stay together, coarse to fine inside it.
pub fn build_draw_list_ranked(
    cells: &[&PreparedCell],
    cell_ranks: &[u32],
    req: &VectorRequest,
    lib: &Library,
) -> DrawList {
    let fr = Frame::new(req.tile, sane_px_per_mm(req.px_per_mm));
    let units_per_mm = fr.units_per_mm;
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
        clears: Vec::new(),
        source: CellSource::S57,
        lc_reach: lc_reach_mm(lib) * units_per_mm,
        edge_top: HashMap::new(),
        major_lights: HashSet::new(),
        towered: HashSet::new(),
        danger_areas: Vec::new(),
    };
    // One entry per raster ring: its chart's clip and the ring.
    let raster: Vec<(&RasterClip, Vec<P>)> = req
        .clip_out
        .iter()
        .flat_map(|c| c.rings.iter().map(move |r| (c, r)))
        .flat_map(|(clip, r)| {
            // Each ring alone, once per world copy that reaches the tile.
            let fr = &b.fr;
            fr.world_paths(std::slice::from_ref(r), CLIP_MARGIN)
                .into_iter()
                .map(|w| (clip, tessellate::clip_ring(&fr.local_ring(&w), CLIP_SQUARE)))
                .collect::<Vec<_>>()
        })
        .filter(|(_, r)| !r.is_empty())
        .collect();
    // The finer cells drawn so far, one entry per cell.
    let mut finer: Vec<Finer> = Vec::new();
    for (cell_at, cell) in cells.iter().enumerate().rev() {
        // Scale 0 (not given) ranks as S57Cell::NO_SCALE, as in the quilt.
        // A CM93 cell ranks under every other chart (`CM93_RANK`).
        let scale = cell.cell.rank_scale();
        // Rasters more detailed than this cell win over it.
        let cell_rank = cell_ranks.get(cell_at).copied().unwrap_or(u32::MAX);
        let cell_scale = req.cell_scales.get(cell_at).copied().unwrap_or(scale);
        let wins = |c: &RasterClip| wins(c, scale, cell_scale, cell_rank);
        let enc = cell.cell.source == CellSource::S57;
        let mut covered: Vec<Cover> = finer.iter().flat_map(|f| f.covers(enc)).cloned().collect();
        covered.extend(
            raster
                .iter()
                .filter(|(c, _)| wins(c))
                .map(|(_, r)| vec![r.clone()]),
        );
        // All rings in one phase, once per world copy that reaches the tile.
        let coverage: Cover =
            b.fr.world_paths(&cell.cell.coverage, CLIP_MARGIN)
                .iter()
                .map(|r| tessellate::clip_ring(&b.fr.local_ring(r), CLIP_SQUARE))
                .filter(|r| !r.is_empty())
                .collect();
        // A cell hidden whole still cuts the coarser ones: a raster that
        // hides it need not cut those (a pack over CM93 above an ENC).
        let hidden = tile_covered(&covered);
        if !hidden {
            let section = b.sections.len();
            b.sections.push(Section {
                finer: finer.len(),
                enc,
                rasters: (0..raster.len()).filter(|&k| wins(raster[k].0)).collect(),
                ..Section::default()
            });
            if !enc {
                b.no_data(section, &coverage);
            }
            b.cell(cell, section, &covered);
        }
        if !coverage.is_empty() {
            let packs: Vec<&Vec<P>> = raster
                .iter()
                .filter(|(c, _)| c.scale == PACK_OVER_CM93_RANK && wins(c))
                .map(|(_, r)| r)
                .collect();
            let less_packs = (!packs.is_empty()).then(|| {
                packs.iter().fold(vec![coverage.clone()], |pieces, ring| {
                    pieces.iter().flat_map(|c| less_box(c, ring)).collect()
                })
            });
            finer.push(Finer {
                all: coverage,
                less_packs,
            });
        }
    }
    let mut labels = b.place_labels();

    let mut items: Vec<DrawItem> = Vec::new();
    // What the canvas has cut now: these coverages and these rasters.
    let mut cut: Vec<&Cover> = Vec::new();
    let mut cut_rasters: HashSet<usize> = HashSet::new();
    for mut sec in b.sections {
        let want: Vec<&Cover> = finer[..sec.finer]
            .iter()
            .flat_map(|f| f.covers(sec.enc))
            .collect();
        // Something cut for a cell above that must not cut this one: start
        // the clips again.
        let kept = cut.len() <= want.len()
            && cut.iter().zip(&want).all(|(a, b)| std::ptr::eq(*a, *b))
            && cut_rasters.iter().all(|k| sec.rasters.contains(k));
        if !kept {
            items.push(DrawItem::ClipReset);
            cut.clear();
            cut_rasters.clear();
        }
        items.extend(want[cut.len()..].iter().map(|c| clip_out(c)));
        cut = want;
        for &k in &sec.rasters {
            if cut_rasters.insert(k) {
                items.push(clip_out(std::slice::from_ref(&raster[k].1)));
            }
        }
        sec.items.sort_by_key(|(p, r, seq, _)| (*p, *r, *seq));
        items.extend(sec.items.into_iter().map(|(_, _, _, item)| item));
    }
    if items.iter().any(|i| matches!(i, DrawItem::ClipOut { .. })) {
        items.push(DrawItem::ClipReset);
    }
    labels.sort_by_key(|(p, r, seq, _)| (*p, *r, *seq));
    items.extend(labels.into_iter().map(|(_, _, _, item)| item));
    items.append(&mut b.clears);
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

/// Whether raster clip `c` cuts a cell ranked by `scale`, whose level or own
/// scale is `cell_scale`, in folder rank `cell_rank`: it is more detailed and
/// its folder is not below the cell's. One too rough for the zoom must also
/// be finer than the cell's level, unless its folder is above the cell's.
pub(crate) fn wins(c: &RasterClip, scale: u32, cell_scale: u32, cell_rank: u32) -> bool {
    c.scale < scale
        && c.rank <= cell_rank
        && (!c.rough || c.rank < cell_rank || c.chart_scale < cell_scale)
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

    /// How far past the tile a mark of pattern `name` can reach, in tile
    /// units: its bitmap's larger side for a bitmap pattern, else 0.
    fn bitmap_reach(&self, name: &str) -> f64 {
        self.lib
            .pattern(name)
            .and_then(|d| d.raster_symbol)
            .and_then(|id| self.lib.symbols().get(usize::from(id)))
            .map_or(0.0, |sym| {
                let [w, h] = bitmap_units(sym, self.fr.units_per_mm);
                if w.is_finite() && h.is_finite() {
                    w.max(h)
                } else {
                    0.0
                }
            })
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

    /// The "no data" grey under everything else of a CM93 cell: its
    /// coverage, read even-odd, cut to the tile as any area.
    fn no_data(&mut self, section: usize, coverage: &[Vec<P>]) {
        let rings: Vec<Vec<P>> = coverage
            .iter()
            .map(|r| tessellate::clip_ring(r, FILL_SQUARE))
            .filter(|r| !r.is_empty())
            .collect();
        if let Some(vertices) = tessellate::tessellate(&rings)
            && !vertices.is_empty()
        {
            let item = DrawItem::Triangles {
                colour: self.colours.get("NODTA"),
                alpha: fill_alpha(0),
                vertices,
            };
            // The lowest priority and rank, and pushed first.
            self.push(section, 0, RANK_AREA, item);
        }
    }

    fn cell(&mut self, cell: &PreparedCell, section: usize, covered: &[Cover]) {
        let ctx = CellContext::new(cell);
        self.source = cell.cell.source;
        let near = self.fr.bounds(BUFFER);
        let reach = (LIGHT_REACH_MM * self.fr.units_per_mm)
            .max(BUFFER + self.lc_reach)
            .max(BUFFER);
        let wide = self.fr.bounds(reach);
        let cell_key = (section as u64) << 32;
        self.major_lights = cell
            .features_in(&wide)
            .filter(|f| is_major_light(f))
            .filter_map(place)
            .collect();
        self.towered = cell
            .features_in(&wide)
            .filter(|f| f.class != "LIGHTS" && self.major(f))
            .filter(|f| shown(f, self.lib, self.s, &ctx, self.scale).is_some())
            .filter_map(place)
            .collect();
        let drawn: Vec<(&Feature, Shown)> = cell
            .features_in(&wide)
            .filter_map(|f| {
                let shown = shown(f, self.lib, self.s, &ctx, self.scale)?;
                Some((
                    f,
                    thin(
                        shown,
                        f,
                        self.source,
                        self.s,
                        self.scale,
                        self.light_rank(f),
                    )?,
                ))
            })
            .collect();
        // Shared edges (OpenCPN `s57chart::SetLinePriorities`,
        // `s57chart.cpp:729`; `s52plib.cpp:7881`, `:7955`): each one goes
        // to the highest priority of the drawn features that stroke it.
        // Unlike OpenCPN, only features drawn in this view count (SCAMIN
        // too), so a hidden feature never takes an edge from a shown one.
        self.edge_top.clear();
        for (f, shown) in &drawn {
            let Some(priority) = line_priority(shown) else {
                continue;
            };
            for e in f.strokes.iter().flatten().flat_map(|p| &p.shared) {
                let top = self.edge_top.entry(e.id).or_insert(priority);
                *top = (*top).max(priority);
            }
        }
        self.danger_areas = drawn
            .iter()
            .filter(|(f, _)| ctx.is_cm93_danger_area(f))
            .map(|(f, _)| f.bounds)
            .collect();
        for (f, shown) in drawn {
            let index = feature_index(cell, f) as u64;
            let owner = cell_key | (index & 0xffff_ffff);
            let drawn_from = (self.sections[section].items.len(), self.labels.len());
            self.feature(f, shown, &ctx, section, owner, covered, &near);
            let point = matches!(f.geometry, Geometry::Point(_));
            if (f.class == "LNDARE" && point) || DANGER_CLASSES.contains(&f.class.as_str()) {
                let line_px = (CLEAR_LINE_MM * self.fr.px_per_mm) as f32;
                self.keep_clear(section, drawn_from, |_| line_px);
            } else if aton(f, self.source).is_some()
                || (point && matches!(f.class.as_str(), "TOPMAR" | "DAYMAR"))
            {
                // A band no wider than the line: a light's arcs and legs.
                self.keep_clear(section, drawn_from, |width_px| width_px / 2.0 + 0.5);
            }
        }
    }

    /// The rank of the opaque fills of area `f` within its priority. Land
    /// and drying ground within a CM93 danger area are never hidden by its
    /// fill; other land stays where it is (a lake may be drawn on it).
    fn fill_rank(&self, f: &Feature, ctx: &CellContext) -> u8 {
        if ctx.is_cm93_danger_area(f) {
            return RANK_DANGER_FILL;
        }
        let b = f.bounds;
        let corners = [(b.south, b.west), (b.north, b.east)];
        let within = |d: &Bounds| {
            corners
                .iter()
                .all(|&(lat, lon)| d.contains(LatLon { lat, lon }))
        };
        if (f.class == "LNDARE" || csp::is_drying(f)) && self.danger_areas.iter().any(within) {
            RANK_OVER_DANGER
        } else {
            RANK_AREA
        }
    }

    /// Marks what a danger or an aid to navigation just drew (its items and
    /// labels from `drawn_from` on) as not to be tinted or covered: a disc
    /// round each symbol's sprite, a band along each line, `band_px` of its
    /// width to each side.
    fn keep_clear(
        &mut self,
        section: usize,
        (item, label): (usize, usize),
        band_px: impl Fn(f32) -> f32,
    ) {
        let units_per_px = self.fr.units_per_mm / self.fr.px_per_mm;
        let clears: Vec<DrawItem> = self.sections[section].items[item..]
            .iter()
            .map(|(_, _, _, i)| i)
            .chain(self.labels[label..].iter().flat_map(|l| &l.items))
            .filter_map(|i| match symbol_at(i) {
                Some((id, at, size)) => {
                    // The pivot may be far from the middle (a pattern's
                    // is near a corner). Half the diagonal covers the box
                    // however the symbol is turned about its middle.
                    // The box at the size drawn, so the hole follows a
                    // symbol drawn smaller when zoomed out.
                    let at = [f64::from(at[0]), f64::from(at[1])];
                    let b = self.symbol_box(id, at, f64::from(size))?;
                    let r = (b.x1 - b.x0).hypot(b.y1 - b.y0) / 2.0 / units_per_px;
                    Some(DrawItem::Clear {
                        radius_px: r as f32 + 1.0,
                        points: vec![f32s([(b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0])],
                    })
                }
                None => match i {
                    DrawItem::Line {
                        width_px, points, ..
                    } => Some(DrawItem::Clear {
                        radius_px: band_px(*width_px),
                        points: points.clone(),
                    }),
                    _ => None,
                },
            })
            .collect();
        self.clears.extend(clears);
    }

    /// The reader's strokes of `f`, without the shared edges a feature of
    /// higher priority than `priority` strokes (OpenCPN skips them,
    /// `s52plib.cpp:4804`, `:5839`), with each run's QUAPOS.
    fn kept_strokes<'f>(
        &self,
        f: &'f Feature,
        priority: Option<u8>,
    ) -> Vec<(Option<u8>, &'f [LatLon])> {
        let mut out = Vec::new();
        for part in f.strokes.iter().flatten() {
            let pts = part.points.as_slice();
            let Some(end) = pts.len().checked_sub(1) else {
                continue;
            };
            let mut start = 0;
            for e in &part.shared {
                let taken =
                    priority.is_some_and(|p| self.edge_top.get(&e.id).is_some_and(|&top| top > p));
                if !taken {
                    continue;
                }
                let first = (e.first as usize).min(end);
                let last = (e.last as usize).min(end);
                if first > start {
                    out.push((part.quapos, &pts[start..=first]));
                }
                start = start.max(last);
            }
            if start < end {
                out.push((part.quapos, &pts[start..]));
            }
        }
        out
    }

    /// The reader's strokes of `f` in world units, with each one's QUAPOS:
    /// all parts in one phase, once per world copy that reaches the tile.
    fn stroke_paths(
        &self,
        f: &Feature,
        margin: f64,
        priority: Option<u8>,
    ) -> Vec<(Option<u8>, Vec<P>)> {
        let parts = self.kept_strokes(f, priority);
        let points: Vec<&[LatLon]> = parts.iter().map(|p| p.1).collect();
        self.fr
            .world_copies(&points, margin)
            .into_iter()
            .flat_map(|copy| {
                copy.into_iter()
                    .zip(parts.iter().map(|p| p.0))
                    .map(|(path, quapos)| (quapos, path))
            })
            .filter(|(_, path)| path.len() >= 2)
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn feature(
        &mut self,
        f: &Feature,
        shown: Shown,
        ctx: &CellContext,
        section: usize,
        owner: u64,
        covered: &[Cover],
        near: &Bounds,
    ) {
        // Arcs reach far from their light and a complex line's repeats
        // from their line (below); everything else must be near.
        let in_reach = f.class == "LIGHTS" || f.bounds.intersects(near);
        let line_priority = line_priority(&shown);
        let (lookup, instructions) = match shown {
            Shown::Soundings { priority } => {
                if in_reach && let Geometry::Soundings(soundings) = &f.geometry {
                    self.soundings(f, soundings, priority, section, covered);
                }
                return;
            }
            Shown::Drawn {
                lookup,
                instructions,
            } => (lookup, instructions),
        };
        let has_lc = instructions
            .iter()
            .any(|(i, _)| matches!(i, Instruction::ComplexLine { .. }));
        if !in_reach && !has_lc {
            return;
        }
        let margin = if has_lc {
            WRAP_MARGIN + self.lc_reach
        } else {
            WRAP_MARGIN
        };
        let shape = Shape::new(f, &self.fr, margin);
        let anchor = shape.anchor();
        // The reader's strokes (edges without cell-limit and masked ones,
        // split by QUAPOS), else the geometry.
        let (stroke_quapos, stroke_paths): (Vec<Option<u8>>, Vec<Vec<P>>) = self
            .stroke_paths(f, margin, line_priority)
            .into_iter()
            .unzip();
        // Edges with QUAPOS: the line instructions are portrayed once per
        // QUAPOS value, after the rest.
        let by_quapos = stroke_quapos.iter().any(Option::is_some);
        let line_paths: &[Vec<P>] = if f.strokes.is_some() {
            &stroke_paths
        } else {
            shape.strokes()
        };
        let mut lines: Vec<(Instruction, u8)> = Vec::new();
        // Area rings clipped to the tile and a margin, made once.
        let mut clipped: Option<Vec<Vec<P>>> = None;
        let mut clipped_rings = |fr: &Frame, shape: &Shape| -> Vec<Vec<P>> {
            clipped
                .get_or_insert_with(|| match shape {
                    Shape::Area(rings, _, _) => rings
                        .iter()
                        .map(|r| {
                            let local: Vec<P> = r.iter().map(|p| fr.local(*p)).collect();
                            tessellate::clip_ring(&local, FILL_SQUARE)
                        })
                        .filter(|r| !r.is_empty())
                        .collect(),
                    _ => Vec::new(),
                })
                .clone()
        };
        let fill_rank = self.fill_rank(f, ctx);
        let mut group: Vec<(u16, f32)> = Vec::new();
        let mut group_priority = 0;
        // Whether a symbol of the group is a depth figure.
        let mut has_depth = false;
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
                        let rank = if transparency == 0 {
                            fill_rank
                        } else {
                            RANK_AREA
                        };
                        self.push(section, priority, rank, item);
                    }
                }
                Instruction::AreaPattern { name } => {
                    if !matches!(shape, Shape::Area(..)) {
                        continue;
                    }
                    // One grid per world copy of the area, each anchored on
                    // its own copy, so a copy across 180 degrees continues
                    // the lattice of the other.
                    let Shape::Area(world, _, shifts) = &shape else {
                        continue;
                    };
                    // A bitmap pattern's marks reach past the tile by up to
                    // their size: the rings are cut that much wider, so a
                    // mark crossing the edge is found from both tiles.
                    let reach = self.bitmap_reach(&name);
                    let square = Square {
                        min: -reach,
                        max: TILE + reach,
                    };
                    let mut groups: Vec<(f64, Vec<Vec<P>>)> = Vec::new();
                    for (r, shift) in world.iter().zip(shifts) {
                        let local: Vec<P> = r.iter().map(|p| self.fr.local(*p)).collect();
                        let ring = tessellate::clip_ring(&local, square);
                        if ring.is_empty() {
                            continue;
                        }
                        match groups.iter_mut().find(|g| g.0 == *shift) {
                            Some(g) => g.1.push(ring),
                            None => groups.push((*shift, vec![ring])),
                        }
                    }
                    if groups.is_empty() {
                        groups.push((0.0, Vec::new()));
                    }
                    let known = self.lib.pattern(&name).is_some();
                    for (shift, rings) in &groups {
                        self.pattern(
                            &name, rings, anchor, priority, section, owner, covered, *shift,
                        );
                        if !known {
                            break;
                        }
                    }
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
                        has_depth |= name.starts_with("SOUND");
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
                    // CM93 has its own `_texto` objects (`s52plib.cpp`
                    // 2397-2414).
                    if self.source == CellSource::Cm93 && CM93_NO_TEXT.contains(&f.class.as_str()) {
                        continue;
                    }
                    if !self.text_shown(aton(f, self.source)) {
                        continue;
                    }
                    let before = self.labels.len();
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
                    // The text of a major light is not dropped for the marks
                    // and depths round it, only for a danger, a safety text
                    // or another major light's. It is placed before names.
                    if f.class == "LIGHTS" && self.major(f) {
                        for l in &mut self.labels[before..] {
                            l.gives_way = GivesWay::ToDangers;
                        }
                    }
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
                        // OpenCPN shrinks the arcs of a light with no SCAMIN
                        // (CM93 has none), so they stay small on the ground.
                        let shrink = self.source == CellSource::Cm93 && f.scamin.is_none();
                        self.arc(
                            c,
                            radius_mm,
                            from_deg,
                            to_deg,
                            colour,
                            width,
                            leg_mm,
                            priority,
                            section,
                            shrink,
                            self.major(f),
                        );
                    }
                }
            }
        }
        if !group.is_empty()
            && let Some(a) = anchor
        {
            let largest_mm = self.largest_symbol_mm(&group);
            let size = symbol_size(&f.class, largest_mm, has_depth, self.major(f), self.scale);
            let before = self.labels.len();
            self.symbol_label(a, &group, size, group_priority, section, owner, covered);
            if DANGER_CLASSES.contains(&f.class.as_str()) {
                for l in &mut self.labels[before..] {
                    l.danger = true;
                }
            }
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
                        // A CM93 danger looks at the water round its rings.
                        Geometry::Area(_) if ctx.is_cm93_danger_area(f) => f.geometry.clone(),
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
                        area: None,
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
                self.symbol_label(w, &group, 1.0, priority, section, own, covered);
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

    /// Whether `f` is a major light, or the tower one stands on.
    fn major(&self, f: &Feature) -> bool {
        is_lighthouse_part(&f.class) && place(f).is_some_and(|p| self.major_lights.contains(&p))
    }

    fn light_rank(&self, f: &Feature) -> Lighthouse {
        match (self.major(f), place(f)) {
            (true, Some(p)) if self.towered.contains(&p) => Lighthouse::Towered,
            (true, _) => Lighthouse::Bare,
            _ => Lighthouse::No,
        }
    }

    /// The longest side, in millimetres at full size, of the largest symbol
    /// of `group`.
    fn largest_symbol_mm(&self, group: &[(u16, f32)]) -> f64 {
        group
            .iter()
            .filter_map(|(id, _)| self.lib.symbols().get(usize::from(*id)))
            .map(|d| f64::from(d.size_mm[0]).max(f64::from(d.size_mm[1])))
            .fold(0.0, f64::max)
    }

    /// The box of a symbol drawn with its pivot at `at` (tile units), at
    /// `size` times its full size, about the pivot.
    fn symbol_box(&self, id: u16, at: P, size: f64) -> Option<Rect> {
        let d = self.lib.symbols().get(usize::from(id))?;
        let w = f64::from(d.size_mm[0]) * self.fr.units_per_mm * size;
        let h = f64::from(d.size_mm[1]) * self.fr.units_per_mm * size;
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
        size: f32,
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
            .filter_map(|(id, _)| self.symbol_box(*id, at, f64::from(size)))
            .collect();
        let items = group
            .iter()
            .map(|(id, r)| DrawItem::Symbol {
                id: *id,
                at: f32s(at),
                rotation_deg: *r,
                size,
            })
            .collect();
        let seq = self.next_seq();
        self.labels.push(Label {
            section,
            priority,
            rank: RANK_SYMBOL,
            // Ruling R17: a symbol is never dropped by placement.
            gives_way: GivesWay::Never,
            danger: false,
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
            gives_way: GivesWay::ToAll,
            danger: false,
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
            self.symbol_label(a, &[(q, 0.0)], 1.0, priority, section, owner, covered);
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

    /// AP(name): the pattern drawn on a grid fixed to the world, so tiles
    /// line up and the fill does not slide as the map moves.
    /// Ported from OpenCPN s52plib.cpp (GPLv2+), Copyright (C) David S. Register
    ///
    /// The grid step is `PatternDef::cell_mm` in both directions: for a
    /// vector pattern its box (grown to hold the pivot) plus the minimum
    /// distance (`CreatePatternBufferSpec`, `s52plib.cpp` 10209-10225); for
    /// a bitmap pattern the bitmap alone (10224-10225; `chartsymbols.cpp`
    /// 572-578). Row `j` moves half a step when the pattern is staggered
    /// (`PATP == 'S'`, 10196, 8669) and `j` is odd. A vector cell at grid
    /// point `g` draws its HPGL with the box's top-left point on `g`
    /// (`r0`, 10311-10316); a bitmap pattern puts its symbol's pivot on
    /// `g` + the pivot, kept to points inside the area and this tile.
    ///
    /// `rings` are the area's rings in tile units, clipped to the tile
    /// (even-odd). A cell is drawn when its drawing could meet them. A cell
    /// no ring edge comes near is wholly inside or wholly outside, and is
    /// drawn whole or not at all; the others have their strokes cut to the
    /// rings (OpenCPN clips its pattern texture to the polygon) and a fill
    /// that is not wholly inside dropped. At most [`MAX_GRID_ANCHORS`]
    /// cells are drawn, and 4 times that many tried. (Rows run top to bottom,
    /// so when a cap is hit the bottom rows stay blank, and a thin diagonal
    /// area can run out of tries; that takes under 0.6 px/mm, where a
    /// 3.5 mm cell is under 34 units and the tile holds over 14 000 cells.)
    ///
    /// The grid is fixed to one canonical world copy of the feature:
    /// `world_shift_units` is the multiple of the world width that puts
    /// its first point into 0..world, and the lattice is laid in that copy
    /// and shifted back. Every tile and world copy then lays one lattice,
    /// also across 180 degrees.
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
        world_shift_units: f64,
    ) {
        let lib = self.lib;
        let Some(def) = lib.pattern(name) else {
            log::debug!("no pattern {name:?}; drawn as QUESMRK1");
            self.question_mark_at(anchor, priority, section, owner, covered);
            return;
        };
        let index = tessellate::RingIndex::new(rings);
        if index.is_empty() {
            return;
        }
        let cell_mm = def.cell_mm.map(f64::from);
        if !cell_mm.iter().all(|s| s.is_finite() && *s >= MIN_REPEAT_MM) {
            return;
        }
        let upm = self.fr.units_per_mm;
        let step_units = cell_mm.map(|s| s * upm);
        // What one cell draws, from its grid point: the offset of the
        // part that can be seen (a bitmap pattern: its pivot), and
        // the drawing and colours of a vector one.
        let units_per_hpgl = upm / 100.0;
        let raster = def
            .raster_symbol
            .and_then(|id| lib.symbols().get(usize::from(id)));
        let (foot_lo_units, foot_hi_units) = if let Some(sym) = raster {
            let px = f64::from(RASTER_MM_PER_PX) * upm;
            let at = [f64::from(sym.pivot[0]) * px, f64::from(sym.pivot[1]) * px];
            (at, at)
        } else {
            let Some(bb) = def.drawing.bbox_units() else {
                return;
            };
            let m = f64::from(def.box_min_units[0]);
            let n = f64::from(def.box_min_units[1]);
            // A dot runs a pixel to the right; widths are under it.
            (
                [
                    (f64::from(bb[0]) - m) * units_per_hpgl - UNITS_PER_PX,
                    (f64::from(bb[1]) - n) * units_per_hpgl - UNITS_PER_PX,
                ],
                [
                    (f64::from(bb[2]) - m) * units_per_hpgl + 2.0 * UNITS_PER_PX,
                    (f64::from(bb[3]) - n) * units_per_hpgl + UNITS_PER_PX,
                ],
            )
        };
        if !(foot_lo_units
            .iter()
            .chain(&foot_hi_units)
            .all(|v| v.is_finite()))
        {
            return;
        }
        let colours: Vec<u16> = def.colours.iter().map(|t| self.colours.get(t)).collect();
        let pivot = [def.box_min_units[0] as f32, def.box_min_units[1] as f32];
        let o = self.fr.origin;
        // The rings' box in world units.
        let (lo_units, hi_units) = (
            [index.lo()[0] + o[0], index.lo()[1] + o[1]],
            [index.hi()[0] + o[0], index.hi()[1] + o[1]],
        );
        let rows = ((lo_units[1] - foot_hi_units[1]) / step_units[1]).ceil() as i64
            ..=((hi_units[1] - foot_lo_units[1]) / step_units[1]).floor() as i64;
        let (mut drawn, mut tried) = (0usize, 0usize);
        for j in rows {
            let shift = if def.staggered && j.rem_euclid(2) == 1 {
                step_units[0] / 2.0
            } else {
                0.0
            };
            let y = j as f64 * step_units[1];
            let first = ((lo_units[0] - world_shift_units - foot_hi_units[0] - shift)
                / step_units[0])
                .ceil() as i64;
            let last = ((hi_units[0] - world_shift_units - foot_lo_units[0] - shift)
                / step_units[0])
                .floor() as i64;
            for i in first..=last {
                tried += 1;
                if tried > 4 * MAX_GRID_ANCHORS {
                    return;
                }
                let g = [i as f64 * step_units[0] + shift + world_shift_units, y];
                let local = self.fr.local(g);
                let (box_lo, box_hi) = (
                    [local[0] + foot_lo_units[0], local[1] + foot_lo_units[1]],
                    [local[0] + foot_hi_units[0], local[1] + foot_hi_units[1]],
                );
                if let Some(sym) = raster {
                    // The bitmap runs from the grid point, its pivot at
                    // `at`. Every tile it touches draws it, cut at the edge.
                    let at = box_lo;
                    let size = bitmap_units(sym, upm);
                    let touches = local[0] < TILE
                        && local[0] + size[0] > 0.0
                        && local[1] < TILE
                        && local[1] + size[1] > 0.0;
                    if !touches || !index.inside(at) {
                        continue;
                    }
                    drawn += 1;
                    if drawn > MAX_GRID_ANCHORS {
                        return;
                    }
                    let item = DrawItem::PatternMark {
                        id: sym.id,
                        at: f32s(at),
                    };
                    self.push(section, priority, RANK_PATTERN, item);
                    continue;
                }
                let near = index.edge_near(box_lo, box_hi);
                let centre = [(box_lo[0] + box_hi[0]) / 2.0, (box_lo[1] + box_hi[1]) / 2.0];
                if !near && !index.inside(centre) {
                    continue;
                }
                drawn += 1;
                if drawn > MAX_GRID_ANCHORS {
                    return;
                }
                self.emit_drawing(
                    &def.drawing,
                    &colours,
                    g,
                    pivot,
                    0.0,
                    near.then_some(&index),
                    priority,
                    section,
                    RANK_PATTERN,
                );
            }
        }
    }

    /// LC(name): the style's HPGL drawing repeated along each path, as
    /// OpenCPN's `draw_lc_poly` does (`s52plib.cpp` 6547-6646).
    /// Ported from OpenCPN s52plib.cpp (GPLv2+), Copyright (C) David S. Register
    ///
    /// Each whole world path (`paths` are never cut to the tile) is thinned
    /// with Douglas-Peucker at 2 px (`reduceLOD`, 5891-5906; LOD of two
    /// pixels, 5575-5579). Then for each segment `a`-`b` of length `L`:
    /// under 1 px it is skipped (`seg_len >= 1`, 6606); up to one repeat
    /// long it is a plain line; else repeats start at `a + k * repeat`
    /// while `(k + 1) * repeat < L` (6623-6628), each turned with the
    /// segment, and a plain line runs from the end of the last repeat to
    /// `b` (6645). The repeat is `isym_len` (5562-5565).
    ///
    /// The phase restarts at every segment start, so it depends only on
    /// the path, never on the tile: a tile draws the repeats whose
    /// footprint (anchor +- the drawing's reach) meets the tile and
    /// [`BUFFER`] around it, whole and unclipped, so a repeat across the
    /// edge is drawn the same by both tiles. At most [`MAX_REPEATS`] items.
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
        let lib = self.lib;
        let Some(def) = lib.line_style(name) else {
            log::debug!("no line style {name:?}; drawn as QUESMRK1");
            self.question_mark_at(anchor, priority, section, owner, covered);
            return;
        };
        let colours: Vec<u16> = def.colours.iter().map(|t| self.colours.get(t)).collect();
        let first = colours.first().copied().unwrap_or(self.colours.fallback);
        let plain_width = self.width_px(1.0);
        let scale = self.fr.units_per_mm / 100.0;
        let pivot = [def.pivot[0] as f32, def.pivot[1] as f32];
        // The farthest any point of the drawing is from the pivot.
        let reach = def
            .drawing
            .strokes
            .iter()
            .flat_map(|k| k.points.iter())
            .chain(def.drawing.fills.iter().flat_map(|f| f.ring.iter()))
            .map(|q| (f64::from(q[0] - pivot[0])).hypot(f64::from(q[1] - pivot[1])) * scale)
            .fold(0.0, f64::max);
        let items_per_repeat = def.drawing.strokes.len() + def.drawing.fills.len();
        let repeat_mm = f64::from(def.repeat_mm);
        // A style too short to repeat (or with nothing to draw) is its
        // plain line.
        let repeat = if repeat_mm.is_finite() && repeat_mm >= MIN_REPEAT_MM && items_per_repeat > 0
        {
            repeat_mm * self.fr.units_per_mm
        } else {
            f64::INFINITY
        };
        let margin = BUFFER + reach;
        let lo = [self.fr.origin[0] - margin, self.fr.origin[1] - margin];
        let hi = [
            self.fr.origin[0] + TILE + margin,
            self.fr.origin[1] + TILE + margin,
        ];
        let start_len = self.sections[section].items.len();
        let mut steps = 0usize;
        let used = |b: &Builder| b.sections[section].items.len() - start_len;
        for path in paths {
            let path = douglas_peucker(path, 2.0 * UNITS_PER_PX);
            for w in path.windows(2) {
                if used(self) >= MAX_REPEATS {
                    return;
                }
                let (a, b) = (w[0], w[1]);
                let len = dist(a, b);
                if len.is_nan() || len < UNITS_PER_PX {
                    continue;
                }
                let plain = |s: &mut Builder, from: P, to: P| {
                    let line = [vec![from, to]];
                    s.stroke(
                        &line,
                        first,
                        plain_width,
                        drawlist::LineKind::Solid,
                        priority,
                        section,
                    );
                };
                if len <= repeat {
                    plain(self, a, b);
                    continue;
                }
                let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
                let angle = d[1].atan2(d[0]);
                // Repeats k = 0..n: (k + 1) * repeat < len.
                let n = (len / repeat).ceil() - 1.0;
                // Those whose anchor is in the expanded tile.
                if let Some((t0, t1)) = param_range(a, [b[0] - a[0], b[1] - a[1]], lo, hi) {
                    let k_lo = (t0 * len / repeat - 1e-9).ceil().max(0.0);
                    let k_hi = (t1 * len / repeat + 1e-9).floor().min(n - 1.0);
                    let mut k = k_lo;
                    while k <= k_hi {
                        // Bounded even if a repeat draws nothing.
                        steps += 1;
                        if steps > MAX_REPEAT_STEPS || used(self) + items_per_repeat > MAX_REPEATS {
                            return;
                        }
                        let at = [a[0] + k * repeat * d[0], a[1] + k * repeat * d[1]];
                        self.emit_drawing(
                            &def.drawing,
                            &colours,
                            at,
                            pivot,
                            angle,
                            None,
                            priority,
                            section,
                            RANK_LINE,
                        );
                        k += 1.0;
                    }
                }
                let tail = [a[0] + n * repeat * d[0], a[1] + n * repeat * d[1]];
                plain(self, tail, b);
            }
        }
    }

    /// `d` placed so its point `pivot_units` lands on world point `at`,
    /// turned `angle_rad` (clockwise on screen) about it, `units_per_mm /
    /// 100` tile units per HPGL unit (`HPGL->Render(..., pivot, pivot,
    /// 1.0, theta)`, `s52plib.cpp` 6636): strokes as solid `Line`s
    /// (`width_px` of their width, at most [`MAX_LC_STROKE_WIDTH_PX`]; a
    /// one-point stroke is a dot, one pixel long and screen-horizontal),
    /// fills as `Triangles`. A colour index past `colours` is the first
    /// colour. With `clip_rings` (tile units, even-odd) strokes are cut to
    /// them and fills not wholly inside are dropped (a fill is not wholly
    /// inside if a ring edge crosses it or a hole lies within it).
    ///
    /// HPGL +y is screen-down, so with the turn a drawing's +y side is
    /// the right of the direction of travel: ticks on a clockwise ring
    /// (the area on the right) point into the area.
    #[allow(clippy::too_many_arguments)]
    fn emit_drawing(
        &mut self,
        d: &HpglDrawing,
        colours: &[u16],
        at: P,
        pivot_units: [f32; 2],
        angle_rad: f64,
        clip_rings: Option<&tessellate::RingIndex>,
        priority: u8,
        section: usize,
        rank: u8,
    ) {
        let scale = self.fr.units_per_mm / 100.0;
        let (sin, cos) = angle_rad.sin_cos();
        let origin = self.fr.local(at);
        let place = |q: &[f32; 2]| -> P {
            let x = (f64::from(q[0]) - f64::from(pivot_units[0])) * scale;
            let y = (f64::from(q[1]) - f64::from(pivot_units[1])) * scale;
            [origin[0] + cos * x - sin * y, origin[1] + sin * x + cos * y]
        };
        let fallback = self.colours.fallback;
        let colour = |i: usize| {
            colours
                .get(i)
                .or_else(|| colours.first())
                .copied()
                .unwrap_or(fallback)
        };
        for k in &d.strokes {
            let mut pts: Vec<P> = k.points.iter().map(place).collect();
            if pts.len() == 1 {
                // A dot: one pixel, never turned.
                pts.push([pts[0][0] + UNITS_PER_PX, pts[0][1]]);
            }
            if pts.len() < 2 || pts.iter().flatten().any(|v| !v.is_finite()) {
                continue;
            }
            let width_px = self.width_px(k.width_units).min(MAX_LC_STROKE_WIDTH_PX);
            let parts = match clip_rings {
                Some(rings) => rings.clip_line(&pts),
                None => vec![pts],
            };
            for part in parts {
                let item = DrawItem::Line {
                    colour: colour(k.colour),
                    width_px,
                    dash: drawlist::LineKind::Solid,
                    points: part.into_iter().map(f32s).collect(),
                };
                self.push(section, priority, rank, item);
            }
        }
        for f in &d.fills {
            let ring: Vec<P> = f.ring.iter().map(place).collect();
            if ring.len() < 3 || ring.iter().flatten().any(|v| !v.is_finite()) {
                continue;
            }
            if let Some(rings) = clip_rings {
                let mut closed = ring.clone();
                closed.push(ring[0]);
                let parts = rings.clip_line(&closed);
                if parts.len() != 1 || parts[0].len() != closed.len() {
                    continue;
                }
                // A hole wholly inside the fill crosses none of its edges.
                if rings.has_vertex_in(&ring) {
                    continue;
                }
            }
            let Some(vertices) = tessellate::tessellate(&[ring]) else {
                continue;
            };
            if vertices.is_empty() {
                continue;
            }
            let item = DrawItem::Triangles {
                colour: colour(f.colour),
                alpha: f.alpha,
                vertices,
            };
            self.push(section, priority, rank, item);
        }
    }

    /// A light sector arc around world point `c` (ruling R7a): the charted
    /// limits are bearings from seaward, so the arc is drawn at those
    /// bearings plus 180 degrees, clockwise. With `leg_mm`, two dashed
    /// CHBLK legs of that length run from the light along the sector
    /// limits (OpenCPN's LIGHTS06 legs, `LS(DASH,1,CHBLK)`); a full circle
    /// has none.
    ///
    /// With `shrink` (a CM93 light with no SCAMIN, `s52plib.cpp`
    /// 7196-7215) the radius, the legs and the width are multiplied by
    /// `x = clamp(1000 / radius_m, 0.5, 1)`, `radius_m` being the arc's
    /// ground radius at the view scale, and the width is then at most a
    /// tenth of the radius.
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
        shrink: bool,
        keep_width: bool,
    ) {
        let Some((start, sweep)) = sector(from_deg, to_deg) else {
            log::debug!("light sector {from_deg}..{to_deg} not drawn");
            return;
        };
        let (mut radius_mm, mut leg_mm, mut width_px) = (radius_mm, leg_mm, width_px);
        if shrink {
            // The view scale is the one SCAMIN is judged at.
            let radius_m = f64::from(radius_mm) / 1000.0 * self.scale;
            let x = (1000.0 / radius_m).clamp(0.5, 1.0);
            if x.is_finite() {
                let x = x as f32;
                radius_mm *= x;
                leg_mm *= x;
                if !keep_width {
                    width_px *= x;
                }
                // The width in pixels against the radius in pixels.
                let radius_px = f64::from(radius_mm) * self.fr.px_per_mm;
                // A major light's lines are capped later, so that its
                // outline stays wider than its colour.
                let part = if keep_width { 5.0 } else { 10.0 };
                width_px = width_px.min((radius_px / part) as f32);
            }
        }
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
                l.gives_way != GivesWay::Never,
                !l.important,
                l.gives_way,
                std::cmp::Reverse(l.priority),
                l.rank,
                l.section,
                l.seq,
            )
        });
        let mut placer = Placer::default();
        let mut out = Vec::new();
        for l in labels {
            if placer.place(&l.boxes, l.owner, l.gives_way, l.danger) && l.owned {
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
/// A raster symbol's bitmap width and height in tile units, at `upm`
/// units a millimetre.
fn bitmap_units(sym: &SymbolDef, upm: f64) -> [f64; 2] {
    let px = f64::from(RASTER_MM_PER_PX) * upm;
    [
        f64::from(sym.atlas_rect[2]) * px,
        f64::from(sym.atlas_rect[3]) * px,
    ]
}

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

/// The largest distance, in millimetres, of any point of any line style's
/// drawing from its pivot: how far a complex-line repeat can reach from
/// the line it is placed on.
fn lc_reach_mm(lib: &Library) -> f64 {
    lib.line_styles()
        .flat_map(|d| {
            let pivot = d.pivot;
            d.drawing
                .strokes
                .iter()
                .flat_map(|k| k.points.iter())
                .chain(d.drawing.fills.iter().flat_map(|f| f.ring.iter()))
                .map(move |q| {
                    (f64::from(q[0]) - f64::from(pivot[0]))
                        .hypot(f64::from(q[1]) - f64::from(pivot[1]))
                })
        })
        .filter(|v| v.is_finite())
        .fold(0.0, f64::max)
        / 100.0
}

/// Distance evaluations Douglas-Peucker may spend per point of a path
/// (plus [`DP_EVALS_BASE`]). A real line needs a few per point; a hostile
/// sawtooth would need N squared.
const DP_EVALS_PER_POINT: usize = 32;
const DP_EVALS_BASE: usize = 1024;

/// Douglas-Peucker: `path` without the points that lie within
/// `tolerance` of the line through their kept neighbours; the first and
/// last points stay. Points that are not finite are left out. Iterative
/// (an explicit stack), so a long path cannot overflow the call stack.
/// A path whose ends are the same point (a ring) is measured from that
/// point.
///
/// Deviations from OpenCPN's `reduceLOD` (`s52plib.cpp` 5891-5906), which
/// reduces only paths of more than 5 points and also keeps point n-2 (an
/// artefact of its DP running over `0..n-2`): this thins every path and
/// keeps just the first and last points, as the design says, so a
/// densely digitised straight line draws as the two-point line does.
///
/// The work is bounded: past [`DP_EVALS_PER_POINT`] distance evaluations
/// per point it gives up and returns the path unthinned. That depends on
/// the path alone, so every tile decides the same.
fn douglas_peucker(path: &[P], tolerance: f64) -> Vec<P> {
    dp_counted(path, tolerance).0
}

/// [`douglas_peucker`], and the distance evaluations it made.
fn dp_counted(path: &[P], tolerance: f64) -> (Vec<P>, usize) {
    let pts: Vec<P> = path
        .iter()
        .copied()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .collect();
    let n = pts.len();
    if n < 3 {
        return (pts, 0);
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let mut stack = vec![(0usize, n - 1)];
    let mut evals = 0usize;
    let budget = DP_EVALS_PER_POINT * n + DP_EVALS_BASE;
    while let Some((i, j)) = stack.pop() {
        if evals + (j - i - 1) > budget {
            return (pts, evals);
        }
        let (a, b) = (pts[i], pts[j]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let len = d[0].hypot(d[1]);
        let mut far = (0.0, 0usize);
        for (m, p) in pts.iter().enumerate().take(j).skip(i + 1) {
            evals += 1;
            let off = if len > 1e-9 {
                ((p[0] - a[0]) * d[1] - (p[1] - a[1]) * d[0]).abs() / len
            } else {
                dist(a, *p)
            };
            if off > far.0 {
                far = (off, m);
            }
        }
        if far.0 > tolerance {
            keep[far.1] = true;
            stack.push((i, far.1));
            stack.push((far.1, j));
        }
    }
    let out = pts
        .into_iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(p))
        .collect();
    (out, evals)
}

/// The part `t0..=t1` of the segment `a` + `t` `d` (`t` in 0..=1) that is
/// inside the box `lo..=hi`, or None.
fn param_range(a: P, d: P, lo: P, hi: P) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for k in 0..2 {
        if d[k] == 0.0 {
            if a[k] < lo[k] || a[k] > hi[k] {
                return None;
            }
        } else {
            let (u, v) = ((lo[k] - a[k]) / d[k], (hi[k] - a[k]) / d[k]);
            t0 = t0.max(u.min(v));
            t1 = t1.min(u.max(v));
        }
    }
    (t0 <= t1).then_some((t0, t1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hpgl::{HpglFill, HpglStroke};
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
            area: None,
        }
    }

    fn rings_of(shape: &Shape) -> usize {
        match shape {
            Shape::Area(r, _, _) | Shape::Lines(r, _) => r.len(),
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
        assert_eq!(rings_of(&Shape::new(&f, &fr, WRAP_MARGIN)), 1);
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
        assert_eq!(rings_of(&Shape::new(&f, &fr, WRAP_MARGIN)), 2);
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

    // ---- complex lines (LC) drawn from HPGL ----

    /// A builder over tile z16 (1000, 1000) with one section, at `ppm`
    /// pixels per mm.
    fn builder(s: &S52Settings, ppm: f64) -> Builder<'_> {
        let lib = Library::builtin();
        let mut b = Builder {
            lib,
            s,
            fr: Frame::new(
                TileId {
                    z: 16,
                    x: 1000,
                    y: 1000,
                },
                ppm,
            ),
            colours: Colours::new(lib),
            scale: 1.0,
            question_mark: None,
            labels: Vec::new(),
            sections: Vec::new(),
            seq: 0,
            lit_texts: HashSet::new(),
            clears: Vec::new(),
            source: CellSource::S57,
            lc_reach: 0.0,
            edge_top: HashMap::new(),
            major_lights: HashSet::new(),
            danger_areas: Vec::new(),
            towered: HashSet::new(),
        };
        b.sections.push(Section::default());
        b
    }

    /// World point of tile-local `(x, y)`.
    fn wp(b: &Builder, x: f64, y: f64) -> P {
        [b.fr.origin[0] + x, b.fr.origin[1] + y]
    }

    /// The `Line` items in the section: (colour, width, points).
    fn lc_lines(b: &Builder) -> Vec<(u16, f32, Vec<[f32; 2]>)> {
        b.sections[0]
            .items
            .iter()
            .filter_map(|(_, _, _, i)| match i {
                DrawItem::Line {
                    colour,
                    width_px,
                    points,
                    ..
                } => Some((*colour, *width_px, points.clone())),
                _ => None,
            })
            .collect()
    }

    fn lc(b: &mut Builder, name: &str, paths: &[Vec<P>]) {
        b.complex_line(name, paths, None, 4, 0, 0, &[]);
    }

    #[test]
    fn lc_repeat_length_follows_opencpn() {
        // Straight ACHARE51 edge: repeats every 32.28 mm (isym_len,
        // s52plib.cpp 5562-5565), phase from the segment's start.
        let s = S52Settings::default();
        let mut b = builder(&s, 1.0);
        let def = b.lib.line_style("ACHARE51").unwrap();
        let strokes = def.drawing.strokes.len();
        assert!(def.drawing.strokes.iter().all(|k| k.points.len() >= 2));
        assert!(def.drawing.fills.is_empty());
        let path = vec![wp(&b, 500.0, 2000.0), wp(&b, 4000.0, 2000.0)];
        lc(&mut b, "ACHARE51", &[path]);
        let lines = lc_lines(&b);
        // 3500 / 516.5 = 6.8: six repeats, then a plain tail.
        assert_eq!(lines.len(), 6 * strokes + 1, "{lines:?}");
        let repeat = 32.28 * b.fr.units_per_mm;
        for k in 0..5 {
            let a = &lines[k * strokes].2[0];
            let c = &lines[(k + 1) * strokes].2[0];
            assert!(
                (f64::from(c[0] - a[0]) - repeat).abs() < 1.0 && (c[1] - a[1]).abs() < 0.01,
                "{k}: {a:?} {c:?} want {repeat}"
            );
        }
        let p0 = def.drawing.strokes[0].points[0];
        let sc = b.fr.units_per_mm / 100.0;
        let want = [
            500.0 + (f64::from(p0[0]) - f64::from(def.pivot[0])) * sc,
            2000.0 + (f64::from(p0[1]) - f64::from(def.pivot[1])) * sc,
        ];
        let got = lines[0].2[0];
        assert!(
            (f64::from(got[0]) - want[0]).abs() < 0.1 && (f64::from(got[1]) - want[1]).abs() < 0.1,
            "{got:?} {want:?}"
        );
    }

    #[test]
    fn lc_short_segment_is_one_plain_line() {
        // ESSARE01 is SW2: the plain line is still 1 unit wide, in the
        // first colour.
        let s = S52Settings::default();
        let mut b = builder(&s, LOGICAL_PX_PER_MM.into());
        let path = vec![
            wp(&b, 100.0, 100.0),
            wp(&b, 100.0 + 2.0 * b.fr.units_per_mm, 100.0),
        ];
        lc(&mut b, "ESSARE01", &[path]);
        let lines = lc_lines(&b);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(lines[0].0, b.colours.get("CHMGD"));
        assert_eq!(lines[0].1, b.width_px(1.0));
        // Under one pixel: nothing.
        let mut b = builder(&s, 1.0);
        let path = vec![wp(&b, 100.0, 100.0), wp(&b, 110.0, 100.0)];
        lc(&mut b, "ESSARE01", &[path]);
        assert!(lc_lines(&b).is_empty());
    }

    /// Whether `p` is within 1 unit of the ring.
    fn near_ring(ring: &[P], p: P) -> bool {
        ring.windows(2).any(|w| {
            let d = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
            let l2 = d[0] * d[0] + d[1] * d[1];
            let t = (((p[0] - w[0][0]) * d[0] + (p[1] - w[0][1]) * d[1]) / l2).clamp(0.0, 1.0);
            (w[0][0] + t * d[0] - p[0]).hypot(w[0][1] + t * d[1] - p[1]) < 1.0
        })
    }

    #[test]
    fn lc_ticks_point_into_area() {
        // A clockwise ring (the area on the right of travel): ENTRES51's
        // ticks (two-point strokes off the axis) and ESSARE01's all fall
        // inside it.
        let s = S52Settings::default();
        for (name, two_points_only) in [("ENTRES51", true), ("ESSARE01", false)] {
            let mut b = builder(&s, 1.0);
            let ring = vec![
                wp(&b, 500.0, 500.0),
                wp(&b, 3500.0, 500.0),
                wp(&b, 3500.0, 3500.0),
                wp(&b, 500.0, 3500.0),
                wp(&b, 500.0, 500.0),
            ];
            lc(&mut b, name, std::slice::from_ref(&ring));
            let square = vec![
                [500.0, 500.0],
                [3500.0, 500.0],
                [3500.0, 3500.0],
                [500.0, 3500.0],
            ];
            let local: Vec<P> = ring.iter().map(|p| b.fr.local(*p)).collect();
            let mut off_axis = 0;
            for (_, _, pts) in lc_lines(&b) {
                if two_points_only && pts.len() != 2 {
                    continue;
                }
                for p in pts {
                    let p = [f64::from(p[0]), f64::from(p[1])];
                    if near_ring(&local, p) {
                        continue;
                    }
                    off_axis += 1;
                    assert!(
                        tessellate::inside(std::slice::from_ref(&square), p),
                        "{name}: {p:?} is outside"
                    );
                }
            }
            assert!(off_axis >= 8, "{name}: only {off_axis} off-axis points");
        }
    }

    #[test]
    fn lc_ticks_are_outside_on_a_reversed_ring() {
        // The same ring run anticlockwise puts the ticks outside: the
        // rule is "right of travel", not "toward the middle".
        let s = S52Settings::default();
        let mut b = builder(&s, 1.0);
        let ring = vec![
            wp(&b, 500.0, 500.0),
            wp(&b, 500.0, 3500.0),
            wp(&b, 3500.0, 3500.0),
            wp(&b, 3500.0, 500.0),
            wp(&b, 500.0, 500.0),
        ];
        lc(&mut b, "ESSARE01", std::slice::from_ref(&ring));
        let square = vec![
            [500.0, 500.0],
            [3500.0, 500.0],
            [3500.0, 3500.0],
            [500.0, 3500.0],
        ];
        let local: Vec<P> = ring.iter().map(|p| b.fr.local(*p)).collect();
        let outside = lc_lines(&b)
            .into_iter()
            .flat_map(|l| l.2)
            .map(|p| [f64::from(p[0]), f64::from(p[1])])
            .filter(|p| {
                !near_ring(&local, *p) && !tessellate::inside(std::slice::from_ref(&square), *p)
            })
            .count();
        assert!(outside >= 8, "{outside}");
    }

    #[test]
    fn lc_colours_are_tokens() {
        // No built-in line style has two colours, so the stroke-to-colour
        // mapping is tried on a made-up drawing: each stroke takes the id
        // at its colour index, and an index past the end the first.
        let s = S52Settings::default();
        let mut b = builder(&s, 1.0);
        let stroke = |c: usize| HpglStroke {
            colour: c,
            width_units: 1.0,
            points: vec![[0.0, 0.0], [100.0, 0.0]],
        };
        let d = HpglDrawing {
            strokes: vec![stroke(0), stroke(1), stroke(2), stroke(9)],
            fills: Vec::new(),
        };
        let at = wp(&b, 1000.0, 1000.0);
        b.emit_drawing(
            &d,
            &[10, 20, 30],
            at,
            [0.0, 0.0],
            0.0,
            None,
            4,
            0,
            RANK_LINE,
        );
        let cols: Vec<u16> = lc_lines(&b).iter().map(|l| l.0).collect();
        assert_eq!(cols, [10, 20, 30, 10]);
        // A real style: its own token, for the repeats and the plain lines.
        let mut b = builder(&s, 1.0);
        let path = vec![wp(&b, 200.0, 2000.0), wp(&b, 3900.0, 2000.0)];
        lc(&mut b, "ESSARE01", &[path]);
        let want = b
            .colours
            .get(&b.lib.line_style("ESSARE01").unwrap().colours[0]);
        let cols: Vec<u16> = lc_lines(&b).iter().map(|l| l.0).collect();
        assert!(
            cols.len() > 4 && cols.iter().all(|c| *c == want),
            "{cols:?}"
        );
    }

    #[test]
    fn lc_stroke_width_is_bounded() {
        let s = S52Settings::default();
        let mut b = builder(&s, 1.0);
        let stroke = |w: f32| HpglStroke {
            colour: 0,
            width_units: w,
            points: vec![[0.0, 0.0], [100.0, 0.0]],
        };
        let d = HpglDrawing {
            strokes: vec![
                stroke(1.0e9),
                stroke(f32::NAN),
                stroke(f32::INFINITY),
                stroke(-3.0),
            ],
            fills: Vec::new(),
        };
        let at = wp(&b, 1000.0, 1000.0);
        b.emit_drawing(&d, &[3], at, [0.0, 0.0], 0.0, None, 4, 0, RANK_LINE);
        let widths: Vec<f32> = lc_lines(&b).iter().map(|l| l.1).collect();
        assert_eq!(widths.len(), 4);
        assert_eq!(widths[0], MAX_LC_STROKE_WIDTH_PX);
        assert!(
            widths
                .iter()
                .all(|w| (1.0..=MAX_LC_STROKE_WIDTH_PX).contains(w)),
            "{widths:?}"
        );
    }

    #[test]
    fn lc_dot_is_one_pixel_horizontal() {
        let s = S52Settings::default();
        let mut b = builder(&s, 1.0);
        let d = HpglDrawing {
            strokes: vec![HpglStroke {
                colour: 0,
                width_units: 1.0,
                points: vec![[50.0, 20.0]],
            }],
            fills: Vec::new(),
        };
        let at = wp(&b, 1000.0, 1000.0);
        b.emit_drawing(&d, &[3], at, [0.0, 0.0], 1.0, None, 4, 0, RANK_LINE);
        let lines = lc_lines(&b);
        assert_eq!(lines.len(), 1);
        let p = &lines[0].2;
        assert_eq!(p.len(), 2);
        assert!((f64::from(p[1][0] - p[0][0]) - UNITS_PER_PX).abs() < 1e-3 && p[1][1] == p[0][1]);
    }

    #[test]
    fn lc_fills_and_clip_rings() {
        let s = S52Settings::default();
        let d = HpglDrawing {
            strokes: vec![HpglStroke {
                colour: 1,
                width_units: 1.0,
                points: vec![[0.0, 100.0], [400.0, 100.0]],
            }],
            fills: vec![HpglFill {
                colour: 0,
                alpha: 128,
                ring: vec![
                    [0.0, 0.0],
                    [200.0, 0.0],
                    [200.0, 200.0],
                    [0.0, 200.0],
                    [0.0, 0.0],
                ],
            }],
        };
        // At 1 px/mm a HPGL unit is 0.16 tile units: the fill is 32 wide,
        // the stroke 64.
        let draw = |clip: Option<&[Vec<P>]>| {
            let index = clip.map(tessellate::RingIndex::new);
            let mut b = builder(&s, 1.0);
            let at = wp(&b, 1000.0, 1000.0);
            b.emit_drawing(
                &d,
                &[3, 4],
                at,
                [0.0, 0.0],
                0.0,
                index.as_ref(),
                4,
                0,
                RANK_LINE,
            );
            b.sections[0]
                .items
                .iter()
                .map(|i| i.3.clone())
                .collect::<Vec<_>>()
        };
        let all = draw(None);
        assert_eq!(all.len(), 2, "{all:?}");
        assert!(all.iter().any(|i| matches!(i, DrawItem::Triangles { colour: 3, alpha: 128, vertices } if !vertices.is_empty() && vertices.len() % 3 == 0)));
        assert!(
            all.iter()
                .any(|i| matches!(i, DrawItem::Line { colour: 4, .. }))
        );
        let wide = vec![vec![
            [900.0, 900.0],
            [1200.0, 900.0],
            [1200.0, 1200.0],
            [900.0, 1200.0],
        ]];
        let inside = draw(Some(&wide));
        assert_eq!(inside.len(), 2, "{inside:?}");
        // A ring that ends mid-fill (x 1000..1010 local): the fill is
        // dropped, the stroke cut to the ring.
        let narrow = vec![vec![
            [1000.0, 900.0],
            [1010.0, 900.0],
            [1010.0, 1200.0],
            [1000.0, 1200.0],
        ]];
        let cut = draw(Some(&narrow));
        assert!(
            !cut.iter().any(|i| matches!(i, DrawItem::Triangles { .. })),
            "{cut:?}"
        );
        let xs: Vec<f32> = cut
            .iter()
            .filter_map(|i| match i {
                DrawItem::Line { points, .. } => Some(points.iter().map(|p| p[0])),
                _ => None,
            })
            .flatten()
            .collect();
        assert!(
            !xs.is_empty() && xs.iter().all(|x| (999.9..=1010.1).contains(x)),
            "{xs:?}"
        );
    }

    #[test]
    fn linear_pattern_not_staggered() {
        // DIAMOND1 (filltype L): every row at the same columns, rows one
        // cell apart (no feature selects it, so the builder is called
        // directly).
        let s = S52Settings::default();
        let mut b = builder(&s, 1.0);
        let def = b.lib.pattern("DIAMOND1").unwrap();
        assert!(!def.staggered && def.raster_symbol.is_none());
        let ring = vec![vec![[0.0, 0.0], [TILE, 0.0], [TILE, TILE], [0.0, TILE]]];
        b.pattern("DIAMOND1", &ring, None, 4, 0, 0, &[], 0.0);
        let k = &def.drawing.strokes[0];
        let sc = b.fr.units_per_mm / 100.0;
        let d = [
            f64::from(k.points[1][0] - k.points[0][0]) * sc,
            f64::from(k.points[1][1] - k.points[0][1]) * sc,
        ];
        let step = [
            f64::from(def.cell_mm[0]) * b.fr.units_per_mm,
            f64::from(def.cell_mm[1]) * b.fr.units_per_mm,
        ];
        let firsts: Vec<[f64; 2]> = lc_lines(&b)
            .iter()
            .filter(|l| {
                l.2.len() == 2
                    && (f64::from(l.2[1][0] - l.2[0][0]) - d[0]).abs() < 0.01
                    && (f64::from(l.2[1][1] - l.2[0][1]) - d[1]).abs() < 0.01
            })
            .map(|l| {
                [
                    f64::from(l.2[0][0]) + b.fr.origin[0],
                    f64::from(l.2[0][1]) + b.fr.origin[1],
                ]
            })
            .collect();
        assert!(firsts.len() >= 20, "{} whole cells", firsts.len());
        let o = firsts[0];
        let mut rows = std::collections::BTreeSet::new();
        for p in &firsts {
            let (c, r) = ((p[0] - o[0]) / step[0], (p[1] - o[1]) / step[1]);
            assert!(
                (c - c.round()).abs() * step[0] < 0.1,
                "{p:?} off the columns"
            );
            assert!((r - r.round()).abs() * step[1] < 0.1, "{p:?} off the rows");
            rows.insert(r.round() as i64);
        }
        assert!(rows.len() >= 3, "{rows:?}");
    }

    #[test]
    fn fill_over_a_hole_in_the_clip_rings_is_dropped() {
        // A hole wholly inside a fill crosses none of its edges, yet the
        // fill is not wholly inside the area.
        let s = S52Settings::default();
        let d = HpglDrawing {
            strokes: Vec::new(),
            fills: vec![HpglFill {
                colour: 0,
                alpha: 255,
                ring: vec![
                    [0.0, 0.0],
                    [400.0, 0.0],
                    [400.0, 400.0],
                    [0.0, 400.0],
                    [0.0, 0.0],
                ],
            }],
        };
        let draw = |clip: &[Vec<P>]| {
            let mut b = builder(&s, 1.0);
            let at = wp(&b, 1000.0, 1000.0);
            let index = tessellate::RingIndex::new(clip);
            b.emit_drawing(&d, &[3], at, [0.0, 0.0], 0.0, Some(&index), 4, 0, RANK_LINE);
            b.sections[0].items.len()
        };
        let outer = vec![
            [900.0, 900.0],
            [1200.0, 900.0],
            [1200.0, 1200.0],
            [900.0, 1200.0],
        ];
        // The fill spans 1000..1064 on both axes.
        let hole = vec![
            [1020.0, 1020.0],
            [1030.0, 1020.0],
            [1030.0, 1030.0],
            [1020.0, 1030.0],
        ];
        assert_eq!(draw(std::slice::from_ref(&outer)), 1);
        assert_eq!(draw(&[outer, hole]), 0);
    }

    #[test]
    fn lc_output_is_capped() {
        let s = S52Settings::default();
        // A zigzag of 30000 short segments: each is a plain line.
        let mut b = builder(&s, 1.0);
        let zig: Vec<P> = (0..30_000)
            .map(|i| {
                wp(
                    &b,
                    100.0 + f64::from(i % 2) * 40.0,
                    100.0 + f64::from(i) * 0.1,
                )
            })
            .collect();
        lc(&mut b, "CBLSUB06", &[zig]);
        assert_eq!(b.sections[0].items.len(), MAX_REPEATS);
        // A line a trillion units long: only the repeats near the tile.
        let mut b = builder(&s, 50.0);
        let long = vec![wp(&b, -1.0e12, 2000.0), wp(&b, 1.0e12, 2000.0)];
        lc(&mut b, "CBLSUB06", &[long]);
        let n = b.sections[0].items.len();
        assert!(n > 2 && n <= MAX_REPEATS, "{n}");
    }

    #[test]
    fn douglas_peucker_keeps_ends_and_corners() {
        let line: Vec<P> = (0..200).map(|i| [f64::from(i) * 30.0, 100.0]).collect();
        assert_eq!(douglas_peucker(&line, 32.0), [line[0], line[199]]);
        let bent = [[0.0, 0.0], [300.0, 0.0], [600.0, 300.0], [900.0, 300.0]];
        assert_eq!(douglas_peucker(&bent, 32.0), bent);
        let ring = [
            [0.0, 0.0],
            [500.0, 0.0],
            [500.0, 500.0],
            [0.0, 500.0],
            [0.0, 0.0],
        ];
        assert_eq!(douglas_peucker(&ring, 32.0), ring);
        let bad = [
            [0.0, 0.0],
            [f64::NAN, 1.0],
            [f64::INFINITY, 3.0],
            [5.0, 5.0],
        ];
        let _ = douglas_peucker(&bad, 32.0);
        let _ = douglas_peucker(&[], 32.0);
        let _ = douglas_peucker(&[[1.0, 1.0]], 32.0);
        assert_eq!(douglas_peucker(&[[1.0, 1.0], [1.0, 1.0]], 32.0).len(), 2);
    }

    #[test]
    fn douglas_peucker_work_is_bounded() {
        // A sawtooth, the worst case: it must stop within its budget and
        // give the path back unthinned.
        let n = 30_000usize;
        let zig: Vec<P> = (0..n)
            .map(|i| [100.0 + (i % 2) as f64 * 40.0, i as f64 * 0.1])
            .collect();
        let (out, evals) = dp_counted(&zig, 32.0);
        let budget = DP_EVALS_PER_POINT * n + DP_EVALS_BASE;
        assert!(evals <= budget, "{evals} evaluations, budget {budget}");
        assert_eq!(out, zig);
        // A real line is thinned well inside the budget.
        let line: Vec<P> = (0..n).map(|i| [i as f64 * 30.0, 100.0]).collect();
        let (out, evals) = dp_counted(&line, 32.0);
        assert_eq!(out.len(), 2);
        assert!(evals <= budget, "{evals}");
    }
}
