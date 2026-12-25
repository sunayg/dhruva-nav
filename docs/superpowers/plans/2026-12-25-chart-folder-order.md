# Chart Folder Order Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** From the map's Charts sheet, show or hide each chart folder with an eye, and drag folders into the order they draw in. The order is saved, and vector, scanned and imagery folders can interleave.

**Architecture:** The engine keeps a saved folder order and gives each chart a rank from its folder. `Quilt::select` picks the same charts as today but sorts them by rank, then by detail. The ordered folders split into bands (runs of raster or vector folders). The app draws one tile layer per raster band and one vector layer per vector band. The sheet's folder rows swap their switch for an eye and gain a drag handle.

**Tech Stack:** Rust (dhruva-charts, dhruva-engine, `app/rust` flutter_rust_bridge), Flutter (`flutter_map`, `ReorderableListView`).

**Spec:** `docs/superpowers/specs/2026-12-25-chart-folder-order-design.md` (issue #106). UI as the two approved mocks: today's sheet, plus an eye on the left and a drag handle on the right of each "Charts here" folder row, and nothing else.

## Global Constraints

- Every source file starts with `SPDX-License-Identifier: GPL-3.0-or-later`.
- All logic in Rust; Dart only shows and asks. Never edit generated files (`app/lib/src/rust/`); run `flutter_rust_bridge_codegen generate` in `app/`.
- Sizes only from `DhruvaSizes.of(context)`: eye and handle are `tapFloor` square (48 Comfortable / 40 Compact), rows `sheetRow` (56 / 44). Test both densities, and Linux via `debugDefaultTargetPlatformOverride`.
- Night: no white anywhere; use theme colours.
- Chart readers and renderers never panic on bad input; a failing chart is skipped for that tile, as today.
- Caches stay bounded.
- Order and hiding never touch alarms, route following, the anchor watch, MOB or the boat. No network.
- Plain short English in UI text: "Charts here · top draws over bottom", "hidden", "only chart here" / "only charts here".
- Rust gates: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`. Flutter in `app/`: `flutter analyze`, `dart format`, `flutter test -j 1`.
- While working, run only the tests for what changed. The full suites run once, in CI on the PR.

## Review Focus

1. **A mixed folder** (KAP and ENC in one folder) gives two adjacent bands: its vector part directly above its raster part, as today inside one folder. Test in Task 4.
2. **A drag in a filtered list:** "Charts here" shows only the folders at this view. Moving one must not shift folders that aren't listed. Test in Task 3 (`merge_moved_keeps_unlisted_in_place`).
3. **A KAP above an ENC:** a raster chart is clipped only by ENCs that draw above it, never by ENCs below it, or the KAP would show holes. Test in Task 2.
4. **The group changes, or a folder is hidden:** bands are worked out from the folders that can draw, so a hidden vector folder between two raster folders merges them into one band. No empty layer is built. Test in Task 4.
5. **The order changes while tiles are loading:** an old tile must not stay on screen. The chart generation bumps on every order change, and app tile keys carry it. Test in Task 6.

---

### Task 1: Quilt ranks and draw order

**Files:**
- Modify: `crates/dhruva-charts/src/quilt.rs`
- Test: `crates/dhruva-charts/tests/quilt.rs`

**Interfaces:**
- Produces: `QuiltSettings { …, rank: HashMap<PathBuf, u32> }`, which maps a chart path to its folder's rank. 0 is the top; a missing path ranks below every ranked one. `Quilt::rank_of(&self, path: &Path) -> u32` (missing = `u32::MAX`).
- `Quilt::select` output stays "draw first to draw last": base maps first, then everything else (CM93 sets included, by the user's change) sorted by `(Reverse(rank), Reverse(scale))`. So the lowest rank draws last (on top), and within a rank the most detailed draws last.

- [ ] **Step 1: Write failing tests** in `tests/quilt.rs`:
  - `select_default_rank_keeps_scale_order`: an empty `rank` gives today's order for two KAPs (1:80,000, 1:10,000) and a pack.
  - `select_orders_by_rank_then_detail`: KAP A (1:10,000, rank 1), KAP B (1:80,000, rank 0) and pack P (rank 2) give the order `[P, A, B]` (B is on top though coarser).
  - `select_keeps_base_maps_first`: a base map comes first whatever the ranks.
  - `select_ranks_cm93_like_other_charts`: a CM93 set with rank 0 comes after a KAP with rank 1 (draws over it); with an empty `rank` it comes right after the base maps, as today.
  - `select_picks_same_charts_whatever_rank`: the set of paths with ranks equals the set without, at z 8, 12 and 15.
- [ ] **Step 2:** `cargo test -p dhruva-charts --test quilt select_` fails (no field `rank`).
- [ ] **Step 3:** Add `rank` to `QuiltSettings` (derive `Default` if it isn't already; fix existing constructors with `rank: HashMap::new()`). Keep it in `Quilt`. Change only the final sort in `select`.
- [ ] **Step 4:** `cargo test -p dhruva-charts --test quilt` passes.
- [ ] **Step 5: Commit** "Quilt: draw charts by folder rank, then detail (#106)".

### Task 2: Band rendering in the tile renderer

**Files:**
- Modify: `crates/dhruva-charts/src/render.rs`
- Test: `crates/dhruva-charts/tests/render.rs`

**Interfaces:**
- Consumes: `QuiltSettings.rank`, `Quilt::rank_of` (Task 1).
- Produces: `pub struct Band { pub charts: HashSet<PathBuf>, pub with_base: bool }` and `TileRenderer::render_band_png(&self, tile: TileId, mode: ColourMode, band_index: u32, band: &Band) -> Result<Option<Arc<Vec<u8>>>, ChartError>`.
  - Draws on a transparent canvas, except that `with_base` first fills the sea and draws the base maps. CM93 sets are drawn like other raster charts of the band, never clipped.
  - Returns `None` when nothing in the band is selected for the tile (and `!with_base`).
  - Selected charts come from both the chart quilt and the overlay quilt, kept when their path is in `band.charts`, and drawn in `select` order.
  - Cache key `(tile, mode, band_index)`, in the existing bounded cache.
  - **Clip rule:** a KAP is clipped where a selected ENC of equal or finer scale covers, but **only an ENC whose rank is lower (drawn above)**, or the same rank (one folder, as today).

- [ ] **Step 1: Write failing tests** in `tests/render.rs`, using the `kap`, `pack` and `renderer` helpers there:
  - `band_draws_only_its_charts`: two KAPs in different bands; each band's tile shows only its own colour, on transparent pixels.
  - `band_with_base_fills_sea_and_base_map`: `with_base` gives an opaque tile with the base map under the band's charts.
  - `cm93_band_draws_without_base`: a band holding only a CM93 set and `with_base: false` draws the set on transparent pixels around its data.
  - `band_none_when_nothing_selected`.
  - `kap_above_enc_is_not_clipped` (rank KAP 0, ENC 1) and `kap_below_finer_enc_is_clipped` (rank KAP 1, ENC 0), checking a pixel under the ENC's coverage.
  - `failing_chart_skipped_in_band`: a chart whose `render_into` errors or panics is skipped; the others in the band still draw.
- [ ] **Step 2:** `cargo test -p dhruva-charts --test render band_` fails.
- [ ] **Step 3:** Implement `render_band_png`, sharing the per-chart draw and clip code with `render_png` (move it into a private helper; `render_png` and `render_overlay_png` keep their behaviour for the headless path).
- [ ] **Step 4:** `cargo test -p dhruva-charts --test render` passes.
- [ ] **Step 5: Commit** "Renderer: draw one band of chart folders per tile (#106)".

### Task 3: Folder order model (pure functions)

**Files:**
- Create: `crates/dhruva-engine/src/folder_order.rs` (register in `lib.rs` as `mod folder_order;`, crate-private)
- Test: unit tests in the same file (`#[cfg(test)] mod tests`)

**Interfaces:**
- Produces:
  - `pub(crate) struct FolderFacts { pub path: PathBuf, pub has_overlay_pack: bool, pub has_official: bool, pub has_cm93: bool, pub best_scale: u32 }`
  - `pub(crate) fn default_order(folders: &[FolderFacts]) -> Vec<PathBuf>`: overlay-pack folders first, then folders with KAP or ENC, then the other pack folders, then CM93-only folders. Within each, the smallest `best_scale` comes first; ties go by path.
  - `pub(crate) fn effective_order(saved: &[PathBuf], folders: &[FolderFacts]) -> Vec<PathBuf>`: the saved paths that are folders now, in saved order. Each other folder, taken in default order, goes just before the first placed folder that comes after it in the default order, or at the end.
  - `pub(crate) fn merge_moved(saved: &[PathBuf], effective: &[PathBuf], moved: &[PathBuf]) -> Vec<PathBuf>`: the new saved list. Start from `effective` plus the saved paths that are missing now, kept at their saved index. The folders in `moved` take, in `moved`'s sequence, the positions they held. Nothing else moves.

- [ ] **Step 1: Write failing tests:**
  - `default_order_kinds_then_detail`;
  - `effective_order_follows_saved`;
  - `effective_order_skips_missing_folder` (failure path: the saved list names a folder that is gone);
  - `effective_order_places_new_folder_at_default` (failure path: a new folder appears);
  - `effective_order_empty_saved_is_default` (failure path: an empty order);
  - `merge_moved_keeps_unlisted_in_place` (folders `[A, X, B, C]`, here-list `[A, B, C]` moved to `[C, A, B]` gives `[C, X, A, B]`);
  - `merge_moved_keeps_missing_folder_slot` (a saved but missing folder keeps its index, so it comes back in place).
- [ ] **Step 2:** `cargo test -p dhruva-engine folder_order` fails.
- [ ] **Step 3:** Implement the three functions.
- [ ] **Step 4:** Tests pass.
- [ ] **Step 5: Commit** "Engine: chart folder order model (#106)".

### Task 4: Engine — saved order, ranks, bands and band tiles

**Files:**
- Modify: `crates/dhruva-engine/src/engine.rs`
- Test: `crates/dhruva-engine/tests/folder_order.rs` (new; reuse the chart fixtures and `config`/`open` helpers that `tests/chart_list.rs` uses, from `tests/common`)

**Interfaces:**
- Consumes: Tasks 1–3.
- Produces:
  - `const KEY_FOLDER_ORDER: &str = "chart_folder_order";` holds a JSON list of normalised paths, loaded with the other chart settings (around `KEY_FOLDER_NAMES`). An unreadable value gets `eprintln!` and an empty list, as the neighbouring keys do.
  - `Engine::chart_folder_order(&self) -> Vec<PathBuf>`: the effective order, top first.
  - `Engine::set_chart_folder_order(&self, folders: &[PathBuf]) -> Result<()>`. `folders` is the moved list (the folders shown in the sheet, in their new order). Any path that isn't a chart folder now is `InvalidInput`, and nothing changes. Otherwise it saves `merge_moved(…)`, then rebuilds, bumps the generation and emits `ChartsChanged`. A store error is returned and nothing changes. Lock order: `data` before `charts`, as every setter.
  - `rebuild_quilts` fills `QuiltSettings.rank` for every chart: its folder's (`folder_of`) index in the effective order. Only folders with charts that can draw count (in the group, not hidden or off, not failed).
  - `pub struct ChartBand { pub vector: bool }` and `Engine::chart_bands(&self) -> Vec<ChartBand>`, top first. It walks the effective order. A folder's ENCs and its other charts are a vector and a raster part, vector above. It merges runs of the same family, skips empty parts, counts CM93 as raster, and puts the base maps into the lowest raster band (`with_base`). If the lowest band is vector, it adds a raster band of its own below it. It keeps the matching `Vec<Band>` (Task 2) in `Charts`, rebuilt in `rebuild_quilts`.
  - `Engine::render_band_tile(&self, band: u32, z: u8, x: u32, y: u32, mode: ColourMode) -> Result<Option<Vec<u8>>>`. A band index out of range is `InvalidInput`.
  - `Engine::vector_band_tile(&self, band: u32, z: u8, x: u32, y: u32, px_per_mm: f32) -> Result<Option<Arc<Vec<u8>>>>`. This is `vector_tile_gen` with the selected cells filtered to the band's charts, and `CacheKey` gains the band index.
  - `charts_here` sorts by `(folder rank, scale, path)` instead of `(scale, path)`.

- [ ] **Step 1: Write failing tests** in `tests/folder_order.rs`:
  - `default_bands_match_today`: KAP, ENC, overlay pack, CM93 and base map give bands `[raster(overlay pack), vector(ENC), raster(KAP + CM93 + base)]`.
  - `cm93_folder_can_move_over_kap`: dragging the CM93 folder above the KAP folder puts it first in `chart_folder_order()` and ranks its set above the KAP.
  - `saved_order_interleaves_bands`: KAP folder on top of the ENC folder gives `[raster, vector, raster(base)]`.
  - `mixed_folder_vector_above_raster`.
  - `hidden_middle_folder_merges_bands`.
  - `order_survives_restart`.
  - `missing_folder_skipped_and_returns_in_place`: save `[B, A, C]`, remove folder A and rescan, and `chart_folder_order()` is `[B, C]`. The stored value still names A. Restore A and it is `[B, A, C]`.
  - `new_folder_takes_default_place`.
  - `unreadable_order_gives_default`: store `"not json"` and the engine opens with the default order, no panic.
  - `set_order_unknown_path_is_invalid_and_unchanged`.
  - `set_order_emits_charts_changed_and_bumps_generation`.
  - `charts_here_in_folder_order`.
  - `band_tile_out_of_range_is_invalid`.
  - Safety, in `tests/safety.rs`: `folder_order_does_not_change_route_or_anchor`. With the simulator and an active route, reorder every folder, hide all charts but one, and check that the route-following output and the anchor alarm state equal a run without the changes. Also check the failure path: a dragging anchor still raises its alarm.
- [ ] **Step 2:** `cargo test -p dhruva-engine --test folder_order` fails.
- [ ] **Step 3:** Implement the interfaces above.
- [ ] **Step 4:** `cargo test -p dhruva-engine --test folder_order --test safety`, and `cargo test -p dhruva-engine --test chart_list` (existing `charts_here` tests: update any that assumed scale order, and only those).
- [ ] **Step 5: Commit** "Engine: saved chart folder order and draw bands (#106)".

### Task 5: Bridge and Dart engine API

**Files:**
- Modify: `app/rust/src/api.rs`, `app/lib/engine/engine_api.dart`, `app/test/fakes/` (the `FakeEngineApi` file)
- Generated: `app/lib/src/rust/` via `flutter_rust_bridge_codegen generate` (in `app/`)
- Test: `app/rust` unit tests (as the existing ones in `api.rs`), `app/test/engine_api_test.dart`

**Interfaces:**
- Produces, in Rust `api.rs`, on `DhruvaEngine`:
  - `chart_folder_order() -> Vec<String>`
  - `set_chart_folder_order(folders: Vec<String>) -> Result<(), BridgeError>`
  - `chart_bands() -> Vec<ChartBandDto>`, where `ChartBandDto { vector: bool }`
  - `render_band_tile(band: u32, z: u8, x: u32, y: u32, mode: ColourModeDto) -> Result<Option<Vec<u8>>, BridgeError>`
  - `vector_band_tile(band: u32, z: u8, x: u32, y: u32, px_per_mm: f32) -> Result<Option<Vec<u8>>, BridgeError>`
- In Dart `EngineApi`: `List<String> chartFolderOrder()`, `Future<void> setChartFolderOrder(List<String> folders)`, `List<ChartBandDto> chartBands()`, `Future<Uint8List?> renderBandTile(int band, int z, int x, int y, ColourModeDto mode)`, `Future<Uint8List?> vectorBandTile(int band, int z, int x, int y, double pxPerMm)`. The sync/async split follows the existing neighbours (`setFolderOn` is async; listings are sync).
- `FakeEngineApi`: keeps an order list and returns bands that tests set, recording `setChartFolderOrder` calls.

- [ ] **Step 1:** Add a failing Rust test in `api.rs`: `set_chart_folder_order_round_trips`, plus an unknown path giving `BridgeError`.
- [ ] **Step 2:** `cargo test --manifest-path app/rust/Cargo.toml set_chart_folder_order` (crate `dhruva_bridge`) fails.
- [ ] **Step 3:** Implement the bridge functions, run codegen, and add the `EngineApi` and `FakeEngineApi` members.
- [ ] **Step 4:** The Rust test passes; `flutter test -j 1 test/engine_api_test.dart` passes; `flutter analyze` is clean.
- [ ] **Step 5: Commit** "Bridge: chart folder order and band tiles (#106)".

### Task 6: Map draws one layer per band

**Files:**
- Modify: `app/lib/map/chart_screen.dart`, `app/lib/map/engine_tile_provider.dart`, `app/lib/map/vector/vector_layer.dart`
- Test: `app/test/chart_screen_test.dart` (or a new `app/test/chart_bands_test.dart`)

**Interfaces:**
- Consumes: `chartBands`, `renderBandTile`, `vectorBandTile` (Task 5).
- Produces:
  - `EngineTileProvider` gets an `int band` and calls `renderBandTile`. A `null` result is a transparent tile.
  - `VectorChartLayer` gets a required `int band` and calls `vectorBandTile`.
  - In `chart_screen.dart`, today's raster `TileLayer`, `VectorChartLayer` and overlay-pack `TileLayer` are replaced by one layer per band from `chartBands()`, read wherever `_chartsGeneration` bumps today. The list is reversed, so the bottom band comes first in `children`. Each layer is keyed by `(mode, _chartsGeneration, band)`. `_overlayPacksOn` and `_overlayTiles` go.
  - The tide, outline and other overlay layers stay above all bands.

- [ ] **Step 1: Write failing widget tests**, with `FakeEngineApi`:
  - `builds_one_layer_per_band_in_order`: bands `[raster, vector, raster]` give, bottom to top, TileLayer(band 2), VectorChartLayer(band 1), TileLayer(band 0).
  - `new_generation_rebuilds_band_layers`: after a `ChartsChanged` with new bands, no layer with the old key is left.
  - `default_bands_three_layers`.
- [ ] **Step 2:** `flutter test -j 1 test/chart_bands_test.dart` fails.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** The test passes, and `test/chart_screen_test.dart` and `test/empty_map_message_test.dart` still pass.
- [ ] **Step 5: Commit** "Map: one chart layer per draw band (#106)".

### Task 7: Sheet — eye and drag handle per folder row

**Files:**
- Modify: `app/lib/map/chart_sheet.dart`
- Test: `app/test/chart_sheet_test.dart`

**Interfaces:**
- Consumes: `setFolderOn` (today), `setChartFolderOrder` (Task 5). `charts_here` already arrives in folder order (Task 4).
- Produces, in `_folderRow`:
  - The heading reads "Charts here · top draws over bottom".
  - Leading: an `IconButton` eye, `Key('folderEye_$folder')`. It shows `Icons.visibility` when on and `Icons.visibility_off` when hidden; `minimumSize` is `Size(sizes.tapFloor, sizes.tapFloor)`. Tooltip "Hide" / "Show". It is disabled with `Icons.lock` and the existing "only chart here" / "only charts here" text when locked (today's rule). It replaces the `Switch`.
  - The second line keeps count and scale and adds "hidden" when off. Drop " · on top" (the order now says it).
  - Trailing: a drag handle `ReorderableDragStartListener` around `Icon(Icons.drag_indicator)` in a `tapFloor` box, `Key('folderHandle_$folder')`. The chevron goes; tapping the row still opens the folder.
  - The folder rows sit in a `ReorderableListView` section, with `buildDefaultDragHandles: false`. Either use `SliverReorderableList` inside the existing lazy list, or turn the sheet into a `CustomScrollView` with the groups/layers part as a sliver list. No nested scroll areas. `onReorder` sends the here-folders in their new order to `setChartFolderOrder`, then re-reads.
  - Groups, Tides and the opened-folder view stay as they are.

- [ ] **Step 1: Write failing widget tests**, each for Comfortable and Compact, Day and Night, and the Linux override where size matters:
  - `folder_row_has_eye_and_handle_at_tap_floor`: each is at least `tapFloor` × `tapFloor`.
  - `eye_hides_and_row_says_hidden`: a tap calls `setFolderOn(folder, false, …)`.
  - `locked_eye_disabled_with_only_chart_here`.
  - `drag_sends_new_order`: dragging the third row to the top calls `setChartFolderOrder([c, a, b])`.
  - `heading_says_top_draws_over_bottom`.
  - `night_sheet_has_no_white`: walk the widget tree's `Text` and `Icon` colours, and none is `Colors.white` or `0xFFFFFFFF`.
  - `row_tap_still_opens_folder`.
- [ ] **Step 2:** `flutter test -j 1 test/chart_sheet_test.dart` fails.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `flutter test -j 1 test/chart_sheet_test.dart test/chart_groups_size_test.dart` passes; `flutter analyze` and `dart format --set-exit-if-changed .` are clean.
- [ ] **Step 5: Commit** "Charts sheet: eye and drag handle per chart folder (#106)".

### Task 8: Gates

- [ ] `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, and the touched crates' tests (`-p dhruva-charts -p dhruva-engine` and the bridge crate).
- [ ] In `app/`: `flutter analyze`, `dart format --set-exit-if-changed .`, and the touched test files one at a time.
- [ ] The full suites run in CI on the PR (a branch into `main`; push and open the PR only when the user asks). The PR body says why: #106, and the 21 Dec order rule is now the default.
