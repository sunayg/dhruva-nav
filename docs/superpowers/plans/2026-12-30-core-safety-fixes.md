# Core app safety fixes

From the blind review of the core app (2026-12-29). Each finding was checked
in the code first.

## 1. An old position looks live

Cause: the engine knows when the last fix came (`last_fix_at`) but never
says that it is old. The chart screen keeps drawing `_fix`, `_shown` and
`_follow` for ever. A GPS that goes quiet without an error (no sky view)
does not even show the GPS-off strip.

Engine:
- `POSITION_OLD_AFTER` = 15 s (three times the slowest GPS rate, 5 s).
- Event `PositionOld`: sent once, by its own tick stage, when the displayed
  fix (`last_fix`) has had no successor for that long. Also sent when
  stopping the simulator clears the simulated fix. The next `Fix` ends it.
- `position_is_old()`: the same answer for a screen that starts late.
- `tide_prediction` gives no distance or bearing from an old position.
- `arm_anchor(None)` with an old position is refused with `NoFix`: the
  anchor would go down where the boat was. An anchor spot given by hand
  (re-arm at the same spot) still arms. No alarm rule changes.

App. "Old" = the engine says so, or the device GPS is off and the simulator
is not running (the same test as `markHereBlockedReason`):
- SOG, COG, DTW, BTW, XTE show dashes. The position stays, because the last
  known place matters, but muted and labelled `LAST POS 14:32`.
- The boat is a hollow ring with a "?", no heading.
- Centre button: tooltip "Following boat (no GPS)" / "Centre on last
  position" with a GPS-off icon.
- No range and bearing from the boat at the pointer.
- The position panel says "Last position, 14:32".
- "Mark here" is blocked.
- Quiet GPS with no other reason: the GPS strip says
  `NO GPS POSITION — last one at 14:32`, over pages too.
- All of it comes back with the next fix.

## 2. "Stop alarm" ends the watch without saying so

It is meant to (the screen then offers to re-arm). The button gets a second
line, "and turn the anchor watch off", while a stop would do that. A retry
that only silences the sound keeps the plain label. The button never gets
smaller than now (56 / 96 px); it may grow with big text.

Making the button only silence would change a safety rule: asked Sunay.

## 3. Man overboard button

- Dialogs: the app draws MOB over a dialog, at the place it had, and the
  dialog is centred with no regard for it. Dialogs now keep to the largest
  part of the screen free of `coveredMobRect`. MOB does not move.
- Tide sheet on a phone: the header (title, MOB, close) is the first row of
  the scrolling list. It becomes a pinned header; the sheet still drags by it.

## Tests

Failing test first, for each. Both sizes, narrow and short screens, and
Android and Linux where the size tests already do that; night colours for
what is drawn new.
