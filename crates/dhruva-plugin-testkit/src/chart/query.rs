// SPDX-License-Identifier: Apache-2.0 OR MIT
//! `check-segments` and `safety-mask` on a [`ChartSet`].

use super::ChartSet;
use super::geom::{DEG_M, Hazard};
use crate::geo::{Arc, M_PER_NM};
use dhruva_plugin_host::testkit::chart_query as cq;
use dhruva_plugin_host::testkit::{HostError, LatLon};

/// Most segments in one `check-segments` call.
pub const MAX_SEGMENTS: usize = 10_000;
/// Most cells in one `safety-mask` call.
pub const MAX_CELLS: u64 = 4_000_000;
/// The least berth kept off base-map land, metres (2 nm).
pub const BASE_MAP_BERTH_MIN_M: f64 = 2.0 * M_PER_NM;
/// The smallest step along a path, metres. See [`ChartSet::check_segment`].
const MIN_STEP_M: f64 = 1.0;
/// Every reach (clearance or berth) is taken as this much larger, metres: the
/// step floor means a path can lie up to half a step from a sample, and a
/// point hazard (a rock) with clearance 0 would otherwise fall between
/// samples. It errs on the safe side, and the mask uses the same number.
const REACH_SLACK_M: f64 = 1.0;

/// The same two numbers as `chart-query`'s `check-options`.
pub type CheckOptions = cq::CheckOptions;

fn invalid(text: impl Into<String>) -> HostError {
    HostError::InvalidInput(text.into())
}

fn check_pos(p: &LatLon, what: &str) -> Result<(), HostError> {
    if !p.lat_deg.is_finite() || !p.lon_deg.is_finite() {
        return Err(invalid(format!("{what}: a position is not a number")));
    }
    if !(-90.0..=90.0).contains(&p.lat_deg) {
        return Err(invalid(format!("{what}: latitude is outside -90 to 90")));
    }
    if !(-180.0..=180.0).contains(&p.lon_deg) {
        return Err(invalid(format!("{what}: longitude is outside -180 to 180")));
    }
    Ok(())
}

fn check_options(o: &cq::CheckOptions) -> Result<(), HostError> {
    for (v, name) in [
        (o.min_depth_m, "min-depth-m"),
        (o.clearance_m, "clearance-m"),
    ] {
        if !v.is_finite() || v < 0.0 {
            return Err(invalid(format!("{name} must be a number, 0 or more")));
        }
    }
    Ok(())
}

/// The sets one call looks at.
struct Classes<'a> {
    land: Hazard<'a>,
    base: Hazard<'a>,
    shallow: Hazard<'a>,
    unknown: Hazard<'a>,
    covered: Hazard<'a>,
}

impl ChartSet {
    fn classes(&self, min_depth_m: f64) -> Classes<'_> {
        let a = &self.arena[..];
        Classes {
            land: Hazard {
                arena: a,
                members: self.land.iter().collect(),
            },
            base: Hazard {
                arena: a,
                members: self.base.iter().collect(),
            },
            shallow: Hazard {
                arena: a,
                members: self
                    .depth
                    .iter()
                    .chain(self.dangers.iter())
                    .filter(|m| m.depth_m < min_depth_m)
                    .collect(),
            },
            unknown: Hazard {
                arena: a,
                members: vec![&self.unknown],
            },
            covered: Hazard {
                arena: a,
                members: vec![&self.covered],
            },
        }
    }

    /// The whole of `check-segments`: up to 10,000 segments, one result each,
    /// in order. Bad numbers are `invalid-input`, too many segments
    /// `too-large`.
    pub fn check_segments(
        &self,
        segments: &[cq::Segment],
        options: cq::CheckOptions,
    ) -> Result<Vec<cq::SegmentResult>, HostError> {
        check_options(&options)?;
        if segments.len() > MAX_SEGMENTS {
            return Err(HostError::TooLarge);
        }
        for (i, s) in segments.iter().enumerate() {
            check_pos(&s.from, &format!("segment {i} from"))?;
            check_pos(&s.to, &format!("segment {i} to"))?;
        }
        let hz = self.classes(options.min_depth_m);
        segments
            .iter()
            .enumerate()
            .map(|(i, s)| self.check_one(&hz, s, &options, i))
            .collect()
    }

    /// One segment, for tests of the fake itself.
    ///
    /// # How a segment is followed, and why it cannot step over land
    ///
    /// The path is the shorter great-circle arc (slerp on the unit sphere).
    /// For each class of trouble (land, base-map land, shallow, uncharted) the
    /// fake has the *exact* distance, in metres, from any point to the nearest
    /// bit of boundary of that class, and 0 inside it. The distance changes by
    /// at most the distance moved (it is 1-Lipschitz, and the flat-map scale
    /// of `geom` only ever shortens it). So from a point whose distance is
    /// `d` with a reach of `r` the path cannot touch the reach before it has
    /// gone `d - r` metres. The step is half of that, at least
    /// 1 m: stretches far from everything cost a few steps, and a feature
    /// *anywhere near* the path is never jumped over, whatever its size (a
    /// rock of one point included), because the distance is taken to the
    /// feature, not read from a grid of samples. Near a reach the samples are
    /// 1 m apart, so none lies more than half a metre from the path; every
    /// reach is therefore taken as 1 m larger than asked (`REACH_SLACK_M`),
    /// which also catches a point-sized rock at clearance 0. When the reach
    /// is entered the point is refined by bisection to a millimetre, so
    /// `first-fail` is at most that metre early.
    pub fn check_segment(
        &self,
        segment: &cq::Segment,
        options: cq::CheckOptions,
    ) -> Result<cq::SegmentResult, HostError> {
        let mut v = self.check_segments(std::slice::from_ref(segment), options)?;
        Ok(v.remove(0))
    }

    fn check_one(
        &self,
        hz: &Classes<'_>,
        s: &cq::Segment,
        o: &cq::CheckOptions,
        index: usize,
    ) -> Result<cq::SegmentResult, HostError> {
        let arc = Arc::new(
            (s.from.lat_deg, s.from.lon_deg),
            (s.to.lat_deg, s.to.lon_deg),
        )
        .map_err(|_| {
            invalid(format!(
                "segment {index}: the ends are exactly opposite, so there is no shorter arc"
            ))
        })?;
        let berth = BASE_MAP_BERTH_MIN_M.max(o.clearance_m);
        let result = |class, hit: Option<(f64, f64)>, base_only| cq::SegmentResult {
            class,
            first_fail: hit.map(|(lat, lon)| LatLon {
                lat_deg: lat,
                lon_deg: lon,
            }),
            base_map_only: base_only,
        };
        // Worst class first. For land there are two sources; the earlier
        // along the path decides, and a vector chart wins a tie.
        let vec_land = first_reach(&arc, &hz.land, o.clearance_m);
        let base_land = first_reach(&arc, &hz.base, berth);
        match (vec_land, base_land) {
            (Some(v), Some(b)) if b.0 < v.0 => {
                return Ok(result(cq::SegmentClass::Land, Some(b.1), true));
            }
            (Some(v), _) => return Ok(result(cq::SegmentClass::Land, Some(v.1), false)),
            (None, Some(b)) => return Ok(result(cq::SegmentClass::Land, Some(b.1), true)),
            (None, None) => {}
        }
        if let Some(h) = first_reach(&arc, &hz.shallow, o.clearance_m) {
            return Ok(result(cq::SegmentClass::Shallow, Some(h.1), false));
        }
        if let Some(h) = first_reach(&arc, &hz.unknown, o.clearance_m) {
            // Uncharted by a vector chart: only the base map is there.
            return Ok(result(cq::SegmentClass::Unknown, Some(h.1), true));
        }
        Ok(result(cq::SegmentClass::Clear, None, false))
    }

    /// The whole of `safety-mask`.
    ///
    /// A cell is judged by the same sets as `check-segments`, from the
    /// *box*: the distance from the whole cell to each class (0 if they
    /// meet; never more than the distance from any point of the cell, see
    /// `geom`).
    ///
    /// - `open`: no vector land, no shallow water or danger within
    ///   `clearance-m`, no base-map land within `max(2 nm, clearance-m)` and no
    ///   uncharted place within `clearance-m`, all strictly farther than the
    ///   reach. So every segment inside would check `clear`.
    /// - `open-uncharted`: the cell touches no chart, and the first three
    ///   (land, shallow, base-map land) are as for `open`. Every segment
    ///   inside would check `unknown`.
    /// - `land`: the whole cell lies in vector land or within `clearance-m` of it.
    /// - `check`: all else, and every cell that sticks out past the south or
    ///   east edge of the area.
    pub fn safety_mask(
        &self,
        area: cq::MaskArea,
        cell_deg: f64,
        options: cq::CheckOptions,
    ) -> Result<cq::SafetyGrid, HostError> {
        check_options(&options)?;
        for (v, what) in [
            (area.south_deg, "south"),
            (area.west_deg, "west"),
            (area.north_deg, "north"),
            (area.east_deg, "east"),
            (cell_deg, "cell-deg"),
        ] {
            if !v.is_finite() {
                return Err(invalid(format!("{what} is not a number")));
            }
        }
        if !(-90.0..=90.0).contains(&area.south_deg) || !(-90.0..=90.0).contains(&area.north_deg) {
            return Err(invalid("a latitude is outside -90 to 90"));
        }
        if !(-180.0..=180.0).contains(&area.west_deg) || !(-180.0..=180.0).contains(&area.east_deg)
        {
            return Err(invalid("a longitude is outside -180 to 180"));
        }
        if area.south_deg >= area.north_deg {
            return Err(invalid("south must be below north"));
        }
        if cell_deg <= 0.0 {
            return Err(invalid("cell-deg must be above 0"));
        }
        if area.west_deg == area.east_deg {
            return Err(invalid("west equals east: that is not a full circle"));
        }
        let east_u = if area.west_deg < area.east_deg {
            area.east_deg
        } else {
            area.east_deg + 360.0
        };
        let width = east_u - area.west_deg;
        if width <= 0.0 {
            return Err(invalid("the area has no width"));
        }
        let height = area.north_deg - area.south_deg;
        let columns = (width / cell_deg).ceil();
        let rows = (height / cell_deg).ceil();
        if columns * rows > MAX_CELLS as f64 {
            return Err(HostError::TooLarge);
        }
        let (columns, rows) = (columns as u32, rows as u32);
        let hz = self.classes(options.min_depth_m);
        let berth = BASE_MAP_BERTH_MIN_M.max(options.clearance_m);
        let cl = options.clearance_m;
        let n = u64::from(columns) * u64::from(rows);
        // All zero is all `check`; the spare bits of the last byte stay 0.
        let mut cells = vec![CHECK; usize::try_from(n.div_ceil(4)).unwrap_or(0)];
        for r in 0..rows {
            for c in 0..columns {
                let north = area.north_deg - f64::from(r) * cell_deg;
                let south = north - cell_deg;
                let west = area.west_deg + f64::from(c) * cell_deg;
                let east = west + cell_deg;
                let sticks_out = south < area.south_deg - 1e-12 || east > east_u + 1e-12;
                let v = if sticks_out {
                    CHECK
                } else {
                    classify(&hz, (south, west, north, east), cl, berth)
                };
                let i = (u64::from(r) * u64::from(columns) + u64::from(c)) as usize;
                cells[i / 4] |= v << ((i % 4) * 2);
            }
        }
        Ok(cq::SafetyGrid {
            area,
            cell_deg,
            columns,
            rows,
            cells,
        })
    }
}

// The cell values of the WIT (`mask-cell`). `check` is 0, so a zeroed byte is
// the cautious value.
const CHECK: u8 = 0;
const LAND: u8 = 1;
const OPEN: u8 = 2;
const OPEN_UNCHARTED: u8 = 3;

fn classify(hz: &Classes<'_>, bx: (f64, f64, f64, f64), cl: f64, berth: f64) -> u8 {
    let (south, west, north, east) = bx;
    let (clat, clon) = ((south + north) / 2.0, (west + east) / 2.0);
    let low = south.abs().min(north.abs());
    let half_diag =
        0.5 * ((east - west) * low.to_radians().cos() * DEG_M).hypot((north - south) * DEG_M);
    // Land: the whole cell is in it, or within the clearance of it.
    let inside = hz.land.contains(clon, clat) && hz.land.edge_box_m(bx) > 0.0;
    let centre_land = hz.land.level_m(clon, clat);
    if inside || (centre_land.is_finite() && centre_land + half_diag <= cl) {
        return LAND;
    }
    let (cl, berth) = (cl + REACH_SLACK_M, berth + REACH_SLACK_M);
    let calm = hz.land.box_level_m(bx) > cl
        && hz.shallow.box_level_m(bx) > cl
        && hz.base.box_level_m(bx) > berth;
    if !calm {
        return CHECK;
    }
    if hz.unknown.box_level_m(bx) > cl {
        return OPEN;
    }
    if hz.covered.box_level_m(bx) > 0.0 {
        return OPEN_UNCHARTED;
    }
    CHECK
}

/// The first point along `arc` (and how far) whose distance to the hazard is
/// at most `reach_m`.
fn first_reach(arc: &Arc, hz: &Hazard<'_>, reach_m: f64) -> Option<(f64, (f64, f64))> {
    let reach_m = reach_m + REACH_SLACK_M;
    let len = arc.len_m();
    let mut d = 0.0_f64;
    let mut clear_at: Option<f64> = None;
    loop {
        let (lat, lon) = arc.at(d);
        let level = hz.level_m(lon, lat);
        if level <= reach_m {
            return Some(refine(arc, hz, reach_m, clear_at, d));
        }
        if !level.is_finite() || d >= len {
            return None;
        }
        clear_at = Some(d);
        d = (d + ((level - reach_m) * 0.5).max(MIN_STEP_M)).min(len);
    }
}

/// Bisects between a point that is clear and the first sample that is not.
fn refine(
    arc: &Arc,
    hz: &Hazard<'_>,
    reach_m: f64,
    clear_at: Option<f64>,
    hit_at: f64,
) -> (f64, (f64, f64)) {
    let (mut lo, mut hi) = (clear_at.unwrap_or(hit_at), hit_at);
    while hi - lo > 1e-3 {
        let mid = (lo + hi) / 2.0;
        let (lat, lon) = arc.at(mid);
        if hz.level_m(lon, lat) <= reach_m {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    (hi, arc.at(hi))
}
