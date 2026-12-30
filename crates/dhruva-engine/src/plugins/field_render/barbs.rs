// SPDX-License-Identifier: GPL-3.0-or-later

//! Wind barbs, WMO style (wind look design §3).
//!
//! - The speed is in knots, rounded to the nearest 5. A half barb is 5 kn,
//!   a full barb 10 kn and a pennant 50 kn. Under 2.5 kn is calm: a ring.
//! - The staff starts at the lattice point and points into the wind: toward
//!   the direction the wind comes from.
//! - The barbs sit on the left of the staff in the northern hemisphere and
//!   on the right in the southern one, looking along the staff from its
//!   outer end toward the station.
//! - Each barb is a symbol ([`super::glyphs`]), drawn whole by the tile that
//!   holds its lattice point, the same size at every zoom.
//! - The lattice is the theme's spacing apart at a whole zoom and fixed on
//!   the world pixels.

use dhruva_s52::drawlist::DrawItem;

use super::glyphs::{self, MarkSizes};
use super::ramps::{self, KN};
use super::{Job, Over, Sink, glyph_points, lat_lon, tile_units, world_step};

pub use super::glyphs::{BarbCounts, barb_counts};

/// The lattice step on the world at zoom `z`, in pixels: about the theme's
/// spacing and a whole number of them round the world.
pub fn step_px(sizes: &MarkSizes, z: u8) -> f64 {
    world_step(sizes.spacing, z)
}

/// The turn of a symbol. 0 would mean "stays upright on the screen", and
/// these turn with the map.
pub(super) fn turn_deg(deg: f32) -> f32 {
    let d = deg.rem_euclid(360.0);
    if d < 0.01 { 360.0 } else { d }
}

/// The barb at a point of the world: `u`, `v` in m/s towards east and north.
/// `None` for no data and for garbage.
pub(super) fn barb_at(job: &Job, u: f32, v: f32, lat: f64) -> Option<(u16, f32)> {
    let kn = u.hypot(v) / KN;
    // Garbage (not a number, or faster than any wind) is no data.
    if !ramps::is_sane(job.q, kn) {
        return None;
    }
    let id = glyphs::barb_id(kn, lat >= 0.0)?;
    // The wind blows toward atan2(u, v); it comes from the other way.
    let from = (u.atan2(v).to_degrees() + 180.0).rem_euclid(360.0);
    // A ring has no direction.
    let rotation = if kn < 2.5 { 0.0 } else { turn_deg(from) };
    Some((id, rotation))
}

/// The barbs of a tile.
pub(super) fn tile(job: &Job, sink: &mut Sink) -> Result<(), Over> {
    let at = glyph_points(job, step_px(&job.sizes, job.tile.z), 0.0);
    if at.is_empty() {
        return Ok(());
    }
    let points: Vec<(f64, f64)> = at
        .iter()
        .map(|&(wx, wy)| lat_lon(wx, wy, job.tile.z))
        .collect();
    let values = job.sample(&points)?;
    for ((&(wx, wy), &(lat, _)), v) in at.iter().zip(&points).zip(values.as_chunks::<2>().0.iter())
    {
        let Some((id, rotation_deg)) = barb_at(job, v[0], v[1], lat) else {
            continue;
        };
        let item = DrawItem::Symbol {
            id,
            at: tile_units(job.tile, wx, wy),
            rotation_deg,
            size: 1.0,
        };
        if !sink.push(item) {
            break;
        }
    }
    Ok(())
}
