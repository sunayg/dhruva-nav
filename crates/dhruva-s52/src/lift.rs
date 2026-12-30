// SPDX-License-Identifier: GPL-3.0-or-later

//! Brighter marks for Dusk and Night.
//!
//! The official S-52 Dusk and Night colours for buoys, lights, wrecks,
//! dangers and warnings are too close to the water: about 1.2 to 1.7 contrast
//! at Night, 2 to 3 at Dusk. They nearly vanish. This module lifts those
//! colours: marks, lines and text are made brighter. Chart areas are not
//! lifted: at Dusk they keep their S-52 colours, and at Night they have
//! Dhruva's own (`colours.rs`), which are lighter, so the Night gains are
//! set to stand out against those. A colour is multiplied by a gain that
//! depends on its hue family. At Night nothing becomes white. Day is never
//! changed.

use dhruva_core::ColourMode;

/// No lifted channel goes above this.
const MAX_CHANNEL: f32 = 225.0;
/// At Night, if even the smallest channel reaches this, the colour is
/// scaled down (the no-white rule).
const NIGHT_WHITE_MIN: f32 = 120.0;
/// Such a colour is scaled so its largest channel is this.
const NIGHT_WHITE_MAX: f32 = 120.0;

/// Which gain set to use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Pixels of the raster symbol atlas.
    Atlas,
    /// Colours of the colour table.
    Table,
}

#[derive(Clone, Copy)]
enum Family {
    Grey,
    Red,
    Brown,
    Yellow,
    Green,
    Blue,
    Magenta,
}

/// Hue family of a colour, by HSV.
fn family([r, g, b]: [u8; 3]) -> Family {
    let (r, g, b) = (f32::from(r), f32::from(g), f32::from(b));
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    if max <= 0.0 || (max - min) / max < 0.25 {
        return Family::Grey;
    }
    let d = max - min;
    let mut h = if max == r {
        60.0 * ((g - b) / d)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    if h < 0.0 {
        h += 360.0;
    }
    match h {
        h if !(20.0..345.0).contains(&h) => Family::Red,
        h if h < 45.0 => Family::Brown,
        h if h < 70.0 => Family::Yellow,
        h if h < 180.0 => Family::Green,
        h if h < 270.0 => Family::Blue,
        _ => Family::Magenta,
    }
}

/// Gain of a hue family. Order: red, brown, yellow, green, blue, magenta,
/// grey.
fn gain(kind: Kind, mode: ColourMode, f: Family) -> f32 {
    let g = match (kind, mode) {
        (_, ColourMode::Day) => return 1.0,
        (Kind::Atlas, ColourMode::Night) => [4.125, 2.125, 3.25, 2.625, 3.0, 3.625, 4.375],
        (Kind::Atlas, ColourMode::Dusk) => [2.0, 1.4, 1.7, 1.55, 1.5, 1.75, 2.1],
        (Kind::Table, ColourMode::Night) => [4.0, 3.625, 3.5, 4.5, 3.0, 4.0, 3.375],
        (Kind::Table, ColourMode::Dusk) => [2.4, 1.8, 1.8, 2.2, 1.5, 1.9, 1.9],
    };
    g[match f {
        Family::Red => 0,
        Family::Brown => 1,
        Family::Yellow => 2,
        Family::Green => 3,
        Family::Blue => 4,
        Family::Magenta => 5,
        Family::Grey => 6,
    }]
}

/// Lifts one RGB colour for a mode. `factor` multiplies the family's gain
/// (1.0 for most colours). A gain never goes below 1, and the largest
/// channel stays at most 225. Day and black are returned as they are.
pub(crate) fn lift(rgb: [u8; 3], mode: ColourMode, kind: Kind, factor: f32) -> [u8; 3] {
    if mode == ColourMode::Day {
        return rgb;
    }
    let max = f32::from(rgb.into_iter().max().unwrap_or(0));
    if max <= 0.0 {
        return rgb;
    }
    let g = (gain(kind, mode, family(rgb)) * factor)
        .min(MAX_CHANNEL / max)
        .max(1.0);
    let mut out = rgb.map(|c| f32::from(c) * g);
    if mode == ColourMode::Night {
        let min = out.into_iter().fold(f32::MAX, f32::min);
        let top = out.into_iter().fold(0.0, f32::max);
        // Greys are held to 120 even when their smallest channel is a bit
        // lower (a bluish grey), so no grey is bright at night.
        let grey = matches!(family(rgb), Family::Grey) && top > NIGHT_WHITE_MAX;
        if min >= NIGHT_WHITE_MIN || grey {
            out = out.map(|c| c * NIGHT_WHITE_MAX / top);
        }
    }
    out.map(|c| c.round().clamp(0.0, 255.0) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_and_black_are_unchanged() {
        assert_eq!(
            lift([10, 200, 30], ColourMode::Day, Kind::Table, 1.0),
            [10, 200, 30]
        );
        assert_eq!(
            lift([0, 0, 0], ColourMode::Night, Kind::Atlas, 1.0),
            [0, 0, 0]
        );
    }

    #[test]
    fn hue_families() {
        let f = |c| match family(c) {
            Family::Grey => "grey",
            Family::Red => "red",
            Family::Brown => "brown",
            Family::Yellow => "yellow",
            Family::Green => "green",
            Family::Blue => "blue",
            Family::Magenta => "magenta",
        };
        assert_eq!(f([100, 100, 100]), "grey");
        assert_eq!(f([0, 0, 0]), "grey");
        assert_eq!(f([200, 20, 20]), "red");
        assert_eq!(f([200, 20, 60]), "red"); // hue ~347
        assert_eq!(f([200, 100, 20]), "brown"); // hue ~27
        assert_eq!(f([200, 190, 20]), "yellow");
        assert_eq!(f([20, 200, 20]), "green");
        assert_eq!(f([20, 20, 200]), "blue");
        assert_eq!(f([200, 20, 200]), "magenta");
    }

    #[test]
    fn gain_is_limited_so_max_is_225() {
        // Red 100 x 3.3 = 330 -> limited to 225.
        let c = lift([100, 0, 0], ColourMode::Night, Kind::Atlas, 1.0);
        assert_eq!(c, [225, 0, 0]);
    }

    #[test]
    fn gain_never_below_one() {
        // A factor of 0.1 must not darken.
        let c = lift([40, 10, 10], ColourMode::Night, Kind::Table, 0.1);
        assert_eq!(c, [40, 10, 10]);
        // An already bright colour is not darkened by the 225 limit.
        let c = lift([250, 10, 10], ColourMode::Dusk, Kind::Table, 1.0);
        assert_eq!(c, [250, 10, 10]);
    }

    #[test]
    fn night_never_white() {
        for r in (0..=255).step_by(15) {
            for g in (0..=255).step_by(15) {
                for b in (0..=255).step_by(15) {
                    let [a, b2, c] = lift([r, g, b], ColourMode::Night, Kind::Table, 1.2);
                    assert!(a < 180 || b2 < 180 || c < 180, "{r},{g},{b}");
                    let grey_in = r.max(g).max(b) - r.min(g).min(b) < 20;
                    if grey_in {
                        assert!(a.max(b2).max(c) <= 120 || a.min(b2).min(c) < 120);
                    }
                }
            }
        }
        // Grey is capped at 120.
        assert_eq!(
            lift([200, 200, 200], ColourMode::Night, Kind::Atlas, 1.0),
            [120, 120, 120]
        );
    }
}
