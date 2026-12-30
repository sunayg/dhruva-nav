// SPDX-License-Identifier: GPL-3.0-or-later

//! The mariner's S-52 display settings.

use crate::DisplayCategory;
use serde::{Deserialize, Serialize};

/// Display settings shared by every device: the depth contours, the
/// display category and which text shows.
///
/// A stored value missing a field (saved before the field existed) keeps
/// its other fields; the missing one takes its default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct S52Settings {
    /// Shallow contour depth in metres.
    pub shallow_m: f64,
    /// Safety contour depth in metres.
    pub safety_m: f64,
    /// Deep contour depth in metres.
    pub deep_m: f64,
    /// Most detailed category drawn.
    pub category: DisplayCategory,
    /// Whether text instructions are drawn at all.
    pub text: bool,
    /// Whether the names of aids to navigation other than lights (buoys,
    /// beacons, light floats and vessels) are drawn. Off by default, as in
    /// OpenCPN (ruling R32).
    pub show_names: bool,
    /// Whether light descriptions (`Fl G 4s`) are drawn. Off by default,
    /// as in OpenCPN (ruling R32).
    pub show_light_descriptions: bool,
    /// Whether depth numbers are drawn below the detail All; at All they
    /// always are.
    pub show_soundings: bool,
}

impl Default for S52Settings {
    fn default() -> Self {
        S52Settings {
            shallow_m: 2.0,
            safety_m: 3.0,
            deep_m: 6.0,
            category: DisplayCategory::Standard,
            text: true,
            show_names: false,
            show_light_descriptions: false,
            show_soundings: false,
        }
    }
}

impl S52Settings {
    /// Checks `0 <= shallow <= safety <= deep <= 1000` (NaN fails).
    pub fn validate(&self) -> Result<(), String> {
        let ordered = 0.0 <= self.shallow_m
            && self.shallow_m <= self.safety_m
            && self.safety_m <= self.deep_m
            && self.deep_m <= 1000.0;
        if ordered {
            Ok(())
        } else {
            Err(format!(
                "contour depths must satisfy 0 <= shallow <= safety <= deep <= 1000 m, got {} / {} / {}",
                self.shallow_m, self.safety_m, self.deep_m
            ))
        }
    }
}
