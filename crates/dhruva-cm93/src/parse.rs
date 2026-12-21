// SPDX-License-Identifier: GPL-3.0-or-later
//
// Ported from OpenCPN gui/src/cm93.cpp (commit bf400eb).
//
// Copyright (C) 2010 by David S. Register
//
// This program is free software; you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation; either version 2 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program; if not, see <https://www.gnu.org/licenses/>.

//! Parsing a decoded CM93 cell: prolog, header, edge / 3-D / 2-D point
//! tables and feature records (`Ingest_CM93_Cell`, 1653-1727;
//! `read_header_and_populate_cib`, 1235-1334; table readers, 1336-1651).
//!
//! Unlike OpenCPN, every count is checked against the bytes left before
//! anything is allocated for it, and every index against its table.

use crate::Cm93Error;

/// The cell header: the area it covers and the table counts.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Header {
    pub lat_min: f64,
    pub lat_max: f64,
    pub lon_min: f64,
    pub lon_max: f64,
    pub easting_min: f64,
    pub easting_max: f64,
    pub northing_min: f64,
    pub northing_max: f64,
    /// Edge records (`usn_vector_records`, header offset 64).
    pub n_edges: u16,
    /// Points in all edges (offset 66).
    pub n_edge_points: i32,
    /// Geometry references of area and line objects (`m_46`, offset 70).
    pub n_geom_refs: i32,
    /// `m_4a` (offset 74): descriptors are `n_geom_refs + this`.
    pub n_descriptor_extra: i32,
    /// 3-D point records (offset 78).
    pub n_records3d: u16,
    /// Points in all 3-D records (`m_50`, offset 80).
    pub n_points3d: i32,
    /// 2-D points (offset 88).
    pub n_points2d: u16,
    /// Feature records (offset 94).
    pub n_features: u16,
    /// Related-object pointers (offset 110).
    pub n_related: i32,
    /// Attribute bytes (`m_78`, offset 120).
    pub attr_bytes: i32,
}

/// One feature as stored: not yet mapped to an S-57 class.
#[derive(Debug, Clone, PartialEq)]
pub struct RawObject {
    /// The CM93 class number (a byte in the file).
    pub class: u16,
    /// The geometry byte as stored. The kind is `geom & 0x0F`
    /// (see [`RawObject::kind`]); `0x80` marks attributes.
    pub geom: u8,
    /// Area and line: edge references as stored, the edge index in the low
    /// 13 bits and the usage in the top 3. Every index is a valid edge.
    pub edges: Vec<u16>,
    /// Point (kind 1): index into the 2-D points.
    pub point: Option<u16>,
    /// 3-D point (kind 8): index into the 3-D records.
    pub record3d: Option<u16>,
    /// The attribute count byte (0 without `0x80`).
    pub n_attrs: u8,
    /// The attribute block, as stored (empty without `0x80`).
    pub attrs: Vec<u8>,
    /// `(x_min, y_min, x_max, y_max)` of the object's points in cell units;
    /// `None` when it has no points.
    pub raw_box: Option<(u16, u16, u16, u16)>,
}

impl RawObject {
    /// 1 point, 2 line, 4 area, 8 3-D point.
    pub fn kind(&self) -> u8 {
        self.geom & 0x0f
    }
}

/// A decoded cell, tables read end to end.
#[derive(Debug, Clone, PartialEq)]
pub struct RawCell {
    pub header: Header,
    pub edges: Vec<Vec<(u16, u16)>>,
    pub points3d: Vec<Vec<(u16, u16, u16)>>,
    pub points2d: Vec<(u16, u16)>,
    pub objects: Vec<RawObject>,
}

fn corrupt<T>(what: &str) -> Result<T, Cm93Error> {
    Err(Cm93Error::Corrupt(what.to_string()))
}

/// Checked little-endian reads over a byte slice.
struct Reader<'a> {
    buf: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn left(&self) -> usize {
        self.buf.len().saturating_sub(self.at)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Cm93Error> {
        let end = self.at.checked_add(n);
        match end.and_then(|e| self.buf.get(self.at..e).map(|s| (e, s))) {
            Some((e, s)) => {
                self.at = e;
                Ok(s)
            }
            None => corrupt("cell ends too soon"),
        }
    }

    /// Refuse a count of `n` records of `size` bytes when the bytes are not
    /// there. Call before allocating for `n`.
    fn need(&self, n: usize, size: usize) -> Result<(), Cm93Error> {
        match n.checked_mul(size) {
            Some(b) if b <= self.left() => Ok(()),
            _ => corrupt("a count is larger than the cell"),
        }
    }

    fn u8(&mut self) -> Result<u8, Cm93Error> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, Cm93Error> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn i32(&mut self) -> Result<i32, Cm93Error> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f64(&mut self) -> Result<f64, Cm93Error> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(f64::from_le_bytes(a))
    }
}

fn read_header(r: &mut Reader) -> Result<Header, Cm93Error> {
    let start = r.at;
    let lon_min = r.f64()?;
    let lat_min = r.f64()?;
    let lon_max = r.f64()?;
    let lat_max = r.f64()?;
    let easting_min = r.f64()?;
    let northing_min = r.f64()?;
    let easting_max = r.f64()?;
    let northing_max = r.f64()?;
    let n_edges = r.u16()?;
    let n_edge_points = r.i32()?;
    let n_geom_refs = r.i32()?; // m_46
    let n_descriptor_extra = r.i32()?; // m_4a
    let n_records3d = r.u16()?;
    let n_points3d = r.i32()?; // m_50
    r.i32()?; // m_54
    let n_points2d = r.u16()?;
    r.u16()?; // m_5a
    r.u16()?; // m_5c
    let n_features = r.u16()?;
    r.i32()?; // m_60
    r.i32()?; // m_64
    r.u16()?; // m_68
    r.u16()?; // m_6a
    r.u16()?; // m_6c
    let n_related = r.i32()?;
    r.i32()?; // m_72
    r.u16()?; // m_76
    let attr_bytes = r.i32()?; // m_78
    r.i32()?; // m_7c
    if r.at - start != HEADER_LEN {
        return corrupt("header is not 128 bytes");
    }
    let all = [
        lon_min,
        lat_min,
        lon_max,
        lat_max,
        easting_min,
        northing_min,
        easting_max,
        northing_max,
    ];
    if all.iter().any(|v| !v.is_finite()) {
        return corrupt("header area is not a number");
    }
    Ok(Header {
        lat_min,
        lat_max,
        lon_min,
        lon_max,
        easting_min,
        easting_max,
        northing_min,
        northing_max,
        n_edges,
        n_edge_points,
        n_geom_refs,
        n_descriptor_extra,
        n_records3d,
        n_points3d,
        n_points2d,
        n_features,
        n_related,
        attr_bytes,
    })
}

const HEADER_LEN: usize = 128;
type Box4 = (u16, u16, u16, u16);

fn grow(b: &mut Option<Box4>, x: u16, y: u16) {
    *b = Some(match *b {
        None => (x, y, x, y),
        Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
    });
}

fn merge(b: &mut Option<Box4>, o: Option<Box4>) {
    if let Some((x0, y0, x1, y1)) = o {
        grow(b, x0, y0);
        grow(b, x1, y1);
    }
}

fn points_box(pts: impl Iterator<Item = (u16, u16)>) -> Option<Box4> {
    let mut b = None;
    for (x, y) in pts {
        grow(&mut b, x, y);
    }
    b
}

/// Parse a decoded cell (see `decode_in_place`).
///
/// The prolog check is only that the three length fields add up to the
/// buffer length (`cm93.cpp:1681-1692`).
pub fn parse(buf: &[u8]) -> Result<RawCell, Cm93Error> {
    let mut r = Reader { buf, at: 0 };
    let word0 = i64::from(r.u16()?);
    let int0 = i64::from(r.i32()?);
    let int1 = i64::from(r.i32()?);
    if word0 + int0 + int1 != buf.len() as i64 {
        return corrupt("lengths in the cell prolog do not add up");
    }
    let header = read_header(&mut r)?;

    // Edge table (1336-1383): u16 count, then (x, y) pairs, per edge.
    let n_edges = usize::from(header.n_edges);
    r.need(n_edges, 2)?;
    let mut edges = Vec::with_capacity(n_edges);
    for _ in 0..n_edges {
        let n = usize::from(r.u16()?);
        r.need(n, 4)?;
        let raw = r.take(n * 4)?;
        edges.push(
            raw.as_chunks::<4>()
                .0
                .iter()
                .map(|c| {
                    (
                        u16::from_le_bytes([c[0], c[1]]),
                        u16::from_le_bytes([c[2], c[3]]),
                    )
                })
                .collect::<Vec<_>>(),
        );
    }

    // 3-D table (1385-1415): u16 count, then (x, y, z) triples, per record.
    // Each record moves past its own points (OpenCPN's overlap is a bug).
    let n3 = usize::from(header.n_records3d);
    r.need(n3, 2)?;
    let mut points3d = Vec::with_capacity(n3);
    for _ in 0..n3 {
        let n = usize::from(r.u16()?);
        r.need(n, 6)?;
        let raw = r.take(n * 6)?;
        points3d.push(
            raw.as_chunks::<6>()
                .0
                .iter()
                .map(|c| {
                    (
                        u16::from_le_bytes([c[0], c[1]]),
                        u16::from_le_bytes([c[2], c[3]]),
                        u16::from_le_bytes([c[4], c[5]]),
                    )
                })
                .collect::<Vec<_>>(),
        );
    }

    // 2-D table (1417-1430): (x, y) pairs, no count.
    let n2 = usize::from(header.n_points2d);
    r.need(n2, 4)?;
    let raw = r.take(n2 * 4)?;
    let points2d: Vec<(u16, u16)> = raw
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| {
            (
                u16::from_le_bytes([c[0], c[1]]),
                u16::from_le_bytes([c[2], c[3]]),
            )
        })
        .collect();

    // Boxes per edge and per 3-D record, once, so an object's box costs
    // only its reference count.
    let edge_boxes: Vec<Option<Box4>> = edges
        .iter()
        .map(|e| points_box(e.iter().copied()))
        .collect();
    let rec3d_boxes: Vec<Option<Box4>> = points3d
        .iter()
        .map(|p| points_box(p.iter().map(|&(x, y, _)| (x, y))))
        .collect();

    // Feature table (1432-1651). Each record is at least its 4-byte head.
    let n_feat = usize::from(header.n_features);
    r.need(n_feat, 4)?;
    let mut objects = Vec::with_capacity(n_feat);
    for _ in 0..n_feat {
        let class = u16::from(r.u8()?);
        let geom = r.u8()?;
        let byte_count = usize::from(r.u16()?);
        // Bytes the geometry, related list and extra word use, from the
        // byte count (OpenCPN's `obj_desc_bytes`).
        let mut used = 0usize;
        let mut edge_refs = Vec::new();
        let mut point = None;
        let mut record3d = None;
        let mut raw_box = None;

        match geom & 0x0f {
            4 | 2 => {
                let n = usize::from(r.u16()?);
                used += 2 + 2 * n;
                r.need(n, 2)?;
                edge_refs.reserve_exact(n);
                for _ in 0..n {
                    let v = r.u16()?;
                    let Some(b) = edge_boxes.get(usize::from(v & 0x1fff)) else {
                        return corrupt("edge index outside the edge table");
                    };
                    merge(&mut raw_box, *b);
                    edge_refs.push(v);
                }
            }
            1 => {
                let i = r.u16()?;
                used += 2;
                let Some(&(x, y)) = points2d.get(usize::from(i)) else {
                    return corrupt("point index outside the point table");
                };
                grow(&mut raw_box, x, y);
                point = Some(i);
            }
            8 => {
                let i = r.u16()?;
                used += 2;
                let Some(b) = rec3d_boxes.get(usize::from(i)) else {
                    return corrupt("3-D index outside the 3-D table");
                };
                merge(&mut raw_box, *b);
                record3d = Some(i);
            }
            _ => {} // no geometry data, as OpenCPN's switch
        }

        if geom & 0x10 != 0 {
            // Related objects: read only to stay in step.
            let n = usize::from(r.u8()?);
            used += 2 * n + 1;
            for _ in 0..n {
                if usize::from(r.u16()?) >= n_feat {
                    return corrupt("related object index outside the feature table");
                }
            }
        }
        if geom & 0x20 != 0 {
            r.u16()?;
            used += 2;
        }
        // 0x40: no data.

        let (mut n_attrs, mut attrs) = (0, Vec::new());
        if geom & 0x80 != 0 {
            n_attrs = r.u8()?;
            // The byte count holds the 4 head bytes and the count byte too.
            let Some(len) = byte_count.checked_sub(used + 5) else {
                return corrupt("attribute length is negative");
            };
            attrs = r.take(len)?.to_vec();
        }
        objects.push(RawObject {
            class,
            geom,
            edges: edge_refs,
            point,
            record3d,
            n_attrs,
            attrs,
            raw_box,
        });
    }

    Ok(RawCell {
        header,
        edges,
        points3d,
        points2d,
        objects,
    })
}
