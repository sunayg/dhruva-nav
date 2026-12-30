// SPDX-License-Identifier: GPL-3.0-or-later

//! Arrows for current, wind and waves (wind look design §3): outlined
//! symbols of the barbs' family ([`super::glyphs`]).
//!
//! - Current: the arrow points where the water goes (u east, v north). All
//!   are one length: the wash under them shows the speed.
//! - Wind: the arrow points where the air goes; it has no wash, so it is
//!   longer the faster the wind.
//! - Waves: the field is the direction the waves come *from*; the arrow
//!   points the way they travel, the other way, and its length grows with
//!   the period (of the same dataset's wave period field, if it has one).
//!
//! Arrows are centred on a lattice fixed on the world pixels, as the barbs
//! are.

use dhruva_plugin_protocol::FieldQuantity;
use dhruva_s52::drawlist::DrawItem;

use super::barbs::turn_deg;
use super::glyphs::{self, CURRENT_ARROW_PX, MarkSizes};
use super::ramps::{self, KN};
use super::{Job, Over, Sink, glyph_points, lat_lon, tile_units, world_step};

/// The shortest and longest wave arrow (periods of 3 s and 18 s).
const WAVE_MIN_PX: f32 = 14.0;
const WAVE_MAX_PX: f32 = 36.0;
/// Length of a wave arrow when the period is not known.
const WAVE_DEFAULT_PX: f32 = 22.0;
/// The shortest and longest wind arrow (calm and 50 kn).
const WIND_MIN_PX: f32 = 12.0;
const WIND_MAX_PX: f32 = 36.0;
/// Under this a vector has no direction worth drawing.
const CALM_KN: f32 = 0.05;

/// The lattice step on the world at zoom `z`, in pixels.
pub fn step_px(sizes: &MarkSizes, z: u8) -> f64 {
    world_step(sizes.spacing, z)
}

/// The way waves travel, in degrees true, from the direction they come from.
pub fn travel_deg(from_deg: f32) -> f32 {
    (from_deg + 180.0).rem_euclid(360.0)
}

/// The length of a wave arrow for a period in seconds, in logical pixels.
pub fn wave_length_px(period_s: f32) -> f32 {
    // A period that is not a number, or over a minute, is no data.
    if !period_s.is_finite() || !(0.0..=ramps::MAX_PERIOD_S).contains(&period_s) {
        return WAVE_DEFAULT_PX;
    }
    let t = period_s.clamp(3.0, 18.0);
    WAVE_MIN_PX + (t - 3.0) / 15.0 * (WAVE_MAX_PX - WAVE_MIN_PX)
}

/// The arrows of a tile. A wave direction's are as long as the wave period
/// of the same run says.
pub(super) fn tile(job: &Job, sink: &mut Sink) -> Result<(), Over> {
    let q = job.q;
    let vector = q.is_vector();
    let at = glyph_points(job, step_px(&job.sizes, job.tile.z), 0.0);
    if at.is_empty() {
        return Ok(());
    }
    let points: Vec<(f64, f64)> = at
        .iter()
        .map(|&(wx, wy)| lat_lon(wx, wy, job.tile.z))
        .collect();
    let values = job.sample(&points)?;
    let periods = if vector {
        None
    } else {
        Some(job.sample_aux(&points)?)
    };
    let comps = q.components();
    for (i, (&(wx, wy), v)) in at.iter().zip(values.chunks_exact(comps)).enumerate() {
        let (to_deg, len) = if vector {
            let (u, vv) = (v[0], v[1]);
            let kn = u.hypot(vv) / KN;
            // Garbage is no data; so is a calm, which has no direction.
            if !ramps::is_sane(q, kn) || kn < CALM_KN {
                continue;
            }
            let len = if q == FieldQuantity::CurrentMps {
                f32::from(CURRENT_ARROW_PX)
            } else {
                WIND_MIN_PX + (kn / 50.0).min(1.0) * (WIND_MAX_PX - WIND_MIN_PX)
            };
            (u.atan2(vv).to_degrees(), len)
        } else {
            let from = v[0];
            if !ramps::is_sane(q, from) {
                continue;
            }
            let period = periods.as_ref().map_or(f32::NAN, |p| p[i]);
            (travel_deg(from), wave_length_px(period))
        };
        let item = DrawItem::Symbol {
            id: glyphs::arrow_id(len),
            at: tile_units(job.tile, wx, wy),
            rotation_deg: turn_deg(to_deg),
            size: 1.0,
        };
        if !sink.push(item) {
            break;
        }
    }
    Ok(())
}
