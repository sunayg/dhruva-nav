# Chart Groups, Scaling and Quilting Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add OpenCPN-style chart groups, per-chart usable scale ranges with quilting, a chart-detail setting and per-chart hiding to Dhruva.

**Architecture:**
- The chart crate gets a pure `quilt` module. Given the charts that intersect a tile, the tile's zoom and a `QuiltSettings` value (group, detail, hidden charts), it decides which charts that tile draws, using OpenCPN's rules applied per tile.
- The engine stores groups and settings in SQLite (schema v2). It rebuilds the renderer and sends `ChartsChanged` whenever these change, so cached tiles are dropped.
- The bridge and the Flutter app add a Settings editor and a group button on the chart screen.

**Tech Stack:** Rust (`dhruva-charts`, `dhruva-engine`, rusqlite, serde_json, uuid), flutter_rust_bridge 2.13.0, Flutter / flutter_map 8.4.0.

**Spec:** `docs/superpowers/specs/2026-12-20-chart-groups-and-quilting-design.md`; the parent spec is `docs/superpowers/specs/2026-12-19-dhruva-nav-design.md`.

## Global Constraints

- **Licence header:** every hand-written source file starts with `SPDX-License-Identifier: GPL-3.0-or-later`. Generated frb files are exempt.
- **Units:** suffixes `_nm/_kn/_deg/_m`; 1 nm = 1852 m.
- **No network access at runtime.**
- **Touch targets:** at least 48 dp; primary buttons at least 56 dp.
- **Night mode:** black background, red `#B00000` text, no white anywhere.
- **SIMULATOR banner:** stays visible while simulating, including on every new page (use `DhruvaPage`).
- **Base maps** (`ChartKind::Basemap`) always draw, whatever the group, detail or hidden setting.
- **"All charts" is always present** and is the default (active group `None`).
- **Detail setting range:** −5 to +5, default 0.
- **OpenCPN rules:** follow the values in the spec's "How OpenCPN does it" section. Verify any doubt against the OpenCPN source on GitHub (copies in `.superpowers/scratch/ocpn/`); never work from memory.
- **Commands:**
  - Rust checks: `cargo test --workspace`, `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`.
  - Flutter: `flutter test -j 1`, never without `-j 1`.
- **Commit trailer:** a blank line, then `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **A group element whose path no longer exists, or lies outside every chart folder:** the group shows only the base map, the chart screen says so, and nothing crashes. (Task 6 test `switch_to_group_with_no_cover_shows_message`; Task 3 test `group_with_missing_folder_is_kept_and_empty`.)
2. **Paths that only look alike:** element `/x/CMAP` must not take in `/x/CMAP2/a.mbtiles`. OpenCPN appends a separator for this (FS#1060). (Task 2 test `prefix_lookalike_folder_not_included`.)
3. **The active group is deleted or renamed:** deleting falls back to "All charts" and the chart screen button updates; renaming keeps it active. (Task 3 test `deleting_active_group_falls_back_to_all`; Task 6 test `button_shows_all_after_active_group_deleted`.)
4. **A real folder of 1,400 charts:** selection per tile looks only at the charts that intersect the tile, so a z8 tile at Mumbai still renders in well under a second. (Task 1 step "real-data check" records times.)
5. **Detail at −5 and +5:** no tile goes blank where some chart in the group could draw at that zoom (hole filling), and no MBTiles pack is chosen below what it can draw (`min_draw_zoom`). (Task 1 tests `no_hole_at_detail_extremes` and `mbtiles_never_selected_below_min_draw_zoom`.)

---

### Task 1: Quilt selection rules (charts crate)

**Files:**
- Create: `crates/dhruva-charts/src/quilt.rs`
- Modify: `crates/dhruva-charts/src/lib.rs` (add `pub mod quilt;`), `crates/dhruva-charts/src/catalog.rs` (`charts_for`), `crates/dhruva-charts/src/render.rs` (pass settings), `crates/dhruva-charts/src/source.rs` (add `fn tile_count(&self) -> Option<u64> { None }` to `ChartSource`), `crates/dhruva-charts/src/mbtiles.rs` (implement `tile_count`)
- Test: `crates/dhruva-charts/tests/quilt.rs`

**Interfaces:**
- Produces:
  - `pub struct QuiltSettings { pub detail: i8, pub group: Option<ChartGroup>, pub hidden: HashSet<PathBuf> }`, with `Default` (detail 0, no group, none hidden). This task also defines the plain data types `ChartGroup` and `GroupElement` (see Task 2's Interfaces for their fields). In this task the `group` and `hidden` fields are ignored.
  - `pub fn view_scale(z: u8) -> f64`, equal to `559_082_264.0 / 2^z`.
  - `pub fn select(candidates: &[Arc<dyn ChartSource>], z: u8, settings: &QuiltSettings) -> Vec<Arc<dyn ChartSource>>`, returning the charts to draw, coarse first.
  - `Catalog::charts_for(&self, tile: TileId, settings: &QuiltSettings) -> Vec<Arc<dyn ChartSource>>`
  - `TileRenderer::new(catalog: Arc<Catalog>, settings: QuiltSettings)`
- Rules for `select`, applied to the non-base-map candidates (charts that intersect the tile and can draw at `z`, i.e. `z >= min_draw_zoom()`). All are from OpenCPN `quilt.cpp` (`GetNomScaleMin`/`Max`, `AdjustRefOnZoom`):
  - `max = scale / 4`; the most detailed candidate gets `max = 1` (unlimited overzoom).
  - `min` (zoomed-out limit):
    - BSB: `scale × mod`, where `mod = clamp(16^(detail/5), 0.2, 16)`;
    - MBTiles: `scale × 4`, without the detail modifier;
    - the least detailed candidate of each kind: × 24.
  - Hole filling, with candidates sorted most detailed first:
    1. For each i except the last: `min[i] = min(max(min[i], max[i+1] + 1), 2 × min[i])`.
    2. Then, for i from n−2 down to 1: `max[i] = min(max[i], min[i−1] − 1)`.
  - The reference is the first chart, most detailed first, with `view_scale(z) < min × 1.05` and `view_scale(z) > max`.
  - Draw the reference plus every candidate with `scale >= ref.scale`.
  - No reference: draw no non-base-map chart.
  - BSB and MBTiles candidates get separate range lists, as in OpenCPN: when both kinds are present, ranges and the reference come from the BSB list, and MBTiles packs are kept only when their own range contains the view.
  - MBTiles cut-off (`mbtiles.cpp` line 856): drop a pack when `view_scale(z) > 20 × scale` and `tile_count() > 500`.
  - Base maps are always appended, coarsest first, ahead of every chart.

- [ ] **Step 1: Write failing tests** in `tests/quilt.rs`, using fake `ChartSource`s with chosen scale, kind, bounds and `min_draw_zoom`:
  - `most_detailed_fitting_chart_is_reference`: charts 1:20k, 1:80k and 1:350k; at z14 it draws {350k, 80k, 20k}; at z11 it draws {350k, 80k} and not 20k.
  - `detailed_chart_hidden_until_in_range`: a 1:12k BSB is not drawn at z10 and is drawn at z15.
  - `least_detailed_kept_far_out`: a lone 1:80k BSB is still drawn at `view_scale` = 80k × 23.
  - `no_hole_at_detail_extremes`: for detail −5, 0 and +5, every z from 6 to 18 where any candidate can draw selects at least one chart.
  - `mbtiles_never_selected_below_min_draw_zoom`: a pack with `min_draw_zoom` 12 is never selected at z11.
  - `big_mbtiles_pack_cut_off_far_out`: tile_count 8710, scale 8530, z10 → dropped; tile_count 300 → kept.
  - `basemap_always_first`.
- [ ] **Step 2: Run** `cargo test -p dhruva-charts --test quilt`. Expected: compile failure (`quilt` missing).
- [ ] **Step 3: Implement** `quilt.rs`. Make `charts_for` filter by intersection and `min_draw_zoom`, then call `select`. Remove the old "any chart within `MAX_ZOOM_GAP`" rule from selection; `min_draw_zoom` stays as the hard limit of what a source can draw.
- [ ] **Step 4: Run** the Rust checks. Expected: all green. Update existing catalog and render tests that assumed the old rule, and say in the report which ones changed and why.
- [ ] **Step 5: Real-data check.**
  - Render tiles at (19.0, 72.8) for z8, z10, z12, z14 and z16 from `~/Documents/Charts`, using a temporary example that is not committed.
  - Look at the PNGs and record in the report which charts each zoom drew, plus the time per tile.
  - Expected: KAP detail appears progressively, and no zoom renders only sea where the OSM KAPs exist.
- [ ] **Step 6: Commit** "Quilt charts by OpenCPN scale ranges".

### Task 2: Group membership and hidden charts (charts crate)

**Files:**
- Modify: `crates/dhruva-charts/src/quilt.rs`
- Test: `crates/dhruva-charts/tests/quilt.rs`

**Interfaces:**
- Consumes: the `ChartGroup` and `GroupElement` types defined in Task 1, with these fields:
  - `#[derive(Clone, Debug, PartialEq)] pub struct ChartGroup { pub id: String, pub name: String, pub elements: Vec<GroupElement> }`
  - `#[derive(Clone, Debug, PartialEq)] pub struct GroupElement { pub path: PathBuf, pub excluded: Vec<PathBuf> }`
- Produces:
  - `pub fn in_group(chart_path: &Path, group: &ChartGroup) -> bool`
  - `select` drops charts not in `settings.group` (when it is `Some`) and charts in `settings.hidden`, before the ranges are computed. Base maps are never dropped.
- Membership rule (OpenCPN `ApplyGroupArray`):
  - A chart is in an element when its path equals the element path, or is under the element path as a directory (compare path components; never a plain string prefix).
  - It is left out if it equals, or is under, any of the element's `excluded` paths.

- [ ] **Step 1: Failing tests:**
  - `chart_under_folder_element_is_in_group`
  - `single_chart_element`
  - `excluded_subfolder_left_out`
  - `prefix_lookalike_folder_not_included`: element `/x/CMAP`, chart `/x/CMAP2/a.mbtiles` → false.
  - `group_filters_selection_but_keeps_basemap`
  - `hidden_chart_not_drawn`
  - `equal_scale_packs_choose_by_group`: two z16 packs over the same area; a group holding one of them draws only that one.
- [ ] **Step 2: Run** them. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the Rust checks. Expected: green.
- [ ] **Step 5: Commit** "Filter quilt by chart group and hidden charts".

### Task 3: Engine — store groups and settings, apply them

**Files:**
- Modify: `crates/dhruva-engine/src/store.rs` (schema v2 migration), `crates/dhruva-engine/src/engine.rs`, `crates/dhruva-engine/src/model.rs` (serde for stored groups)
- Test: `crates/dhruva-engine/tests/engine.rs`, plus unit tests in `store.rs`

**Interfaces:**
- **Consumes:** `ChartGroup`, `GroupElement`, `QuiltSettings`, `TileRenderer::new(catalog, settings)`.
- **Store:**
  - Migration 1 → 2 creates `chart_groups(id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE, sort INTEGER NOT NULL, elements TEXT NOT NULL)`, with `elements` stored as JSON `[{"path":..,"excluded":[..]}]`. It runs inside the existing transactional migration (`BEGIN IMMEDIATE`).
  - Settings keys: `chart_group_active` (group id), `chart_detail` (integer as text) and `hidden_charts` (JSON array of path strings).
- **Engine methods** (all `Result` unless noted):
  - `list_chart_groups(&self) -> Result<Vec<ChartGroup>>`, ordered by `sort`.
  - `save_chart_group(&self, g: &ChartGroup) -> Result<()>`. It inserts or updates by id. A new group goes last. An empty or whitespace-only name, or a name already used by another group (case-insensitive), → `InvalidInput`.
  - `delete_chart_group(&self, id: &str) -> Result<()>`. Deleting the active group sets the active group to `None`.
  - `active_chart_group(&self) -> Option<String>` (not a Result).
  - `set_active_chart_group(&self, id: Option<&str>) -> Result<()>`. An unknown id → `InvalidInput`.
  - `chart_detail(&self) -> i8` and `set_chart_detail(&self, d: i8) -> Result<()>`. A value outside −5..=5 → `InvalidInput`.
  - `hidden_charts(&self) -> Vec<PathBuf>` and `set_chart_hidden(&self, path: &Path, hidden: bool) -> Result<()>`.
  - `group_covers(&self, id: Option<&str>, at: LatLon) -> bool`: true if any non-base-map chart in that group (or in all charts, for `None`) has bounds containing `at`.
- Every change that affects drawing does three things:
  1. rebuilds the `TileRenderer` with the current catalog and new `QuiltSettings`;
  2. bumps `generation`;
  3. sends `ChartsChanged`.
  These changes are: saving the active group, deleting the active group, setting the active group, setting detail and hiding a chart. The chart scan and `set_chart_dirs` also build the renderer with the current settings.
- On open, the settings are loaded from the store.

- [ ] **Step 1: Failing tests:**
  - `groups_round_trip_across_reopen`
  - `active_group_and_detail_persist_across_reopen`
  - `deleting_active_group_falls_back_to_all`
  - `duplicate_or_blank_group_name_rejected`
  - `detail_out_of_range_rejected`
  - `group_with_missing_folder_is_kept_and_empty`
  - `setting_group_sends_charts_changed`
  - `render_tile_respects_active_group`: use two fixture MBTiles packs of equal scale over the same area. With group A the tile matches pack A's pixels; with group B, pack B's.
  - `hidden_chart_persists_and_is_not_drawn`
  - `migration_from_v1_keeps_data`: open a v1 database that has a waypoint, then confirm the migration ran (v2) and the waypoint is kept.
- [ ] **Step 2: Run** them. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the Rust checks. Expected: green.
- [ ] **Step 5: Commit** "Store chart groups, detail and hidden charts in the engine".

### Task 4: Bridge and Dart API

**Files:**
- Modify: `app/rust/src/api.rs`, `app/lib/engine/engine_api.dart`, `app/test/fakes/fake_engine_api.dart`
- Regenerate: run `flutter_rust_bridge_codegen generate` from `app/`
- Test: `app/rust` unit tests; `app/test/engine_api_test.dart` (create it if it doesn't exist)

**Interfaces:**
- **DTOs:**
  - `ChartGroupDto { id: String, name: String, elements: Vec<GroupElementDto> }`
  - `GroupElementDto { path: String, excluded: Vec<String> }`
- **`DhruvaEngine` methods**, mirroring Task 3:
  - sync: `list_chart_groups`, `save_chart_group(g)`, `delete_chart_group(id)`, `active_chart_group()`, `set_active_chart_group(id: Option<String>)`, `chart_detail() -> i8`, `set_chart_detail(d: i8)`, `hidden_charts() -> Vec<String>`, `set_chart_hidden(path, hidden)`;
  - `group_covers(id: Option<String>, lat: f64, lon: f64) -> bool`.
  Errors map to `BridgeError` as for the existing calls.
- **Dart `EngineApi`:** add the same names in camelCase:
  - `List<ChartGroupDto> listChartGroups()`
  - `void saveChartGroup(ChartGroupDto g)`
  - `void deleteChartGroup(String id)`
  - `String? activeChartGroup()`
  - `void setActiveChartGroup(String? id)`
  - `int chartDetail()`
  - `void setChartDetail(int d)`
  - `List<String> hiddenCharts()`
  - `void setChartHidden(String path, bool hidden)`
  - `bool groupCovers(String? id, double lat, double lon)`

  `BridgeEngineApi` forwards each one. `FakeEngineApi` implements the same rules in memory: deleting the active group → `null`; a duplicate or blank name, or detail out of range, throws the same error type the real API throws; changes push a `chartsChanged` event.
- New ids are generated in Dart (`uuid` v4, already a dependency if it is in pubspec; otherwise generate in Rust through a `new_chart_group_id()` bridge call). Record which was used.

- [ ] **Step 1: Failing tests:**
  - Rust: `dto_round_trip_group`.
  - Dart: `fake_matches_rules`, covering the delete-active fallback, the duplicate name and the event on change.
- [ ] **Step 2: Run** them. Expected: FAIL.
- [ ] **Step 3: Implement**, then regenerate the bindings.
- [ ] **Step 4: Run** the Rust checks, then `flutter test -j 1` and `flutter analyze`. Expected: green.
- [ ] **Step 5: Commit** "Bridge chart groups, detail and hidden charts".

### Task 5: Settings — chart groups, chart detail and the chart list

**Files:**
- Create: `app/lib/settings/chart_groups_screen.dart`, `app/lib/settings/chart_group_edit_screen.dart`, `app/lib/settings/charts_list_screen.dart`
- Modify: `app/lib/settings/settings_screen.dart`
- Test: `app/test/chart_groups_test.dart`

**Behaviour:**
- **Settings sections:**
  - **"Chart groups"** opens the groups list.
  - **"Chart detail"** is a slider from −5 to +5 in steps of 1, labelled "Less detail" to "More detail". It calls `setChartDetail` when released.
  - **"Charts"** opens the chart list.
- **Groups list:**
  - Shows "All charts" first; it is not editable.
  - Then the groups in order, each with rename and delete. Delete asks "Delete group <name>?" first.
  - "New group" asks for a name.
  - A name error from the engine is shown inline.
- **Group editor:**
  - Shows a tree built from the chart folders and the folders of the charts found under them.
  - Each folder and each chart has a checkbox:
    - ticking a folder adds it as an element;
    - unticking a subfolder or chart inside a ticked folder adds it to that element's `excluded`;
    - ticking a single chart whose folder isn't ticked adds the chart as its own element.
  - Shows the chart count in the group.
  - Saves on Back.
- **Chart list:**
  - Lists every chart with its name, kind, scale (1:N) and folder.
  - Has a search field that filters by name or folder.
  - Each chart has a Show switch that calls `setChartHidden`.
  - Base maps are not listed.
  - The list stays smooth with 1,400 charts (use a lazy list).
- **Every new page:**
  - uses `DhruvaPage`, so the SIMULATOR banner shows;
  - follows the Night theme;
  - has touch targets of at least 48 dp (56 for "New group").

- [ ] **Step 1: Failing widget tests** against `FakeEngineApi`:
  - `create_group_and_add_folder`
  - `untick_subfolder_adds_exclusion`
  - `delete_group_asks_first`
  - `duplicate_name_shows_error`
  - `detail_slider_sets_engine`
  - `chart_list_hide_switch`
  - `chart_list_search_filters`
  - `night_mode_pages_have_no_white`
- [ ] **Step 2: Run** `flutter test -j 1 test/chart_groups_test.dart`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `flutter test -j 1`, `flutter analyze` and `flutter build linux`. Expected: green.
- [ ] **Step 5: Commit** "Add chart groups, detail and chart list to Settings".

### Task 6: Chart screen — group button and switching

**Files:**
- Create: `app/lib/map/group_button.dart`
- Modify: `app/lib/map/chart_screen.dart`
- Test: `app/test/group_switch_test.dart`

**Behaviour:**
- **Group button:**
  - A button on the chart screen, next to the existing buttons and at least 48 dp, shows the current group's name, or "All charts".
  - Tapping it opens a bottom sheet listing "All charts" plus the groups, with the current one marked. Choosing one calls `setActiveChartGroup`.
- **No-cover message:** after switching, if `groupCovers(id, mapCentre)` is false, show "No charts in <name> cover this area" for 4 s.
- **Keyboard:** on desktop, the keys 0–9 switch group, as in OpenCPN `chcanv.cpp`. 0 is "All charts" and 1–9 are the groups in list order. A key with no group does nothing.
- **Staying in sync:** the button follows `chartsChanged`. A group deleted or renamed in Settings shows correctly on return.
- **Tiles:** tiles refresh through the existing chart generation in the tile key. No extra cache work is needed if the engine sends `chartsChanged`; verify it.

- [ ] **Step 1: Failing widget tests:**
  - `button_shows_current_group`
  - `choosing_group_sets_engine`
  - `switch_to_group_with_no_cover_shows_message`
  - `number_keys_switch_group`
  - `button_shows_all_after_active_group_deleted`
  - `night_mode_group_sheet_has_no_white`
- [ ] **Step 2: Run** them. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `flutter test -j 1`, `flutter analyze` and `flutter build linux --release`. Expected: green.
- [ ] **Step 5: Commit** "Switch chart groups from the chart screen".
