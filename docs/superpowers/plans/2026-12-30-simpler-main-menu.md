<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Simpler main menu and Auto colours

Asked for and decided with Sunay, 2026-12-30. A clickable version was made
first. This file is both the design and the plan.

## What changes for a sailor

**Menu.** No action buttons on top. Rows, in this order: Charts (wide window
only, where the map has no chart button), Routes, Tracks, Marks, Anchor (only
where the anchor watch may run: Linux), one per plugin panel, Settings. Then
**Auto | Day | Dusk | Night** at the bottom, with one line under it that says
what shows and until when: `Night until first light, 06:40`.

| Was in the menu | Now |
|---|---|
| Mark here | Hold the boat (right click with a mouse), then Add mark |
| Start / Stop track | Tracks, top button. The red dot stays on the Tracks row |
| New route | Routes, top button; or hold the chart or the boat, then New route |
| Drop anchor | The Anchor row opens the same page. It says `Watch on` while armed. Never greyed: the page itself asks for the Boat GPS |

**Hold the boat.** The hold menu opens with the title `Your boat` and the
boat's position. Add mark and New route use the GPS position of the moment of
the hold, not the finger. It wins over a saved mark under the boat (a tap still
opens the mark). Go to is left out. With an old, lost or no position nothing
snaps: it is a hold on the chart like any other, and on the `?` boat it adds
`GPS is old: a mark goes where you held.`

**Auto.** By the sun where the boat is, worked out offline in the engine:

| Sun's altitude | Colours |
|---|---|
| above -0.833° (sunrise, sunset) | Day |
| down to -6° (civil twilight) | Dusk |
| lower | Night |

- **Place:** the current position, else the last known one (kept across
  restarts, to 0.1°, never a simulated one). Never had one: the colours stay
  as they are and the line says `Auto needs GPS`.
- **A colour picked by hand** holds until the next sunrise or sunset, then
  Auto goes on. Two safe exceptions: a brighter colour picked in the evening
  twilight ends when it gets dark, so Day cannot stay on all night; a picked
  Night ends at first light, so Dusk always comes before Day. Where the sun
  does neither for 24 hours, it ends after 24 hours. This rule is one function
  (`hand_ends`), because Sunay has not confirmed it.
- **Alarm screens:** while an anchor alarm or MOB alarm is up, an automatic
  change may go darker, never brighter. The brighter change comes when the
  alarm screen is closed.
- **Off:** Settings, Display, `Auto colours`. Off, the menu shows three
  buttons and a choice lasts, as before.
- **No fade:** Dusk between Night and Day is the soft step. (A slow fade
  between dark-on-light and light-on-dark passes through unreadable colours.)

**After an update** nothing changes at once: the saved Day, Dusk or Night
counts as a colour picked by hand, so the first automatic change comes at the
next sunrise or sunset. It says once `Colours now follow the sun`. A new
installation starts on Auto.

Colours are not a safety function: no alarm or route logic reads them.

## Rules for every task

Failing test first. Sizes only from `DhruvaSizes`; no white at night; both
sizes, also as Linux; 360x640, 640x360 and 1280x800; 200 % text. Never loosen a
safety test. Never edit generated files. Run only the touched test files while
working. No `git commit --amend`, rebase or force-push.

## Task 1: the sun (`crates/dhruva-core/src/sun.rs`) and `Engine::colours`

Core, pure functions of a place and a UTC time:
- `sun_altitude_deg(at, t)`: NOAA's solar formulas, good to about 0.1°.
- `SunEvent { FirstLight, Sunrise, Sunset, Dark }`,
  `colour_at(at, t) -> ColourMode`,
  `next_event(at, t) -> Option<(DateTime<Utc>, SunEvent)>` within 24 hours,
  by scanning in steps of at most 5 minutes and halving,
  `hand_ends(at, t, picked) -> DateTime<Utc>` as above.

Tests: known sunrise and sunset to 2 minutes at mid latitudes, both
hemispheres, both solstices; polar day, polar night, a place with twilight but
no sunrise, one with no dark; the poles; 179.99° E and 179.99° W agree; lon
180 and -180; evening events that fall on the next UTC day; NaN or out-of-range
place never panics; every `hand_ends` case.

Engine: `colours(ask, now) -> ColoursNow`, no state kept. In: auto on or off;
the hand choice and when it ends; the mode shown; the saved place; alarm up.
Out: mode, the hand choice to keep, next event and time, what the place came
from (now, last, none), whether a brighter change waits, the place to save, and
when to ask again. Time: the engine's clock, put right by the last device
fix's own time when that is more than 5 minutes ahead (a clock never set; a
fix time behind may be a cached location). A hand choice whose
end is more than 25 hours ahead (the clock was put back) has ended. One made
without a place gets its end once there is a place. Through `api.rs`, codegen,
`EngineApi`, the fake.

## Task 2: menu, Anchor row, hold on the boat

`main_menu.dart`, `chart_screen.dart`, `place_menu.dart`, `marks_screen.dart`.
Remove what nothing uses any more (`AnchorButton`, `_ActionButtons`, unused
sizes). Old tests that started a track, route or anchor from the menu go
through the page and keep what they check.

## Task 3: Auto in the app

`app/lib/settings/colours.dart`: a controller that owns the choice, asks the
engine at start (before the first frame), when the app comes back, on a fix
after none, when an alarm screen opens or closes, and when the next event is
due (a timer of at most a minute, as a device may sleep). It decides nothing
itself. Kept in the files next to `colour_mode`; old files still load. The menu
row and its line, Settings › Display, the message once.

## Task 4: guide

`docs/user/`: display, first-start, README, routes-marks-tracks, anchor-watch.
`CHANGELOG` or release notes if there are any.
