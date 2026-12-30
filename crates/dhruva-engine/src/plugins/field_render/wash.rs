// SPDX-License-Identifier: GPL-3.0-or-later

//! The wash of wind, gusts, waves and current (wind look design §3): one
//! flat colour for each of seven steps, with an edge and no blend. The wash
//! is light enough that the chart under it, coast and dangers, stays
//! readable.

use dhruva_core::ColourMode;
use dhruva_plugin_protocol::FieldQuantity;

/// The steps of the wash: its edges and colours.
pub const STEPS: usize = 7;

/// Where each step of the wind starts, in knots: what a sailor decides at.
/// Waves and current have the same seven colours from their own values.
pub const WIND_KN: [f32; STEPS] = [5.0, 10.0, 15.0, 20.0, 25.0, 34.0, 48.0];
const WAVES_M: [f32; STEPS] = [0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0];
const CURRENT_KN: [f32; STEPS] = [0.25, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0];

/// Red, green, blue and opacity in percent, of each step: sunset colours.
type Table = [[u8; 4]; STEPS];

const DAY: Table = [
    [255, 195, 70, 32],
    [255, 125, 0, 38],
    [250, 55, 60, 40],
    [235, 0, 135, 40],
    [160, 0, 185, 40],
    [75, 0, 225, 40],
    [30, 0, 140, 40],
];

const DUSK: Table = [
    [255, 210, 90, 20],
    [255, 125, 15, 23],
    [230, 45, 40, 25],
    [215, 15, 130, 28],
    [150, 15, 180, 30],
    [100, 20, 255, 30],
    [35, 0, 170, 30],
];

/// Red only.
const NIGHT: Table = [
    [40, 0, 0, 21],
    [75, 0, 0, 21],
    [110, 0, 0, 21],
    [150, 0, 0, 21],
    [185, 0, 0, 21],
    [220, 0, 0, 21],
    [255, 0, 0, 21],
];

/// The wash of one quantity in one colour mode.
#[derive(Debug, Clone, Copy)]
pub struct Wash {
    /// Where each step starts, in display units.
    pub at: [f32; STEPS],
    table: Table,
}

/// The wash of `q`; `None` for a quantity that keeps its colour steps.
pub fn wash(q: FieldQuantity, mode: ColourMode) -> Option<Wash> {
    let at = match q {
        FieldQuantity::WindMps | FieldQuantity::GustMps => WIND_KN,
        FieldQuantity::WaveHeightM => WAVES_M,
        FieldQuantity::CurrentMps => CURRENT_KN,
        _ => return None,
    };
    let table = match mode {
        ColourMode::Day => DAY,
        ColourMode::Dusk => DUSK,
        ColourMode::Night => NIGHT,
    };
    Some(Wash { at, table })
}

impl Wash {
    /// The step a value in display units is in; a value on an edge is in the
    /// step above it. `None` below the first (calm), and for no data.
    pub fn step_of(&self, v: f32) -> Option<usize> {
        self.at.iter().rposition(|a| v >= *a)
    }

    /// Red, green, blue and alpha for a value in display units; `None` where
    /// nothing is drawn (no data, or calm).
    pub fn colour_of(&self, v: f32) -> Option<[u8; 4]> {
        self.step_of(v).map(|i| self.step(i))
    }

    /// The colour of step `i`.
    pub fn step(&self, i: usize) -> [u8; 4] {
        let [r, g, b, a] = self.table[i.min(STEPS - 1)];
        [r, g, b, (f32::from(a) * 2.55).round() as u8]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use FieldQuantity as Q;

    #[test]
    fn one_flat_colour_a_step_with_the_edge_in_the_step_above() {
        let day = wash(Q::WindMps, ColourMode::Day).unwrap();
        for calm in [0.0, 4.99, f32::NAN] {
            assert_eq!(day.colour_of(calm), None, "{calm}");
        }
        for (i, edge) in WIND_KN.into_iter().enumerate() {
            let below = i.checked_sub(1).map(|i| day.step(i));
            assert_eq!(day.colour_of(edge - 0.01), below, "below {edge}");
            assert_eq!(day.colour_of(edge), Some(day.step(i)), "on {edge}");
            assert_eq!(day.colour_of(edge + 0.01), Some(day.step(i)), "over {edge}");
        }
        assert_eq!(day.colour_of(5.0), Some([255, 195, 70, 82]));
        assert_eq!(day.colour_of(9.9), Some([255, 195, 70, 82]), "no blend");
        assert_eq!(day.colour_of(34.0), Some([75, 0, 225, 102]));
        assert_eq!(day.colour_of(120.0), Some([30, 0, 140, 102]));
        let dusk = wash(Q::GustMps, ColourMode::Dusk).unwrap();
        assert_eq!(dusk.colour_of(20.0), Some([215, 15, 130, 71]));
        let night = wash(Q::WindMps, ColourMode::Night).unwrap();
        assert_eq!(night.colour_of(25.0), Some([185, 0, 0, 54]));
        let waves = wash(Q::WaveHeightM, ColourMode::Day).unwrap();
        assert_eq!(waves.colour_of(0.49), None);
        assert_eq!(waves.colour_of(0.5), Some(day.step(0)));
        assert_eq!(waves.colour_of(6.0), Some(day.step(6)));
        let current = wash(Q::CurrentMps, ColourMode::Day).unwrap();
        assert_eq!(current.colour_of(0.24), None);
        assert_eq!(current.colour_of(4.0), Some(day.step(6)));
        assert!(wash(Q::PressureMslPa, ColourMode::Day).is_none());
        assert!(wash(Q::RainRateKgM2S, ColourMode::Day).is_none());
    }

    #[test]
    fn opacity_is_capped_and_night_is_red() {
        for q in [Q::WindMps, Q::WaveHeightM, Q::CurrentMps] {
            for k in 0..600 {
                let v = k as f32 / 10.0;
                for (mode, cap) in [
                    (ColourMode::Day, 102),
                    (ColourMode::Dusk, 77),
                    (ColourMode::Night, 54),
                ] {
                    let Some(c) = wash(q, mode).unwrap().colour_of(v) else {
                        continue;
                    };
                    assert!(c[3] <= cap, "{q:?} {v} {mode:?}: {c:?}");
                    if mode == ColourMode::Night {
                        assert_eq!((c[1], c[2]), (0, 0));
                    }
                }
            }
        }
    }
}
