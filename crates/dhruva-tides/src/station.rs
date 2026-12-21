// SPDX-License-Identifier: GPL-3.0-or-later
//! Station records and constants as read from a TCD file.

use dhruva_core::LatLon;

/// Level units of a station, from the file's level-unit strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Units {
    Feet,
    Metres,
    Knots,
    KnotsSquared,
}

impl Units {
    /// Knots and knots squared are currents; feet and metres are tides.
    pub fn is_current(self) -> bool {
        matches!(self, Units::Knots | Units::KnotsSquared)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StationKind {
    Tide,
    Current,
}

/// Subordinate station corrections. Times in minutes, adds in station units.
/// A multiplier of 0 in the file means "not set" and is stored as 1.0.
#[derive(Debug, Clone, PartialEq)]
pub struct Offsets {
    /// Record number of the reference station. `usize::MAX` if the file's
    /// value is negative; callers must check it names a reference record.
    pub reference: usize,
    pub high_time_min: i32,
    pub high_add: f64,
    pub high_mul: f64,
    pub low_time_min: i32,
    pub low_add: f64,
    pub low_mul: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StationDetail {
    Reference { datum_offset: f64, meridian_s: i32 },
    Subordinate(Offsets),
}

#[derive(Debug, Clone, PartialEq)]
pub struct StationRecord {
    pub record: usize,
    pub name: String,
    pub pos: LatLon,
    /// IANA zone name, the file's leading ':' removed.
    pub zone: String,
    pub kind: StationKind,
    pub units: Units,
    pub flood_dir_deg: Option<f64>,
    /// 361 (not set) in the file is `None`.
    pub ebb_dir_deg: Option<f64>,
    pub data_source: String,
    pub station_id: String,
    /// False for a reference kept only so subordinates can use it; not shown
    /// or listed.
    pub listed: bool,
    pub detail: StationDetail,
}

/// Harmonic constants of a reference station, one entry per constituent of
/// the file's tables. Amplitude in the station's units.
#[derive(Debug, Clone, PartialEq)]
pub struct Constants {
    pub amplitude: Vec<f64>,
    pub phase_deg: Vec<f64>,
}
