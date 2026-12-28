// SPDX-License-Identifier: GPL-3.0-or-later

//! The colour steps of shaded fields, and the units fields are shown in
//! (weather design §5.2).
//!
//! Nothing here is a new colour: a step is one of the plugin palette's
//! colour ids ([`dhruva_s52::plugin_palette`]), ramp 0 to ramp 9. Day and
//! Dusk use the palette's ramps (viridis-like, which colour-blind people can
//! tell apart); each mode's palette has its own colours. Night uses at most
//! six of them, and the Night palette's ramps are dark red on black with
//! nothing above red 230, so a Night ramp has no white and no hue.
//!
//! Steps are in the units a sailor reads: knots for wind, gusts and
//! current, hPa for pressure, metres for waves, mm/h for rain.

use dhruva_core::ColourMode;
use dhruva_plugin_protocol::FieldQuantity;

/// One knot in m/s.
pub const KN: f32 = 1852.0 / 3600.0;

/// The colour id of ramp 0 in a plugin palette (after the six roles).
const RAMP0: u16 = 6;

/// The quantities that can be shaded.
pub const SHADED: &[FieldQuantity] = &[
    FieldQuantity::WindMps,
    FieldQuantity::GustMps,
    FieldQuantity::PressureMslPa,
    FieldQuantity::WaveHeightM,
    FieldQuantity::RainRateKgM2S,
    FieldQuantity::CurrentMps,
];

/// A step: values from `lo` (in display units) up to the next step's `lo`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    pub lo: f32,
    /// A colour id of the plugin palette.
    pub colour: u16,
}

/// The steps of one quantity in one colour mode.
#[derive(Debug, Clone, PartialEq)]
pub struct Ramp {
    /// Ascending by `lo`.
    pub bands: Vec<Band>,
    /// Under this (display units) nothing is drawn.
    pub floor: Option<f32>,
}

impl Ramp {
    /// The colour id for a value in display units; `None` for no data and
    /// for a value under the floor.
    pub fn colour_of(&self, display: f32) -> Option<u16> {
        if display.is_nan() || self.floor.is_some_and(|f| display < f) {
            return None;
        }
        let at = self
            .bands
            .iter()
            .rposition(|b| b.lo <= display)
            .unwrap_or(0);
        self.bands.get(at).map(|b| b.colour)
    }
}

/// Which ramps of the palette Night uses: six, evenly spread over the
/// palette's dark-to-bright red steps (50 to 230).
const NIGHT_RAMPS: [u16; 6] = [0, 2, 4, 6, 8, 9];

struct Table {
    /// Where each Day and Dusk step starts, display units.
    day: &'static [f32],
    /// Which palette ramp (0 to 9) each Day and Dusk step is.
    day_ramps: &'static [u16],
    /// Night: at most six.
    night: &'static [f32],
    floor: Option<f32>,
}

const SPEED_KN: Table = Table {
    day: &[0.0, 5.0, 10.0, 15.0, 20.0, 25.0, 30.0, 35.0, 40.0, 50.0],
    day_ramps: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
    night: &[0.0, 10.0, 20.0, 30.0, 40.0, 50.0],
    floor: None,
};

const WAVES_M: Table = Table {
    day: &[0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0],
    day_ramps: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
    night: &[0.0, 1.0, 2.0, 3.0, 5.0, 8.0],
    floor: None,
};

const PRESSURE_HPA: Table = Table {
    day: &[0.0, 980.0, 990.0, 1000.0, 1010.0, 1020.0, 1030.0, 1040.0],
    day_ramps: &[0, 1, 2, 3, 4, 5, 6, 7],
    night: &[0.0, 990.0, 1000.0, 1010.0, 1020.0, 1030.0],
    floor: None,
};

/// Nothing under 0.1 mm/h; the steps run through the palette's blue and
/// teal middle.
const RAIN_MM_H: Table = Table {
    day: &[0.1, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0],
    day_ramps: &[1, 2, 3, 4, 5, 6, 7],
    night: &[0.1, 0.5, 2.0, 4.0, 8.0, 16.0],
    floor: Some(0.1),
};

const CURRENT_KN: Table = Table {
    day: &[0.0, 0.25, 0.5, 1.0, 1.5, 2.0, 3.0],
    day_ramps: &[0, 1, 2, 3, 4, 5, 6],
    night: &[0.0, 0.5, 1.0, 1.5, 2.0, 3.0],
    floor: None,
};

/// The steps of `q` in `mode`; `None` for a quantity that has no shading.
pub fn ramp(q: FieldQuantity, mode: ColourMode) -> Option<Ramp> {
    let t = match q {
        FieldQuantity::WindMps | FieldQuantity::GustMps => &SPEED_KN,
        FieldQuantity::PressureMslPa => &PRESSURE_HPA,
        FieldQuantity::WaveHeightM => &WAVES_M,
        FieldQuantity::RainRateKgM2S => &RAIN_MM_H,
        FieldQuantity::CurrentMps => &CURRENT_KN,
        _ => return None,
    };
    let bands = match mode {
        ColourMode::Day | ColourMode::Dusk => t
            .day
            .iter()
            .zip(t.day_ramps)
            .map(|(lo, r)| Band {
                lo: *lo,
                colour: RAMP0 + r,
            })
            .collect(),
        ColourMode::Night => t
            .night
            .iter()
            .zip(NIGHT_RAMPS)
            .map(|(lo, r)| Band {
                lo: *lo,
                colour: RAMP0 + r,
            })
            .collect(),
    };
    Some(Ramp {
        bands,
        floor: t.floor,
    })
}

/// A field's value in the unit people read it in: knots, hPa, mm/h; metres,
/// seconds and degrees stay as they are.
pub fn to_display(q: FieldQuantity, raw: f32) -> f32 {
    match q {
        FieldQuantity::WindMps | FieldQuantity::GustMps | FieldQuantity::CurrentMps => raw / KN,
        FieldQuantity::PressureMslPa => raw / 100.0,
        FieldQuantity::RainRateKgM2S => raw * 3600.0,
        _ => raw,
    }
}

/// Is a value in display units one a field can have? Garbage (a missing
/// value sentinel, infinity, a wild number from a bad file) is not: it is
/// no data, drawn as nothing, and never formatted or indexed from. The
/// bounds are far beyond any sea: speeds to 300 kn, wave periods to 60 s.
pub fn is_sane(q: FieldQuantity, display: f32) -> bool {
    if !display.is_finite() {
        return false;
    }
    let max = match q {
        FieldQuantity::WindMps | FieldQuantity::GustMps | FieldQuantity::CurrentMps => MAX_KN,
        FieldQuantity::PressureMslPa => 2000.0,
        FieldQuantity::WaveHeightM => 100.0,
        FieldQuantity::WavePeriodMeanS | FieldQuantity::WavePeriodPeakS => MAX_PERIOD_S,
        FieldQuantity::WaveDirMeanFromDeg | FieldQuantity::WaveDirPeakFromDeg => 720.0,
        FieldQuantity::RainRateKgM2S => 1000.0,
        _ => f32::MAX,
    };
    display.abs() <= max
}

/// The fastest wind or current drawn, in knots.
pub const MAX_KN: f32 = 300.0;
/// The longest wave period that is data, in seconds.
pub const MAX_PERIOD_S: f32 = 60.0;

/// The text of a value in display units for the `numbers` look; `None`
/// where nothing is to be written (no data, rain under the floor).
pub fn number_text(q: FieldQuantity, display: f32) -> Option<String> {
    if !is_sane(q, display) {
        return None;
    }
    Some(match q {
        FieldQuantity::WindMps
        | FieldQuantity::GustMps
        | FieldQuantity::PressureMslPa
        | FieldQuantity::WavePeriodMeanS
        | FieldQuantity::WavePeriodPeakS
        | FieldQuantity::WaveDirMeanFromDeg
        | FieldQuantity::WaveDirPeakFromDeg => format!("{display:.0}"),
        FieldQuantity::CurrentMps | FieldQuantity::WaveHeightM => format!("{display:.1}"),
        FieldQuantity::RainRateKgM2S => {
            if display < 0.1 {
                return None;
            }
            format!("{display:.1}")
        }
        _ => return None,
    })
}
