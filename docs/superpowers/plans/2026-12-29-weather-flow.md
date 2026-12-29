<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Weather flow Implementation Plan

**Later the same day, parts of this were replaced:** the panels by
`../specs/2026-12-29-simpler-panels-design.md`, and how wind, waves and current look
by `../specs/2026-12-29-wind-look-design.md` (barbs, and stepped Sunset wind
colours). Where they differ from this text or its prototype, they win.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** From the chart to wind on it in three taps, with what shows and
which forecast chosen on the chart itself, from blocks any plugin can use.

**Architecture:** The app gains general blocks any plugin can use: chart
buttons, rows to pick from, "draw these of my fields", one switch per plugin,
and jobs that answer presses. The weather plugin builds the flow from them.
Nothing in the app is about weather. The plugin API changes once, before the
freeze (0.2.0, protocol 9).

**First rule:** nothing is tightly coupled (spec §0). A task that breaks it is
not done.

**Tech Stack:** Rust 2024, `flutter_rust_bridge`, Flutter, `flutter_map`, the
plugin SDK.

**Spec:** `docs/superpowers/specs/2026-12-29-weather-flow-design.md` and its
prototype `…-mocks.html`. Read both.

## Do not start before

- The user approved §4 of the spec on 2026-12-29. Every task may be built.
- dhruva-nav PR #221 and dhruva-weather PR #4: merged 2026-12-29.

If names below moved, follow the code. Task numbers of the first version are
kept; 11 to 19 are new.

## Order and pull requests

**Step 1, the app and weather:**

- **A** dhruva-nav: 3, 5, 1, 2, 11, 13, then 15, 4, 6, 18.
- **B** dhruva-weather: 7, 8, 14, 12, then 16, 19.
- Then 10 on the emulator, and the user tries it on the phone.

**Step 2, routing,** only when the user is happy with step 1: 9, revised by
spec §4.6. dhruva-routing PR #4 stays open and waits.

A and B are each built, tested and merged alone. They meet at the API: 0.2.0
is not 0.1.0, so this one time a plugin needs a rebuild. From 1.0 on each
updates by itself.

## Global Constraints

- **The app and engine never name weather, routing or a forecast** in code,
  words, types or tests. Names of quantities (wind, wave height) are fine.
- All choosing logic in the plugin or the engine; Dart shows and asks.
- No code reads the words of an error, or relies on the order of a list.
- The WIT is exactly spec §4.2. Changing it needs the user.
- Limits: 3 chart buttons a plugin, 4 cells and 40 characters a label, 200
  rows, 6 cells a row's detail, 16 shown fields, `wait` 1,000 ms. Over a
  limit: `too-large` or `invalid-input`, no strike.
- The one hint is `area`=`view`. A panel must make sense with it ignored.
- Tap targets 48 px Comfortable, 40 px Compact, from `DhruvaSizes`. No
  hard-coded sizes.
- No safety strip, SIMULATOR banner or MOB button is ever hidden or covered.
- No white at Night. Widget tests use `eachVariant`
  (`app/test/plugin_ui_support.dart`), plus Dusk for new widgets.
- Failing test first. Never edit generated files by hand.
- The weather plugin's `old-after-ms` is 24 h, counted from the run.
- Licences: API, SDK, host, test kit and `plugins/` are `Apache-2.0 OR MIT`.

## Review Focus

1. Moving the chart and pressing Get at once: the box sent is the one framed
   at the press, not the one before (Task 5).
2. An update that fails, is cancelled or keeps only some steps: the old
   forecast stays saved and shown (Task 8).
3. A press while a download hangs on a silent server is answered within a
   second (Tasks 11 and 12).
4. Start-up republishes saved forecasts in any order: the shown model, the
   quantity and the switch being off do not change (Tasks 2 and 12).
5. A plugin that crashes or is removed: its buttons go, no sheet is left
   open on nothing, and its fields' age keeps counting (Tasks 1 and 4).
6. A small window with MOB, anchor and GPS strips up: chart buttons go,
   strips stay (Task 4).
7. Typing in any plugin panel on a phone: the field in use stays above the
   keyboard (Task 6, #223). The weather panels have no typed fields; Routing
   and other plugins do.
8. The phone's storage runs low and every plugin stops: the panel, the menu
   and the chart say why and what to do (Task 13).
9. The app is killed during a download: the area is remembered and Resume is
   there (Task 14).
10. An area across the date line, from the frame to the barbs (Tasks 5, 10).
11. The forecast has run out, or the wind has and the waves have not: the
    chart says so, so an empty chart is never read as calm (Task 18, #228).

---

### Task 1: Chart buttons, rows and open/close, down to the engine

**Files:**
- Modify: `crates/dhruva-plugin-api/wit/{types,host}.wit`;
  `crates/dhruva-plugin-protocol/src/msg.rs`, `lib.rs` (`PROTOCOL_VERSION` 9);
  `crates/dhruva-plugin-host/src/{linker,convert,caps}.rs`;
  `crates/dhruva-plugin-sdk`; `crates/dhruva-plugin-testkit`;
  `crates/dhruva-engine/src/plugins/{panels,supervisor,validate,engine_api}.rs`;
  `docs/plugins/writing-a-plugin.md`; every plugin in `plugins/` (`menu: true`)
- Create: `crates/dhruva-engine/src/plugins/chart_buttons.rs`,
  `plugins/chart-buttons/` (sample: "Harbours", a button with a count and an
  age, a warning button, an outside-only button, rows that reorder, a row
  that opens a second panel, a job that waits)
- Test: `crates/dhruva-engine/tests/plugin_chart_buttons.rs`

**Interfaces — Produces:** the whole WIT of spec §4.2 in one commit, with
`show`, `start-fetch` and `wait` answering `unavailable` until Tasks 2 and
11. In the engine:

```rust
pub struct ChartButton { pub plugin: String, pub id: String,
    pub label: Vec<Cell>, pub level: Level,
    pub opens: Option<String>, pub outside_only: bool }
impl Engine {
    pub fn plugin_chart_buttons(&self) -> Vec<ChartButton>; // running, switched on
    pub fn plugin_press_chart_button(&self, plugin: &str, id: &str) -> Result<()>;
}
// PluginEvent gains ChartButtonsChanged, OpenPanel { plugin, panel }, ClosePanel { plugin }
```

- [ ] **Step 1: Failing tests:**
  - `buttons_replace_the_last_list_and_go_when_the_plugin_stops`.
  - `a_fourth_button_is_too_large_and_the_old_ones_stay`.
  - `a_button_that_opens_an_unknown_panel_is_invalid_input`.
  - `a_press_without_opens_reaches_on_ui_and_may_start_a_job`: panel
    `chart-buttons`.
  - `a_plugin_may_not_offer_a_panel_named_chart_buttons`.
  - `open_and_close_panel_only_after_a_press`: from `init`, an event or a job
    `not-allowed`; another plugin's panel `invalid-input`.
  - `picking_a_row_sends_its_id`; `a_row_gone_since_is_ignored`.
  - `bad_ages_and_field_cells_are_invalid_input` (time out of range, over 8
    ids, a field the plugin may not read).
- [ ] **Step 2: Run** `cargo test -p dhruva-engine --test plugin_chart_buttons`.
  Expected: does not compile.
- [ ] **Step 3: Implement,** and write a "Buttons on the chart" part in the
  guide from the sample.
- [ ] **Step 4: Run** it, `plugin_panels`, `plugin_start_job`, the protocol
  and test kit tests, and `scripts/check-plugin-licences.sh`. Expected: PASS.
- [ ] **Step 5: Commit** "Plugins: buttons on the chart, and rows to pick from". Push, and
  tell the dhruva-weather and dhruva-routing work.

### Task 2: The plugin says which of its fields to draw

**Files:** Modify `crates/dhruva-engine/src/plugins/field_render/mod.rs`
(remove `first_wind` and `pin_source`), `store.rs` (table `plugin_shown`:
plugin, on; drop `field_choices`), `supervisor.rs`, `fields.rs` (`list`),
`crates/dhruva-plugin-testkit`, `host.wit` and `reserved.wit` (comments), the
guide. Test: `plugin_field_render.rs`, `plugin_fields.rs`.

**Interfaces — Produces:**

```rust
impl Engine {
    pub fn plugin_shown(&self, plugin: &str) -> bool;            // default true
    pub fn set_plugin_shown(&self, plugin: &str, on: bool) -> Result<()>;
    /// Boxes of the fields a plugin shows, date-line parts apart.
    pub fn shown_areas(&self, plugin: &str) -> Vec<Bbox>;
    pub fn field_here(&self, plugin: &str, fields: &[String],
        boat: Option<LatLon>, mid: LatLon) -> Option<FieldHere>; // value, quantity, at_boat
}
```

`list-fields`: shown fields of switched-on plugins first, then the other
fields of the same publisher and source, then newest `run-time-ms`, then id.
`field-info` gains `shown: bool`.

- [ ] **Step 1: Failing tests:**
  - `only_fields_in_the_last_show_are_drawn`, with the look asked for.
  - `showing_another_plugins_field_is_invalid_input`; `a_look_that_does_not_fit_is_invalid_input` (barbs for pressure).
  - `two_shown_runs_of_one_model_draw_the_newest_at_each_place`: barbs are
    never doubled where they overlap, and both areas are drawn (#213).
  - `a_removed_field_leaves_the_show_list`; `a_replaced_field_stays_in_it`.
  - `off_hides_fields_layers_and_buttons_and_lasts_a_restart`.
  - `show_from_a_job_a_person_started_turns_it_on_again`; `show_from_init_or_an_event_does_not`.
  - `the_rest_of_a_shown_source_comes_before_a_newer_one` (GFS gusts shown,
    ECMWF newer: GFS wind before ECMWF wind); `shown_says_what_is_drawn`:
    false when hidden by the switch.
  - `shown_fields_are_listed_first`; `a_new_show_tells_readers_once`
    (`fields-changed`); `off_lists_newest_first`.
  - `field_here_is_at_the_boat_or_mid_chart`, over 180° too, at the chart time.
- [ ] **Step 2: Run** both files. Expected: FAIL.
- [ ] **Step 3: Implement.** `set_field_layer` goes with its last caller in
  Task 4. Existing tests that switched layers on use `show`.
- [ ] **Step 4: Run** both, `plugin_chart_time` and the test kit. Expected:
  PASS, golden tiles unchanged.
- [ ] **Step 5: Commit** "Plugins: a plugin chooses which of its fields show".

### Task 3: Always something to see

**Files:** Modify `crates/dhruva-engine/src/plugins/field_render/mod.rs`.
Test: `crates/dhruva-engine/tests/plugin_field_render.rs`.

- [ ] **Step 1: Failing test** `a_small_area_has_one_barb_at_any_zoom`: wind
  over 0.5° × 0.5°; for z 3 to 12, draw every tile that touches it; at least
  one barb in each zoom, and the same single barb in each tile it reaches.
- [ ] **Step 2: Run.** Expected: FAIL at low zooms.
- [ ] **Step 3: Implement** in the lattice: when no lattice point falls in an
  area at this zoom, use the area's centre. Barbs and arrows only.
- [ ] **Step 4: Run** the file. Expected: PASS, golden tiles unchanged.
- [ ] **Step 5: Commit** "Weather: a small forecast shows at any zoom".

### Task 4: Buttons, rows, scale, edge and switch in the app

**Files:**
- Modify: `app/rust/src/api.rs` (DTOs and functions of Tasks 1 and 2), then `flutter_rust_bridge_codegen generate`;
  `app/lib/engine/engine_api.dart`, `app/packages/dhruva_fakes/`,
  `app/lib/map/chart_screen.dart`, `app/lib/map/chart_sheet.dart`,
  `app/lib/plugins/{panel_view,panel_widgets,time_bar}.dart`
- Create: `app/lib/plugins/chart_buttons.dart` (buttons, More, scale),
  `app/lib/plugins/panel_rows.dart` (rows, and one cell-to-text function used
  by buttons, rows and data tables), `app/lib/plugins/field_edge.dart`
- Rename: `weather_format.dart` to `field_format.dart`, `weatherAt` to
  `fieldsAt`; the tap sheet's title is the plugin's name. Delete
  `field_layer_row.dart` and `staleRunHours`
- Test: `app/test/chart_buttons_test.dart`, `panel_rows_test.dart`,
  `chart_sheet_test.dart`

A panel opened from a chart button is a short sheet over a live chart, with
the time bar in view. Copy, exactly: "Show on the chart", "Hide <plugin
name>", "More", "At the boat", "Mid-chart" (one caption under rows that hold
a `field-here`). An age reads "3 min old", "6 h old", "2 days old"; under a
minute "just now".

- [ ] **Step 1: Failing widget tests,** with the "Harbours" sample's data,
  each over `eachVariant`:
  - `a button shows its text, time and age`, and `the age moves on by itself`.
  - `warning and old ages are in the caution colour`.
  - `a button opens its panel at once`, before the plugin has answered.
  - `rows show values in the person's units and send the row's id`.
  - `field-here is at the boat, else mid-chart, and says which`.
  - `an outside-only button shows only when mid-chart is outside`.
  - `with three strips on a small window the buttons go and strips stay`.
  - `eight buttons make two rows and More`.
  - `the plugin stopping closes its sheet and removes its buttons`.
  - `Charts has one switch per plugin with something to show`; `Hide and the
    switch agree`.
  - `with nothing shown the time bar goes and chart time returns to now`.
- [ ] **Step 2: Run** `flutter test -j 1 test/chart_buttons_test.dart test/panel_rows_test.dart`. Expected: FAIL.
- [ ] **Step 3: Implement.** `field_here` is asked at most 4 times a second.
- [ ] **Step 4: Run** the three files and the `time_bar` tests. Expected:
  PASS. `grep -rniE "weather|forecast" app/lib crates/dhruva-engine/src`
  finds only comments that give an example.
- [ ] **Step 5: Commit** "Plugins: buttons on the chart in the app".

### Task 5: The chart is the area

**Files:**
- Create: `app/lib/plugins/view_area.dart`
- Modify: `app/rust/src/api.rs` (`UiNodeDto` gains `hints: Vec<UiHintDto>`,
  `UiHintDto { name: String, value: String }`), then generate
- Modify: `app/lib/map/chart_screen.dart`, `app/lib/plugins/panel_view.dart`,
  `app/lib/plugins/panel_widgets.dart`
- Test: `app/test/view_area_test.dart`

**Interfaces — Produces:**

```dart
/// The frame on screen and the camera that shows [before] inside it.
({Rect frame, double zoom, LatLng centre}) frameView({
  required Size chart, required double coveredBottom,
  required MapCamera before, required double margin});
/// The box under [frame], longitudes wrapped, west above east over 180°.
GeoBoxDto boxUnder(MapCamera camera, Rect frame);
```

A panel with an `area`=`view` item opens in a sheet that is not modal: the
chart above it takes drags and pinches. The sheet carries MOB. The box is
sent with `setArea` 300 ms after the chart comes to rest, and always, awaited,
before any press in that panel.

- [ ] **Step 1: Failing tests:** `frameView keeps all that was on screen`;
  `boxUnder over 180° has west above east`; `moving the chart sends the box
  once it rests`; `Get right after a move sends the new box, then the press`;
  `closing puts the chart back where the frame is`; `an alarm or MOB closes
  it`; `Back closes it`; `a route edit under way refuses it`; `without the
  hint the area field is as today`; `beside the chart the frame is the whole
  chart`.
- [ ] **Date line (#225):** `the view near 180° is not cut there`: boat at
  18° S 179°54′ E, a view 36° wide, and again at 179°54′ W: the box has about
  as much on each side of the boat. `the frame opens over the boat near 180°`;
  `a box over 180° from the plugin moves the chart to it`. The same for
  "Draw on chart" (`_pickArea`, `_areaInView`), which other plugins still use:
  they read `visibleBounds`, which ends at 180°. Use one unwrapped helper.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** While it is open a chart tap does nothing, and
  chart buttons and job chips are hidden.
- [ ] **Step 4: Run** it with `plugin_panel_test.dart`. Expected: PASS.
- [ ] **Step 5: Commit** "Plugins: the chart's view as the area".

### Task 6: Menu, the tap, and the finished chip

**Files:** Modify `panel_view.dart`, `chart_screen.dart`,
`map/chart_objects_sheet.dart`, `plugins/job_chips.dart`.
Test: `plugin_panel_test.dart`, `chart_buttons_test.dart`.

- [ ] **Step 1: Failing tests:** `panels with menu false are not in the
  menu`; `close-panel closes the sheet, and beside the chart too`;
  `open-panel swaps the sheet`; `an open-panel that comes after the person
  closed the sheet is ignored` (over 2 s after the press); `the menu panel of
  a plugin with something to show starts with Show on the chart`; `a tap
  outside everything shown offers the outside-only button`; `the chip of a
  job that showed fields goes after 4 s; any other result stays`; `the field
  in use is above the keyboard`: with `viewInsets.bottom` 300 px, tap the
  last text, number and typed-corner field of a long panel in turn, in the
  modal sheet and in the short sheet over the chart. Closes #223.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the full app suite once (`flutter test -j 1`), `flutter
  analyze`, and the Rust checks in CLAUDE.md. Expected: PASS. PR A opens after
  Task 18.
- [ ] **Step 5: Commit** "Plugins: panels open and close from the chart".

### Task 7: The short panel (dhruva-weather)

**Files:** Modify `crates/plugin/src/panel.rs`, `panel/tests.rs`,
`crates/sources/catalogue.toml` (new `short` and `about` per model),
`docs/user-guide.md`, `CHANGELOG.md`.

**Interfaces — Produces:** panel ids `area` (hint `area`=`view`), `where`
(choice: "This view", "Around route"; only with an active route), `days`
(choice 2, 3, 5, 7, 10, cut to the model), `model`, `wind-only` (GFS only),
`download` (label "Get forecast, 0.3 MB"), `open-file`. No API change, except
that `download` calls `close-panel` after `jobs.start` once Task 1 is pushed.

- [ ] **Step 1: Failing tests:** `the panel has at most seven items before
  Saved`; `a set-area while on Around route switches to This view`;
  `opening with a route starts Around route`; `too big says "Too big: zoom
  in"`; `days fall back to the most the model has`; `every model has a short
  name of at most 12 characters and an about line`; `the size ask stays in
  the panel and starts no job`; `the step is 3 h, or 6 h for AIFS`.
- [ ] **Step 2: Run** `cargo test -p plugin panel`. Expected: FAIL.
- [ ] **Step 3: Implement;** remove `more`, `step`, `gust`, `pressure`,
  `waves`, `rain`. The privacy line stays as a caption in the model list.
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** "Weather: a short panel".

### Task 8: Update, replace and plain words (dhruva-weather)

**Files:** Modify `crates/plugin/src/panel.rs`, `download.rs`, `datasets.rs`,
`plugin.rs`. Test: `tests/download.rs`, `tests/panel.rs`.

**Interfaces — Produces:** `update(dataset) -> job args` and
`delete(dataset)`, used by Task 12's buttons. The dataset index keeps the
request (`area`, `days`, `wind_only`); an opened file or an index without one
has no Update. No API change.

- [ ] **Step 1: Failing tests:**
  - `update_asks_for_the_same_area_days_and_contents`.
  - `a_whole_new_run_replaces_the_old_one_it_covers`.
  - `a_new_run_of_part_of_the_area_keeps_the_old_one`.
  - `a_failed_cancelled_or_partial_update_keeps_the_old_one` (each in turn:
    old files present, old fields still published).
  - `an_update_with_no_newer_run_says_so`: "Up to date".
  - `no_internet_says_what_still_shows`: "No internet. Still showing the one
    31 h old."; with none saved: "No internet".
  - `a_silent_server_is_named`: "ECMWF is not answering", with Use GFS.
  - `an_index_from_0_1_1_still_loads`.
- [ ] **Step 2: Run** `cargo test --workspace`. Expected: FAIL.
- [ ] **Step 3: Implement.** Save the new dataset, publish it, then delete the
  old. If the field store is full, ask as today and delete nothing.
- [ ] **Step 4: Run** again. Expected: PASS.
- [ ] **Step 5: Commit** "Weather: update in one tap, plain words".

### Task 9: Routing follows the chart (dhruva-routing). STEP 2, ON HOLD

Not before the user is happy with step 1. Revise it first by spec §4.6.

**Needs:** Tasks 1 and 2 (protocol 9, `menu: true` on its panel).

**Files:** Modify `crates/plugin/src/fields.rs` (`wind_choices`: keep the
host's order, drop `newest_first`), the wind line of the panel.
Test: beside the code.

- [ ] **Step 1: Failing tests:** `the_first_listed_wind_that_covers_the_start_is_used`
  (older first, newer second: the older); `a_pinned_choice_still_wins`;
  `the_panel_says_same_as_the_chart` when a field of the used publisher and
  source is `shown`, and never while weather is hidden;
  `gusts_on_the_chart_still_picks_that_models_wind`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** The manifest has no lowest app
  version, so on an older beta the order is not promised. Say so in the
  release notes; 1.0 ships the app and both plugins together.
- [ ] **Step 4: Run** the workspace tests. Expected: PASS. Open PR C.
- [ ] **Step 5: Commit** "Routing: use the forecast on the chart".

### Task 11: Jobs that answer presses (dhruva-nav)

**Files:** Modify `msg.rs` (`Request::{NextPress, StartFetch}` and their
replies), `crates/dhruva-plugin-host/src/{caps,linker}.rs`,
`supervisor.rs`, `net.rs`, SDK, test kit, the guide.
Test: `crates/dhruva-engine/tests/plugin_job_wait.rs`.

**Interfaces — Produces:** `net::start_fetch`, `jobs::wait`, and in the SDK
`jobs::fetch(job, &req, |press| ..) -> Result<FetchResponse, HostError>`,
which waits and hands presses to the closure.

The host makes `wait` from what the engine sends it, on the job's own worker
thread: no async, no second call into the plugin. A press taken by `wait`
leaves the queue as `pump` would take it (greyed-out nodes dropped).

- [ ] **Step 1: Failing tests:** `a_press_during_a_hanging_fetch_is_answered_within_a_second`;
  `open_panel_works_from_a_press_in_wait_and_not_after_the_next_wait`;
  `start_job_from_a_press_in_wait_is_busy`; `cancel_wakes_wait`;
  `start_fetch_outside_a_job_is_not_allowed`; `an_unread_fetch_ends_with_the_job`;
  `presses_left_when_the_job_ends_reach_on_ui_in_order`; `a_job_that_never_waits_works_as_before`.
- [ ] **Step 2: Run** `cargo test -p dhruva-engine --test plugin_job_wait`. Expected: does not compile.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** it with `plugin_jobs`, `plugin_net`, `plugin_start_job`. Expected: PASS.
- [ ] **Step 5: Commit** "Plugins: a job can answer presses while it waits".

### Task 12: The weather plugin's buttons and panels (dhruva-weather)

**Needs:** Tasks 1, 2, 11.

**Files:** Create `crates/plugin/src/view.rs` (what shows, saved as
`view.json`), `crates/plugin/src/chart.rs` (buttons, What, Which). Modify
`offers.rs`, `plugin.rs`, `download.rs` (`HostNet` uses `jobs::fetch`),
`docs/user-guide.md`, `CHANGELOG.md`. Test: beside the code, with the kit.

**Interfaces — Produces:** panels `main` (menu; the Get form while nothing is
saved, else "Get another forecast" and Saved), `get`, `what`, `which` (all
three `menu: false`). Buttons `what`, `which`, and `get-here` (`outside-only`,
opens `get`, "No forecast here. Get it").

```rust
pub enum Group { Wind, Gusts, Waves, Rain, Pressure, Current }
pub struct View { pub source: Option<String>, pub group: Group,
    pub pressure_lines: bool, pub wind_colours: bool }
/// The fields to draw. Waves is height (shading) and direction (arrows).
pub fn show_list(view: &View, saved: &[Dataset]) -> Vec<FieldShow>;
```

Copy, exactly: "Which forecast", "Pressure lines on top", "Barbs", "Colours",
"Get another", "Update GFS", "Delete GFS", "Delete GFS?", "Made", "Until".

- [ ] **Step 1: Failing tests:**
  - `one_model_shows_at_a_time`; `waves_is_height_and_direction`;
    `pressure_lines_go_over_any_group`.
  - `a_new_download_shows_itself`: GFS Gusts showing, ICON with gusts: ICON,
    Gusts. Without gusts: Wind. A current model: Current.
  - `wind_after_current_goes_back_to_the_model_before`: GFS, Current, Wind
    shows GFS, not a newer ECMWF.
  - `start_up_changes_nothing`, whatever order the forecasts load in.
  - `deleting_the_shown_model_shows_the_newest_left`; with none left no
    buttons and an empty `show`.
  - `the_buttons_say_what_and_how_old`: "Wind"; "GFS," and an age from the
    run, old after 24 h.
  - `choosing_current_without_a_current_model_offers_to_get_one`.
  - `a_model_has_one_row_with_made_until_and_the_wind_here`.
  - `delete_asks_first`; `an_opened_file_has_no_update`.
  - `gusts_during_a_download_shows_at_once` (the kit's hanging fetch).
- [ ] **Step 2: Run** `cargo test --workspace`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** again. Expected: PASS.
- [ ] **Step 5: Commit** "Weather: its own buttons and panels on the chart".

### Task 13: Say why, in the app (dhruva-nav)

From the end-to-end test. Both parts are for every plugin.

**Files:** Modify `crates/dhruva-engine/src/plugins/{net,supervisor,engine_api}.rs`,
`app/rust/src/api.rs`, `app/lib/map/chart_screen.dart`,
`app/lib/plugins/{panel_view,plugin_widgets}.dart`, the guide (the reasons
`fetch` gives). Test: `plugin_net.rs`, `plugin_panels.rs`,
`app/test/plugin_panel_test.dart`.

**Interfaces — Produces:** the panel list keeps the menu panels of a plugin
that stopped or was turned off by the engine, with its `state` and reason
(not of one the person switched off). `fetch` fails with
`unavailable("no internet")` when the name can't be looked up or the network
is unreachable, `unavailable("the request timed out")` for any time-out, the
connect one included, and `failed("could not connect")` otherwise.

Copy, exactly: "Weather has stopped" (the plugin's name), then "Storage on
this device is nearly full, so Dhruva stopped its plugins to keep the alarms
safe. Free up space and Weather starts again by itself." For any other
reason: the text of `stateText`, and a button "Plugins".

- [ ] **Step 1: Failing tests:** `a_low_disk_keeps_the_menu_row_with_its_reason`;
  `it_comes_back_by_itself_with_room`; `a_silent_connect_is_a_time_out`;
  `no_name_lookup_is_no_internet`; `a_refused_connect_is_neither`; and in the
  app, over `eachVariant`: `an open panel turns into the reason when its
  plugin stops`, with no control left to press; `a press that crossed the
  stop shows the reason, never "invalid input"`; `the menu row opens the
  reason`; `the panel comes back when the plugin does`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** The 512 MB and 768 MB limits do not change.
- [ ] **Step 4: Run** the three files. Expected: PASS.
- [ ] **Step 5: Commit** "Plugins: a stopped plugin says why".

### Task 14: Plain errors, a quick no, and Resume after a kill (dhruva-weather)

**Needs:** Task 13's reasons for the last run; the tests use the fake net.

**Files:** Modify `crates/plugin/src/{download,datasets,panel,plugin}.rs`,
`crates/sources/src/reply.rs`.

**Interfaces — Produces:** `request.json` in a download's folder, written
before its first fetch (`model`, `run`, `area`, `days`, `wind_only`). A folder
with it and no index is still a download to resume. `Partial` gains
`request: Option<Request>`.

| What happened | What it says |
|---|---|
| `no internet` | "No internet" |
| Time-out, or could not connect | "NOAA is not answering" |
| 429, 403 | "NOAA is busy. Try again in a few minutes" |
| 500 to 599 | "NOAA has a fault. Try again later" |
| A download that can't be read | "The file from NOAA is damaged" |
| An opened file that can't be read | "This file is damaged" |
| An opened file with nothing we show | "No weather in this file that Dhruva can show" |

Each is followed by "Still showing the one 31 h old." when one shows. The
name is the server's or model's short name, as in Task 8.

- [ ] **Step 1: Failing tests:** one row of the table each; `a_silent_server_gives_up_after_one_time_out`
  (nothing has arrived in this download: no second try);
  `silence_part_way_is_tried_once_more`; `a_server_fault_keeps_the_parts_for_resume`;
  `after_a_kill_the_panel_has_the_area_and_resume`: files as a kill leaves
  them, then a fresh start: same area, days and model in the panel, Resume
  fetches only what is missing; `parts_from_0_1_1_without_a_request_are_dropped`;
  `the_area_and_model_last_used_come_back_after_a_restart`.
- [ ] **Step 2: Run** `cargo test --workspace`. Expected: FAIL.
- [ ] **Step 3: Implement.** With `jobs.wait` (Task 11), the job's text turns
  to "Waiting for NOAA" after 10 s of silence.
- [ ] **Step 4: Run** again. Expected: PASS.
- [ ] **Step 5: Commit** "Weather: plain errors, and Resume after a restart".

### Task 15: The first rule, in the API and in tests (dhruva-nav)

**Files:** Modify `crates/dhruva-plugin-api/wit/*` and `Cargo.toml`,
`crates/dhruva-plugin-{protocol,host,sdk,testkit}`,
`crates/dhruva-engine/src/plugins/{package,supervisor,engine_api,net,storage}.rs`,
`plugins/`, `app/lib/plugins/plugin_widgets.dart`, `docs/user/weather.md`,
`docs/plugins/writing-a-plugin.md`, the CI workflow.
Create: `scripts/check-plugin-independence.sh`.
Test: `crates/dhruva-plugin-host/tests/versions.rs`, `plugin_install.rs`,
`plugin_net.rs`, `plugin_storage.rs`, `app/test/no_plugins_test.dart`.

**Interfaces — Produces:** package `dhruva:plugin@0.2.0`, `SUPPORTED_API` and
`API_VERSION` 0.2.0; while the major is 0 a different minor is refused both
ways. `host-error` gains `offline`, `timed-out`, `no-room`, `not-found`, used
wherever the host now says it in words (`fetch`, `storage`, picked files);
`unavailable` and `failed` keep their text for logs only.

Copy, exactly, for a plugin that does not fit this app: "Routing needs an
update to work with this version of Dhruva." (the plugin's name). At install
of an older one: "This plugin was made for an older Dhruva. Get a newer
version of it."

- [ ] **Step 1: Failing tests:**
  - `versions.rs`, small components in WAT: a 1.0 plugin loads on a 1.1 host;
    a 1.1 plugin that uses nothing new loads on 1.0; one that uses a new
    function is refused; 0.1 on 0.2 is refused.
  - `a_plugin_that_no_longer_fits_stops_alone`: two installed, one built for
    0.1.0, the app started: the other runs; the old one has its Menu row by
    its name (it never loaded, so it offered no panel) with the reason; its
    data folder and settings are untouched; no strike.
  - `a_plugin_update_leaves_the_other_running`: a job, a panel and shown
    fields of the other are as before.
  - `no_plugins`: chart, Menu, Charts sheet, a tap on the chart and Settings
    over `eachVariant`: no plugin row, button, switch or time bar.
  - one test each for the four errors.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** `check-plugin-independence.sh` fails on
  `org.dhruva.weather`, `org.dhruva.routing`, and the words weather, forecast
  and routing in `app/lib`, `app/rust/src`, `crates/*/src`, the WIT, and on the
  first two in `app/test` and `crates/*/tests`. Allowed, listed in the script
  with the reason: nothing but doc comments that give an example. Tests use
  made-up plugins ("Harbours", "Buoys"). The by-hand weather check in
  `app/integration_test/e2e` moves to dhruva-weather's docs or takes the
  plugin's id from the command line.
  `RESERVED_NAMES` in `package.rs` loses "weather", "weather routing" and
  "routing" (the user, 2026-12-29); the app's own words stay reserved. In
  their place: a package whose name (case and spaces folded) is that of an
  installed plugin with another id is refused: "You already have a plugin
  called Weather." Tests: `a_name_in_use_by_another_plugin_is_refused`, an
  update of the same id is not; `weather_is_a_free_name_with_none_installed`.
  The reserved ids (`org.dhruva.*`) and their key do not change.
- [ ] **Step 4: Guide.** It opens with "The rules": all eight of spec §0, in
  a line or two each, without the "Today" column. Under the first, one thing
  to do for each of its points: read by quantity and never by publisher; say
  what is missing; match on error cases and never on text; do not rely on
  order; keep working when a permission or a field goes. Say that
  `list-fields` promises no order. Under the seventh: not in force until 1.0.
  Test for rules 2 and 8: `removing_a_plugin_takes_its_buttons_and_panel`
  with its panel open; `an_alarm_closes_a_panel_opened_from_a_button`.
- [ ] **Step 5: Run** the new tests, the script, the licence check and the
  test kit. Expected: PASS.
- [ ] **Step 6: Commit** "Plugins: nothing is tightly coupled". Do this before
  Tasks 4 and 6, so the script holds for them.

### Task 16: Weather on its own feet (dhruva-weather)

**Needs:** Task 15.

- [ ] **Step 1: Failing tests:** `errors_are_matched_by_case`: each of the
  four with its text changed to "x" gives the same words on screen;
  `works_without_the_routes_permission` (no "Around route", all else the
  same); `another_plugins_fields_change_nothing`: a made-up plugin publishes
  a newer "GFS" wind, and the lists, the buttons and `show` are unchanged.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** `api = "0.2.0"` in `plugin.toml`, the plugin's
  own version to 0.2.0. No `contains(` or `starts_with(` on a host message is
  left.
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS. PR B opens
  after Task 19.
- [ ] **Step 5: Commit** "Weather: no reliance on the app's words".

### Task 18: The chart says when the data has ended (dhruva-nav)

From the end-to-end test: #228, #229 parts 2 and 3, #227. For every plugin.
No change to the plugin API.

**Files:** Modify `crates/dhruva-engine/src/plugins/{fields,mod,supervisor}.rs`
(or where `shown_areas` is), `app/rust/src/api.rs`, then generate;
`app/lib/plugins/{time_bar,notice_banner,panel_widgets}.dart`,
`app/lib/map/chart_screen.dart`, `docs/plugins/writing-a-plugin.md`.
Test: `plugin_shown.rs`, `plugin_panels.rs`, `app/test/time_bar_test.dart`,
`chart_buttons_test.dart`, `plugin_panel_test.dart`.

**Interfaces — Produces:** in the engine, not in Dart:

```rust
pub struct FieldGap { pub plugin: String, pub plugin_name: String,
    /// Empty: nothing the plugin shows has data at this time.
    pub quantities: Vec<Quantity>,
    /// The last time with data, or the first when `before`. UTC ms.
    pub edge_ms: i64, pub before: bool }
/// Fields that are on, whose area holds the place, and that have no data at
/// the time. One quantity counts as a gap only when none of its fields there
/// has data then. With no field at the place, all that are on count.
pub fn field_gaps(&self, lat: f64, lon: f64, time_ms: i64) -> Vec<FieldGap>;
```

The words are a line across the top of the time bar, at the chart's lower
edge, in the caution colour with the warning icon, one line per plugin. The
time bar is there whenever a field is on and never makes way, so the line
stays in a route edit, a pick, and on a chart too low for buttons. A tap
opens the plugin's menu panel (a plugin with none: no tap).

Copy, exactly: "Weather: no data after Fri 12:00"; "Weather: no wind data
after Fri 12:00"; "Weather: no data before Sun 06:00". "Weather" is the
plugin's name, "wind" the app's own name of the quantity.

- [ ] **Step 1: Failing tests:**
  - engine: `a_run_out_field_is_a_gap`; `wind_ended_but_waves_go_on`;
    `an_older_run_that_still_reaches_is_no_gap`; `the_area_at_the_place_counts`:
    two areas, the one here has ended and the other has not;
    `before_the_first_step`; `a_switched_off_plugin_has_no_gap`.
  - app, over `eachVariant`: `five days on, the chart says the data has
    ended`, right after the start and with no touch; `the line comes by itself
    when the last step passes`; `it stays in a route edit and on a low chart`;
    `the line opens the plugin's panel`; `with data there is no line`.
  - `outside-only counts only fields with data at the chart time` when some
    have it. With none, it goes by place alone, as now.
  - `the full-disk notice goes when there is room again` (#229):
    `check_disk` tells the app that its notice is over, and `NoticeCenter`
    drops it only if it is still the one on show. A plugin's own notice stays.
  - `a notice from Dhruva is not headed twice`: "Plugins stopped: the disk is
    nearly full", not "Plugins: Plugins stopped…" (#229).
  - `no grey in a plugin panel at Night`: the drop-down's line, arrow, open
    list and its off state take the theme's colours (#227). Test every kind
    of node, not the drop-down alone.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** Gaps are worked out again each minute, on a
  change of chart time or fields, and when the chart comes to rest.
- [ ] **Step 4: Run** the files above. Expected: PASS.
- [ ] **Step 5: Commit** "Plugins: the chart says when the data has ended".
  Closes #227, #228 and #229.

### Task 19: What is left of the failure words (dhruva-weather)

From #228 and #230.

**Files:** Modify `crates/plugin/src/{download,panel,chart,plugin}.rs`,
`crates/sources/src/reply.rs`, `docs/user-guide.md`.

| What happened | What it says |
|---|---|
| A web page came, not a forecast | "NOAA sent a web page, not a forecast. If this Wi-Fi needs a sign-in, do that first" |
| Could not connect (not a time-out, not offline) | "Can't reach NOAA. If this Wi-Fi needs a sign-in, do that first" |
| 500 to 599 | "NOAA has a fault. Try later, or another model" |

These replace the rows of Task 14's table. Most sign-in pages can't answer
for a secure address, so they show up as "could not connect": both rows need
the hint. The page's own title is not shown.

- [ ] **Step 1: Failing tests:**
  - one per row; a page is a page whatever its status is (200, 403, 511).
  - `an_ended_forecast_offers_update_first`: when the shown model has no data
    now, the menu panel starts with "GFS ended Fri 12:00" and "Update GFS";
    after the update both are gone. Task 18's line opens this panel.
  - `two_areas_of_one_model_can_be_told_apart`: in Saved each says "Around"
    and the middle of its area (a `position` cell). In Which the one row
    says "2 areas", and the question is "Delete GFS, 2 areas?".
- [ ] **Step 2: Run** `cargo test --workspace`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** again. Expected: PASS.
- [ ] **Step 5: Commit** "Weather: say when a forecast has ended".

### Task 10: On the emulator

Step 1: the app and weather only.

- [ ] The app alone, with no plugins: nothing of weather, no gaps.
- [ ] Update from the draft release with the old Routing installed: Routing
  says it needs an update, its boats are kept, saved routes work, and Weather
  works beside it.
- [ ] Rebuild the weather plugin and the app. Run the end-to-end rig with
  `--flow` (N1 to N11 and the shared cases), after the additions below.
- [ ] Install the "Harbours" sample beside it: both sets of buttons fit, and
  neither plugin's switch touches the other.
- [ ] By touch: first forecast in three taps; pan to an edge and get more;
  switch models; update with the network cut half way; delete; Night; both
  sizes; anchor strip up; Gusts
  while a download runs; turn Weather off, remove it and install it again
  while "Harbours" runs.
- [ ] The faults the first test found: storage under 512 MB with the panel
  open; a silent server (an answer within 35 s); no internet; a 500 and a 429
  from each server; a damaged file; the app killed during a download; an area
  across the date line, drawn, downloaded and shown on both sides.
- [ ] The forecast has run out: the phone's clock five days on. The chart
  says so at once, and the line leads to Update. The same with only the wind
  run out (#228).
- [ ] Added to the rig (`flow.py`; checked against N1 to N11 on 2026-12-29):
  - No case yet: the app with no plugins; the update from the draft release
    with the old Routing; "Harbours" beside Weather; Gusts during a download;
    delete; remove and install again; the anchor strip up, and man overboard
    while Get forecast is open; Around route; the ended forecast; two areas
    of one model; the shown model and quantity after a restart.
  - Left out by `--flow`, and needed in the new screens: C1 (all 11 models,
    a Current one too), C3 (tiny area), F2 (each quantity with its scale,
    barbs and colours, pressure lines), Day and Dusk of F5 in both sizes.
  - Too loose: N2 notes the box sent and must check it; N3 is NOAA only, add
    ECMWF; N9 must get the new forecast and see both edges; D5 has no limit
    of 35 s; D7 has no 429 from grib.bosun.io; G5 checks only the age.
    E4 looks for Resume but not that the area is the same, and never presses it.
  - Old words: D5 waits for "No answer", now "is not answering"; F6 waits for
    "Weather here", now the plugin's name.
- [ ] Put the screenshots beside the prototype, fix what differs, and give
  the user the APK and the weather plugin file.

### Task 17: Prove rule 7 when the API is frozen (dhruva-nav)

Not now: with the change to 1.0.0, before the release.

- [ ] Keep a copy of the 1.0 WIT and a small plugin built with it in the
  repo. CI fails if a type or function in the copy changed or went, and if
  the old plugin no longer loads and runs its panel, button, field and job.
- [ ] Never rebuild that plugin. Each later 1.x adds one of its own.
