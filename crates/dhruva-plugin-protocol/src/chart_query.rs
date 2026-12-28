// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The `chart-query` service on the wire (WIT `chart-query`, spec §7.5):
//! land and depth checks along segments, in batches, and the safety mask.
//!
//! The numbers a call may carry are checked here, by [`check_chart_options`],
//! [`check_chart_position`] and [`check_mask_request`], so the host (before
//! it sends) and the engine (before it works) say the same thing.

use crate::bounds::*;
use crate::msg::{HostError, LatLon};
use serde::{Deserialize, Serialize};

/// Most segments in one `check-segments` call (the rule).
pub const MAX_CHECK_SEGMENTS: usize = 10_000;
/// Most segments the decoder lets through. Above the rule, so the engine
/// can answer `too-large` itself rather than the decode failing.
pub const MAX_CHECK_SEGMENTS_WIRE: usize = 20_000;
/// Most cells in one `safety-mask` call.
pub const MAX_MASK_CELLS: u64 = 4_000_000;
/// Most bytes of mask cells (4 cells a byte).
pub const MAX_MASK_BYTES: usize = (MAX_MASK_CELLS as usize).div_ceil(4);

/// A leg (WIT `segment`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChartSegment {
    pub from: LatLon,
    pub to: LatLon,
}

/// WIT `check-options`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChartOptions {
    pub min_depth_m: f64,
    pub clearance_m: f64,
}

/// WIT `segment-class`, worst first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SegmentClass {
    Land,
    Shallow,
    Unknown,
    Clear,
}

/// WIT `segment-result`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SegmentResult {
    pub class: SegmentClass,
    pub first_fail: Option<LatLon>,
    pub base_map_only: bool,
}

/// WIT `mask-area`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MaskArea {
    pub south_deg: f64,
    pub west_deg: f64,
    pub north_deg: f64,
    pub east_deg: f64,
}

/// WIT `safety-grid`. `cells` holds 2 bits a cell as the WIT says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SafetyGrid {
    pub area: MaskArea,
    pub cell_deg: f64,
    pub columns: u32,
    pub rows: u32,
    #[serde(
        serialize_with = "ser_bytes",
        deserialize_with = "capped_bytes::<_, MAX_MASK_BYTES>"
    )]
    pub cells: Vec<u8>,
}

fn finite(x: f64, what: &str) -> Result<(), HostError> {
    if x.is_finite() {
        Ok(())
    } else {
        Err(HostError::InvalidInput(format!("{what} is not a number")))
    }
}

/// `min-depth-m` and `clearance-m`: finite, 0 or more.
pub fn check_chart_options(o: &ChartOptions) -> Result<(), HostError> {
    for (v, name) in [
        (o.min_depth_m, "min-depth-m"),
        (o.clearance_m, "clearance-m"),
    ] {
        finite(v, name)?;
        if v < 0.0 {
            return Err(HostError::InvalidInput(format!(
                "{name} must be a number, 0 or more"
            )));
        }
    }
    Ok(())
}

/// A position: finite, latitude -90 to 90, longitude -180 to 180.
pub fn check_chart_position(p: &LatLon, what: &str) -> Result<(), HostError> {
    finite(p.lat_deg, what)?;
    finite(p.lon_deg, what)?;
    if !(-90.0..=90.0).contains(&p.lat_deg) {
        return Err(HostError::InvalidInput(format!(
            "{what}: latitude is outside -90 to 90"
        )));
    }
    if !(-180.0..=180.0).contains(&p.lon_deg) {
        return Err(HostError::InvalidInput(format!(
            "{what}: longitude is outside -180 to 180"
        )));
    }
    Ok(())
}

/// The shape of a mask: how many columns and rows an area and a cell size
/// make.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaskShape {
    pub columns: u32,
    pub rows: u32,
    /// The east edge with the longitude unwrapped (above `west` always).
    pub east_unwrapped_deg: f64,
}

/// Checks a mask request and gives its shape. Bad numbers are
/// `invalid-input`; over 4,000,000 cells is `too-large`.
pub fn check_mask_request(
    area: &MaskArea,
    cell_deg: f64,
    options: &ChartOptions,
) -> Result<MaskShape, HostError> {
    check_chart_options(options)?;
    for (v, what) in [
        (area.south_deg, "south"),
        (area.west_deg, "west"),
        (area.north_deg, "north"),
        (area.east_deg, "east"),
        (cell_deg, "cell-deg"),
    ] {
        finite(v, what)?;
    }
    let bad = |m: &str| Err(HostError::InvalidInput(m.into()));
    if area.south_deg.abs() > 90.0 || area.north_deg.abs() > 90.0 {
        return bad("a latitude is outside -90 to 90");
    }
    if area.west_deg.abs() > 180.0 || area.east_deg.abs() > 180.0 {
        return bad("a longitude is outside -180 to 180");
    }
    if area.south_deg >= area.north_deg {
        return bad("south must be below north");
    }
    if cell_deg <= 0.0 {
        return bad("cell-deg must be above 0");
    }
    if area.west_deg == area.east_deg {
        return bad("west equals east: that is not a full circle");
    }
    let east = if area.west_deg < area.east_deg {
        area.east_deg
    } else {
        area.east_deg + 360.0
    };
    let width = east - area.west_deg;
    if width <= 0.0 || (area.west_deg == 180.0 && area.east_deg == -180.0) {
        return bad("the area has no width");
    }
    let columns = (width / cell_deg).ceil();
    let rows = ((area.north_deg - area.south_deg) / cell_deg).ceil();
    if columns * rows > MAX_MASK_CELLS as f64 {
        return Err(HostError::TooLarge);
    }
    Ok(MaskShape {
        columns: columns as u32,
        rows: rows as u32,
        east_unwrapped_deg: east,
    })
}
