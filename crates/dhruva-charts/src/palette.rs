// SPDX-License-Identifier: GPL-3.0-or-later

//! Base-map colours per colour mode. Night stays dark red/black.

use dhruva_core::ColourMode;

/// Sea colour as RGBA.
pub fn sea(mode: ColourMode) -> [u8; 4] {
    match mode {
        ColourMode::Day => [0xD4, 0xE8, 0xF5, 0xFF],
        ColourMode::Dusk => [0x5A, 0x6E, 0x7A, 0xFF],
        ColourMode::Night => [0x00, 0x00, 0x00, 0xFF],
    }
}

/// Land colour as RGBA.
pub fn land(mode: ColourMode) -> [u8; 4] {
    match mode {
        ColourMode::Day => [0xF2, 0xE9, 0xCF, 0xFF],
        ColourMode::Dusk => [0x6E, 0x66, 0x50, 0xFF],
        ColourMode::Night => [0x1E, 0x0A, 0x00, 0xFF],
    }
}

/// Coastline colour as RGBA.
pub fn coast(mode: ColourMode) -> [u8; 4] {
    match mode {
        ColourMode::Day => [0x1E, 0x28, 0x2E, 0xFF],
        ColourMode::Dusk => [0x0A, 0x0E, 0x10, 0xFF],
        ColourMode::Night => [0x96, 0x00, 0x00, 0xFF],
    }
}
