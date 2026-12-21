// SPDX-License-Identifier: GPL-3.0-or-later
//! Time zone names from the data files, resolved with the zone database
//! compiled into the binary.

use chrono_tz::Tz;

/// The zone of an IANA name; a leading ':' (as in the TCD files) is
/// stripped. An unknown name is `None`; callers then use UTC.
pub fn resolve_zone(name: &str) -> Option<Tz> {
    name.strip_prefix(':').unwrap_or(name).parse::<Tz>().ok()
}
