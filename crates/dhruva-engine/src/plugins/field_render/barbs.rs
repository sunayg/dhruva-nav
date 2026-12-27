// SPDX-License-Identifier: GPL-3.0-or-later

//! Wind barbs, WMO style (weather design §5.2).
//!
//! - The speed is in knots, rounded to the nearest 5. A half barb is 5 kn,
//!   a full barb 10 kn and a pennant 50 kn. Under 2.5 kn is calm: a small
//!   circle.
//! - The staff starts at the lattice point and points into the wind: toward
//!   the direction the wind comes from.
//! - The barbs sit on the left of the staff in the northern hemisphere and
//!   on the right in the southern one, looking along the staff from its
//!   outer end toward the station.
//! - The lattice is [`BARBS_SPACING_MM`] apart and fixed on the world
//!   pixels, so a barb is the same in every tile it reaches into.

use dhruva_s52::drawlist::{DrawItem, LineKind};

use super::ramps::{self, KN, MAX_KN};
use super::{Job, Over, Sink, lat_lon, lattice, line_px, sane_ppm, tile_units, world_step};

/// How far apart the barbs are, in millimetres.
pub const BARBS_SPACING_MM: f32 = 16.0;

/// Length of the staff.
const STAFF_MM: f32 = 8.0;
/// Length of a full barb; a half barb is half of it.
const BARB_MM: f32 = 3.6;
/// How far a barb leans toward the staff's outer end, as a part of its length.
const LEAN: f32 = 0.35;
/// Distance between barbs along the staff.
const GAP_MM: f32 = 1.3;
/// Width of a pennant along the staff.
const PENNANT_MM: f32 = 1.6;
/// Radius of the circle of a calm.
const CALM_MM: f32 = 1.0;
/// The most a barb reaches from its lattice point.
const REACH_MM: f32 = STAFF_MM + 2.0;
/// The colour id of the `primary` role.
const COLOUR: u16 = 0;

/// What a barb is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarbCounts {
    pub pennants: u32,
    pub full: u32,
    pub half: u32,
}

/// The pennants, full barbs and half barbs of a speed in knots; `None` for
/// calm (under 2.5 kn) and for a speed that is not a number.
pub fn barb_counts(kn: f32) -> Option<BarbCounts> {
    if !kn.is_finite() || kn < 2.5 {
        return None;
    }
    // No more than a wind can be: a wild number cannot make a wild barb.
    let n = (kn.min(MAX_KN) / 5.0).round() as u32 * 5;
    let rest = n % 50;
    Some(BarbCounts {
        pennants: n / 50,
        full: rest / 10,
        half: (rest % 10) / 5,
    })
}

/// The lattice step on the world at zoom `z`, in pixels: about
/// [`BARBS_SPACING_MM`] and a whole number of them round the world.
pub fn step_px(ppm: f32, z: u8) -> f64 {
    world_step((BARBS_SPACING_MM * sane_ppm(ppm)).max(24.0), z)
}

/// The draw items of one barb: `at` is the lattice point (tile units),
/// `from_deg` the direction the wind comes from (true), `north` whether the
/// barbs sit on the left.
pub fn barb_items(at: [f32; 2], kn: f32, from_deg: f32, north: bool, ppm: f32) -> Vec<DrawItem> {
    let ppm = sane_ppm(ppm);
    let width = line_px(ppm);
    let (px, units) = (|mm: f32| mm * ppm, 16.0f32);
    let th = from_deg.to_radians();
    // Screen: x right, y down; a bearing 0 is up.
    let s = [th.sin(), -th.cos()];
    let p = if north { [-s[1], s[0]] } else { [s[1], -s[0]] };
    let at_px = [at[0] / units, at[1] / units];
    let point = |along: f32, side: f32, lean: f32| -> [f32; 2] {
        let a = along + lean;
        [
            (at_px[0] + s[0] * px(a) + p[0] * px(side)) * units,
            (at_px[1] + s[1] * px(a) + p[1] * px(side)) * units,
        ]
    };
    let Some(c) = barb_counts(kn) else {
        // A ring.
        let mut ring: Vec<[f32; 2]> = (0..12)
            .map(|i| {
                let a = i as f32 / 12.0 * std::f32::consts::TAU;
                [
                    at[0] + a.cos() * px(CALM_MM) * units,
                    at[1] + a.sin() * px(CALM_MM) * units,
                ]
            })
            .collect();
        // Closed exactly.
        ring.push(ring[0]);
        return vec![DrawItem::Line {
            colour: COLOUR,
            width_px: width,
            dash: LineKind::Solid,
            points: ring,
        }];
    };
    let mut items = vec![DrawItem::Line {
        colour: COLOUR,
        width_px: width,
        dash: LineKind::Solid,
        points: vec![at, point(STAFF_MM, 0.0, 0.0)],
    }];
    let mut t = STAFF_MM;
    for _ in 0..c.pennants {
        items.push(DrawItem::Triangles {
            colour: COLOUR,
            alpha: 255,
            vertices: vec![
                point(t, 0.0, 0.0),
                point(t - PENNANT_MM, 0.0, 0.0),
                point(t, BARB_MM, BARB_MM * LEAN),
            ],
        });
        t -= PENNANT_MM + GAP_MM;
    }
    for _ in 0..c.full {
        items.push(DrawItem::Line {
            colour: COLOUR,
            width_px: width,
            dash: LineKind::Solid,
            points: vec![point(t, 0.0, 0.0), point(t, BARB_MM, BARB_MM * LEAN)],
        });
        t -= GAP_MM;
    }
    if c.half > 0 {
        // A lone half barb is set in from the end, so it is not taken for
        // the start of a full one.
        if c.pennants == 0 && c.full == 0 {
            t -= GAP_MM;
        }
        items.push(DrawItem::Line {
            colour: COLOUR,
            width_px: width,
            dash: LineKind::Solid,
            points: vec![
                point(t, 0.0, 0.0),
                point(t, BARB_MM / 2.0, BARB_MM / 2.0 * LEAN),
            ],
        });
    }
    items
}

/// The barbs of a tile.
pub(super) fn tile(job: &Job, sink: &mut Sink) -> Result<(), Over> {
    let ppm = sane_ppm(job.ppm);
    let step = step_px(ppm, job.tile.z);
    let margin = f64::from((REACH_MM * ppm).ceil());
    let at = lattice(job.tile, step, margin);
    if at.is_empty() {
        return Ok(());
    }
    let points: Vec<(f64, f64)> = at
        .iter()
        .map(|&(wx, wy)| lat_lon(wx, wy, job.tile.z))
        .collect();
    let values = job.sample(job.ids, &points)?;
    for ((&(wx, wy), &(lat, _)), v) in at.iter().zip(&points).zip(values.as_chunks::<2>().0.iter())
    {
        let (u, vv) = (v[0], v[1]);
        let kn = u.hypot(vv) / KN;
        // Garbage (not a number, or faster than any wind) is no data.
        if !ramps::is_sane(job.q, kn) {
            continue;
        }
        // The wind blows toward atan2(u, v); it comes from the other way.
        let from = (u.atan2(vv).to_degrees() + 180.0).rem_euclid(360.0);
        let items = barb_items(tile_units(job.tile, wx, wy), kn, from, lat >= 0.0, ppm);
        if !sink.extend(items) {
            break;
        }
    }
    Ok(())
}
