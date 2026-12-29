<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Weather flow Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** From the chart to wind on it in three taps, with what shows and
which forecast chosen on the chart itself.

**Architecture:** The engine stores one weather view and derives which field
layers are on. The app draws the buttons, sheets and frame from it. The
weather plugin's panel shrinks to a short form that marks items with display
hints; Routing follows the list order. No WIT type changes.

**Tech Stack:** Rust 2024, `flutter_rust_bridge`, Flutter, `flutter_map`, the
plugin SDK.

**Spec:** `docs/superpowers/specs/2026-12-29-weather-flow-design.md` and its
prototype `…-mocks.html`. Read both.

## Do not start before

- dhruva-nav PR #221 and dhruva-weather PR #4 are merged. Task 1 replaces
  #221's `first_wind`; Task 7 builds on #4's smallest area.

If names below moved, follow the code.

## Pull requests

- **A** dhruva-nav, Tasks 1–6. **B** dhruva-weather, Tasks 7–8. **C**
  dhruva-routing, Task 9. Then Task 10 on the emulator with all three. A
  works with the old plugin, and B with the old app (hints are ignored).

## Global Constraints

- All choosing logic in Rust; Dart shows and asks.
- No change to any WIT record, enum or variant, or to the protocol version.
- Hints: name up to 32 bytes, value up to 64. A panel must make sense with
  every hint ignored.
- Hint names, exactly: `area`=`view`, `close`=`start`, `forecast-update`,
  `forecast-delete`, `forecast-delete-yes`, `forecast-delete-no`.
- Tap targets 48 px Comfortable, 40 px Compact, from `DhruvaSizes`. No
  hard-coded sizes.
- No safety strip, SIMULATOR banner or MOB button is ever hidden or covered.
- No white at Night. Widget tests use `eachVariant`
  (`app/test/plugin_ui_support.dart`), plus Dusk for new widgets.
- Failing test first. Never edit generated files by hand.
- Old after 24 h (`staleRunHours`), counted from the run.

## Review Focus

1. Moving the chart and pressing Get at once: the box sent is the one framed
   at the press, not the one before (Task 5).
2. An update that fails, is cancelled or keeps only some steps: the old
   forecast stays saved and shown (Task 8).
3. Start-up republishes saved forecasts in any order: the shown model and a
   "hidden" choice do not change (Task 1).
4. Deleting the forecast that is showing: another shows, or the time bar and
   buttons go, and chart time returns to now (Tasks 1 and 4).
5. A small window with MOB, anchor and GPS strips up: weather buttons go,
   strips stay (Task 4).

---

### Task 1: The weather view in the engine

**Files:**
- Create: `crates/dhruva-engine/src/plugins/weather_view.rs`
- Modify: `crates/dhruva-engine/src/plugins/field_render/mod.rs`
  (`field_entries`, `pin_source`, remove `first_wind`),
  `crates/dhruva-engine/src/plugins/store.rs`,
  `crates/dhruva-engine/src/plugins/supervisor.rs`
- Test: `crates/dhruva-engine/tests/plugin_weather_view.rs`

**Interfaces — Produces:**

```rust
pub enum WeatherGroup { Wind, Gust, Waves, Rain, Pressure, Current }
pub struct WeatherModel {
    pub publisher: String, pub source: String,
    pub dataset: String,            // newest readable run
    pub run_ms: i64, pub until_ms: i64,
    pub areas: Vec<Bbox>,           // all its runs, date-line parts apart
    pub groups: Vec<WeatherGroup>,
    pub stopped: bool,
}
pub struct WeatherView {
    pub models: Vec<WeatherModel>,  // shown first, then newest run
    pub shown: Option<(String, String)>, // publisher, source
    pub group: WeatherGroup,
    pub pressure_lines: bool,
    pub wind_look: FieldLook,       // Barbs or Shading
    pub hidden: bool,
}
impl Engine {
    pub fn weather_view(&self) -> WeatherView;
    pub fn show_weather_model(&self, publisher: &str, source: &str) -> Result<()>;
    pub fn show_weather_group(&self, group: WeatherGroup) -> Result<()>;
    pub fn set_pressure_lines(&self, on: bool) -> Result<()>;
    pub fn set_wind_look(&self, look: FieldLook) -> Result<()>;
    pub fn set_weather_hidden(&self, hidden: bool) -> Result<()>;
}
```

The view is one row in a new table `weather_view` in the plugin store. A
layer is on when its publisher and source are the shown ones and its quantity
is in the group: Waves is `WaveHeightM` (Shading) and the wave direction
(Arrows); Pressure is `PressureMslPa` (Isolines), also on when
`pressure_lines` is set and the group is not Pressure. `field_choices` keeps
only looks; its on column is no longer read.

- [ ] **Step 1: Write the failing tests** (rig as in `plugin_field_render.rs`)
  - `one_model_shows_at_a_time`: publish wind for "GFS" and "ECMWF";
    `show_weather_model` for each in turn; exactly one wind layer is `on`.
  - `a_new_download_shows_itself`: showing GFS Gust, a job publishes ICON
    with gust: shown is ICON, group Gust. Without gust: group Wind.
  - `a_current_model_shows_current_and_back`.
  - `a_download_brings_hidden_weather_back`: hidden, then a job publishes:
    `hidden == false`.
  - `start_up_changes_nothing`: GFS shown and `hidden == true`; restart the
    engine; republish ECMWF then GFS from the plugin's start: same view.
  - `deleting_the_shown_model_shows_the_newest_left`, and with none left
    `shown == None` and no layer on.
  - `waves_is_height_and_direction`, `pressure_lines_go_over_any_group`.
  - `an_old_store_with_two_layers_on_shows_the_newest` (migration: the newest
    run among layers that were on; none on and none ever chosen: newest wind;
    all switched off by hand: hidden).
- [ ] **Step 2: Run** `cargo test -p dhruva-engine --test plugin_weather_view`.
  Expected: does not compile, no `weather_view`.
- [ ] **Step 3: Implement.** A publish counts as a download when the
  publisher has a job running that a press started; anything else (start-up)
  leaves the view alone, except that with `shown == None` and not hidden the
  first model shows. Every setter sends `Cmd::FieldLayerChanged`.
- [ ] **Step 4: Run** the new test, `plugin_field_render`, `plugin_fields`
  and `plugin_chart_time`. Expected: PASS. Tests that switched two models on
  with `set_field_layer` now use the view; `set_field_layer` is removed with
  its last caller in Task 4.
- [ ] **Step 5: Commit** "Weather: the engine keeps what shows, one forecast at a time".

### Task 2: List order for plugins

**Files:** Modify `crates/dhruva-engine/src/plugins/supervisor.rs`,
`crates/dhruva-engine/src/plugins/fields.rs` (`list`),
`crates/dhruva-plugin-api/wit/host.wit` and `reserved.wit` (comments only),
`crates/dhruva-plugin-testkit`, `docs/plugins/writing-a-plugin.md`.
Test: `crates/dhruva-engine/tests/plugin_fields.rs`.

**Interfaces — Consumes:** `weather_view().shown`. **Produces:** `list-fields`
gives the shown source's fields first, then newest `run-time-ms`, then id.

- [ ] **Step 1: Failing tests:** `the_forecast_on_the_chart_is_listed_first`
  (older GFS shown, newer ECMWF saved: first field's source is GFS; hidden:
  ECMWF first); `choosing_another_forecast_tells_readers` (a reader with
  `fields-read` that wants `fields-changed` gets one event after
  `show_weather_model`).
- [ ] **Step 2: Run** `cargo test -p dhruva-engine --test plugin_fields`. Expected: both FAIL.
- [ ] **Step 3: Implement,** write the order into the comment on
  `list-fields`, add the case to `fields-changed`'s comment, and list all six
  hints in the guide's "Display hints" with one line each.
- [ ] **Step 4: Run** it again, and the testkit tests. Expected: PASS.
- [ ] **Step 5: Commit** "Plugins: the forecast on the chart is listed first".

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

### Task 4: The two buttons and their sheets

**Files:**
- Modify: `app/rust/src/api.rs` (DTOs `WeatherViewDto`, `WeatherModelDto`,
  `WeatherGroupDto`; the six functions; `UiNodeDto` gains
  `hints: Vec<UiHintDto>`, `UiHintDto { name: String, value: String }`), then `flutter_rust_bridge_codegen generate`
- Modify: `app/lib/engine/engine_api.dart`, `app/packages/dhruva_fakes/`
- Create: `app/lib/plugins/weather_buttons.dart` (buttons, scale, "No
  forecast here"), `app/lib/plugins/weather_sheets.dart` (What and Which),
  `app/lib/plugins/weather_edge.dart` (dotted outline layer)
- Modify: `app/lib/map/chart_screen.dart`, `app/lib/map/chart_sheet.dart`,
  `app/lib/plugins/time_bar.dart` (visible from the view); delete
  `field_layer_row.dart`
- Test: `app/test/weather_buttons_test.dart`, `app/test/chart_sheet_test.dart`

**Interfaces — Produces:** `WeatherController(api)`: `view`, `modelHere(LatLng)`,
`showModel`, `showGroup`, `hide`, `refresh` (on `fieldsChanged`);
`pressHinted(String name, String value)`, which finds the button with that
hint in the publisher's panels and sends `pluginUi(..., press)`, or returns
false when there is none.

Copy, exactly: "No forecast here. Get it", "Show on the chart", "Which
forecast", "Pressure lines on top", "Hide weather", "Get another", "Update
GFS", "Delete GFS?", "Made Tue 09:00, 6 h old. Until Sun 09:00".

- [ ] **Step 1: Failing widget tests,** each over `eachVariant`:
  - `the buttons name what shows and its age` ("Wind", "GFS, 6 h old").
  - `over 24 h the age is in the caution colour`.
  - `picking a model calls showWeatherModel once and closes nothing`.
  - `values are at the boat, or mid-chart when the boat is outside`.
  - `mid-chart outside every area shows No forecast here`.
  - `no Update or Delete without the hinted buttons in the panel`.
  - `Delete asks, and Yes presses forecast-delete-yes`.
  - `with three strips on a small window the buttons go and strips stay`.
  - `Charts has one Weather switch, whatever is saved`.
  - `deleting the last forecast hides the bar and returns to now`.
- [ ] **Step 2: Run** `flutter test -j 1 test/weather_buttons_test.dart`. Expected: FAIL.
- [ ] **Step 3: Implement.** Values come from `weatherAt`-style sampling in
  Rust: add `weather_model_values(publisher, source, lat, lon)`; Dart only
  formats.
- [ ] **Step 4: Run** both test files and `time_bar` tests. Expected: PASS.
- [ ] **Step 5: Commit** "Weather: choose what shows, and which forecast, on the chart".

### Task 5: The chart is the area

**Files:**
- Create: `app/lib/plugins/view_area.dart`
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
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** While it is open a chart tap does nothing, and
  the weather buttons and job chips are hidden.
- [ ] **Step 4: Run** it with `plugin_panel_test.dart`. Expected: PASS.
- [ ] **Step 5: Commit** "Plugins: the chart's view as the area".

### Task 6: Close on start, Menu, and the tap

**Files:** Modify `panel_view.dart`, `chart_screen.dart`,
`map/chart_objects_sheet.dart`, `plugins/job_chips.dart`.
Test: `plugin_panel_test.dart`, `weather_buttons_test.dart`.

- [ ] **Step 1: Failing tests:** `a close=start button closes the panel when
  its job starts` and `stays open when no job starts` (the size ask);
  `Menu, Weather with a forecast opens the short sheet, without one the
  panel`; `a tap outside the forecast offers Get it for here`; `the "ready"
  chip of a forecast that now shows goes after 4 s; a failed one stays`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** A plugin is a weather plugin here when it
  published a field or its panel has an `area`=`view` item.
- [ ] **Step 4: Run** the full app suite once (`flutter test -j 1`), `flutter
  analyze`, and the Rust checks in CLAUDE.md. Expected: PASS. Open PR A.
- [ ] **Step 5: Commit** "Weather: three taps from the chart to wind".

### Task 7: The short panel (dhruva-weather)

**Files:** Modify `crates/plugin/src/panel.rs`, `panel/tests.rs`,
`crates/sources/catalogue.toml` (new `short` and `about` per model),
`docs/user-guide.md`, `CHANGELOG.md`.

**Interfaces — Produces:** panel ids `area` (hint `area`=`view`), `where`
(choice: "This view", "Around route"; only with an active route), `days`
(choice 2, 3, 5, 7, 10, cut to the model), `model`, `wind-only` (GFS only),
`download` (hint `close`=`start`, label "Get forecast, 0.3 MB"), `open-file`.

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

**Interfaces — Produces:** each saved row has `up-<id>` (hint
`forecast-update`=id) and `del-<id>` (hint `forecast-delete`=id), the ask
`del-yes-<id>` and `del-no-<id>` with their hints. The dataset index keeps
the request (`area`, `days`, `wind_only`); an opened file or an index without
one has no Update.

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
- [ ] **Step 4: Run** again. Expected: PASS. Open PR B.
- [ ] **Step 5: Commit** "Weather: update in one tap, plain words".

### Task 9: Routing follows the chart (dhruva-routing)

**Files:** Modify `crates/plugin/src/fields.rs` (`wind_choices`: keep the
host's order, drop `newest_first`), the wind line of the panel.
Test: beside the code.

- [ ] **Step 1: Failing tests:** `the_first_listed_wind_that_covers_the_start_is_used`
  (older first, newer second: the older); `a_pinned_choice_still_wins`;
  `the_panel_says_same_as_the_chart` when the used one is first in the list.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** The manifest has no lowest app
  version, so on an older beta the order is not promised. Say so in the
  release notes; 1.0 ships the app and both plugins together.
- [ ] **Step 4: Run** the workspace tests. Expected: PASS. Open PR C.
- [ ] **Step 5: Commit** "Routing: use the forecast on the chart".

### Task 10: On the emulator

- [ ] Rebuild both plugins and the app. Run the end-to-end rig's cases
  against the new flow, changing its steps where the screens changed.
- [ ] By touch: first forecast in three taps; pan to an edge and get more;
  switch models; update with the network cut half way; delete; Night; both
  sizes; anchor strip up; Routing after switching models.
- [ ] Put the screenshots beside the prototype, fix what differs, and give
  the user the APK and both plugin files.
