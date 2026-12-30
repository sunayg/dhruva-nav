<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Simpler routing Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** From a tapped place to a saved route in three presses, with several
routes to compare and no other plugin needed while you plan.

**Architecture:** The app gains general blocks (a plugin's button on a tapped
place, drafts that open at once, display hints). The routing plugin builds its
one panel from them, keeps its own copy of the wind, and finds up to 6 routes
in one job. The search engine (`crates/isochrone`, `crates/trip`) is not
changed.

**Tech Stack:** Rust 2024, `flutter_rust_bridge`, Flutter, the plugin SDK and
test kit.

**Spec:** `docs/superpowers/specs/2026-12-29-simpler-routing-design.md` and
its prototype `2026-12-29-simpler-routing-mocks.html`. Read both.

## Order and pull requests

- **A, dhruva-nav** (one PR into `main`): A1 to A9. Start after PR #232 is
  merged. Line numbers below are from PR #232 at `3bfa631`.
- **B, dhruva-routing** (one PR into `main`): R1 to R11. Start from PR #4's
  code, after it is merged. R1 to R7 need nothing from A. R8 to R10 need A's
  hints in the test kit: pin the SDK to A's branch, and to `main` before merge.
- **C**: the end-to-end run, with both. A and B are each built, tested and
  merged alone: each works with the other missing.

## Global Constraints

- **App and engine never name routing, weather or a forecast; Routing names no
  other plugin**, in code, words or tests ("a weather plugin" as a kind is fine).
- The WIT files and the API version (0.2.0) do not change. Needing to change
  them stops the task: ask the user.
- Hints are optional: a test shows each panel page makes sense without them.
- Safety logic in Rust. A check never reads as passed when it was not made.
- Tap targets 48 px Comfortable, 40 px Compact, from `DhruvaSizes`. Every page
  tested in both sizes, Day, Dusk and Night, at 360 px and with text at 200 %.
- No white at night. No safety strip, SIMULATOR banner or MOB button covered.
- Words are the spec's and the prototype's, in `text.rs` and
  `docs/ui-strings.md`. Times are typed cells, never text, except in a draft's
  note and a job's answer.
- Limits: 6 routes a trip; 4 more a comparison; wind copies 4, 8 MB each, 32 MB
  together; 2 place buttons a plugin.
- Tests first. App: `flutter test -j 1`. Rust: fmt, clippy `-D warnings`, test.

## Review Focus

Failures the spec implies that are easy to miss. Each has its test in the task
named.

1. A route where one leg lies past the last detailed chart must not read "Clear
   of land" (R6).
2. The wind's publisher is switched off between the plan and Find route: the
   run uses the kept copy and finds the same route (R3).
3. Find route is pressed after the picked leaving time went by with the panel
   open: refused with "That time has passed", not run in the past (R8).
4. A comparison that is cancelled or hits the memory limit at route 3 of 4
   keeps routes 1 and 2, with their letters (R1, R7).
5. Man overboard starts while a place sheet or a new draft is opening: the draft
   waits in the strip and the MOB screen is not covered (A2).

---

## Part A: the app

### Task A1: A plugin's button on a tapped place

**Files:**
- Create: `crates/dhruva-engine/src/plugins/place_buttons.rs`,
  `crates/dhruva-engine/tests/plugin_place_buttons.rs`,
  `app/test/plugins/place_buttons_test.dart`, a sample in `plugins/`
- Modify: `supervisor.rs` (offer check beside `BUTTONS_PANEL`), `engine_api.rs`,
  `app/rust/src/api.rs`, `app/lib/engine/engine_api.dart`,
  `app/packages/dhruva_fakes/`, `app/lib/map/chart_objects_sheet.dart`,
  `app/lib/map/chart_screen.dart` (`_showObjectsAt`),
  `crates/dhruva-plugin-testkit/src/session.rs`,
  `docs/plugins/writing-a-plugin.md`

**Interfaces (produces):**
- `pub const PLACE_PANEL: &str = "chart-place";`
- `pub struct PlaceButton { pub plugin: String, pub command: String, pub title: String }`
- `Engine::plugin_place_buttons(&self) -> Vec<PlaceButton>`: running plugins'
  commands with `takes_position && !is_job`, first 2 a plugin, by plugin name
  then offer order.
- `Engine::plugin_press_place(&self, plugin: &str, command: &str, at: LatLon, name: Option<String>) -> Result<()>`:
  queues `on-ui(PLACE_PANEL, command, SetPosition(PickedPlace { at, name }))`
  on the queue panel presses use, so `pressed()` and `jobs.wait` treat it as one.
- `EngineApi.pluginPlaceButtons()`, `EngineApi.pluginPressPlace(...)`.
- Kit: `Session::press_place(&mut self, command: &str, at: LatLon, name: Option<&str>) -> Result<(), CallError>`.

- [ ] **Step 1: Failing engine tests**
  - `a_press_arrives_as_a_place`: `on_ui` got `("chart-place", "here", SetPosition)` with the same place and name.
  - `a_place_press_may_open_a_panel_and_start_a_job`: `OpenPanel` event seen, job started.
  - `a_job_or_a_command_without_a_place_is_no_button`; `the_third_button_is_left_out`.
  - `a_stopped_plugin_has_no_button`: list empty, a late press is `Err`, nothing queued.
  - `no_panel_may_be_named_chart_place`: refused at load, as `chart-buttons` is.
  - `a_place_off_the_globe_is_refused`.
- [ ] **Step 2: Run** `cargo test -p dhruva-engine --test plugin_place_buttons`. Expected: does not compile.
- [ ] **Step 3: Implement**, then run again. Expected: PASS.
- [ ] **Step 4: Failing widget tests**, both sizes:
  - `empty water opens the sheet when a plugin has a place button`, and does not when none has.
  - `the button closes the sheet and sends the tapped place`; tapped on a mark, the mark's place and name.
  - `a refused press says so`: snackbar, no exception.
- [ ] **Step 5: Implement.** The buttons are the first row of the sheet, above
  the objects. `flutter_rust_bridge_codegen generate` in `app/`. Run
  `flutter test -j 1 test/plugins/place_buttons_test.dart`. Expected: PASS.
- [ ] **Step 6:** Guide section "A button on a tapped place". Commit
  `Plugins: a plugin's button on a tapped place`.

### Task A2: A draft made by a press opens at once

**Files:** Modify `supervisor.rs` (`propose`), `plugins/mod.rs` (`PluginEvent`),
`app/rust/src/api.rs`, `chart_screen.dart` (`_showDraft`), `draft_sheet.dart`.
Tests: `crates/dhruva-engine/tests/drafts.rs`, `app/test/plugins/draft_open_test.dart`.

**Interfaces (produces):** `PluginEvent::DraftFromPress { draft: Uuid }`, sent
after `DraftsChanged` when `self.pressed(id).is_ok()`.

- [ ] **Step 1: Failing tests**
  - Rust: `a_draft_from_a_press_says_so`; `a_draft_from_an_event_or_a_plain_job_does_not`.
  - Dart: `a draft from a press opens its sheet`; `not over an alarm, MOB, a pick, a route edit`
    (four cases: strip shows it, no sheet, and it does not pop up later);
    `MOB pressed while the sheet opens stays on top`; `Approve says Route saved, Open shows Routes`.
- [ ] **Step 2:** Run both, see them fail. Implement. Run again: PASS.
- [ ] **Step 3:** Commit `Drafts: one made by a press opens at once`.

### Task A3: Figures and columns in rows

**Files:** Modify `app/lib/plugins/panel_rows.dart`, `app/lib/theme.dart`
(new `DhruvaSizes.figure` text style, both sizes),
`crates/dhruva-plugin-testkit/src/checks.rs` (`unknown_hints`), the guide's hint
table. Test: `app/test/plugins/panel_rows_test.dart`.

**Interfaces (produces):** hints `look`=`big`, `columns`=`1|2|3`, `heads` on `Rows`.

- [ ] **Step 1: Failing tests**
  - `big rows stand side by side and wrap at 200 % text`: no overflow at 360 px.
  - `columns line up`: the left edge of cell 2 is equal in all rows.
  - `headings name the columns`; `cells past the columns go on the second line`.
  - `at 200 % text columns fall back to the plain row`: nothing cut off.
  - `a bad columns value is ignored`: "9", "x".
  - `a screen reader hears heading and value together`.
  - Rust: `unknown_hints` is empty for these on `Rows`, not on other nodes.
- [ ] **Step 2:** Run, implement, run: PASS. Commit `Panels: figures and columns in a plugin's rows`.

### Task A4: Rows that pick, chips and a time

**Files:** Modify `panel_widgets.dart` (`_PositionNode`, `_DateTimeNode`,
`_ChoiceNode`), `checks.rs`, the guide. Test: `app/test/plugins/panel_look_test.dart`.

**Interfaces (produces):** hints `look`=`row` on `Position` and `DateTime`,
`look`=`chips` on `Choice`, `look`=`time` on `DateTime`.

- [ ] **Step 1: Failing tests**
  - `a row position starts the pick from anywhere on the row`.
  - `ten chips wrap and each is a full tap target`; the picked one has a tick, not only a colour.
  - `time only: asks no date and keeps the day`: 30 Dec 06:00, pick 14:37, sends 30 Dec 14:37 local as UTC.
  - `time only on a day the clocks change sends the time shown`.
  - `with no value yet, time only uses today`.
- [ ] **Step 2:** Run, implement, run: PASS. Commit `Panels: rows that pick, chips, and a time alone`.

### Task A5: Tap a plugin's line to pick its row

**Files:** Modify `crates/dhruva-engine/src/plugins/layers.rs`, `engine_api.rs`,
`app/rust/src/api.rs`, `chart_screen.dart` (`_onMapTap`), `checks.rs`, the guide.
Tests: `crates/dhruva-engine/tests/plugin_layers.rs`, `app/test/plugins/chart_pick_test.dart`.

**Interfaces (produces):**
- `Engine::plugin_pick_at(&self, at: LatLon, zoom: f64, radius_px: f64) -> Option<PanelPick>`
  with `pub struct PanelPick { pub plugin: String, pub panel: String, pub node: String, pub row: String }`.
  It looks through the last sent panels for `Rows` with a `chart` hint and finds
  the nearest feature of that shown layer with a row's id. The app then sends the
  usual row pick and opens the panel if it is closed.

- [ ] **Step 1: Failing tests**
  - `the nearer of two lines is picked`; `a tap farther than the radius picks nothing`.
  - `a line across 180 degrees is hit on both sides`.
  - `a hidden layer, a stopped plugin or a greyed-out list picks nothing`.
  - `a layer no list names never takes a tap`: the object sheet opens as before.
  - Dart: `a hit picks the row and opens no sheet`; `during a route edit or a pick it does nothing`.
- [ ] **Step 2:** Run, implement, run: PASS. Commit `Plugins: tap a line on the chart to pick its row`.

### Task A6: No dimming behind a plugin's panel

**Files:** Modify `chart_screen.dart` (`_openPluginPanel`). Test: `app/test/plugins/panel_barrier_test.dart`.

- [ ] **Step 1: Failing tests**: `the chart behind a plugin's panel is not dimmed`
  (barrier colour is transparent, Compact and Comfortable); `other sheets still dim`;
  `a tap on a pickable line behind the panel picks it and leaves the panel open`;
  `a tap elsewhere closes it, as now`.
- [ ] **Step 2:** Run, implement, run: PASS. Commit `Panels: the chart stays bright behind a plugin's panel`.

### Task A7: Any file a plugin asks for, on Android (#220)

**Files:** Modify `app/lib/settings/settings_platform.dart` (`_dataFilePick`).
Test: beside its existing tests.

- [ ] **Step 1: Failing test** `an ending Android has no type for can be picked`:
  for `.pol` the picker is asked for any file; a file with another ending is
  refused with its name and the endings wanted.
- [ ] **Step 2:** Run, implement, run: PASS. Commit `Plugins: pick files Android has no type for`, "Closes #220".

### Task A8: The app works out the time, not the plugin (added 2026-12-30)

Before the merge of PR #266. The plugin guessed the zone from the longitude, so
"tomorrow 06:00" could be hours off. And `_DateTimeNode` uses the device's zone
while the cells beside it use the user's, so with UTC chosen they disagree.

**Files:** Modify `app/lib/plugins/panel_widgets.dart` (`_DateTimeNode`; move it
to `app/lib/plugins/date_time_node.dart`), `panel_units.dart`, `checks.rs`
(`known_hint`), the guide's hint table. Test: `app/test/plugins/date_time_zone_test.dart`.

**Interfaces (produces):** hints on `DateTime`, spec §6.4: `look`=`when`,
`now`=`yes|no`, `first`=`HH:MM`, `until`=UTC ms. The action stays
`SetDateTime(ms)`. `PanelUnits.toUtcMs(int year, int month, int day, int hour, int minute) -> int`,
the one way from a clock time to a moment.

- [ ] **Step 1: Failing tests**, with the zone given by the test, not the machine's
  - `Pick a time sends tomorrow 06:00 in the user's zone`: India (+5:30) at 2026-12-30 20:00 UTC, which is 31 Dec there, sends 2027-01-01 00:30 UTC; New York at the same moment sends 2026-12-31 11:00 UTC.
  - `with UTC chosen, the chips, the time, the picker and what is sent are UTC, and say so`; the same for a plain `DateTime`, `look`=`row` and `look`=`time`.
  - `another day keeps the clock time over a change of summer time`: New York, 2027-03-13 06:00 to the 14th sends 10:00 UTC, not 11:00.
  - `a time that day does not have moves on`: New York, 2027-03-14 02:30 gives 03:30, and 03:30 is shown.
  - `days run from today to until, ten at most`; `with no until, ten`.
  - `the first day is the user's today, not UTC's`; `past midnight the chips move on`.
  - `a picked date outside the chips shows under Any date, and no chip is ticked`.
  - `Now sends the present moment`; `a bad first or until is ignored`.
  - `nothing is sent before a press`.
  - Both sizes, 360 px, text at 200 %; MOB stays in reach in the pickers.
  - Rust: `unknown_hints` knows them on `DateTime` only, `now` and `until` only with `look`=`when`, `first` only with `now`.
- [ ] **Step 2:** Run, implement, run: PASS. Commit `Panels: the app works out days and times, in the user's zone`.

### Task A9: The tapped place says where it is (added 2026-12-30)

**Files:** Modify `app/lib/map/chart_objects_sheet.dart`. Test: `app/test/plugins/place_buttons_test.dart`.

- [ ] Failing tests: `the sheet with place buttons is headed by the mark's name, its position under it`;
  `with no mark, by the position`, in the app's own position format. Implement,
  run: PASS. Commit `Tapped place: say where it is`.

---

## Part B: the routing plugin

All paths are under `crates/plugin/` unless they start with `crates/`.

### Task R1: Several routes in one job

**Files:** Modify `src/job.rs`, `src/plugin.rs` (`run_job`). Test: `tests/job.rs`, `tests/kit_job.rs`.

**Interfaces (produces):**
- `pub struct BatchSpec { pub runs: Vec<RunSpec> }`, 1 to 6, the job's `spec` argument.
- `pub struct BatchDone { pub done: Vec<(usize, Done)>, pub failed: Vec<(usize, String)>, pub cancelled: bool }`
- `pub fn run_batch<H: Host>(host: &H, spec_json: &str, each: &mut dyn FnMut(usize, &Done)) -> Result<BatchDone, String>`;
  `each` is called as every route finishes, and the glue keeps it at once.

- [ ] **Step 1: Failing tests**
  - `one_run_is_the_same_as_before`: same digest as `run_compute`.
  - `four_runs_give_four_routes_in_order`; `progress_never_goes_back` over the whole batch.
  - `cancel_in_the_third_keeps_two`; `too_big_in_the_third_keeps_the_others`.
  - `no_runs_or_seven_are_refused`.
  - `memory_is_given_back_between_runs`: peak of 4 runs is within 10 % of 1 run.
- [ ] **Step 2:** Run, implement, run: PASS. Commit `Several routes in one run`.

### Task R2: Wind set by hand, and none

**Files:** Modify `src/fields.rs`, `src/job.rs`. Test: `tests/fields.rs`, `tests/job.rs`.

**Interfaces (produces):**
- `pub enum WindSpec { Best, Field(String), Hand { tws_kn: f64, from_deg: f64 }, None }`
  replaces `RunSpec::wind_field` (default `Best`).
- `pub enum BoatSpec { File(String), Typical(String), Motor { cruise_kn: f64 } }`
  replaces `RunSpec::polar`. `Typical` is filled in R4.
- `pub fn uniform_wind(area: Bbox, from_ms: i64, to_ms: i64, tws_kn: f64, from_deg: f64) -> Grid`;
  `None` reads as 0 kn and sets `Summary::wind_looked_at = false`.

- [ ] **Step 1: Failing tests**
  - `hand_wind_is_the_same_everywhere_and_always`: 15 kn from 225°, at three places and times, to 0.01.
  - `hand_wind_from_350_and_10_does_not_turn_the_wrong_way`.
  - `a_motor_boat_goes_without_wind_at_its_speed`: 60 nm at 6 kn in open water takes 10 h ± 5 min; `wind_looked_at` is false.
  - `a_sailing_boat_without_wind_is_refused` with "Needs wind".
  - `a_hand_wind_never_ends`: no `forecast-ended` on a 6-day trip.
  - `bad_numbers_are_refused`: NaN, −1 kn, 101 kn, 0 kn boat speed.
- [ ] **Step 2:** Run, implement, run: PASS. Commit `Wind set by hand, and a motor boat without`.

### Task R3: The plugin's own copy of the wind

**Files:** Create `src/wind_store.rs`. Modify `src/fields.rs` (`wind_choices`),
`src/plugin.rs` (`on_time_event`, panel open, run). Test: `tests/wind_store.rs`, `tests/kit_panel.rs`.

**Interfaces (produces):**
- `pub struct WindStore<'a>`; `load(files: &'a dyn Files) -> WindStore<'a>`;
  `list(&self) -> Vec<FieldInfo>`;
  `keep_next(&mut self, src: &dyn FieldSource, now_ms: i64) -> Result<bool, String>`
  (copies at most one, true if more wait); `prune(&mut self, now_ms: i64)`.
- `pub struct Winds<'a>` implements `FieldSource` over store and copies, each forecast once.
- `wind_choices(fields: &[FieldInfo], start: LatLon, leave_ms: i64) -> Vec<Choice>`:
  no longer looks at `shown`. `Choice::on_chart` goes.

One file a forecast, with a version and a checksum, written under a new name and
then listed, so a stop half-way leaves the old list.

- [ ] **Step 1: Failing tests**
  - `the_publisher_goes_and_the_route_is_the_same`: run, drop all fields, run: same digest.
  - `after_a_restart_with_an_empty_store_the_copies_are_listed`.
  - `the_same_forecast_is_listed_once`; `a_newer_run_replaces_the_older`.
  - `a_fifth_pushes_out_the_oldest`; `over_8_mb_is_not_copied`; `an_ended_one_goes`.
  - `a_cut_or_changed_file_is_dropped_and_the_rest_listed`; `a_full_disk_does_not_stop_the_run`.
  - `the_newest_that_covers_the_trip_wins_whatever_is_shown`; `not_yet_valid_at_leaving_is_not_chosen`.
  - `a_pick_that_is_gone_is_said_not_switched`.
  - Kit: `copying_8_mb_stays_inside_the_call_limit` (under 1 s of the 2 s).
- [ ] **Step 2:** Run, implement, run: PASS. Commit `Routing keeps its own copy of the wind`.

### Task R4: Boats without a file

**Files:** Create `src/typical.rs`, `boats/sail-30ft.pol`, `sail-35ft.pol`,
`sail-40ft.pol`, `cat-40ft.pol`. Modify `src/keep.rs` (`Boats`). Test: `tests/typical.rs`, `tests/keep.rs`.

**Interfaces (produces):** `pub struct Typical { pub id: &'static str, pub name: &'static str, pub pol: &'static str }`,
`pub const TYPICAL: [Typical; 4]`; `Boats::chosen(&self) -> Option<BoatSpec>`,
`Boats::choose_spec(&mut self, files: &dyn Files, b: BoatSpec)`, kept over a restart.

The 35 ft is the repo's `cruiser-35ft.pol`. The 30 and 40 ft are it times 0.92
and 1.07 (about the square root of the waterline). The catamaran is written new:
slower than the 35 ft closer than 55° to the wind, up to 1.25 times it on a reach.

- [ ] **Step 1: Failing tests**
  - `every_typical_boat_opens_and_covers_6_to_30_kn`.
  - `a_longer_boat_is_faster_at_every_angle` (the three sailing boats).
  - `the_catamaran_does_not_point_higher_than_the_cruisers`.
  - `no_boat_is_chosen_the_first_time`; `the_choice_and_motor_speed_survive_a_restart`.
  - `a_chosen_file_that_is_gone_means_no_boat_not_another`.
- [ ] **Step 2:** Run, implement, run: PASS. Add the files to `testdata/README.md`'s
  licence table. Commit `Typical boats and a motor boat`.

### Task R5: Limits kept by the plugin

**Files:** Create `src/limits.rs`; remove `src/settings.rs`; modify `src/offers.rs`
(`settings_schema: None`), `src/job.rs`. Test: `tests/limits.rs`.

**Interfaces (produces):** `pub struct Limits { pub off_land_nm: f64, pub min_depth_m: Option<f64>, pub avoid_unknown: bool, pub currents: bool, pub waves: bool }`,
`load(files, old_json: Option<&str>) -> Limits`, `save(&self, files)`.
Defaults: 0.1, None, false, and today's values for the two last.

- [ ] **Step 1: Failing tests**
  - `old_settings_are_taken_over_once`; `an_unreadable_file_gives_the_defaults_and_says_so`.
  - `least_depth_never_goes_under_the_charts`: chart 5 m, set 3 m: the run uses 5 m; set 8 m: 8 m.
  - `off_land_stays_between_0_and_5_nm`.
- [ ] **Step 2:** Run, implement, run: PASS. Commit `Limits live in the panel`.

### Task R6: Was the way checked?

**Files:** Create `src/way.rs`; modify `src/job.rs` (`Summary`), `src/drafts.rs`. Test: `tests/way.rs`, `tests/drafts.rs`.

**Interfaces (produces):** `pub enum Way { Clear, DepthUnknown { nm: f64 }, NotChecked }`;
`pub fn way_of(route: &[RoutePt], base_map_only: bool) -> Way`; `Summary::way`,
missing in old data reads as `NotChecked`; `text::way_line(&Way) -> String`.

- [ ] **Step 1: Failing tests** with the spec §5 words exactly
  - `all_checked_is_clear`; `one_unchecked_leg_is_not_clear` and names its length, rounded up (0.2 nm says 1).
  - `no_leg_checked_is_not_checked`; `world_map_only_is_not_checked`.
  - `a_route_leaving_the_detailed_chart_half_way_is_not_clear` (test charts: detailed west, world map east).
  - `an_empty_route_or_old_data_is_not_checked`.
  - `the_draft_note_says_the_same`; every line has "Not for primary navigation."
- [ ] **Step 2:** Run, implement, run: PASS. Commit `Say whether the way was checked`.

### Task R7: The routes of a trip

**Files:** Create `src/routes.rs`; modify `src/keep.rs` (`Last` goes), `src/state.rs`. Test: `tests/routes.rs`.

**Interfaces (produces):**
- `pub struct Found { pub letter: char, pub spec: RunSpec, pub summary: Summary, pub boat: String, pub wind: String, pub wind_run_ms: Option<i64>, pub found_ms: i64, pub drafted: bool }`
- `pub struct Routes`: `add(&mut self, Found) -> Result<char, Full>`, `remove(&mut self, char)`,
  `clear(&mut self)`, `picked(&self) -> Option<&Found>`, `pick(&mut self, char)`,
  `same_trip(&self, &RunSpec) -> bool`, `tags(&self) -> Vec<(char, Tag)>`, `load`, `save`.
- `pub enum Tag { Quickest, ArrivesFirst, LeastWind }`
- `pub fn more_times(have_ms: &[i64], from_ms: i64, gap_h: u32, now_ms: i64, wind_ends_ms: Option<i64>, room: usize) -> Vec<i64>`: up to 4.

- [ ] **Step 1: Failing tests**
  - `letters_stay_after_a_removal`: A B C, remove B, add: the new one is B; `the_seventh_is_refused`.
  - `another_stop_or_place_is_another_trip`, another time, boat, wind or limit is not.
  - `one_tag_a_route_and_none_when_there_is_one`; `ties_give_the_tag_to_the_first`; `a_route_cut_short_gets_no_tag`.
  - `more_times_skips_what_is_there_and_the_past_and_the_end`: 3 h from 06:00, wind ends 14:00 gives 09:00, 12:00.
  - `routes_come_back_after_a_restart`; `a_cut_file_gives_no_routes_not_half`.
  - `a_newer_wind_marks_only_the_routes_that_used_the_older`.
- [ ] **Step 2:** Run, implement, run: PASS. Commit `Keep and compare the routes of a trip`.

### Task R8: The plan page and its pages

**Files:** Split `src/panel.rs` into `src/panel/mod.rs` (`Model`, `View`, `Effect`),
`plan.rs`, `leave.rs`, `boat.rs`, `wind.rs`, `limits_page.rs`, `stop.rs`; modify
`src/plugin.rs`, `src/offers.rs`. Test: `tests/panel.rs` (split the same way), `tests/kit_panel.rs`.

**Interfaces**
- Consumes: R1 to R5, R7; A1's `chart-place` press, A3 and A4's hints.
- Produces: `pub enum View { Plan, Leave, Boat, Wind, Limits, Stop(usize), Running, Results, Details(char), Compare }`;
  command `route-here` ("Route here", `takes_position`, not a job);
  `Effect::Start(BatchSpec)`; `pub fn why_off(&self, env: &Env) -> Option<String>`.

- [ ] **Step 1: Failing tests**
  - `route_here_fills_to_and_opens_the_panel`, with the mark's name; during a run it opens the panel and changes nothing.
  - `why_off_is_the_spec_line`: one case for each of the 10 reasons in spec §3.
  - `a_place_on_land_is_said_when_picked`.
  - `leave_now_is_the_time_of_the_press`; `a_time_that_went_by_while_open_is_refused_at_the_press`.
  - `day_chips_run_from_today_to_the_winds_end`, 10 at most, in the user's days.
  - `picking_a_time_starts_at_tomorrow_six`; the caption's three forms (how long, wind ends before, passed).
  - `no_wind_shows_the_block_and_the_way_out`; `a_motor_boat_needs_no_wind`; `no_page_names_a_plugin`.
  - `a_new_trip_warns_before_it_clears`, and Find route then clears.
  - `every_page_reads_without_hints`; `kit.warnings()` is empty.
- [ ] **Step 2:** Run, implement page by page, run: PASS. Commit each page,
  `Routing panel: <page>`.

### Task R9: Results, details and comparing

**Files:** Create `src/panel/results.rs`, `details.rs`, `compare.rs`, `running.rs`;
modify `src/plugin.rs`. Test: as R8.

**Interfaces**
- Consumes: R6 `way_line`, R7 `Routes`, R8 `View`.
- Produces: `Effect::Save(char)`; `pub fn round_5_min(ms: i64) -> i64` (up, never earlier than computed).

- [ ] **Step 1: Failing tests**
  - `the_check_line_comes_right_after_the_figures`, for each `Way`.
  - `one_route_shows_details_two_show_the_list`; the list's cells in order Leave, Arrive, Time, Top wind.
  - `short_of_the_end_offers_change_first` and Save says "Save this part"; `newer_wind_offers_find_again`; `no_way_offers_place_and_limits` with the limit's number in the line.
  - `an_arrival_is_never_rounded_earlier`.
  - `boat_and_wind_are_named_only_where_they_differ`.
  - `cancel_keeps_the_finished_ones`; `progress_says_route_2_of_4`.
  - `save_proposes_the_picked_route_once`; a second press says it is saved.
  - `every_result_says_not_for_primary_navigation`.
- [ ] **Step 2:** Run, implement, run: PASS. Commit `Routing panel: results and comparing`.

### Task R10: On the chart, and the words

**Files:** Modify `src/layers.rs`, `src/plugin.rs`, `src/text.rs`,
`docs/ui-strings.md`, `README.md`. Test: `tests/layers.rs`, `tests/text.rs`, `tests/kit_job.rs`.

**Interfaces**
- Consumes: R7 `Routes`; A5's `chart` hint (value `route`, feature ids are the row ids).
- Produces: `pub fn routes_features(routes: &Routes) -> Vec<TimedFeature>`; one chart button, id `routes`, `opens: Some("routing")`.

- [ ] **Step 1: Failing tests**
  - `the_picked_route_is_bold_and_the_rest_thin_with_letters`; `unchecked_legs_stay_dashed_on_every_route`.
  - `the_boat_is_where_the_route_is_at_that_time`: half-way in a leg, to 0.1 nm; before leaving and after arriving there is none.
  - `search_lines_go_when_the_run_ends`, also after a cancel and an error.
  - `the_button_is_a_typed_time_and_fits`: 4 cells, 40 characters, 6 routes; it goes with Clear.
  - `six_long_routes_fit_the_layer_limits`; `the_layer_is_not_sent_faster_than_once_a_second`.
  - `text_names_no_plugin_and_no_utc`.
- [ ] **Step 2:** Run, implement, run: PASS. Commit `Routes on the chart`.
- [ ] **Step 3:** The whole suite once, then the PR.

### Task R11: No guessed times, and what differs from the prototype (added 2026-12-30)

Before the merge of PR #4. Needs A8 in the pinned test kit.

**Files:** Modify `src/panel/leave.rs`, `plan.rs`, `wind.rs`, `details.rs`,
`results.rs`, `running.rs`, `mod.rs`, `src/drafts.rs`, `src/job.rs`,
`src/routes.rs`, `src/offers.rs`, `src/plugin.rs`, `src/text.rs`.

- [ ] **Step 1: Leaving time.** `tomorrow_six`, `days`, the `mode` choice and
  the day rows go. One `DateTime` with `look`=`when`, `now`, `first`=`06:00`, and
  `until` where the wind ends. With `now`=`yes` its value is `env.now_ms`. Tests:
  `no_zone_is_worked_out_from_a_place` (the same tree for a start at 0° and at 150° E);
  `a_moment_within_60_s_of_now_is_now`, 61 s ahead is a picked time, 61 s back "That time has passed";
  `until_is_the_winds_end_and_absent_without_one`.
- [ ] **Step 2: No clock times in words** (#219). A job answers "Route found, 8 h
  5 min, 42 nm"; a draft's note is "8 h 5 min" and the way line (the app shows
  each point's time in the user's zone). Test: `no_answer_or_note_holds_a_clock_time_or_utc`.
- [ ] **Step 3: A draft that was dismissed can be saved again.** Ask for
  `DraftResult`; keep the draft's id with the route. Dismissed, expired or gone
  after a restart: Save is back. Approved: "Saved", off. Tests:
  `a_dismissed_draft_can_be_saved_again`, `an_approved_one_says_saved`,
  `after_a_restart_no_route_says_in_drafts`.
- [ ] **Step 4: Change starts from the picked route**, not the last plan: its
  leaving time, boat, wind and stops. Test: `change_takes_the_picked_routes_time_boat_and_wind`.
- [ ] **Step 5: The plan says what the wind is.** Under Wind: name, age, "ends"
  and its end; by hand, "12 kn from 225°" (also in the comparison, where two
  hand-set winds differ). Under Leave: "In 40 h 43 min". Tests: `the_plan_names_the_winds_age_and_end`,
  `two_hand_winds_can_be_told_apart`.
- [ ] **Step 6: Small ones.** Add a stop opens that stop's page. Cancel with no
  route goes back to the plan with "Cancelled"; "Compute again" and "Run again" go.
- [ ] **Step 7:** The whole suite once. Commit each step.

---

## Part C: both together

- [ ] On the emulator, phone and tablet, and Linux: spec §2 from a fresh install
  with only Routing on (wind by hand), then with a weather plugin that is
  switched off after its download. Compare 4 leaving times, save one, follow it.
  Every row of spec §3's "Not a whole result", and §7.
- [ ] Screenshots of each page beside the prototype, both sizes, Day and Night.
  Differences are fixed or listed for the user.
- [ ] Sev 1 and 2 findings are fixed before the merge; Sev 3 become issues.
