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
//! list     = "DDL3" (4 bytes) | u32 item_count | item * item_count
//! item     = u8 kind | fields
//! points   = u32 count | (f32 x, f32 y) * count          (8 bytes per point)
//! string   = u32 byte_length | UTF-8 bytes               (no terminator)
//!
//! kind 0 Triangles: u16 colour | u8 alpha | points vertices
//! kind 1 Line:      u16 colour | f32 width_px | u8 dash | points points
//! kind 2 Symbol:    u16 id | f32 at_x | f32 at_y | f32 rotation_deg
//!                   | f32 size
//! kind 3 Text:      string text | f32 at_x | f32 at_y | f32 offset_x
//!                   | f32 offset_y | f32 size_px | u16 colour | u8 hjust
//!                   | u8 vjust | u8 important
//! kind 4 ClipOut:   u32 ring_count | points * ring_count
//! kind 5 ClipReset: (no fields)
//! kind 6 PatternMark: u16 id | f32 at_x | f32 at_y
//! kind 7 Clear:     f32 radius_px | points points
//! ```
//!
//! Kinds 6 and 7 came later than the "DDL2" magic: a reader that does not know
//! them rejects the list as an unknown kind, as it must. "DDL3" added the
//! `size` of a Symbol.
//!
//! The list ends exactly after the last item: trailing bytes are an error.
//! `decode` also rejects a bad magic (the first format, "DDL1", had no
//! `important` byte; "DDL2" had no symbol `size`), an unknown item kind, a
//! symbol `size` that is not in 0..=1 (0 excluded), an unknown `dash` byte, an
//! `important` byte other than 0 or 1, text that is not UTF-8, a truncated list, and a count that claims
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
//! - `Symbol.size`: the factor its bitmap is drawn smaller by, about its
//!   pivot: 1 is full size, and it is never over 1 or 0 or under.
//! - `Text`: `at` is the anchor; `offset_px` is added to it in pixels (x
//!   right, y down). `hjust` follows S-52: 1 centre, 2 right, 3 left (the
//!   text sits to the left of the anchor for right). `vjust`: 1 bottom,
//!   2 centre, 3 top. Other values are drawn as centre. `important`: 1
//!   when the S-52 text group is under 20 (OpenCPN's "important text",
//!   `s52plib.cpp` 2460: clearances, depths and the like), else 0.
//! - `ClipOut`: rings are closed (the last point joins the first); the
//!   union of the rings is removed from everything drawn by later items,
//!   up to the next `ClipReset`.
//! - `ClipReset`: clears every `ClipOut` before it; later items are drawn
//!   unclipped until the next `ClipOut`.
//! - `Clear`: not drawn. A part of the chart that marks a danger, or an
//!   aid to navigation: what is laid over the chart (a wind tint, a
//!   plugin's filled area) leaves it clear. One point is a disc
//!   of `radius_px`; more are a band `radius_px` to each side of the line
//!   through them. Every `Clear` comes after all the other items.
//! - `PatternMark`: one mark of a bitmap area pattern (FOULAR01, MARSHES1
//!   and the like). `id` is the pattern's bitmap symbol and `at` its
//!   pivot; it is never turned. It is part of the area, not a label: it
//!   is drawn in list order with the areas and lines (so lines drawn
//!   after it lie on top, as in S-52 and OpenCPN) and cut at the tile's
//!   edge. A mark whose bitmap crosses a tile edge is in the lists of all
//!   the tiles it touches, at the same point, so the parts meet.
//!
//! # Painter contract (ruling R15)
//!
//! A painter draws one tile's list into the tile's square. It clips
//! `Triangles` and `Line` items to the tile rect: lines run up to 64 units
//! past the edge so their stroke ends meet the neighbour's without a
//! notch, and areas are cut at the edge exactly. `PatternMark` items are
//! cut at the edge exactly too. It draws `Symbol` and
//! `Text` items *unclipped* by the tile rect: only the tile that holds a
//! label's anchor emits it, so a label near an edge spills into the
//! neighbour rather than being cut. `ClipOut` applies to all kinds.
//!
//! # Painting (ruling R11)
//!
//! What every painter does with each item. The engine painter
//! ([`crate::paint`]) is the reference; the app's painter copies it.
//!
//! - **Scale.** A tile of `S` screen pixels maps tile units to pixels by
//!   `S / 4096`. `px_per_mm` is the one the list was built with (the app's
//!   is 96 / 25.4 on Linux, [`crate::LOGICAL_PX_PER_MM`], and 160 / 25.4
//!   on Android, ruling R34). `Line.width_px`, `Text.size_px` and
//!   `Text.offset_px` are already pixels at that density: they are not
//!   scaled again. Symbols and dash patterns are sized at paint time from
//!   millimetres times `px_per_mm`.
//! - **Colours.** A colour id is an index into the colour table of the
//!   colour mode (Day, Dusk, Night); an id past the table's end paints
//!   [`crate::UNKNOWN_COLOUR`]. Symbols come from the mode's atlas.
//! - **Triangles.** All triangles of one item fill as one shape (non-zero
//!   winding, after turning each triangle to the same winding and leaving
//!   out triangles with no area), anti-aliased, so shared edges show no
//!   seam and overlaps are not painted twice. Opacity is `alpha / 255`
//!   times the colour's own.
//! - **Lines.** Stroked `width_px` wide (a width of 0 or less draws
//!   nothing; more than 128 is drawn 128), butt caps, round joins. The
//!   dash pattern starts at the line's first point and runs on across its
//!   vertices: `Dash` is 1.98 mm on, 1.02 mm off; `Dot` 0.5 mm on, 0.5 mm
//!   off, each times `px_per_mm`. These are OpenCPN's values
//!   (`libs/s52plib/src/s52plib.cpp`, `RenderLS_Dash_GLSL`, lines
//!   5208-5216: a period of 3 mm on for 0.66 of it, and of 1 mm on for
//!   half; the shader is in `s52shaders.cpp` lines 270-274). OpenCPN notes
//!   that S-52 itself asks for 3.6 mm on, 1.8 mm off for a dash, and draws
//!   it shorter because that looks better. OpenCPN restarts the pattern
//!   at each segment; Dhruva carries it on across vertices.
//! - **Symbols and pattern marks.** The symbol's atlas bitmap (`atlas_rect`) is scaled
//!   evenly so its width is `size_mm[0] × px_per_mm` pixels, placed with
//!   its `pivot` pixel on the anchor, then turned `rotation_deg` clockwise
//!   about the pivot, with bilinear filtering. A symbol with an empty
//!   `atlas_rect`, an unknown id, or a rect outside the atlas draws
//!   nothing. `size_mm` is the bitmap's pixels at one logical pixel
//!   (25.4/96 mm, [`crate::RASTER_MM_PER_PX`]) each, so one bitmap pixel
//!   is `25.4/96 × px_per_mm` screen pixels: one at the app's density,
//!   as OpenCPN draws them (ruling R30). `rotation_deg` is
//!   final: the builder has already left out the angle a bitmap is drawn
//!   at (the light flares) and the angle of a raster-only symbol, so a
//!   painter turns by it and nothing else.
//! - **Text.** Font DejaVu Sans (`data/font/`), one line, no kerning.
//!   `size_px` is the em size (the font's units-per-em scaled to
//!   `size_px` pixels); text under 1 px or over 256 px is not drawn. A
//!   character the font lacks draws nothing and takes no room. The text
//!   box is the sum of the glyph advances wide, and runs from the font's
//!   ascent line (top) to its descent line (bottom), with no leading. The
//!   reference point is `at` (in pixels) plus `offset_px`; justification
//!   then puts the box on it: `hjust` 1 centre, 2 right edge, 3 left
//!   edge; `vjust` 1 the bottom (descent line), 2 the middle between
//!   ascent and descent lines, 3 the top (ascent line). Other values are
//!   centre. Glyphs are placed on whole pixels.
//! - **ClipOut.** A mask, at first all visible. Each `ClipOut` fills all
//!   its rings as one shape with the even-odd rule (so a ring inside a
//!   ring is a hole that stays visible) and removes that shape from the
//!   mask. `ClipOut`s join as a union by adding their cut coverage,
//!   capped at full: `visible = max(0, visible − cut)`, on 0..255 alpha.
//!   So two `ClipOut`s that share an edge through the middle of a pixel
//!   cut all of that pixel and leave no seam (multiplying the visible
//!   parts, or taking the larger cut, would leave a faint line).
//!   `ClipReset` makes all visible again. The mask cuts every later item
//!   of every kind, edges anti-aliased.
//! - **Texts across tiles (ruling R33).** A painter that draws many tiles
//!   on one screen keeps one list of the screen boxes of the texts it drew
//!   this frame, across all tiles, and leaves out a text whose box
//!   overlaps one in the list (touching is not overlapping). Tiles are
//!   drawn in (z, x, y) order and each tile's items in list order, so the
//!   first text wins on every frame. Important texts go first (ruling
//!   R35): one round over all tiles for them, then one for the rest, so a
//!   name never hides a bridge clearance. Symbols are never left out. The
//!   app's painter does this; a painter of one tile, such as
//!   [`crate::paint`], has nothing to compare against.
//! - **Out of range.** Every number `decode` accepts is finite, but may be
//!   huge. A painter draws only the part of a line or area near the tile,
//!   and leaves out a symbol or text wholly off the tile; it never fails
//!   or stalls on a huge coordinate, width or size.
//!
//! # Item order the builder makes
//!
//! All cells' Triangles, Lines and PatternMarks, finest cell first, each
//! cell's in S-52 display priority order (a pattern's marks after its
//! area's fill and before its lines). A CM93 cell's first item, under all
//! its others, is an opaque NODTA fill of its coverage, so a gap in its
//! areas reads as "no data". Before the coarser
//! cells come the finer cell's coverage `ClipOut` (one per cell, all its
//! rings, so a hole in its coverage is not cut) and the `ClipOut`s of
//! raster charts more detailed than the next cell: a raster's `ClipOut`
//! comes just before the first cell coarser than it, so it never cuts a
//! cell as detailed as it or more (where a clip made for a finer cell must
//! not cut a coarser one, a `ClipReset` and the clips again). Then (if any `ClipOut` came before) a
//! `ClipReset`; then every Symbol and Text. So no coarse area paints over
//! a finer cell's label that sticks out past its coverage. Labels under a
//! finer cell's coverage or a more detailed raster are left out by the
//! builder, not clipped.

const MAGIC: &[u8; 4] = b"DDL3";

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
    /// Screen-upright unless `rotation_deg` is set. `size` (0 excluded, at
    /// most 1) is the factor it is drawn smaller by, about `at`.
    Symbol {
        id: u16,
        at: [f32; 2],
        rotation_deg: f32,
        size: f32,
    },
    Text {
        text: String,
        at: [f32; 2],
        offset_px: [f32; 2],
        size_px: f32,
        colour: u16,
        hjust: u8,
        vjust: u8,
        /// The S-52 text group is under 20 (ruling R35).
        important: bool,
    },
    /// Applies to all later items, up to the next `ClipReset`.
    ClipOut { rings: Vec<Vec<[f32; 2]>> },
    /// Clears every `ClipOut` before it.
    ClipReset,
    /// One mark of a bitmap area pattern, at its pivot, upright. Drawn
    /// with the areas and lines, in list order, cut at the tile edge.
    PatternMark { id: u16, at: [f32; 2] },
    /// Not drawn: what tints and fills over the chart leave clear.
    Clear {
        radius_px: f32,
        points: Vec<[f32; 2]>,
    },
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
                    size,
                } => {
                    o.push(2);
                    o.extend_from_slice(&id.to_le_bytes());
                    put_f32(&mut o, at[0]);
                    put_f32(&mut o, at[1]);
                    put_f32(&mut o, *rotation_deg);
                    put_f32(&mut o, *size);
                }
                DrawItem::Text {
                    text,
                    at,
                    offset_px,
                    size_px,
                    colour,
                    hjust,
                    vjust,
                    important,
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
                    o.push(u8::from(*important));
                }
                DrawItem::ClipOut { rings } => {
                    o.push(4);
                    put_len(&mut o, rings.len());
                    for ring in rings {
                        put_points(&mut o, ring);
                    }
                }
                DrawItem::ClipReset => o.push(5),
                DrawItem::PatternMark { id, at } => {
                    o.push(6);
                    o.extend_from_slice(&id.to_le_bytes());
                    put_f32(&mut o, at[0]);
                    put_f32(&mut o, at[1]);
                }
                DrawItem::Clear { radius_px, points } => {
                    o.push(7);
                    put_f32(&mut o, *radius_px);
                    put_points(&mut o, points);
                }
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
                    size: {
                        let size = r.f32()?;
                        if !(size > 0.0 && size <= 1.0) {
                            return Err(format!("symbol size {size} is not in 0..=1"));
                        }
                        size
                    },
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
                        important: match r.u8()? {
                            0 => false,
                            1 => true,
                            k => return Err(format!("bad important flag {k}")),
                        },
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
                6 => DrawItem::PatternMark {
                    id: r.u16()?,
                    at: [r.f32()?, r.f32()?],
                },
                7 => DrawItem::Clear {
                    radius_px: r.f32()?,
                    points: r.points()?,
                },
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
