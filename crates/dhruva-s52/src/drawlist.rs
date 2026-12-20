// SPDX-License-Identifier: GPL-3.0-or-later

//! The draw list: the one description of a vector tile that both painters
//! (the engine's `tiny-skia` painter and the Flutter canvas painter) follow.
//! This comment is the full format spec: a decoder can be written from it.
//!
//! Coordinates are tile units: 0..4096 across a 256 px tile, y down.
//! Colours are indexes into [`crate::Library::colour_tokens`]. Symbol ids are
//! [`crate::SymbolDef::id`].
//!
//! # Binary layout
//!
//! All numbers are little-endian. `f32` is IEEE-754 binary32. Every `f32`
//! must be finite: `decode` rejects NaN and infinity.
//!
//! ```text
//! list     = "DDL1" (4 bytes) | u32 item_count | item * item_count
//! item     = u8 kind | fields
//! points   = u32 count | (f32 x, f32 y) * count          (8 bytes per point)
//! string   = u32 byte_length | UTF-8 bytes               (no terminator)
//!
//! kind 0 Triangles: u16 colour | u8 alpha | points vertices
//! kind 1 Line:      u16 colour | f32 width_px | u8 dash | points points
//! kind 2 Symbol:    u16 id | f32 at_x | f32 at_y | f32 rotation_deg
//! kind 3 Text:      string text | f32 at_x | f32 at_y | f32 offset_x
//!                   | f32 offset_y | f32 size_px | u16 colour | u8 hjust
//!                   | u8 vjust
//! kind 4 ClipOut:   u32 ring_count | points * ring_count
//! kind 5 ClipReset: (no fields)
//! ```
//!
//! The list ends exactly after the last item: trailing bytes are an error.
//! `decode` also rejects a bad magic, an unknown item kind, an unknown `dash`
//! byte, text that is not UTF-8, a truncated list, and a count that claims
//! more data than the bytes left. It never allocates from an untrusted count
//! beyond the bytes that are really there.
//!
//! # Field meanings
//!
//! - `Triangles.alpha`: opacity, 0 to 255 (255 is opaque). `vertices` holds
//!   three points per triangle, so its length must be a multiple of 3;
//!   `decode` rejects any other length.
//! - `Line.dash`: 0 solid, 1 dash, 2 dot (see [`LineKind`]; this is not the
//!   same type as [`crate::LineKind`], which is S-52's own style before
//!   portrayal and is spelled Solid, Dashed, Dotted).
//! - `Symbol.rotation_deg`: degrees, clockwise as seen on screen; 0 is
//!   upright. `at` is the symbol's pivot.
//! - `Text`: `at` is the anchor; `offset_px` is added to it in pixels (x
//!   right, y down). `hjust` follows S-52: 1 centre, 2 right, 3 left (the
//!   text sits to the left of the anchor for right). `vjust`: 1 bottom,
//!   2 centre, 3 top. Other values are drawn as centre.
//! - `ClipOut`: rings are closed (the last point joins the first); the
//!   union of the rings is removed from everything drawn by later items,
//!   up to the next `ClipReset`.
//! - `ClipReset`: clears every `ClipOut` before it; later items are drawn
//!   unclipped until the next `ClipOut`.
//!
//! # Painter contract (ruling R15)
//!
//! A painter draws one tile's list into the tile's square. It clips
//! `Triangles` and `Line` items to the tile rect: lines run up to 64 units
//! past the edge so their stroke ends meet the neighbour's without a
//! notch, and areas are cut at the edge exactly. It draws `Symbol` and
//! `Text` items *unclipped* by the tile rect: only the tile that holds a
//! label's anchor emits it, so a label near an edge spills into the
//! neighbour rather than being cut. `ClipOut` applies to all kinds.
//!
//! # Item order the builder makes
//!
//! The raster `ClipOut` (if any); all cells' Triangles and Lines, finest
//! cell first, each finer cell's coverage `ClipOut` before the coarser
//! cells; then (if any `ClipOut` came before) `ClipReset` and the raster
//! `ClipOut` again; then every Symbol and Text. So no coarse area paints
//! over a finer cell's label that sticks out past its coverage.

const MAGIC: &[u8; 4] = b"DDL1";

/// Most elements `decode` reserves room for up front.
const MAX_RESERVE: usize = 4096;

/// How a [`DrawItem::Line`] is stroked. Encoded as a `u8`: 0, 1, 2. Not the
/// same type as [`crate::LineKind`] (S-52's style before portrayal).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Solid,
    Dash,
    Dot,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DrawItem {
    /// Filled triangles, three vertices each. `alpha` is opacity, 0..=255
    /// (255 is opaque).
    Triangles {
        colour: u16,
        alpha: u8,
        vertices: Vec<[f32; 2]>,
    },
    Line {
        colour: u16,
        width_px: f32,
        dash: LineKind,
        points: Vec<[f32; 2]>,
    },
    /// Screen-upright unless `rotation_deg` is set.
    Symbol {
        id: u16,
        at: [f32; 2],
        rotation_deg: f32,
    },
    Text {
        text: String,
        at: [f32; 2],
        offset_px: [f32; 2],
        size_px: f32,
        colour: u16,
        hjust: u8,
        vjust: u8,
    },
    /// Applies to all later items, up to the next `ClipReset`.
    ClipOut { rings: Vec<Vec<[f32; 2]>> },
    /// Clears every `ClipOut` before it.
    ClipReset,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawList {
    pub items: Vec<DrawItem>,
}

impl DrawList {
    pub fn encode(&self) -> Vec<u8> {
        let mut o = Vec::new();
        o.extend_from_slice(MAGIC);
        put_len(&mut o, self.items.len());
        for item in &self.items {
            match item {
                DrawItem::Triangles {
                    colour,
                    alpha,
                    vertices,
                } => {
                    o.push(0);
                    o.extend_from_slice(&colour.to_le_bytes());
                    o.push(*alpha);
                    put_points(&mut o, vertices);
                }
                DrawItem::Line {
                    colour,
                    width_px,
                    dash,
                    points,
                } => {
                    o.push(1);
                    o.extend_from_slice(&colour.to_le_bytes());
                    put_f32(&mut o, *width_px);
                    o.push(match dash {
                        LineKind::Solid => 0,
                        LineKind::Dash => 1,
                        LineKind::Dot => 2,
                    });
                    put_points(&mut o, points);
                }
                DrawItem::Symbol {
                    id,
                    at,
                    rotation_deg,
                } => {
                    o.push(2);
                    o.extend_from_slice(&id.to_le_bytes());
                    put_f32(&mut o, at[0]);
                    put_f32(&mut o, at[1]);
                    put_f32(&mut o, *rotation_deg);
                }
                DrawItem::Text {
                    text,
                    at,
                    offset_px,
                    size_px,
                    colour,
                    hjust,
                    vjust,
                } => {
                    o.push(3);
                    put_len(&mut o, text.len());
                    o.extend_from_slice(text.as_bytes());
                    for v in [at[0], at[1], offset_px[0], offset_px[1], *size_px] {
                        put_f32(&mut o, v);
                    }
                    o.extend_from_slice(&colour.to_le_bytes());
                    o.push(*hjust);
                    o.push(*vjust);
                }
                DrawItem::ClipOut { rings } => {
                    o.push(4);
                    put_len(&mut o, rings.len());
                    for ring in rings {
                        put_points(&mut o, ring);
                    }
                }
                DrawItem::ClipReset => o.push(5),
            }
        }
        o
    }

    /// Never panics. Every length is checked against the bytes left before
    /// anything is allocated.
    pub fn decode(b: &[u8]) -> Result<DrawList, String> {
        let mut r = Reader { b, pos: 0 };
        if r.take(4)? != MAGIC {
            return Err("not a draw list (bad magic)".into());
        }
        // The smallest item is a ClipReset: 1 byte.
        let count = r.len(1)?;
        // Not `count`: an item is much larger in memory than on the wire.
        let mut items = Vec::with_capacity(count.min(MAX_RESERVE));
        for _ in 0..count {
            let item = match r.u8()? {
                0 => DrawItem::Triangles {
                    colour: r.u16()?,
                    alpha: r.u8()?,
                    vertices: {
                        let v = r.points()?;
                        if v.len() % 3 != 0 {
                            return Err("triangle vertices not a multiple of 3".into());
                        }
                        v
                    },
                },
                1 => DrawItem::Line {
                    colour: r.u16()?,
                    width_px: r.f32()?,
                    dash: match r.u8()? {
                        0 => LineKind::Solid,
                        1 => LineKind::Dash,
                        2 => LineKind::Dot,
                        k => return Err(format!("unknown line kind {k}")),
                    },
                    points: r.points()?,
                },
                2 => DrawItem::Symbol {
                    id: r.u16()?,
                    at: [r.f32()?, r.f32()?],
                    rotation_deg: r.f32()?,
                },
                3 => {
                    let n = r.len(1)?;
                    let text = std::str::from_utf8(r.take(n)?)
                        .map_err(|_| "text is not UTF-8".to_string())?
                        .to_string();
                    DrawItem::Text {
                        text,
                        at: [r.f32()?, r.f32()?],
                        offset_px: [r.f32()?, r.f32()?],
                        size_px: r.f32()?,
                        colour: r.u16()?,
                        hjust: r.u8()?,
                        vjust: r.u8()?,
                    }
                }
                4 => {
                    let n = r.len(4)?; // a ring is at least its length word
                    let mut rings = Vec::with_capacity(n.min(MAX_RESERVE));
                    for _ in 0..n {
                        rings.push(r.points()?);
                    }
                    DrawItem::ClipOut { rings }
                }
                5 => DrawItem::ClipReset,
                k => return Err(format!("unknown item kind {k}")),
            };
            items.push(item);
        }
        if r.pos != b.len() {
            return Err(format!("{} trailing bytes", b.len() - r.pos));
        }
        Ok(DrawList { items })
    }
}

fn put_len(o: &mut Vec<u8>, n: usize) {
    let n = u32::try_from(n).expect("draw list part longer than u32::MAX");
    o.extend_from_slice(&n.to_le_bytes());
}

fn put_f32(o: &mut Vec<u8>, v: f32) {
    o.extend_from_slice(&v.to_le_bytes());
}

fn put_points(o: &mut Vec<u8>, pts: &[[f32; 2]]) {
    put_len(o, pts.len());
    for p in pts {
        put_f32(o, p[0]);
        put_f32(o, p[1]);
    }
}

struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.b.len())
            .ok_or_else(|| "draw list is truncated".to_string())?;
        let s = &self.b[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, String> {
        let s = self.take(2)?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }

    fn f32(&mut self) -> Result<f32, String> {
        let s = self.take(4)?;
        let v = f32::from_le_bytes([s[0], s[1], s[2], s[3]]);
        if v.is_finite() {
            Ok(v)
        } else {
            Err("draw list holds a NaN or infinite number".into())
        }
    }

    /// Reads a `u32` count of elements that each take at least `min_each`
    /// bytes, and checks that many bytes are left.
    fn len(&mut self, min_each: usize) -> Result<usize, String> {
        let s = self.take(4)?;
        let n = u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize;
        let left = self.b.len() - self.pos;
        if n.checked_mul(min_each).is_none_or(|need| need > left) {
            return Err("draw list length is larger than the data".into());
        }
        Ok(n)
    }

    fn points(&mut self) -> Result<Vec<[f32; 2]>, String> {
        let n = self.len(8)?;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push([self.f32()?, self.f32()?]);
        }
        Ok(v)
    }
}
