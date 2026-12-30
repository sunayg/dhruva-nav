# Plan: chart taps, hold and right click

Design: `../specs/2026-12-30-chart-taps-design.md`. Failing test first in
each task; one commit per task.

1. **Engine.** `ObjectsAt.on_object: bool` (true only when `rank` chose
   `main`, not the fallback), through `ObjectsAtDto`, codegen, the fakes.
   Tests in `tapped.rs`: buoy true; land, depth, sounding, restricted area
   and empty false.
2. **Tap.** `_showObjectsAt` from a tap opens the sheet only with
   `onObject`. Tests: open water with a cell, with fields, with place buttons
   and with outside buttons: no sheet, no ring; a buoy: sheet and ring;
   during an alarm the same.
3. **Hold and right click.** Record the kind of the last pointer down on the
   chart. `onLongPress` acts for touch and stylus only; `onSecondaryTap` for
   the mouse. Both call one `_placeMenuAt(at)`. `_dropMark` is reached only
   from the menu. Tests: mouse hold saves nothing; touch hold saves nothing
   and opens the menu; no menu in any mode; a mode or alarm starting while
   the engine answers opens nothing; a failed read still opens the menu.
4. **The menu.** New `app/lib/map/place_menu.dart`: one list of actions, two
   looks (sheet, menu at the pointer). Sizes from `DhruvaSizes`. Tests: each
   action; plugin rows present, absent and failing; MOB works at first press
   with the pointer menu open; all ways to close; following pauses and goes
   on; near each chart edge it stays inside; 200 % text and 360 x 640; both
   sizes, also as Linux; Day, Dusk, Night (no white).
5. **First time message**, stored with the other settings.
6. **Old tests and docs.** Update tests that tapped open water to reach the
   sheet so that they go through Info, keeping what they check. Update
   user docs and e2e scripts that mention the long press.
