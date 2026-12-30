<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Charts panel, Chart settings and My charts Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Charts panel that only shows and hides the charts on the screen,
with chart settings, chart files, tides and plugin settings each in their own
place, and a chart order the app keeps by itself.

**Architecture:** The engine decides the order, what is on the screen and what
is hidden; the app only shows it. The order change lands first and alone,
because it changes what people see at sea. Then the saved orders and groups
go, then the app's pages move one by one.

**Tech Stack:** Rust 2024, `flutter_rust_bridge` 2.13.0, Flutter, `flutter_map`.

**Spec:** `docs/superpowers/specs/2026-12-30-charts-panel-design.md` and the
clickable version next to it (`…-mocks.html`). Read both.

Written against main 2f095be. **Not to be built until Sunay says so.**

## Global Constraints

- Words come from the spec, then the clickable version. Button labels are one
  or two words. Plain short English.
- Sizes only from `DhruvaSizes.of(context)`; tap targets at least 40 px, 48 in
  Comfortable. Colours only from the theme. No white at night.
- MOB and the safety strips stay on every page and panel.
- Both sizes, Linux and Android, Day, Dusk and Night, and 200 % text on
  360 × 640 with no overflow, for each page touched.
- No change to `crates/dhruva-plugin-api`, and none to what
  `plugins/chart_query.rs` answers.
- Failing test first. Run only the tests of the files you touch;
  `flutter test -j 1`. No real chart files or pictures of them in the repo.
- Keep each `Key` that still names the same control. Delete code and tests
  that nothing uses any more; move the checks that still apply.

## Review Focus

- CM93 that has only a coarse cell under a too rough KAP: the KAP stays on
  top. (Task 2)
- The first start after the update is cut short, the data file is read-only,
  or a scan is still running: the old group still holds, nothing is lost, and
  the next start finishes it. (Task 3)
- A folder with thousands of charts, and a view of the whole world: the panel
  stays quick and the list is lazy. (Tasks 4 and 5)
- An overlay pack that is mostly clear (sea marks only) lies over a chart: the
  chart below never says "Under …". (Task 4)
- The safety depth was lost, or a typed depth is out of order when the panel
  is closed by a tap on the map or by MOB: the person is told what is in
  force. (Task 6)

## Order and pull requests

1. **Chart order:** Tasks 1 and 2. Alone, checked on real charts, merged first.
2. **Saved orders and groups:** Tasks 3, 4 and 5 together, because the old
   panel cannot show what Task 3 leaves behind.
3. **Pages:** Tasks 6, 7 and 8. They can be separate; the panel's rows for
   them go with the task that gives each its new place, so nothing is ever
   without a home.
4. Task 9 closes.

---

### Task 1: A KAP's scale from its picture

**Files:** modify `crates/dhruva-charts/src/bsb.rs`; test
`crates/dhruva-charts/tests/bsb.rs`.

**Produces:** `fn scale_or_picture(header: u32, metres_per_dot: f64) -> u32`,
private to `bsb.rs`; `ChartInfo::scale` of a KAP is its answer. Constants
`DOT_M: f64 = 0.0002`, `SCALE_OFF: f64 = 10.0`.

- [ ] Tests: header 0 (and a missing `SC`) with 10 m per dot gives 50,000;
  header 25,000 with 5 m per dot (25,000) stays; 25,000 with 2.26 m per dot
  stays; 1,000 with 500 m per dot gives 2,500,000; a dot size that is not
  finite or not above 0 keeps the header, or 100,000,000 when that is 0.
- [ ] Test: a chart list saved before this change reads the new scale once
  (raise the list's version in `chart_list.rs`).
- [ ] Implement. Metres per dot: the chart's own geo-reference at its middle,
  one dot east and one south, the larger. A failing reference keeps the header.
- [ ] `cargo test -p dhruva-charts`, clippy and fmt pass; commit.

### Task 2: Ties and charts that are too rough

**Files:** modify `crates/dhruva-charts/src/quilt.rs`, `render.rs`, `cm93.rs`;
`crates/dhruva-core/src/geo.rs` (`RasterClip`); `crates/dhruva-s52/src/build.rs`,
`pick.rs`; `crates/dhruva-engine/src/engine.rs` (`load_vector_cells` and the
callers that build a request). Test each crate's `quilt.rs`, `render.rs`,
`cm93.rs`, `build.rs`, `pick.rs`, and `crates/dhruva-engine/tests/cm93.rs`.

**Produces:**
- `pub const TOO_ROUGH: f64 = 4.0;` and
  `pub fn too_rough(scale: u32, z: u8) -> bool` in `quilt.rs`
  (`f64::from(scale) > TOO_ROUGH * view_scale(z)`).
- `pub(crate) fn draw_key(info: &ChartInfo, overlay: bool, z: u8) -> (u8, Reverse<u32>, Reverse<u64>, PathBuf)`,
  the one sort key of `Quilt::select`, `render_png_full`, `render_band_png_full`
  and `render_overlay_png`. First part: base map 0; too rough KAP, ENC or pack
  1; CM93 1; pack 2; KAP and ENC 3; overlay 4. Then scale, coarse first; then
  area, larger first (square metres, 180° safe); then path.
- `RasterClip` gains `chart_scale: u32` (the raster's real scale, where
  `scale` may be a rank) and `rough: bool`.
- `Cm93Tile` gains `scales: Vec<u32>`, the level's scale of each cell. The
  builder and pick requests gain `cell_scales: Vec<u32>`, as `cell_ranks`.

**The rule in the builder and in `pick`:** a raster with `rough` cuts a CM93
cell only when `chart_scale < cell_scale`. A raster without it cuts as today.
In `load_vector_cells` a too rough ENC takes its place among the CM93 cells by
scale; every other ENC stays above them.

- [ ] Quilt tests: at zoom 8 a 1:10,000,000 chart is too rough and at zoom 7
  it is not; the same for 1:100,000 at 15 and 14; two packs of one scale give
  the smaller last whatever order they come in, also over 180°; equal in all,
  the order is by path.
- [ ] Render tests on a hand-made KAP over a hand-made CM93 set: below the
  limit the KAP shows; past it CM93 shows; past it, outside CM93's cells, the
  KAP shows and no pixel is bare; where CM93 has only a cell coarser than the
  KAP, the KAP shows.
- [ ] The same with a too rough KAP over a base-layer pack, with a hole in the
  pack: the KAP shows in the hole.
- [ ] A too rough ENC goes under a finer CM93 cell and over a coarser one. An
  ENC that is not too rough stays above both. An overlay pack is on top in
  each case.
- [ ] Every tile of one zoom gives the same order: neighbouring tiles at 0°,
  45° and 70° N.
- [ ] `pick` at a point answers from the chart that is drawn there, on both
  sides of the limit.
- [ ] A route check over the same charts gives the same answer as before.
- [ ] With no CM93, no base pack and no equal scales, the existing render tests
  pass unchanged.
- [ ] Implement; the tests of the four crates pass; commit.
- [ ] Look at real charts (`DHRUVA_TEST_CHARTS`, `DHRUVA_TEST_CM93`): a rough
  chart, a set of KAPs and CM93 over one harbour, zoom 6 to 18, Day and Night,
  and one place near 60° N. Check that a CM93 cell with an unfilled patch does
  not let a stretched KAP show through in a way that misleads; if it does, cut
  the KAP by the CM93 cells' coverage. Settle `TOO_ROUGH`. Time a tile before
  and after (`--release`): no more than 5 % slower.

### Task 3: Clear saved orders and groups

**Files:** create `crates/dhruva-engine/src/chart_tidy.rs`; modify `engine.rs`
(`Charts`, `ranks_and_bands`, `save_switch`, scan end), `store.rs`; delete
`folder_order.rs`. Test: create `crates/dhruva-engine/tests/chart_tidy.rs`;
delete `tests/folder_order.rs`.

**Produces:**
- `Engine::take_chart_notice(&self) -> Option<ChartNotice>`, with
  `enum ChartNotice { OrderCleared, GroupCleared }`; one at a time, the order
  first, each once.
- `Store::tidy_charts(&self, off: &[PathBuf]) -> Result<()>`: in one
  transaction writes `charts_off` and deletes `chart_folder_order`,
  `chart_group_active`, `chart_groups_auto` and `hidden_charts`.
- `Engine::set_chart_on(&self, path: &Path, on: bool) -> Result<()>` and
  `Engine::set_folder_on(&self, folder: &Path, on: bool) -> Result<()>`: the
  map's middle and "only chart here" go.

It runs when a scan has ended and one of the four settings is there:
`off = off ∪ hidden ∪ (charts not in the group)`. The keys being gone is what
says it is done, so there is no flag. A start with an unreadable group is as
with no group.

- [ ] Tests, each with a restart after it: a saved order is gone and the order
  is the app's own; a picked hand-made group, with an exclusion, draws the same
  charts before and after; the same for a group of one folder; a group with no
  chart left; no group and no order says nothing and writes nothing; hidden
  charts are off.
- [ ] Failure tests: the save fails, or the engine closes before the scan
  ends: the group still holds, no notice, all four settings are there, and the
  next start does it.
- [ ] Tests: the last chart in view goes off; a new file in a folder that is
  wholly off starts off; in a folder partly off it starts on.
- [ ] An anchor watch that is armed stays armed over the first start.
- [ ] Implement. The three bands that apply with no saved order are the only
  ones left; `QuiltSettings::rank`, `RasterClip::rank`, `cell_ranks` and
  `QuiltSettings::group` go. The `chart_groups` table stays, unread.
- [ ] `cargo test` of the crates touched; commit.

### Task 4: What is on the screen

**Files:** modify `engine.rs` (`charts_here`, `ChartHere`, `ChartHereState`,
`view_coverage`), `app/rust/src/api.rs`, `app/lib/engine/engine_api.dart`,
`app/packages/dhruva_fakes/lib/fake_engine_api.dart`; test
`crates/dhruva-engine/tests/engine.rs`, `app/test/engine_api_test.dart`.

**Produces:**
- `Engine::charts_here(&self, view: ViewArea) -> Vec<ChartHere>`: every chart
  whose box touches the view, in the order drawn, top first. The charts of a
  folder are together, at the place of its top one. Hidden charts keep the
  place they would have.
- `ChartHereState { On, ZoomIn, Off }`. `folder_holds_last` goes. `ChartHere`
  gains `place: Option<String>`.
- `Engine::charts_under(&self, view: ViewArea) -> HashMap<PathBuf, PathBuf>`:
  a chart that is drawn and seen nowhere in the view, and the folder that
  covers most of it. In Dart `Future<Map<String, String>> chartsUnder(...)`,
  off the UI thread; an older answer that comes late is dropped.
- `ViewCoverage::Off` when every chart that touches the view is off.

"Under" is sampled on 12 × 20 points of the view. A chart covers a point when
its `coverage()` holds it. A pack covers it only when the pack has a tile there
and that dot is opaque.

- [ ] Tests: a chart in a corner of the view is listed; none outside; hidden
  charts keep their place; the order equals that of `draw_key`; charts across
  180°.
- [ ] Tests for "under": wholly under an opaque pack; under a pack with clear
  tiles, no; under a pack with a hole, no; under a finer chart of its own
  folder, that folder; hidden or not drawn, no entry.
- [ ] 10,000 charts and the whole world in view: `charts_here` in under 20 ms
  in release.
- [ ] Implement, generate the bridge, update the fake; commit.

### Task 5: The panel

**Files:** rewrite `app/lib/map/chart_sheet.dart` (`ChartsPanel`); create
`app/lib/map/chart_folder_list.dart`; modify `chart_screen.dart` (the card, the
notices, the digit keys), `group_button.dart`; delete
`app/lib/settings/chart_groups_screen.dart` and `chart_group_edit_screen.dart`
(move `normPath` to `chart_dirs.dart`). Test `app/test/chart_sheet_test.dart`,
`chart_screen` tests.

**Consumes:** Task 4. The rows for Tides, plugins, Chart settings and credits
stay at the foot until Tasks 6 to 8 take them.

- [ ] Widget tests, from the spec's list: each small line and their order; one
  chart, no chevron; the switch on a folder partly hidden; the grey row; "All
  charts here are hidden" in the panel and on the map, and **Show**; "No charts
  here" and **Get charts**; charts that share a name; CM93's line; a folder
  that leaves the view while its charts are open goes back to the list; the
  list follows the map after 300 ms and keeps its scroll.
- [ ] Both notices show once, and **Charts** opens the panel.
- [ ] Tests for the floors in Global Constraints.
- [ ] Implement; commit.

### Task 6: Chart settings over the map

**Files:** create `app/lib/map/chart_look_panel.dart`; move the depth boxes of
`depths_page.dart` into `app/lib/settings/depth_boxes.dart`; delete
`depths_page.dart`, `detail_page.dart` and `depth_picture.dart`; modify
`settings_screen.dart`, `chart_screen.dart` (`_openDepths`). Test: create
`app/test/chart_look_panel_test.dart`, moving the checks of the pages it
replaces.

**Produces:** `class ChartLookPanel extends StatefulWidget`, with
`{required EngineApi api, required ValueListenable<MapCamera> camera, required VoidCallback onBack}`.

- [ ] Tests: all nine settings, in the spec's order, with today's defaults;
  each saves at once and the chart draws again; Depth numbers and the two
  rows under Text are greyed as today; both lines for picture charts and for
  the world map.
- [ ] Failure tests: a refused depth says why and what is in force; closing by
  Back, by a tap on the map and by MOB with a depth typed saves it or says "Not
  saved"; lost depths show on the strip and on the row in Settings, and the
  strip opens the panel.
- [ ] Implement; take the row out of the Charts panel; commit.

### Task 7: My charts, Settings and Tides

**Files:** rename `chart_settings_page.dart` to `my_charts_page.dart`
(`MyChartsPage`); modify `chart_folder_page.dart`, `settings_screen.dart`,
`settings_summary.dart`, `tides/tide_settings_screen.dart`. Tests of each.

- [ ] Tests: Settings lists Chart settings, My charts, GPS, Display, Tides,
  Plugins, About, each with its line ("Detail Standard · Safety depth 3 m",
  "3 folders", "On"); My charts has no Reload, Groups, Depths or Detail; a
  folder's page has no switches; a hidden folder says "Hidden", and **Show**
  goes there with the panel open; credits show for each downloaded pack that
  needs one; "Tides on the chart" is saved and works at once.
- [ ] Implement; take Tides and the credits out of the Charts panel; commit.

### Task 8: A plugin's settings in its own screen

**Files:** modify `app/lib/plugins/panel_view.dart`,
`plugin_settings_page.dart`; create `app/lib/plugins/plugin_layers_list.dart`
(the layer rows from `chart_sheet.dart`). Test `app/test/plugin_panel_test.dart`
and the tests of the Plugins pages.

- [ ] Tests with a made-up plugin, never Weather or Routing by name: the
  switch is first in the screen when on and when off; off, the screen opens
  from the Menu and the switch brings it back, also after a restart; a stopped
  plugin's screen says so and still has the switch; **Layers** only when it has
  layers, with on, off and opacity; **Settings** only when it declares a form;
  its page under Plugins has none of the three; a plugin with no Menu panel has
  them there.
- [ ] Nothing else in the app shows or sets them: no plugin row in the Charts
  panel.
- [ ] A field, a layer and a chart button go and come with the switch, and the
  time bar follows.
- [ ] Implement; take the plugin rows out of the Charts panel; commit.

### Task 9: Clean up

- [ ] Remove the engine and bridge calls with no caller left: groups, folder
  order, `take_group_notice`, `group_covers`, `set_chart_hidden`,
  `any_chart_switched` if replaced. Test: a data file from before this work
  opens, and an old group or order in it does no harm.
- [ ] `docs/user/charts.md` and the pages on tides, plugins, weather and
  routing: the new places, no groups, no dragging, the order in five lines.
- [ ] Run the whole suite once; review the branch against the spec; try it in
  the real app on a phone and on Linux, from a data file with a saved order and
  a picked group.
