// SPDX-License-Identifier: GPL-3.0-or-later

/// Chart colour scheme. Used as a cache key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColourMode {
    Day,
    Dusk,
    Night,
}
