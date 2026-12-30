# Simpler Routes and Tracks Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Undo while drawing, a chosen route on the chart, the route's name with Stop and Skip while following, and a recording sign on the chart.

**Architecture:** Two small engine calls (go to a point of the followed route; the last points of the recording) cross the bridge; everything else is Flutter. The chart screen holds one "shown route"; the follow line is its own widget placed by the instrument strip.

**Tech Stack:** Rust engine, flutter_rust_bridge 2.13.0, Flutter 3.50.3.

**Spec:** `docs/superpowers/specs/2026-12-30-simpler-routes-tracks-design.md`; look: `docs/superpowers/specs/2026-12-30-simpler-routes-tracks-mocks.html`.

## Global Constraints

- Read `CLAUDE.md`. SPDX header on every file. Failing test first.
- Sizes only from `DhruvaSizes.of(context)`; add a field with both values if one is missing. Tap targets ≥ 40 px, ≥ 48 px in Comfortable.
- Test in `UiSize.compact` and `UiSize.comfortable`, also as Linux. No white at night: filled buttons through `MainButton`.
- Button labels one or two words, exactly as in the spec.
- Keep to the files named.
- `flutter test -j 1`; run only the test files a task touches. Existing tests change only where the spec changes the behaviour.
- Plugin code, `lib/plugins/`, is not touched.

## Review Focus

1. Skip pressed as the boat arrives: the engine refuses, and the point is never skipped twice.
2. Stop, delete or arrival while the shown route, the follow line or a question is open: nothing stale stays, nothing throws.
3. Undo after editing a saved route: never shorter than the saved one unless points were deleted.
4. Follow line with no GPS, after a restart, and with several safety strips on a 360 × 640 phone: Stop reachable, SOG and COG whole.
5. A man overboard while recording or following: the MOB's own track shows as recording; the follow line goes and comes back.

---

### Task 1: Engine calls

**Files:** Modify `crates/dhruva-engine/src/follow.rs`, `engine.rs`, `store.rs`, `app/rust/src/api.rs`, `app/lib/engine/engine_api.dart`, `app/packages/dhruva_fakes/lib/fake_engine_api.dart`; regenerate the bridge. Tests in the crates' own test modules/files next to the present follow and track tests.

**Interfaces, produces:**
- `RouteFollower::next_index(&self) -> usize`; `RouteFollower::go_to(&mut self, next: usize)`: `leg_start` becomes the point before `next`, or `None` for 0; `finished` false. Caller checks the range.
- `Engine::go_to_route_point(&self, route: Uuid, from: usize, to: usize) -> Result<()>`: `InvalidInput` when nothing or another route is followed ("This route is not being followed"), when the next point is no longer `from` ("The next point has changed"), when `to` is out of range, or during a MOB ("Clear the MOB first"). On success: saved in the safety file at once, status worked out from the last fix if it is usable and still counts as current (by the same rule the engine uses elsewhere; else the status is cleared), one `Follow` event. If that status is `finished`, exactly what an arrival from a fix does: share one function with the fix path.
- `Engine::active_route_next(&self) -> Option<usize>`: next point of the followed route, with or without a fix.
- `Engine::recording_path(&self, max: usize) -> Result<Vec<LatLon>>`: the newest `max` points of the recording track, oldest first; empty when none records. Reads on `aux`, queued points flushed first, SQL limited (never the whole track).
- Dart `EngineApi`: `Future<void> goToRoutePoint(String routeId, int from, int to)`, `int? activeRouteNext()` (sync), `Future<List<LatLonDto>> recordingPath(int max)`.
- Fake: `int activeNext` (0 on activate), `goToCalls` list of `(String, int, int)`, `BridgeError? failGoTo`, `List<LatLonDto> recordingPoints`; `goToRoutePoint` emits a `follow` event and changes `activeNext`.

- [ ] Failing Rust tests: `go_to_starts_the_leg_at_the_point_before`, `go_to_first_point_starts_from_the_boat`, `skip_is_saved_and_survives_a_restart`, `skip_with_a_stale_from_is_refused`, `skip_of_another_route_is_refused`, `skip_during_mob_is_refused`, `skip_with_no_fix_keeps_following_without_a_status`, `skip_to_a_last_point_already_reached_finishes_like_an_arrival`, `recording_path_is_the_newest_points_in_order`, `recording_path_is_empty_when_nothing_records`, `recording_path_includes_queued_points`.
- [ ] Implement; `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, tests of `dhruva-engine` for these and all `follow`/`track`/`mob` tests.
- [ ] Bridge, API, fake; `flutter_rust_bridge_codegen generate` in `app/`; `flutter analyze`. Commit.

### Task 2: Drawing

**Files:** Modify `app/lib/routes/route_edit_mode.dart`, `app/lib/map/chart_screen.dart`, `app/lib/widgets/dhruva_page.dart`. Test `app/test/routes_test.dart`, `app/test/route_edit_phone_test.dart`.

**Interfaces, produces:** `RouteEdit`: `bool get canUndo`, `void undo()`, `int? selected`, `void select(int? i)`, `bool get isNew`, `double lengthNm(EngineApi)`; `beginMove()` marks one drag as one change; `removeLast` goes. `confirmDelete` gains `cancelLabel` (default "Cancel").

- [ ] Failing tests: undo of add, of a whole drag, of delete; undo on an opened saved route returns to it and stops; undo off at the start; narrow bar has `undoPointButton` labelled "Undo"; total shown in both layouts; tapping a point selects and opens no sheet; Delete removes it and Undo brings it back; chart tap with a selection adds no point; Back clears the selection first; Cancel with nothing changed asks nothing; the question has Keep and Discard with the spec's titles; the bar fits in every case of `route_edit_phone_test`.
- [ ] Implement per spec. Replace the tests of the old sheet and of "no Undo on narrow". Commit.

### Task 3: The shown route (closes #272)

**Files:** Modify `app/lib/map/overlays.dart` (`ShownRouteLayer`), `app/lib/map/chart_screen.dart`, `app/lib/routes/routes_screen.dart`; create `app/lib/routes/shown_route_bar.dart`. Test `app/test/routes_test.dart`.

**Interfaces, produces:** `ShownRouteLayer({required RouteDto route})` drawn dashed like `RouteEditLayer`; `ShownRouteBar({required RouteDto route, required double lengthNm, required VoidCallback onClose, required VoidCallback onFollow})`, keys `shownRouteBar`, `shownRouteClose`, `shownRouteFollow`; `RoutesScreen.onShow(RouteDto?)` (null: nothing shown) and `initialOpenId`.

- [ ] Failing tests: wide: opening a row draws it, another row replaces it, closing the row, leaving the page or New route removes it; narrow: Show closes the page, draws, fits, shows the bar; Close removes both; Follow starts following and removes both; Done shows the saved route in both layouts, not when it is the followed one; deleting the shown route removes it; the followed route is drawn once; the bar steps aside for an area or place pick and a plugin sheet; window crossing the cut-off throws nothing; two quick taps draw the later route.
- [ ] Implement per spec. Commit "Routes: draw the route opened in the list (Closes #272)".

### Task 4: Following

**Files:** Create `app/lib/routes/follow_line.dart`; modify `app/lib/widgets/instrument_strip.dart`, `app/lib/map/chart_screen.dart`, `app/lib/routes/routes_screen.dart`, `app/lib/widgets/quiet_row.dart` (an action can be off: `onPressed` null; a first action can be outlined: `mainFirst`, default true; `detailLead`, bold text before the detail). Test `app/test/instrument_strip_test.dart`, `app/test/routes_test.dart`, `app/test/strips_small_window_test.dart`.

**Interfaces, produces:** `FollowLine({required String name, required int? next, required int count, required VoidCallback onOpen, required VoidCallback onStop})`, keys `followLine`, `followLineOpen`, `followStop`; `InstrumentStrip.followLine: Widget?`; `Future<bool> confirmStopFollowing(BuildContext, String name)`.

- [ ] Failing tests: the line shows name, "To point 2 of 5" and Stop, with a fix, with none, after a restart, and with the strip folded; gone on stop, arrival, delete and MOB, back after the MOB; Stop asks, Keep keeps, Stop stops, from the line and the page; a refused stop keeps the line; tapping the name opens Routes at that route in both layouts; Skip calls `goToRoutePoint(id, 1, 2)`, says "Now to point 3", Undo calls `(id, 2, 1)`; a refused Skip or Undo says why; Skip off at the last point; legs: done grey, current bold; on 360 × 640 with three strips SOG and COG are whole and Stop is hit-testable by scrolling at most; short screens put the line after the numbers; targets ≥ tap floor; no white at night.
- [ ] Implement. The floor measured for `_SafetyLayout` covers the line and the SOG/COG row when the line is first. Commit.

### Task 5: Recording

**Files:** Create `app/lib/tracks/recording_chip.dart`, `app/lib/tracks/live_track.dart`; modify `app/lib/map/chart_screen.dart`, `app/lib/map/main_menu.dart`, `app/lib/tracks/tracks_screen.dart`. Test `app/test/recording_test.dart` (new), `app/test/tracks_screen_test.dart`, `app/test/main_menu_test.dart`.

**Interfaces, produces:** `LiveTrack extends ChangeNotifier` (`List<LatLonDto> points`, `Future<void> sync(String? recordingId)` reads `recordingPath(2000)` on a new id, `void onFix(PositionFixDto)` appends when ≥ 10 m from the last, drops the oldest past 2000); `RecordingChip({required VoidCallback onTap})`, key `recordingChip`.

- [ ] Failing tests: chip and line while recording, gone on stop, delete and failed start; there after a restart and for the MOB's own track; a stopped-then-started track starts a new line; a late read of the old track is dropped; the chip sits above job chips, under strips, and not under the map buttons at 360 × 640; hidden while a point is being placed for the MOB, never while drawing a route; tap opens Tracks; the shown track and the live one are not drawn twice; labels "Start track", "Stop track"; Start is filled by day, outlined at night.
- [ ] Implement. Commit.

### Task 6: Whole branch

- [ ] Update `docs/user/` where it describes these screens. `grep -rn "Undo point\|Stop following\|· recording" app docs prototypes` and fix what is out of date.
- [ ] Merge `main`; `flutter analyze`, `dart format`, `cargo fmt`, `clippy`; the test files named above. Pictures of each step in both sizes, day and night, against the mocks.
- [ ] Independent review of the diff; fix Sev 1 and 2, file Sev 3. Open the PR ("Closes #272"); the full suite runs in CI.
