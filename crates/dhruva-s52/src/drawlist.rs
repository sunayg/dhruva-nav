// SPDX-License-Identifier: GPL-3.0-or-later

//! The draw list: the one description of a vector tile that both painters
//! (the engine's `tiny-skia` painter and the Flutter canvas painter) follow.
//!
//! Coordinates are tile units: 0..4096 across a 256 px tile, y down.
//! Colours are indexes into [`crate::Library::colour_tokens`]. Symbol ids are
//! [`crate::SymbolDef::id`].
//!
//! Binary layout (little-endian): magic `DDL1`, `u32` item count, then per
//! item a `u8` kind (0 Triangles, 1 Line, 2 Symbol, 3 Text, 4 ClipOut) and its
//! fields in declaration order. Vectors are a `u32` length then data; points
//! are two `f32`; strings are a `u32` byte length then UTF-8.

const MAGIC: &[u8; 4] = b"DDL1";

/// How a [`DrawItem::Line`] is stroked. Encoded as a `u8`: 0, 1, 2.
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
    /// Applies to all later items.
    ClipOut { rings: Vec<Vec<[f32; 2]>> },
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
        let count = r.len(1)?; // every item is at least its kind byte
        let mut items = Vec::with_capacity(count);
        for _ in 0..count {
            let item = match r.u8()? {
                0 => DrawItem::Triangles {
                    colour: r.u16()?,
                    alpha: r.u8()?,
                    vertices: r.points()?,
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
                    let mut rings = Vec::with_capacity(n);
                    for _ in 0..n {
                        rings.push(r.points()?);
                    }
                    DrawItem::ClipOut { rings }
                }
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
        Ok(f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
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
