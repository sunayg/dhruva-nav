// SPDX-License-Identifier: GPL-3.0-or-later

//! The wash of wind, gusts, waves and current (wind look design §3): colour
//! and opacity blended in a straight line between ten steps. The wash is
//! light enough that the chart under it, coast and dangers, stays readable.

use dhruva_core::ColourMode;
use dhruva_plugin_protocol::FieldQuantity;

/// Where the steps are for wind, in knots. Waves and current have the same
/// ten steps at their own values, and the key is laid out by these.
pub const WIND_KN: [f32; 10] = [0.0, 5.0, 10.0, 15.0, 20.0, 25.0, 30.0, 35.0, 40.0, 50.0];
const WAVES_M: [f32; 10] = [0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0];
const CURRENT_KN: [f32; 10] = [0.0, 0.25, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0];

/// Red, green, blue and opacity in percent, at each step. The first two are
/// clear and have the hue of the third, so the blend has no grey edge.
type Table = [[u8; 4]; 10];

const DAY: Table = [
    [30, 135, 100, 0],
    [30, 135, 100, 0],
    [30, 135, 100, 18],
    [10, 130, 95, 29],
    [80, 110, 140, 35],
    [110, 85, 190, 38],
    [130, 60, 225, 40],
    [165, 35, 240, 40],
    [215, 35, 235, 40],
    [250, 50, 210, 40],
];

const DUSK: Table = [
    [40, 125, 100, 0],
    [40, 125, 100, 0],
    [40, 125, 100, 15],
    [40, 140, 110, 20],
    [85, 120, 160, 25],
    [125, 105, 215, 28],
    [165, 95, 225, 30],
    [205, 85, 195, 30],
    [240, 90, 150, 30],
    [255, 140, 150, 30],
];

/// Red only; the steps the design leaves open are half-way.
const NIGHT: Table = [
    [80, 0, 0, 0],
    [80, 0, 0, 0],
    [80, 0, 0, 21],
    [98, 0, 0, 21],
    [115, 0, 0, 21],
    [138, 0, 0, 21],
    [160, 0, 0, 21],
    [183, 0, 0, 21],
    [205, 0, 0, 21],
    [230, 0, 0, 21],
];

/// The wash of one quantity in one colour mode.
#[derive(Debug, Clone, Copy)]
pub struct Wash {
    /// The values of the ten steps, in display units.
    pub at: [f32; 10],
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
    /// Red, green, blue and alpha for a value in display units; `None` where
    /// nothing is drawn (no data, or calm).
    pub fn colour_of(&self, v: f32) -> Option<[u8; 4]> {
        if v.is_nan() || v <= self.at[1] {
            return None;
        }
        let i = self.at.iter().rposition(|a| *a <= v).unwrap_or(0);
        let j = (i + 1).min(9);
        let t = if i == j {
            0.0
        } else {
            (v - self.at[i]) / (self.at[j] - self.at[i])
        };
        let mix = |c: usize| {
            let (a, b) = (f32::from(self.table[i][c]), f32::from(self.table[j][c]));
            a + (b - a) * t
        };
        let alpha = (mix(3) * 2.55).round() as u8;
        (alpha > 0).then(|| {
            [
                mix(0).round() as u8,
                mix(1).round() as u8,
                mix(2).round() as u8,
                alpha,
            ]
        })
    }

    /// The colour of step `i`, clear steps included.
    pub fn step(&self, i: usize) -> [u8; 4] {
        let [r, g, b, a] = self.table[i.min(9)];
        [r, g, b, (f32::from(a) * 2.55).round() as u8]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use FieldQuantity as Q;

    #[test]
    fn values_at_each_step_and_half_way() {
        let day = wash(Q::WindMps, ColourMode::Day).unwrap();
        for calm in [0.0, 4.9, 5.0, f32::NAN] {
            assert_eq!(day.colour_of(calm), None, "{calm}");
        }
        assert_eq!(day.colour_of(10.0), Some([30, 135, 100, 46]));
        assert_eq!(day.colour_of(15.0), Some([10, 130, 95, 74]));
        assert_eq!(day.colour_of(7.5), Some([30, 135, 100, 23]), "no grey edge");
        assert_eq!(day.colour_of(12.5), Some([20, 133, 98, 60]));
        assert_eq!(day.colour_of(45.0), Some([233, 43, 223, 102]));
        assert_eq!(day.colour_of(50.0), Some([250, 50, 210, 102]));
        assert_eq!(day.colour_of(120.0), Some([250, 50, 210, 102]));
        let dusk = wash(Q::GustMps, ColourMode::Dusk).unwrap();
        assert_eq!(dusk.colour_of(20.0), Some([85, 120, 160, 64]));
        let waves = wash(Q::WaveHeightM, ColourMode::Day).unwrap();
        assert_eq!(waves.colour_of(0.5), None);
        assert_eq!(waves.colour_of(1.0), Some([30, 135, 100, 46]));
        assert_eq!(waves.colour_of(8.0), Some([250, 50, 210, 102]));
        let current = wash(Q::CurrentMps, ColourMode::Day).unwrap();
        assert_eq!(current.colour_of(0.25), None);
        assert_eq!(current.colour_of(0.5), Some([30, 135, 100, 46]));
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
