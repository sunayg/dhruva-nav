<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# First start, tides, data file error and small fixes: plan

Spec: `../specs/2026-12-30-first-start-and-tides-design.md` and its mock.
Failing test first in every task. Each task is tested in both sizes, and the
new looks in Day, Dusk and Night. Sonnet builds, Opus reviews each task.

**Start after** PR 276 (GPS strip, tide header, clear dialogs) and PR 280
(depth strip) are merged. If names moved, follow the code.

Two pull requests: A is tasks 1 to 4, B is tasks 5 to 8.

## A. Engine, tides and the data file

1. **Engine: tide now.** `Engine::tide_now(id)`: value, rising, direction and
   slack for a current, and the next high or low (slack for a current) within
   26 h. Uses the engine clock. Tests: rising and falling, at a turn, a
   current, a station with no prediction gives its error. Bridge and fake.
2. **Tide sheet** to spec §2, on the pinned header from PR 276. Tests: order,
   the height stays now on another day, units and zone folded but working,
   refresh each minute, error shows no number, MOB in reach while scrolled.
3. **Engine: why the data file is down.** `DataStoreError` gets a cause:
   damaged, in use, other. `can_start_new` stays true only for damaged. Tests
   per cause. Bridge and fake.
4. **Data file strip and question** to spec §3; the depth strip's words and
   "Depths" button; no second message at the bottom; the three lists say "Not
   available". Update `troubleshooting.md`.

## B. First start and small fixes

5. **GPS turn on.** `DeviceGps.start` no longer asks; a new `turnOn` asks,
   or opens the right Android page. The off state becomes a kind, not text.
   Strip button and Settings › GPS state. Tests: never asked, refused, refused
   for good, location off, already allowed, Linux. The strip shows while
   nothing has been asked.
6. **Chart card.** "No charts yet" and "No chart here", from what the engine
   says covers the view's middle. Tests: gives way as in spec §1, comes back
   next start, never covers MOB or a strip in either size or sideways.
7. **Chart objects.** The engine gives each object a short summary: the light
   description from `litdsn01`, the depth range of a depth area. Then the
   sheet to spec §4. Tests with a real light, an unlit buoy, open water, a
   cancelled cell's warning, CM93 areas and plugin fields still in place.
8. **Sheet titles, menu, mark sheet, Undo, empty Marks, tapped spot in view.**
   Every `showDhruvaSheet` caller gets its title in the MOB row. Update
   `first-start.md`.

After each PR: full CI, then the user tries a build on the phone.
