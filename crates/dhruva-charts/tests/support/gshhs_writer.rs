// SPDX-License-Identifier: GPL-3.0-or-later
//! Test-only writer for OpenCPN's `poly-?-1.dat` GSHHG files (format as read
//! by `GshhsPolyReader` / `GshhsPolyCell` in OpenCPN's `gshhs.cpp`).
//!
//! Layout, little-endian: a 12-int header (version, pasx, pasy, xmin, ymin,
//! xmax, ymax, 5 spares); a table of 360 x 180 int32 byte offsets, indexed
//! `lon_cell * 180 + (lat_cell + 90)`; then, per cell, four contour lists
//! (land, lake, island in lake, pond on island). A list is an int32 contour
//! count, then per contour an int32 hole flag, an int32 vertex count and that
//! many (lon, lat) f64 pairs in micro-degrees. Longitudes run 0..360 east.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::Path;

pub const HEADER_BYTES: usize = 48;
pub const CELLS: usize = 360 * 180;

/// A contour as (lat, lon) degrees, lon in -180..180; the writer stores
/// lon 0..360 like the real files.
pub type Contour = Vec<(f64, f64)>;

/// The four lists of one 1x1 degree cell.
#[derive(Default, Clone)]
pub struct Cell {
    pub lists: [Vec<Contour>; 4],
}

/// Closed square contour (lat/lon degrees).
pub fn square(s: f64, w: f64, n: f64, e: f64) -> Contour {
    vec![(s, w), (n, w), (n, e), (s, e)]
}

/// Cell index in the offset table for the cell with south-west corner
/// (`lat`, `lon`), whole degrees.
pub fn cell_index(lat: i32, lon: i32) -> usize {
    (lon.rem_euclid(360) as usize) * 180 + (lat + 90) as usize
}

fn put_list(out: &mut Vec<u8>, list: &[Contour], lon_shift: f64) {
    out.extend((list.len() as i32).to_le_bytes());
    for c in list {
        out.extend(0i32.to_le_bytes());
        out.extend((c.len() as i32).to_le_bytes());
        for &(lat, lon) in c {
            out.extend(((lon + lon_shift) * 1e6).to_le_bytes());
            out.extend((lat * 1e6).to_le_bytes());
        }
    }
}

/// File bytes. `cells` maps (lat, lon) of the south-west corner to content;
/// every other cell is four empty lists, as in the real files. Returns the
/// bytes and the byte offset of each given cell.
pub fn gshhs_bytes(cells: &BTreeMap<(i32, i32), Cell>) -> (Vec<u8>, BTreeMap<(i32, i32), usize>) {
    let mut out = Vec::new();
    for v in [237i32, 1, 1, 0, -90, 360, 90, 1, 2, 3, 4, 5] {
        out.extend(v.to_le_bytes());
    }
    let table_end = HEADER_BYTES + CELLS * 4;
    let mut body = Vec::new();
    let mut table = vec![0i32; CELLS];
    let mut offsets = BTreeMap::new();
    let empty = Cell::default();
    for lon in 0..360i32 {
        for lat in -90..90i32 {
            let signed_lon = if lon >= 180 { lon - 360 } else { lon };
            let cell = cells.get(&(lat, signed_lon)).unwrap_or(&empty);
            let at = table_end + body.len();
            table[cell_index(lat, lon)] = at as i32;
            if cells.contains_key(&(lat, signed_lon)) {
                offsets.insert((lat, signed_lon), at);
            }
            // Contours are given in -180..180; stored 0..360.
            let shift = if lon >= 180 { 360.0 } else { 0.0 };
            for l in &cell.lists {
                put_list(&mut body, l, shift);
            }
        }
    }
    for t in table {
        out.extend(t.to_le_bytes());
    }
    out.extend(body);
    (out, offsets)
}

pub fn write_gshhs(path: &Path, cells: &BTreeMap<(i32, i32), Cell>) -> BTreeMap<(i32, i32), usize> {
    let (b, o) = gshhs_bytes(cells);
    std::fs::write(path, b).unwrap();
    o
}

/// One land square (lat, lon) in `poly-?-1.dat` form: a land contour in every
/// 1x1 degree cell it touches (clipped to the cell, like the real files).
pub fn land_square(s: f64, w: f64, n: f64, e: f64) -> BTreeMap<(i32, i32), Cell> {
    let mut m = BTreeMap::new();
    for lat in (s.floor() as i32)..(n.ceil() as i32) {
        for lon in (w.floor() as i32)..(e.ceil() as i32) {
            let c = square(
                s.max(f64::from(lat)),
                w.max(f64::from(lon)),
                n.min(f64::from(lat + 1)),
                e.min(f64::from(lon + 1)),
            );
            let mut cell = Cell::default();
            cell.lists[0].push(c);
            m.insert((lat, lon), cell);
        }
    }
    m
}
