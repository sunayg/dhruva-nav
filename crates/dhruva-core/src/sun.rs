// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the sun is, and when the light changes. Pure functions of a place
//! and a UTC time, worked out offline with NOAA's solar formulas (good to
//! about 0.1°). Used for Auto colours only: no alarm or route logic reads it.

use chrono::{DateTime, TimeDelta, Utc};

use crate::{ColourMode, LatLon};

/// The sun's centre at sunrise and sunset: refraction and its radius.
const HORIZON_DEG: f64 = -0.833;
/// The end of civil twilight.
const CIVIL_DEG: f64 = -6.0;
/// The scan step. A crossing and its return within one step are missed: the
/// sun is then only thousandths of a degree past the line.
const STEP: TimeDelta = TimeDelta::minutes(5);
const DAY_LONG: TimeDelta = TimeDelta::hours(24);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SunEvent {
    FirstLight,
    Sunrise,
    Sunset,
    Dark,
}

/// A place the sun can be worked out for.
pub fn valid_place(at: LatLon) -> bool {
    (-90.0..=90.0).contains(&at.lat) && (-180.0..=180.0).contains(&at.lon)
}

/// The height of the sun's centre above the horizon in degrees, without
/// refraction. NaN for an invalid place.
pub fn sun_altitude_deg(at: LatLon, t: DateTime<Utc>) -> f64 {
    if !valid_place(at) {
        return f64::NAN;
    }
    let unix_days = t.timestamp_millis() as f64 / 86_400_000.0;
    // Julian centuries from J2000.
    let c = (unix_days + 2_440_587.5 - 2_451_545.0) / 36_525.0;
    let mean_long = (280.46646 + c * (36_000.769_83 + c * 0.000_303_2)).rem_euclid(360.0);
    let anom = (357.529_11 + c * (35_999.050_29 - 0.000_153_7 * c)).to_radians();
    let ecc = 0.016_708_634 - c * (0.000_042_037 + 0.000_000_126_7 * c);
    let centre = anom.sin() * (1.914_602 - c * (0.004_817 + 0.000_014 * c))
        + (2.0 * anom).sin() * (0.019_993 - 0.000_101 * c)
        + (3.0 * anom).sin() * 0.000_289;
    let node = (125.04 - 1_934.136 * c).to_radians();
    let long = (mean_long + centre - 0.005_69 - 0.004_78 * node.sin()).to_radians();
    let arc = 21.448 - c * (46.815 + c * (0.000_59 - c * 0.001_813));
    let obliq = (23.0 + (26.0 + arc / 60.0) / 60.0 + 0.002_56 * node.cos()).to_radians();
    let decl = (obliq.sin() * long.sin()).asin();
    let y = (obliq / 2.0).tan().powi(2);
    let l0 = mean_long.to_radians();
    let eq_time_min = 4.0
        * (y * (2.0 * l0).sin() - 2.0 * ecc * anom.sin()
            + 4.0 * ecc * y * anom.sin() * (2.0 * l0).cos()
            - 0.5 * y * y * (4.0 * l0).sin()
            - 1.25 * ecc * ecc * (2.0 * anom).sin())
        .to_degrees();
    let utc_min = unix_days.rem_euclid(1.0) * 1_440.0;
    let solar_min = (utc_min + eq_time_min + 4.0 * at.lon).rem_euclid(1_440.0);
    let hour_angle = (solar_min / 4.0 - 180.0).to_radians();
    let lat = at.lat.to_radians();
    (lat.sin() * decl.sin() + lat.cos() * decl.cos() * hour_angle.cos())
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees()
}

/// Day above the horizon, Dusk in civil twilight, else Night (also for an
/// invalid place).
pub fn colour_at(at: LatLon, t: DateTime<Utc>) -> ColourMode {
    let alt = sun_altitude_deg(at, t);
    if alt > HORIZON_DEG {
        ColourMode::Day
    } else if alt >= CIVIL_DEG {
        ColourMode::Dusk
    } else {
        ColourMode::Night
    }
}

/// The changes of light after `t`, in order, up to `t + 24 h`.
fn events(at: LatLon, t: DateTime<Utc>) -> impl Iterator<Item = (DateTime<Utc>, SunEvent)> {
    let end = t.checked_add_signed(DAY_LONG).unwrap_or(t);
    let mut from = t;
    let mut light = colour_at(at, t);
    std::iter::from_fn(move || {
        if !valid_place(at) {
            return None;
        }
        while from < end {
            let mut hi = end.min(from.checked_add_signed(STEP).unwrap_or(end));
            let mut next = colour_at(at, hi);
            if next == light {
                from = hi;
                continue;
            }
            // Halve down to within a millisecond of the change.
            let mut lo = from;
            while hi - lo > TimeDelta::milliseconds(1) {
                let mid = lo + (hi - lo) / 2;
                let c = colour_at(at, mid);
                if c == light {
                    lo = mid;
                } else {
                    hi = mid;
                    next = c;
                }
            }
            let event = match (light, next) {
                (ColourMode::Night, _) => SunEvent::FirstLight,
                (_, ColourMode::Day) => SunEvent::Sunrise,
                (ColourMode::Day, _) => SunEvent::Sunset,
                _ => SunEvent::Dark,
            };
            from = hi;
            light = next;
            return Some((hi, event));
        }
        None
    })
}

/// The next change of light after `t`, within 24 hours. The time is in the
/// new light, less than a millisecond after the change.
pub fn next_event(at: LatLon, t: DateTime<Utc>) -> Option<(DateTime<Utc>, SunEvent)> {
    events(at, t).next()
}

/// Whether `event` ends a colour `picked` by hand: the next sunrise or
/// sunset. A brighter colour than Night also ends when it gets dark, so Day
/// picked in the evening cannot stay on all night; a picked Night ends at
/// first light, so Dusk always comes before Day.
pub fn ends_hand_choice(picked: ColourMode, event: SunEvent) -> bool {
    match event {
        SunEvent::Sunrise | SunEvent::Sunset => true,
        SunEvent::Dark => picked != ColourMode::Night,
        SunEvent::FirstLight => picked == ColourMode::Night,
    }
}

/// When a colour picked by hand at `t` gives way to Auto again: the first
/// event for which [`ends_hand_choice`] holds, else 24 hours later.
pub fn hand_ends(at: LatLon, t: DateTime<Utc>, picked: ColourMode) -> DateTime<Utc> {
    events(at, t)
        .find(|&(_, e)| ends_hand_choice(picked, e))
        .map(|(when, _)| when)
        .unwrap_or_else(|| t.checked_add_signed(DAY_LONG).unwrap_or(t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeDelta, TimeZone};

    fn at(lat: f64, lon: f64) -> LatLon {
        LatLon { lat, lon }
    }
    fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }
    fn first(p: LatLon, from: DateTime<Utc>, want: SunEvent) -> Option<DateTime<Utc>> {
        let mut t = from;
        for _ in 0..16 {
            let (when, ev) = next_event(p, t)?;
            if ev == want {
                return Some(when);
            }
            t = when;
        }
        None
    }

    const LONDON: LatLon = LatLon {
        lat: 51.5074,
        lon: -0.1278,
    };
    const NEW_YORK: LatLon = LatLon {
        lat: 40.7128,
        lon: -74.0060,
    };
    const SYDNEY: LatLon = LatLon {
        lat: -33.8688,
        lon: 151.2093,
    };

    // UTC, to the minute. Checked against PyEphem (the sun's centre 50' below
    // the horizon), which agrees with each to within a minute.
    #[test]
    fn known_sunrise_and_sunset() {
        use SunEvent::{Sunrise, Sunset};
        let cases = [
            (
                LONDON,
                utc(2024, 6, 20, 0, 0),
                Sunrise,
                utc(2024, 6, 20, 3, 43),
            ),
            (
                LONDON,
                utc(2024, 6, 20, 12, 0),
                Sunset,
                utc(2024, 6, 20, 20, 21),
            ),
            (
                LONDON,
                utc(2024, 12, 21, 0, 0),
                Sunrise,
                utc(2024, 12, 21, 8, 4),
            ),
            (
                LONDON,
                utc(2024, 12, 21, 12, 0),
                Sunset,
                utc(2024, 12, 21, 15, 53),
            ),
            (
                NEW_YORK,
                utc(2024, 6, 21, 5, 0),
                Sunrise,
                utc(2024, 6, 21, 9, 25),
            ),
            // Evening events that fall on the next UTC day.
            (
                NEW_YORK,
                utc(2024, 6, 21, 17, 0),
                Sunset,
                utc(2024, 6, 22, 0, 31),
            ),
            (
                NEW_YORK,
                utc(2024, 12, 21, 5, 0),
                Sunrise,
                utc(2024, 12, 21, 12, 17),
            ),
            (
                NEW_YORK,
                utc(2024, 12, 21, 17, 0),
                Sunset,
                utc(2024, 12, 21, 21, 32),
            ),
            (
                SYDNEY,
                utc(2024, 6, 20, 14, 0),
                Sunrise,
                utc(2024, 6, 20, 21, 0),
            ),
            (
                SYDNEY,
                utc(2024, 6, 21, 2, 0),
                Sunset,
                utc(2024, 6, 21, 6, 54),
            ),
            (
                SYDNEY,
                utc(2024, 12, 20, 14, 0),
                Sunrise,
                utc(2024, 12, 20, 18, 41),
            ),
            (
                SYDNEY,
                utc(2024, 12, 21, 2, 0),
                Sunset,
                utc(2024, 12, 21, 9, 5),
            ),
        ];
        for (p, from, ev, want) in cases {
            let got = first(p, from, ev).unwrap();
            assert!(
                (got - want).abs() <= TimeDelta::minutes(2),
                "{p:?} {ev:?}: got {got}, want {want}"
            );
        }
    }

    #[test]
    fn events_sit_on_their_altitude_and_colour() {
        for p in [LONDON, NEW_YORK, SYDNEY, at(0.0, 0.0), at(64.0, -22.0)] {
            let mut t = utc(2026, 3, 1, 0, 0);
            for _ in 0..12 {
                let (when, ev) = next_event(p, t).unwrap();
                assert!(when > t);
                let (alt, colour) = match ev {
                    SunEvent::Sunrise => (-0.833, ColourMode::Day),
                    SunEvent::Sunset => (-0.833, ColourMode::Dusk),
                    SunEvent::FirstLight => (-6.0, ColourMode::Dusk),
                    SunEvent::Dark => (-6.0, ColourMode::Night),
                };
                assert!((sun_altitude_deg(p, when) - alt).abs() < 0.05);
                assert_eq!(colour_at(p, when), colour);
                t = when;
            }
        }
    }

    #[test]
    fn equinox_at_the_equator() {
        let p = at(0.0, 0.0);
        let rise = first(p, utc(2026, 3, 20, 0, 0), SunEvent::Sunrise).unwrap();
        let set = first(p, rise, SunEvent::Sunset).unwrap();
        // 12 h plus about 7 minutes of refraction and sun's radius.
        let day = (set - rise).num_minutes();
        assert!((724..=730).contains(&day), "{day}");
        // Overhead at local noon.
        assert!(sun_altitude_deg(p, utc(2026, 3, 20, 12, 7)) > 89.0);
    }

    #[test]
    fn polar_day_and_night() {
        let p = at(80.0, 0.0);
        assert_eq!(next_event(p, utc(2026, 6, 21, 0, 0)), None);
        assert_eq!(colour_at(p, utc(2026, 6, 21, 0, 0)), ColourMode::Day);
        let p = at(85.0, 0.0);
        assert_eq!(next_event(p, utc(2026, 12, 21, 0, 0)), None);
        assert_eq!(colour_at(p, utc(2026, 12, 21, 12, 0)), ColourMode::Night);
    }

    #[test]
    fn twilight_without_sunrise_and_without_dark() {
        // 70° N at midwinter: noon altitude about -3.4°.
        let p = at(70.0, 0.0);
        let t = utc(2026, 12, 21, 0, 0);
        assert_eq!(
            first(p, t, SunEvent::FirstLight).map(|w| w.date_naive()),
            Some(t.date_naive())
        );
        assert_eq!(next_event(p, t).unwrap().1, SunEvent::FirstLight);
        let (light, _) = next_event(p, t).unwrap();
        assert_eq!(next_event(p, light).unwrap().1, SunEvent::Dark);
        // 63° N at midsummer: sets, but never below -6°.
        let p = at(63.0, 0.0);
        let (set, ev) = next_event(p, utc(2026, 6, 21, 12, 0)).unwrap();
        assert_eq!(ev, SunEvent::Sunset);
        assert_eq!(next_event(p, set).unwrap().1, SunEvent::Sunrise);
    }

    #[test]
    fn the_poles_do_not_break() {
        for lat in [90.0, -90.0] {
            for month in 1..=12 {
                let t = utc(2026, month, 21, 0, 0);
                assert!(sun_altitude_deg(at(lat, 0.0), t).is_finite());
                next_event(at(lat, 0.0), t);
                hand_ends(at(lat, 0.0), t, ColourMode::Night);
            }
        }
    }

    #[test]
    fn the_date_line() {
        let t = utc(2026, 4, 1, 6, 0);
        let a = next_event(at(20.0, 179.99), t).unwrap();
        let b = next_event(at(20.0, -179.99), t).unwrap();
        assert_eq!(a.1, b.1);
        assert!((a.0 - b.0).abs() < TimeDelta::seconds(30));
        let east = sun_altitude_deg(at(20.0, 180.0), t);
        let west = sun_altitude_deg(at(20.0, -180.0), t);
        assert!((east - west).abs() < 1e-9);
    }

    #[test]
    fn a_bad_place_never_panics() {
        let t = utc(2026, 4, 1, 6, 0);
        let bad = [f64::NAN, f64::INFINITY, -f64::INFINITY, 91.0, 1e300, -181.0];
        for v in bad {
            for p in [at(v, 0.0), at(0.0, if v == 91.0 { 181.0 } else { v })] {
                assert!(!valid_place(p), "{p:?}");
                assert!(sun_altitude_deg(p, t).is_nan());
                colour_at(p, t);
                assert_eq!(next_event(p, t), None);
                assert_eq!(hand_ends(p, t, ColourMode::Day), t + TimeDelta::hours(24));
            }
        }
        for t in [DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC] {
            colour_at(LONDON, t);
            next_event(LONDON, t);
            hand_ends(LONDON, t, ColourMode::Day);
        }
    }

    #[test]
    fn a_hand_choice_ends() {
        use ColourMode::{Day, Dusk, Night};
        let p = LONDON;
        let day = utc(2026, 3, 1, 12, 0);
        let sunset = first(p, day, SunEvent::Sunset).unwrap();
        let dark = first(p, day, SunEvent::Dark).unwrap();
        let evening = sunset + TimeDelta::minutes(5);
        let night = dark + TimeDelta::hours(1);
        let first_light = first(p, night, SunEvent::FirstLight).unwrap();
        let sunrise = first(p, night, SunEvent::Sunrise).unwrap();
        let morning = first_light + TimeDelta::minutes(5);
        // By day: at sunset, whatever was picked.
        for m in [Day, Dusk, Night] {
            assert_eq!(hand_ends(p, day, m), sunset, "{m:?}");
        }
        // Evening twilight: brighter ends at dark, Night at first light.
        assert_eq!(hand_ends(p, evening, Day), dark);
        assert_eq!(hand_ends(p, evening, Dusk), dark);
        assert_eq!(hand_ends(p, evening, Night), first_light);
        // At night: brighter at sunrise, Night at first light.
        assert_eq!(hand_ends(p, night, Day), sunrise);
        assert_eq!(hand_ends(p, night, Dusk), sunrise);
        assert_eq!(hand_ends(p, night, Night), first_light);
        // Morning twilight: at sunrise.
        for m in [Day, Dusk, Night] {
            assert_eq!(hand_ends(p, morning, m), sunrise, "{m:?}");
        }
        // No sunrise or sunset: 24 hours.
        let t = utc(2026, 6, 21, 0, 0);
        for m in [Day, Dusk, Night] {
            assert_eq!(hand_ends(at(80.0, 0.0), t, m), t + TimeDelta::hours(24));
        }
    }
}
