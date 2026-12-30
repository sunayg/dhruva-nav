// SPDX-License-Identifier: GPL-3.0-or-later
//! Which colours the screen shows: Auto by the sun where the boat is, or
//! the one picked by hand. A pure decision with no state kept, gathered by
//! [`crate::Engine::colours`]. Colours are not a safety function: no alarm
//! or route logic reads this.

use chrono::{DateTime, TimeDelta, Utc};
use dhruva_core::{
    ColourMode, LatLon, SunEvent, colour_at, ends_hand_choice, hand_ends, next_event, valid_place,
};

use crate::position::{FixSource, PositionFix};

/// A colour picked by hand, and when it gives way to Auto again (`None`
/// until there is a place to work that out from).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandColour {
    pub mode: ColourMode,
    pub ends: Option<DateTime<Utc>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColoursAsk {
    pub auto: bool,
    pub hand: Option<HandColour>,
    /// The colours on screen now.
    pub shown: ColourMode,
    /// The place saved from an earlier answer.
    pub saved_place: Option<LatLon>,
    /// An alarm screen is up: no automatic change may go brighter.
    pub alarm_up: bool,
}

/// Where the sun was worked out for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceFrom {
    Current,
    Last,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColoursNow {
    pub mode: ColourMode,
    /// The hand choice to keep.
    pub hand: Option<HandColour>,
    /// When the colours next change, or the hand choice ends.
    pub next_at: Option<DateTime<Utc>>,
    /// What happens then (`None` for the 24 hour end).
    pub next_event: Option<SunEvent>,
    pub place: PlaceFrom,
    /// A brighter change waits for the alarm screen to close.
    pub waiting: bool,
    /// The place to save, to 0.1°. Never a simulated one.
    pub save_place: Option<LatLon>,
    /// How long until the app should ask again.
    pub check_in: TimeDelta,
}

/// What the engine knows about the boat's position and the time.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sight {
    pub last_fix: Option<PositionFix>,
    /// `last_fix` is too old to be where the boat is now.
    pub old: bool,
    /// The last device fix of this run and when it was received.
    pub device: Option<(PositionFix, DateTime<Utc>)>,
}

/// A GPS date this far ahead of the engine's clock puts it right.
const CLOCK_SLIP: TimeDelta = TimeDelta::minutes(5);
/// A hand choice ends at most 24 hours after it was made: an end further
/// ahead than this means the clock was put back since.
const HAND_FAR_AHEAD: TimeDelta = TimeDelta::hours(25);
/// How far the boat's movement can shift the event a stored end was made for.
const END_NEAR: TimeDelta = TimeDelta::minutes(30);
const ASK_AT_MOST: TimeDelta = TimeDelta::seconds(60);
const ASK_AT_LEAST: TimeDelta = TimeDelta::seconds(1);

/// `now`, put right by the last device fix's own time when that was more than
/// [`CLOCK_SLIP`] ahead of the clock as it was received (a clock that was
/// never set). A fix time behind it says nothing: it may be a cached, hours
/// old location, and the clock is right.
pub(crate) fn corrected(now: DateTime<Utc>, sight: &Sight) -> DateTime<Utc> {
    sight
        .device
        .as_ref()
        .map(|(fix, received_at)| fix.time - *received_at)
        .filter(|slip| *slip > CLOCK_SLIP)
        .and_then(|slip| now.checked_add_signed(slip))
        .unwrap_or(now)
}

fn place_of(ask: &ColoursAsk, sight: &Sight) -> (Option<LatLon>, PlaceFrom) {
    let usable = |p: LatLon| Some(p).filter(|p| valid_place(*p));
    let current = sight.last_fix.as_ref().filter(|_| !sight.old);
    if let Some(p) = current.and_then(|f| usable(f.pos)) {
        return (Some(p), PlaceFrom::Current);
    }
    let last = sight
        .device
        .as_ref()
        .and_then(|(f, _)| usable(f.pos))
        .or_else(|| ask.saved_place.and_then(usable));
    match last {
        Some(p) => (Some(p), PlaceFrom::Last),
        None => (None, PlaceFrom::None),
    }
}

/// The position of the last device fix, to 0.1°.
fn place_to_save(sight: &Sight) -> Option<LatLon> {
    let (fix, _) = sight.device.as_ref()?;
    let tenth = |v: f64| (v * 10.0).round() / 10.0;
    (fix.source == FixSource::Device && valid_place(fix.pos)).then(|| LatLon {
        lat: tenth(fix.pos.lat),
        lon: tenth(fix.pos.lon),
    })
}

/// The event a hand choice's end was made for, looked up again at `place`:
/// the one nearest to `ends`, if any is near.
fn event_at(place: LatLon, ends: DateTime<Utc>, picked: ColourMode) -> Option<SunEvent> {
    let mut from = ends.checked_sub_signed(END_NEAR)?;
    let mut best: Option<(TimeDelta, SunEvent)> = None;
    while let Some((when, event)) = next_event(place, from) {
        if when - ends > END_NEAR {
            break;
        }
        let off = (when - ends).abs();
        if ends_hand_choice(picked, event) && best.is_none_or(|(b, _)| off < b) {
            best = Some((off, event));
        }
        from = when;
    }
    best.map(|(_, event)| event)
}

/// 0 for the darkest.
fn brightness(mode: ColourMode) -> u8 {
    match mode {
        ColourMode::Night => 0,
        ColourMode::Dusk => 1,
        ColourMode::Day => 2,
    }
}

pub(crate) fn decide(ask: &ColoursAsk, sight: &Sight, now: DateTime<Utc>) -> ColoursNow {
    let now = corrected(now, sight);
    let (at, place) = place_of(ask, sight);
    let mut out = ColoursNow {
        mode: ask.shown,
        hand: None,
        next_at: None,
        next_event: None,
        place,
        waiting: false,
        save_place: place_to_save(sight),
        check_in: ASK_AT_MOST,
    };
    if !ask.auto {
        // A choice just lasts; Auto turned on again gives it a new end.
        out.hand = ask.hand.map(|h| HandColour { ends: None, ..h });
        out.mode = ask.hand.map_or(ask.shown, |h| h.mode);
        return out;
    }
    let held = ask.hand.and_then(|h| {
        let ends = h.ends.or_else(|| at.map(|p| hand_ends(p, now, h.mode)));
        let ended = ends.is_some_and(|e| now >= e || e - now > HAND_FAR_AHEAD);
        (!ended).then_some(HandColour { ends, ..h })
    });
    if let Some(h) = held {
        out.mode = h.mode;
        out.hand = held;
        out.next_at = h.ends;
        out.next_event = at.zip(h.ends).and_then(|(p, e)| event_at(p, e, h.mode));
    } else if let Some(p) = at {
        out.mode = colour_at(p, now);
        (out.next_at, out.next_event) = next_event(p, now).unzip();
    }
    if ask.alarm_up && held.is_none() && brightness(out.mode) > brightness(ask.shown) {
        out.mode = ask.shown;
        out.waiting = true;
    }
    if let Some(next) = out.next_at {
        out.check_in = (next - now).clamp(ASK_AT_LEAST, ASK_AT_MOST);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use dhruva_core::{hand_ends, next_event};

    const LONDON: LatLon = LatLon {
        lat: 51.5,
        lon: -0.1,
    };
    const SYDNEY: LatLon = LatLon {
        lat: -33.9,
        lon: 151.2,
    };
    use ColourMode::{Day, Dusk, Night};

    fn noon() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 3, 1, 12, 0, 0).unwrap()
    }
    fn midnight() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 3, 1, 0, 0, 0).unwrap()
    }
    fn ask(shown: ColourMode) -> ColoursAsk {
        ColoursAsk {
            auto: true,
            hand: None,
            shown,
            saved_place: None,
            alarm_up: false,
        }
    }
    fn hand(mode: ColourMode, ends: Option<DateTime<Utc>>) -> Option<HandColour> {
        Some(HandColour { mode, ends })
    }
    fn fix(pos: LatLon, time: DateTime<Utc>, source: FixSource) -> PositionFix {
        PositionFix {
            pos,
            sog_kn: None,
            cog_deg: None,
            accuracy_m: None,
            time,
            source,
        }
    }
    /// A current device fix at `pos`.
    fn here(pos: LatLon, now: DateTime<Utc>) -> Sight {
        let f = fix(pos, now, FixSource::Device);
        Sight {
            last_fix: Some(f.clone()),
            old: false,
            device: Some((f, now)),
        }
    }

    #[test]
    fn auto_follows_the_sun_here() {
        let got = decide(&ask(Night), &here(LONDON, noon()), noon());
        assert_eq!(got.mode, Day);
        assert_eq!(got.place, PlaceFrom::Current);
        let (when, ev) = next_event(LONDON, noon()).unwrap();
        assert_eq!((got.next_at, got.next_event), (Some(when), Some(ev)));
        assert_eq!(got.hand, None);
        assert!(!got.waiting);
        assert_eq!(got.check_in, TimeDelta::seconds(60));
        assert_eq!(
            decide(&ask(Day), &here(LONDON, midnight()), midnight()).mode,
            Night
        );
    }

    #[test]
    fn it_asks_again_when_the_event_is_due() {
        let (when, _) = next_event(LONDON, noon()).unwrap();
        let t = when - TimeDelta::seconds(20);
        let got = decide(&ask(Day), &here(LONDON, t), t);
        assert!((got.check_in - TimeDelta::seconds(20)).abs() < TimeDelta::seconds(1));
        let t = when - TimeDelta::milliseconds(10);
        assert_eq!(
            decide(&ask(Day), &here(LONDON, t), t).check_in,
            TimeDelta::seconds(1)
        );
    }

    #[test]
    fn auto_off_keeps_what_was_picked() {
        let mut a = ask(Night);
        a.auto = false;
        let got = decide(&a, &here(LONDON, noon()), noon());
        assert_eq!((got.mode, got.next_at, got.next_event), (Night, None, None));
        a.hand = hand(Dusk, Some(noon() - TimeDelta::days(9)));
        let got = decide(&a, &here(LONDON, noon()), noon());
        assert_eq!(
            (got.mode, got.hand, got.next_at),
            (Dusk, hand(Dusk, None), None)
        );
    }

    #[test]
    fn no_place_holds_what_is_shown() {
        let got = decide(&ask(Dusk), &Sight::default(), noon());
        assert_eq!((got.mode, got.place), (Dusk, PlaceFrom::None));
        assert_eq!(
            (got.next_at, got.next_event, got.save_place),
            (None, None, None)
        );
        let mut a = ask(Night);
        a.hand = hand(Night, None);
        let got = decide(&a, &Sight::default(), noon());
        assert_eq!((got.mode, got.hand), (Night, hand(Night, None)));
    }

    #[test]
    fn a_bad_saved_place_is_no_place() {
        for (lat, lon) in [
            (f64::NAN, 0.0),
            (0.0, f64::INFINITY),
            (95.0, 0.0),
            (0.0, 200.0),
        ] {
            let mut a = ask(Dusk);
            a.saved_place = Some(LatLon { lat, lon });
            let got = decide(&a, &Sight::default(), noon());
            assert_eq!((got.mode, got.place), (Dusk, PlaceFrom::None));
        }
    }

    #[test]
    fn the_saved_place_then_an_old_fix_of_this_run() {
        let mut a = ask(Day);
        a.saved_place = Some(SYDNEY);
        // Noon UTC is night in Sydney.
        let got = decide(&a, &Sight::default(), noon());
        assert_eq!((got.mode, got.place), (Night, PlaceFrom::Last));
        let mut s = here(LONDON, noon());
        s.old = true;
        let got = decide(&a, &s, noon());
        assert_eq!((got.mode, got.place), (Day, PlaceFrom::Last));
    }

    #[test]
    fn the_place_to_save_is_rounded_and_never_simulated() {
        let at = LatLon {
            lat: 51.4567,
            lon: -0.1499,
        };
        let got = decide(&ask(Day), &here(at, noon()), noon());
        assert_eq!(
            got.save_place,
            Some(LatLon {
                lat: 51.5,
                lon: -0.1
            })
        );
        let sim = Sight {
            last_fix: Some(fix(SYDNEY, noon(), FixSource::Simulator)),
            old: false,
            device: None,
        };
        let got = decide(&ask(Day), &sim, noon());
        assert_eq!((got.mode, got.place), (Night, PlaceFrom::Current));
        assert_eq!(got.save_place, None);
        // With a device fix of this run, that one is saved.
        let both = Sight {
            device: Some((fix(at, noon(), FixSource::Device), noon())),
            ..sim
        };
        let got = decide(&ask(Day), &both, noon());
        assert_eq!(
            got.save_place,
            Some(LatLon {
                lat: 51.5,
                lon: -0.1
            })
        );
    }

    #[test]
    fn a_hand_choice_holds_until_its_end() {
        let ends = hand_ends(LONDON, noon(), Night);
        let mut a = ask(Night);
        a.hand = hand(Night, None);
        let got = decide(&a, &here(LONDON, noon()), noon());
        assert_eq!(got.mode, Night);
        assert_eq!(got.hand, hand(Night, Some(ends)));
        assert_eq!(
            (got.next_at, got.next_event),
            (Some(ends), Some(SunEvent::Sunset))
        );
        // Kept as it was made, then dropped at its end.
        a.hand = got.hand;
        let t = ends - TimeDelta::seconds(1);
        assert_eq!(decide(&a, &here(LONDON, t), t).hand, a.hand);
        let got = decide(&a, &here(LONDON, ends), ends);
        assert_eq!((got.mode, got.hand), (Dusk, None));
        // The boat has moved a little: the line still names the event.
        let moved = LatLon {
            lat: 51.5,
            lon: 0.4,
        };
        let got = decide(&a, &here(moved, noon()), noon());
        assert_eq!(
            (got.next_at, got.next_event),
            (Some(ends), Some(SunEvent::Sunset))
        );
    }

    #[test]
    fn a_hand_choice_far_ahead_has_ended() {
        let mut a = ask(Night);
        a.hand = hand(
            Night,
            Some(noon() + TimeDelta::hours(25) + TimeDelta::seconds(1)),
        );
        let got = decide(&a, &here(LONDON, noon()), noon());
        assert_eq!((got.mode, got.hand), (Day, None));
        a.hand = hand(Night, Some(noon() + TimeDelta::hours(25)));
        assert_eq!(decide(&a, &here(LONDON, noon()), noon()).mode, Night);
    }

    #[test]
    fn the_24_hour_end_has_no_event() {
        let t = Utc.with_ymd_and_hms(2026, 6, 21, 0, 0, 0).unwrap();
        let mut a = ask(Night);
        a.hand = hand(Night, None);
        let got = decide(
            &a,
            &here(
                LatLon {
                    lat: 80.0,
                    lon: 0.0,
                },
                t,
            ),
            t,
        );
        let ends = t + TimeDelta::hours(24);
        assert_eq!((got.next_at, got.next_event), (Some(ends), None));
    }

    #[test]
    fn an_alarm_screen_holds_back_only_a_brighter_automatic_change() {
        let mut a = ask(Night);
        a.alarm_up = true;
        let got = decide(&a, &here(LONDON, noon()), noon());
        assert_eq!((got.mode, got.waiting), (Night, true));
        // Darker goes through.
        let mut a = ask(Day);
        a.alarm_up = true;
        let got = decide(&a, &here(LONDON, midnight()), midnight());
        assert_eq!((got.mode, got.waiting), (Night, false));
        // A colour picked by hand is never held back.
        let mut a = ask(Night);
        a.alarm_up = true;
        a.hand = hand(Day, None);
        let got = decide(&a, &here(LONDON, noon()), noon());
        assert_eq!((got.mode, got.waiting), (Day, false));
        // An ended one is an automatic change.
        a.hand = hand(Day, Some(noon()));
        let got = decide(&a, &here(LONDON, noon()), noon());
        assert_eq!((got.mode, got.waiting), (Night, true));
    }

    #[test]
    fn a_wrong_clock_is_put_right_by_the_gps() {
        // The engine's clock says midnight, the GPS says noon.
        let device = (fix(LONDON, noon(), FixSource::Device), midnight());
        let s = Sight {
            last_fix: Some(device.0.clone()),
            old: false,
            device: Some(device),
        };
        let got = decide(&ask(Night), &s, midnight());
        assert_eq!(got.mode, Day);
        assert_eq!(got.next_at, next_event(LONDON, noon()).map(|e| e.0));
        // A fix far behind the clock is a cached one (Android gives an
        // hours-old location at start): the clock is right.
        let s = Sight {
            device: Some((
                fix(LONDON, noon() - TimeDelta::hours(12), FixSource::Device),
                noon(),
            )),
            ..Sight::default()
        };
        assert_eq!(corrected(noon(), &s), noon());
        // Five minutes or less is left alone.
        let s = Sight {
            device: Some((
                fix(
                    LONDON,
                    midnight() + TimeDelta::minutes(5),
                    FixSource::Device,
                ),
                midnight(),
            )),
            ..Sight::default()
        };
        assert_eq!(corrected(midnight(), &s), midnight());
        // A nonsense GPS date never panics.
        let s = Sight {
            device: Some((
                fix(LONDON, DateTime::<Utc>::MAX_UTC, FixSource::Device),
                midnight(),
            )),
            ..Sight::default()
        };
        decide(&ask(Night), &s, DateTime::<Utc>::MAX_UTC);
    }
}
