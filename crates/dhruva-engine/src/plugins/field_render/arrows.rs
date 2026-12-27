// SPDX-License-Identifier: GPL-3.0-or-later

//! Arrows for current, wind and waves (weather design §5.2).
//!
//! - Current and wind: the arrow points where the water or the air goes
//!   (u east, v north), coloured by speed from the ramps of the colour
//!   mode.
//! - Waves: the field is the direction the waves come *from*; the arrow
//!   points the way they travel, the other way, and its length grows with
//!   the period (of the same dataset's wave period field, if it has one).
//!
//! Arrows are centred on a lattice [`ARROWS_SPACING_MM`] apart, fixed on
//! the world pixels (see [`super::barbs`] for how tiles join).

use dhruva_core::ColourMode;
use dhruva_s52::drawlist::{DrawItem, LineKind};

use super::ramps::{self, KN};
use super::{Job, Over, Sink, lat_lon, lattice, line_px, sane_ppm, tile_units, world_step};

/// How far apart the arrows are, in millimetres.
pub const ARROWS_SPACING_MM: f32 = 16.0;
/// Length of a wind or current arrow.
const ARROW_MM: f32 = 9.0;
/// The shortest and longest wave arrow (periods of 3 s and 18 s).
const WAVE_MIN_MM: f32 = 4.0;
const WAVE_MAX_MM: f32 = 12.0;
/// Length of a wave arrow when the period is not known.
const WAVE_DEFAULT_MM: f32 = 7.0;
/// Under this a vector has no direction worth drawing.
const CALM_KN: f32 = 0.05;
/// Half of the longest arrow, with its head: how far one reaches.
const REACH_MM: f32 = WAVE_MAX_MM / 2.0 + 2.0;
/// The colour id of the `secondary` role: wave arrows.
const WAVE_COLOUR: u16 = 1;

/// The lattice step on the world at zoom `z`, in pixels: about
/// [`ARROWS_SPACING_MM`] and a whole number of them round the world.
pub fn step_px(ppm: f32, z: u8) -> f64 {
    world_step((ARROWS_SPACING_MM * sane_ppm(ppm)).max(24.0), z)
}

/// The way waves travel on the screen (x right, y down, a unit vector),
/// from the direction they come from, in degrees true.
pub fn travel_vector(from_deg: f32) -> (f32, f32) {
    let to = (from_deg + 180.0).to_radians();
    (to.sin(), -to.cos())
}

/// The length of a wave arrow for a period in seconds, in millimetres.
pub fn wave_length_mm(period_s: f32) -> f32 {
    // A period that is not a number, or over a minute, is no data.
    if !period_s.is_finite() || !(0.0..=ramps::MAX_PERIOD_S).contains(&period_s) {
        return WAVE_DEFAULT_MM;
    }
    let t = period_s.clamp(3.0, 18.0);
    WAVE_MIN_MM + (t - 3.0) / 15.0 * (WAVE_MAX_MM - WAVE_MIN_MM)
}

/// The draw items of one arrow centred on `at` (tile units), pointing along
/// the unit vector `dir` (screen: x right, y down), `len_mm` long.
pub fn arrow_items(
    at: [f32; 2],
    dir: (f32, f32),
    len_mm: f32,
    colour: u16,
    ppm: f32,
) -> Vec<DrawItem> {
    let ppm = sane_ppm(ppm);
    let width = line_px(ppm);
    let units = 16.0f32;
    let half = len_mm * ppm / 2.0 * units;
    let head = (len_mm * 0.4).min(2.5) * ppm * units;
    let (dx, dy) = dir;
    let (nx, ny) = (-dy, dx);
    let tail = [at[0] - dx * half, at[1] - dy * half];
    let tip = [at[0] + dx * half, at[1] + dy * half];
    let wing = |side: f32| {
        [
            tip[0] - dx * head + nx * head * 0.5 * side,
            tip[1] - dy * head + ny * head * 0.5 * side,
        ]
    };
    vec![
        DrawItem::Line {
            colour,
            width_px: width,
            dash: LineKind::Solid,
            points: vec![tail, tip],
        },
        DrawItem::Line {
            colour,
            width_px: width,
            dash: LineKind::Solid,
            points: vec![wing(1.0), tip, wing(-1.0)],
        },
    ]
}

/// The arrows of a tile. `aux` is the wave period field of a wave
/// direction.
pub(super) fn tile(
    job: &Job,
    aux: Option<&str>,
    mode: ColourMode,
    sink: &mut Sink,
) -> Result<(), Over> {
    let ppm = sane_ppm(job.ppm);
    let q = job.q;
    let vector = q.is_vector();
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
    let periods = match aux {
        Some(id) if !vector => Some(job.sample(&[id.to_string()], &points)?),
        _ => None,
    };
    let ramp = if vector { ramps::ramp(q, mode) } else { None };
    let comps = q.components();
    for (i, (&(wx, wy), v)) in at.iter().zip(values.chunks_exact(comps)).enumerate() {
        let here = tile_units(job.tile, wx, wy);
        let items = if vector {
            let (u, vv) = (v[0], v[1]);
            let speed = u.hypot(vv);
            let kn = speed / KN;
            // Garbage is no data; so is a calm, which has no direction.
            if !ramps::is_sane(q, kn) || kn < CALM_KN {
                continue;
            }
            let Some(colour) = ramp.as_ref().and_then(|r| r.colour_of(kn)) else {
                continue;
            };
            // To the east and the north: the screen's y is down.
            arrow_items(here, (u / speed, -vv / speed), ARROW_MM, colour, ppm)
        } else {
            let from = v[0];
            if !ramps::is_sane(q, from) {
                continue;
            }
            let period = periods.as_ref().map_or(f32::NAN, |p| p[i]);
            arrow_items(
                here,
                travel_vector(from),
                wave_length_mm(period),
                WAVE_COLOUR,
                ppm,
            )
        };
        if !sink.extend(items) {
            break;
        }
    }
    Ok(())
}
