<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Simpler emergency screens: plan

**Spec:** `docs/superpowers/specs/2026-12-30-emergency-screens-design.md`.
The clickable version beside it shows the look; the spec wins where they
differ. Read both, and `CLAUDE.md`, before a task.

## Rules for every task

- Failing test first. No safety test is loosened, skipped or deleted. A test
  that checks words or places the spec changes is updated to the new ones and
  still checks the same safety property.
- Sizes only from `DhruvaSizes`, with a Comfortable and a Compact value.
  Colours only from the theme. No white at night.
- Tests run in both sizes, as Android and as Linux, and at 360x640, 640x360
  and 1280x800. Also 200 % text: nothing overflows, and the red button and the
  main button can be reached.
- Never edit generated files by hand.
- While working run only the touched test files (`flutter test -j 1 <files>`),
  `flutter analyze` and `dart format`. The whole suite runs once at the end.
- Do not change the "Stop alarm" button.

## Review focus

1. Undo: after a second press, a clear, a target change or another move; and
   when the engine refuses.
2. The red button works while placing, in every window size, and its hold is
   not lost when the clock ticks.
3. No old number shown as current; "You are at the mark" never with GPS lost
   or poor.
4. Every notice that showed before still shows somewhere.
5. The anchor alarm screen with every state, with missing distances.

## Task 1: engine and bridge

`undo_mob_move` in `mob.rs`, `engine.rs`, `app/rust/src/api.rs`,
`EngineApi`, the fake. Bearing on `Dragging`; last good distance and bearing
on `GpsLost` and `PoorAccuracy`, in the DTO's `distanceM` and `bearingDeg`.
Check first whether `AnchorState` is ever saved or sent to a plugin; if so old
data must still load. Tests: undo to pending, undo to the old position, undo
of nothing, unknown id, saved and restored, a fix may fill it again within 10
minutes and not after; bearing of a drag; last distance after GPS loss, and
none when there never was a fix. Regenerate the bridge.

## Task 2: MOB screen and strip

`mob_screen.dart`, `mob_strip.dart`, `mob_text.dart`, `theme.dart`, and
`app.dart` for the GPS-off reason. The direction words, the 10 m rule and the
reasons are pure functions in `mob_text.dart` with table tests.

## Task 3: placing by hand and the mark on the chart

`chart_screen.dart` (`_PickMode`, `_placePicked`), `mob_watch.dart`
(`undoMove`), `overlays.dart`. Carry over
`pick_bar_clear_of_mob_test.dart`; the `place_mob_here_clear_of_mob_*` cases
become "no question is asked".

## Task 4: anchor alarm screen

`alarm_screen.dart`, and `anchor_watch.dart` for what it needs. `alarmReason`
stays for the notification.

Then: merge the tasks, whole suite, review against the spec, pictures, PR.
