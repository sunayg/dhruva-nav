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

//! CM93 scale levels, the zoom-to-level rule, cell indices and cell file
//! paths. Nothing here panics: a non-finite input gives an empty answer or
//! a clamped one, as each function says.

use dhruva_core::Bounds;
use std::path::PathBuf;

/// A CM93 scale level, coarse (`Z`) to fine (`G`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Level {
    Z,
    A,
    B,
    C,
    D,
    E,
    F,
    G,
}

impl Level {
    /// All levels, coarse to fine.
    pub const ALL: [Level; 8] = [
        Level::Z,
        Level::A,
        Level::B,
        Level::C,
        Level::D,
        Level::E,
        Level::F,
        Level::G,
    ];

    /// Upper-case level letter.
    pub fn letter(self) -> char {
        match self {
            Level::Z => 'Z',
            Level::A => 'A',
            Level::B => 'B',
            Level::C => 'C',
            Level::D => 'D',
            Level::E => 'E',
            Level::F => 'F',
            Level::G => 'G',
        }
    }

    /// Level for a letter, in any case.
    pub fn from_letter(c: char) -> Option<Level> {
        match c.to_ascii_uppercase() {
            'Z' => Some(Level::Z),
            'A' => Some(Level::A),
            'B' => Some(Level::B),
            'C' => Some(Level::C),
            'D' => Some(Level::D),
            'E' => Some(Level::E),
            'F' => Some(Level::F),
            'G' => Some(Level::G),
            _ => None,
        }
    }

    /// Native scale denominator.
    pub fn scale(self) -> u32 {
        match self {
            Level::Z => 20_000_000,
            Level::A => 3_000_000,
            Level::B => 1_000_000,
            Level::C => 200_000,
            Level::D => 100_000,
            Level::E => 50_000,
            Level::F => 20_000,
            Level::G => 7_500,
        }
    }

    /// Cell size in 20-minute units.
    pub fn dval(self) -> u32 {
        match self {
            Level::Z => 120,
            Level::A => 60,
            Level::B => 30,
            Level::C => 12,
            Level::D => 3,
            Level::E | Level::F | Level::G => 1,
        }
    }

    /// The next coarser level, `None` for `Z`.
    pub fn coarser(self) -> Option<Level> {
        match self {
            Level::Z => None,
            Level::A => Some(Level::Z),
            Level::B => Some(Level::A),
            Level::C => Some(Level::B),
            Level::D => Some(Level::C),
            Level::E => Some(Level::D),
            Level::F => Some(Level::E),
            Level::G => Some(Level::F),
        }
    }
}

/// `scale_breaks` (cm93.cpp:4731-4740), finest first: G, F, E, D, C, B, A, Z.
const SCALE_BREAKS: [f64; 8] = [
    5_000.0,
    15_000.0,
    40_000.0,
    150_000.0,
    300_000.0,
    1_000_000.0,
    5_000_000.0,
    20_000_000.0,
];

/// Metres per pixel of a 256 px web-mercator tile at zoom 0.
const MPP_Z0: f64 = 156_543.033_928_040_97;

/// Level to draw at web-mercator zoom `z`, with a `detail` setting (clamped
/// to -5..=5). From `GetCMScaleFromVP` (cm93.cpp:4746-4790).
pub fn level_for_zoom(z: u8, detail: i8) -> Level {
    let detail = detail.clamp(-5, 5);
    let pow2 = 2f64.powi(i32::from(z));
    // OpenCPN: 3000 / view_scale_ppm, and ppm is 1 / (metres per pixel).
    let scale_mpp = 3000.0 * MPP_Z0 / pow2;
    let mut adj = scale_mpp;
    if detail != 0 {
        let efr = f64::from(detail) * scale_mpp.powf(-0.05);
        adj *= 0.6f64.powf(efr);
    }
    // Walk from G (calc 7) towards Z while the scale is past the break.
    let mut calc: usize = 7;
    let mut brk = 0;
    while calc > 0 {
        if adj < SCALE_BREAKS[brk] {
            break;
        }
        calc -= 1;
        brk += 1;
    }
    // Over-zoom: one level finer when the break is far above the view scale.
    let view_scale = 559_082_264.0 / pow2;
    if SCALE_BREAKS[7 - calc] / view_scale > 4.0 && calc < 7 {
        calc += 1;
    }
    Level::ALL[calc]
}

/// Coverage band, in cell rows: latitude `lat * 3 + 240` runs 0..480.
const LAT_MIN_DEG: f64 = -80.0;
const LAT_MAX_DEG: f64 = 79.99999;

fn lat_units(lat: f64) -> f64 {
    lat.clamp(LAT_MIN_DEG, LAT_MAX_DEG) * 3.0 + 240.0
}

fn compose(row: i64, col: i64, dval: i64) -> u32 {
    let lat3 = row * dval;
    let lon3 = (col * dval).rem_euclid(1080);
    ((lat3 + 30) * 10_000 + lon3) as u32
}

/// Cell index at `level` holding a point (`Get_CM93_CellIndex`,
/// cm93.cpp:1046-1099). Latitude is clamped to the coverage band; longitude
/// wraps, so 180 and -180 agree. A non-finite input gives 0, which is
/// outside the band and names no cell.
pub fn cell_index(lat: f64, lon: f64, level: Level) -> u32 {
    if !lat.is_finite() || !lon.is_finite() {
        return 0;
    }
    let dval = f64::from(level.dval());
    // Basic cell is 20 minutes: three per degree. OpenCPN subtracts 1080 in
    // a loop; rem_euclid does the same for any finite longitude.
    let lon1 = ((lon + 360.0) * 3.0).rem_euclid(1080.0);
    let col = (lon1 / dval).floor() as i64;
    let row = (lat_units(lat) / dval).floor() as i64;
    compose(row, col, i64::from(level.dval()))
}

/// South-west corner `(lat, lon)` of a cell, longitude in -180..180
/// (`Get_CM93_Cell_Origin`, cm93.cpp:1101). OpenCPN returns longitude > 0;
/// this converts. The level is not needed (the index holds the corner) but
/// is kept so callers state which grid an index belongs to.
pub fn cell_origin(index: u32, _level: Level) -> (f64, f64) {
    let lon = f64::from(index % 10_000) / 3.0;
    let lon = if lon >= 180.0 { lon - 360.0 } else { lon };
    let lat = (f64::from(index / 10_000) - 270.0) / 3.0;
    (lat, lon)
}

/// Cell indices at `level` meeting a box. Latitude is clamped to the
/// coverage band (80 S to 79.99999 N); a box wholly outside it, a box with
/// south above north, or a non-finite box gives nothing. A box across 180
/// is split in two; a span of 360 or more is the whole ring. Sorted, no
/// repeats. Touching a cell edge counts as meeting only the cell that
/// starts there, not the one that ends there.
pub fn cells_meeting(b: &Bounds, level: Level) -> Vec<u32> {
    if ![b.south, b.west, b.north, b.east]
        .iter()
        .all(|v| v.is_finite())
    {
        return Vec::new();
    }
    if b.south > b.north || b.north < LAT_MIN_DEG || b.south > LAT_MAX_DEG {
        return Vec::new();
    }
    let dval = f64::from(level.dval());
    let d = i64::from(level.dval());
    let row_first = (lat_units(b.south) / dval).floor() as i64;
    let row_last = (((lat_units(b.north) / dval).ceil() as i64) - 1).max(row_first);

    // Longitude ranges (w, e) with -180 <= w <= e <= 180.
    let span = if b.west <= b.east {
        b.east - b.west
    } else {
        (b.east - b.west).rem_euclid(360.0)
    };
    let ranges: Vec<(f64, f64)> = if span >= 360.0 {
        vec![(-180.0, 180.0)]
    } else {
        let w = (b.west + 180.0).rem_euclid(360.0) - 180.0;
        let e = w + span;
        if e > 180.0 {
            vec![(w, 180.0), (-180.0, e - 360.0)]
        } else {
            vec![(w, e)]
        }
    };

    let mut out = Vec::new();
    for (w, e) in ranges {
        let col_first = (((w + 360.0) * 3.0) / dval).floor() as i64;
        let col_last = ((((e + 360.0) * 3.0) / dval).ceil() as i64 - 1).max(col_first);
        for row in row_first..=row_last {
            for col in col_first..=col_last {
                out.push(compose(row, col, d));
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Path of a cell file below the set root: `{latroot:04}{lonroot:04}/{L}/{name}`,
/// the name being `{jlat:04}{jlon:04}.{L}` with its first character replaced
/// by `sub` (`loadsubcell`, cm93.cpp:4300-4344). The level directory is
/// upper case; matching a set that uses lower case is the caller's job.
pub fn cell_rel_path(index: u32, level: Level, sub: char) -> PathBuf {
    let ilat = i64::from(index / 10_000);
    let ilon = i64::from(index % 10_000);
    let dval = i64::from(level.dval());
    // Rust and C both truncate integer division towards zero.
    let jlat = ((ilat - 30) / dval) * dval + 30;
    let jlon = (ilon / dval) * dval;
    let latroot = ((ilat - 30) / 60) * 60 + 30;
    let lonroot = (ilon / 60) * 60;
    let l = level.letter();
    let mut name: Vec<char> = format!("{jlat:04}{jlon:04}.{l}").chars().collect();
    name[0] = sub;
    let name: String = name.into_iter().collect();
    let mut p = PathBuf::from(format!("{latroot:04}{lonroot:04}"));
    p.push(l.to_string());
    p.push(name);
    p
}
