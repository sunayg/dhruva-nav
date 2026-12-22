<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# What shows on the chart Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build one sheet, opened from the group button, for what the chart shows. It holds the hand-made groups and an automatic group for each chart folder, the overlays (Tides), and "Charts here", whose on/off switches last until the app closes. Tile packs draw under the official charts (ENC and KAP) and over the base map; `type=overlay` packs draw on top of the charts and start off. Both by the user's choice (design, "Layer order").

**Architecture:**
- `dhruva-charts`:
  - reports which folders it could not read;
  - works out the automatic groups with a pure function;
  - draws packs in the chart tile above the base map and below every KAP, while ENCs stay in the vector layer above (see Task 4b);
  - draws `type=overlay` packs in an overlay tile of their own, for a layer above the ENCs (Task 4c).
- `dhruva-engine` holds:
  - the auto groups, rebuilt on each scan install, with the fallback when the active one goes away;
  - the session on/off map, in memory only, folded into the quilt's hidden set;
  - "Charts here".
- The app:
  - adds the overlay pack layer above `VectorChartLayer` (Task 9);
  - replaces the group sheet with the three-part sheet;
  - moves `TidesLayerSwitch` into it;
  - adds the auto section to Settings → Chart groups.

**Tech Stack:** Rust 2024, flutter_rust_bridge 2.13, Flutter with `flutter_map` 8.

**Spec:** `docs/superpowers/specs/2026-12-21-what-shows-on-the-chart-design.md` (approved 2026-12-21). The spec cites OpenCPN file:line for every rule copied here. Project rules: `CLAUDE.md`.

**Do not start until the coordinator says so.** Navigation basics is still changing `chart_screen.dart`, the engine and the settings files. Before Task 1, rebase onto `origin/main`, then check every line number this plan cites. The plan names functions, so it still holds where the line numbers have moved.

## Global Constraints

- **Headers and tests:**
  - Every new source file starts with `// SPDX-License-Identifier: GPL-3.0-or-later`.
  - Write the failing test first, then the code.
- **Build commands:**
  - Always run builds as `systemd-run --user --scope -q -p MemoryMax=6G -p MemorySwapMax=0 flock /tmp/dhruva-build.lock nice -n 10 env CARGO_BUILD_JOBS=4 <cargo|flutter …>`. If a build dies from the memory cap, report it; never raise the cap.
  - Flutter tests always run with `-j 1`.
  - Never run `flutter build apk` or any Android or Gradle build.
  - Never use `sleep`; run long jobs in the background.
  - Regenerate the bridge with `flutter_rust_bridge_codegen generate` in `app/`. Never edit `app/lib/src/rust/` by hand.
- **Gates:**
  - Rust: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`.
  - Flutter, in `app/`: `flutter analyze`, `dart format --set-exit-if-changed .`, `flutter test -j 1`.
- **Safety:**
  - Alarms, route following, the anchor watch and the Boat GPS rule do not read groups, packs, session switches or overlays. No task touches them.
  - The chart is never blank because of a group.
  - Session switches are never written to the store.
- **Sizes and colours:**
  - Every size is a `DhruvaSizes` field with a Comfortable and a Compact value, and every colour comes from the theme.
  - Night is red on black, with no white.
  - Tap targets are ≥ 44 px in Compact (`sheetRow` 44) and ≥ 48 px in Comfortable (`sheetRow` 56).
  - Every widget test runs in both sizes, and size tests also run as Linux (`debugDefaultTargetPlatformOverride`).
- **Exact copy (UI text):**
  - `All charts`
  - `From chart folders`
  - `No charts here`
  - `Overlays`
  - `Charts here`
  - `Hidden in Settings`
  - `Not drawn at this zoom`
  - `Only chart here`
  - `Switch all back on`
  - `Some charts switched off`
  - `Make a group for each chart folder`
  - `Copy to my groups`
  - `Group {name} is gone: showing all charts`
  - `Group {name} can't be read: showing all charts`
  - `No charts in {name} cover this area` (as today)
- **Fixed values:**

  | What | Value |
  |---|---|
  | Auto group id | `auto:` + normalised folder path |
  | Setting key for the switch | `chart_groups_auto` (default on) |
  | Subfolder limit | more than 10 subfolders with charts → only the folder's own group |
  | Layer order (top down) | overlays (tides, boat, routes); `type=overlay` packs (start off); ENC; KAP; normal packs (coarse to fine); CM93 later; base map |
  | Overlay tile cache | 256 entries |
  | Pack dimming | Dusk × 0.8, Night × 0.3 (rounded) |
  | Sheet height | at most half the screen height |
  | "Charts here" tile limit | 100 visible tiles |
- **Commits:** subject prefix `Chart display: …`; the body says why; the last line is `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Don't push.

## Review Focus

1. **A chart switched off where two charts overlapped, then a pan to where it was the only chart.** The base map shows, the group button carries its mark, and "Switch all back on" restores the chart. Test in Task 10.
2. **A folder unreadable at start, such as a card not mounted or Android before all-files access.** The saved auto group is kept, All charts shows, and the group comes back on the next good scan. Tests in Tasks 1 and 6.
3. **The user picks a group while a scan installs.** Their choice is not wiped by the fallback save. Test in Task 6.
4. **A catalog of thousands of ENC cells.** Opening the sheet stays quick, because "Charts here" is bounded to 100 tiles and uses no extra `Quilt::new` when nothing is switched off. Test in Task 7.
5. **Night mode with a white satellite pack on.** No pixel above 77 in any channel (255 × 0.3, rounded). Test in Task 4.

---

### Task 1: Folders the scan could not read

**Files:**
- Modify: `crates/dhruva-charts/src/catalog.rs` (`ScanReport`, `walk`, `Catalog::scan_with`)
- Test: `crates/dhruva-charts/tests/catalog.rs`

**Interfaces:**
- Produces: `ScanReport.unreadable: Vec<PathBuf>`. These are the folders where `fs::canonicalize`, `fs::read_dir` or reading an entry failed: the three places that set `complete = false` today. Each folder is listed once, as the path `walk` was given. A bad base map file in a folder that could be read is not included.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn unreadable_lists_missing_and_unreadable_folders_only() {
    // dirs: [tmp/ok (holds a junk `basemap_l.shp` set that fails to open), tmp/missing]
    let r = Catalog::scan(&[ok.clone(), missing.clone()]);
    assert_eq!(r.unreadable, vec![missing]);
    assert!(r.errors.iter().any(|(p, _)| p == &ok)); // base map error still reported
}

#[cfg(unix)]
#[test]
fn unreadable_lists_a_subfolder_without_read_permission() {
    // tmp/top/locked with mode 0o000
    let r = Catalog::scan(&[top]);
    assert_eq!(r.unreadable, vec![top.join("locked")]);
}
```

- [ ] **Step 2: Run them and check they fail**

Run: `cargo test -p dhruva-charts --test catalog unreadable` → FAIL (no field `unreadable`).

- [ ] **Step 3: Implement**

Add the field. Pass a `&mut Vec<PathBuf>` through `walk` next to `complete`, and push `dir` at each of the three failure points. Skip duplicates; there is at most one push per folder.

- [ ] **Step 4: Run them and check they pass**

Run the same command → PASS. Then run `cargo test -p dhruva-charts` → PASS.

- [ ] **Step 5: Commit**

Message: `Chart display: report the folders a scan could not read`.

### Task 2: Automatic groups, a pure function

**Files:**
- Create: `crates/dhruva-charts/src/auto_groups.rs`
- Modify: `crates/dhruva-charts/src/lib.rs` (`pub mod auto_groups;`)
- Test: `crates/dhruva-charts/tests/auto_groups.rs`

**Interfaces:**
- Consumes: `ChartGroup`, `GroupElement` and `in_group` from `quilt.rs`; `ChartInfo` and `ChartKind`.
- Produces:
  - `pub const AUTO_PREFIX: &str = "auto:";`
  - `pub fn auto_group_id(folder: &Path) -> String`: the prefix plus `folder.to_string_lossy()` of the lexically normalised path.
  - `pub fn auto_group_folder(id: &str) -> Option<PathBuf>`: the inverse, or `None` without the prefix.
  - `pub fn is_auto(id: &str) -> bool`.
  - `pub fn auto_groups(dirs: &[PathBuf], charts: &[&ChartInfo]) -> Vec<ChartGroup>`.
  - Each group has one element (the folder, no exclusions), its id from `auto_group_id`, and its name.

- [ ] **Step 1: Write the failing tests**

Use fake `ChartInfo` paths; no files are needed. Each item below is one test.

| Test | Setup | Expected |
|---|---|---|
| `folder_and_three_subfolders` | `/c` holding `/c/KAP/a.kap`, `/c/MBTiles/b.mbtiles`, `/c/Sat/x/c.mbtiles` | names `["c","KAP","MBTiles","Sat"]` |
| `eleven_subfolders_give_only_the_folder` | an ENC layout `/enc/US5AAA/ENC_ROOT/US5AAA/US5AAA.000` ×11 | 1 group |
| `ten_subfolders_give_all` | the same layout ×10 | 11 groups |
| `base_maps_and_empty_folders_give_none` | a basemap-kind chart only | `[]` |
| `same_folder_twice_gives_one` | dirs `["/c","/c/"]` | 1 |
| `later_folder_with_no_charts_gives_none` | dirs `["/a","/b"]`, all charts under `/a` | only `/a` and its subfolders |
| `name_clash_takes_parent` | `/x/Bahamas/KAP` and `/x/Maine/KAP` as dirs | `"Bahamas/KAP"`, `"Maine/KAP"` |
| `root_uses_full_path` | dir `/` | name `"/"` |
| `order_follows_dirs_then_subfolders_by_name` | — | stable order |
| `id_round_trips` | — | `auto_group_folder(&auto_group_id(p)) == Some(p)` |

- [ ] **Step 2: Run them and check they fail**

Run: `cargo test -p dhruva-charts --test auto_groups` → FAIL (no module).

- [ ] **Step 3: Implement `auto_groups`**

1. For each dir, deduplicated after normalising and in order, find its charts. A chart counts if it is not a base map and its path starts with the dir.
2. If the dir has none, skip it.
3. Otherwise emit the dir's group. Then work out the set of first path parts below the dir among those charts. If that set has 10 parts or fewer, emit one group per part, sorted by name.
4. Name groups by their last part.
5. On a clash, prepend parent parts until all the clashing names differ.

- [ ] **Step 4: Run them and check they pass**

Run the same command → PASS.

- [ ] **Step 5: Commit**

Message: `Chart display: work out one group per chart folder`.

### Task 3: Which charts the quilt leaves out, and when a pack starts on

> **Rework (2026-12-21, done in Task 4b):** the user changed the layer order (official charts on top). `pack_starts_on`, `starting_off`, `file_bytes` and the basemap cut are removed again; every pack starts on. `is_overlay_pack` stays.

**Files:**
- Modify:
  - `crates/dhruva-charts/src/source.rs`: trait methods.
  - `crates/dhruva-charts/src/mbtiles.rs`: read `type` and the file size.
  - `crates/dhruva-charts/src/quilt.rs`: `pack_starts_on` and the basemap cut in `select`.
- Test: `crates/dhruva-charts/tests/quilt.rs`, `crates/dhruva-charts/tests/mbtiles.rs`

**Interfaces:**
- Produces, on `ChartSource`, both with defaults:
  - `fn is_overlay_pack(&self) -> bool { false }`
  - `fn file_bytes(&self) -> Option<u64> { None }`
- `MbTilesChart` implements both. `is_overlay_pack` is true when metadata `type`, uppercased, is `OVERLAY`. `file_bytes` is the file length read at `open`.
- Produces:
  - `pub fn pack_starts_on(pack: &ChartInfo, bytes: Option<u64>, group_only_packs: bool, chart_under: bool) -> bool`. It is true when any of these holds:
    - the path, lowercased, contains `"basemap"`;
    - `!chart_under`;
    - `group_only_packs && bytes.is_none_or(|b| (b >> 20) <= 5000)`.
  - `pub fn starting_off(active: &[Arc<dyn ChartSource>], group: Option<&ChartGroup>, hidden: &HashSet<PathBuf>) -> HashSet<PathBuf>`. It returns the packs in the group, not in `hidden`, for which `pack_starts_on` is false.
    - `chart_under` means some BSB or ENC chart in the group, not in `hidden`, has bounds intersecting the pack's.
    - `group_only_packs` means every non-basemap chart in the group is MbTiles.
- Changes `Quilt::select`: a pack whose path contains "basemap" (case ignored) is dropped when `view_scale(z) < scale / 4.0` and a BSB or ENC chart is also in the output.

- [ ] **Step 1: Write the failing tests**

In `quilt.rs` tests:
- `pack_alone_starts_on_in_mixed_group`: `starting_off` with a pack whose bounds meet no KAP → empty.
- `pack_over_kap_starts_off`.
- `pack_starts_on_in_packs_only_group`.
- `big_pack_starts_off_even_in_packs_only_group`: bytes `5001 << 20`.
- `basemap_path_starts_on_any_case`: `/c/BaseMap/x.mbtiles`.
- `basemap_pack_cut_past_four_times_only_over_charts`:
  - The pack has scale 50 000, with a KAP under it.
  - At the zoom where `view_scale < 12 500`, the pack is not selected.
  - With no KAP, it is still selected.

In `mbtiles.rs` tests:
- `overlay_type_read_from_metadata`: fixture with `type=overlay` → `is_overlay_pack()`.
- `file_bytes_is_file_length`.

- [ ] **Step 2: Run them and check they fail**

Run: `cargo test -p dhruva-charts --test quilt --test mbtiles` → FAIL.

- [ ] **Step 3: Implement**

Write the functions and the trait methods. In `select`, apply the basemap cut after the pack list is built, before the 500-tile cut-off.

- [ ] **Step 4: Run them and check they pass**

Run: `cargo test -p dhruva-charts` → PASS.

- [ ] **Step 5: Commit**

Message: `Chart display: when a pack starts on; basemap packs give way to charts`.

### Task 4: Packs in a tile layer of their own

> **Rework (2026-12-21, done in Task 4b):** packs go back into the chart tile, under the KAPs. `render_pack_png`, the pack cache and `Engine::render_pack_tile` are removed again. The dimming and the two-pass pack order stay.

**Files:**
- Modify:
  - `crates/dhruva-charts/src/render.rs`: split the layers, plus a pack cache.
  - `crates/dhruva-charts/src/mbtiles.rs`: `blend` dims at Dusk and Night.
- Test: `crates/dhruva-charts/tests/render.rs` (create it if missing; otherwise use the existing test module)

**Interfaces:**
- Changes `render_png(tile, mode)`:
  - It draws base maps, KAPs and anything else that is not a pack. Packs are never drawn here.
  - Packs are never in the ENC clip masks.
  - It keeps its sea fill and its 512-tile cache.
- Produces `pub fn render_pack_png(&self, tile: TileId, mode: ColourMode) -> Result<Option<Arc<Vec<u8>>>, ChartError>`:
  - The selected packs are drawn on a transparent canvas, in two passes: `is_overlay_pack() == false` first, then `true`.
  - Within each pass the order is coarse to fine (scale descending), so the finest pack is drawn last.
  - It returns `None` when no pack is selected.
  - Results, `None` included, go in their own `LruCache<(TileId, ColourMode), Option<Arc<Vec<u8>>>>` of 256 entries.
- Changes pack dimming: Day × 1, Dusk × 0.8, Night × 0.3, rounded to nearest.

- [ ] **Step 1: Write the failing tests**

- `packs_not_in_chart_layer`: with a KAP and a red pack covering the tile, `render_png` has no red pixel.
- `pack_layer_transparent_where_pack_has_no_data`: the corner outside the pack's bounds has alpha 0.
- `pack_layer_none_without_packs`: KAP only → `Ok(None)`.
- `overlay_pack_drawn_after_finer_base_pack`: a base pack (finer) is red and an overlay pack is blue, with the same pixel → blue.
- `finer_pack_on_top_within_a_pass`.
- `night_pack_never_white`: a white pack at Night → max channel ≤ 77. At Dusk → 204.

- [ ] **Step 2: Run them and check they fail**

Run: `cargo test -p dhruva-charts --test render` → FAIL.

- [ ] **Step 3: Implement**

Filter `charts_for` output by kind in each function. Give each its own cache, and keep the existing "only cache when all charts drew" rule for both.

- [ ] **Step 4: Run them and check they pass**

Run: `cargo test -p dhruva-charts` → PASS.

- [ ] **Step 5: Commit**

Message: `Chart display: draw tile packs in their own layer, over the charts (reverses R22)`. Also add one line to `docs/superpowers/plans/2026-12-20-vector-charts-s57-decisions.md` under R22: "Reversed 2026-12-21: packs draw over charts, see 2026-12-21-what-shows-on-the-chart-design.md".

### Task 4b: Packs back under the official charts

The user's layer order (design, "Layer order"): overlays; ENC and KAP; packs; CM93 later; base map. A pack shows only where no official chart has data.

**Files:**
- Modify: `crates/dhruva-charts/src/render.rs`, `crates/dhruva-charts/src/quilt.rs`, `crates/dhruva-charts/src/source.rs`, `crates/dhruva-charts/src/mbtiles.rs`, `crates/dhruva-engine/src/engine.rs`, `docs/superpowers/plans/2026-12-20-vector-charts-s57-decisions.md` (the R22 line)
- Test: `crates/dhruva-charts/tests/render.rs`, `crates/dhruva-charts/tests/quilt.rs`, `crates/dhruva-charts/tests/mbtiles.rs`, `crates/dhruva-engine/tests/engine.rs`

**Interfaces:**
- `render_png(tile, mode)` draws, in order: sea; base maps; packs (non-overlay pass, then `is_overlay_pack()` pass, each coarse to fine); then KAPs coarse to fine, each clipped out where a selected ENC of equal or finer scale covers (as before). Packs are never clipped and never in a clip mask. One 512-entry cache, as before.
- Removed: `render_pack_png` and its cache; `Engine::render_pack_tile`; `pack_starts_on`, `starting_off`, `ChartSource::file_bytes` and the `MbTilesChart` file size; the basemap cut in `Quilt::select`; their tests.
- Kept: `is_overlay_pack`; pack dimming (Dusk × 0.8, Night × 0.3).
- Engine tests that read a pack's pixel go back to `render_tile`.
- The R22 line in the decisions doc reads: "Kept and extended 2026-12-21: packs draw under all official charts (ENC and KAP), by the user's choice; see 2026-12-21-what-shows-on-the-chart-design.md".

- [ ] **Step 1: Write the failing tests** (in `tests/render.rs`)

- `kap_hides_coarser_pack`: a KAP (red) and a coarser pack (blue) cover the same pixel → red.
- `kap_hides_finer_pack`: a KAP (red) and a finer pack (blue) → red. (Before, a finer pack drew over a coarser KAP.)
- `pack_shows_where_no_kap_has_data`: a KAP covering half the tile; the other half shows the pack, over the base map.
- `overlay_pack_drawn_after_finer_base_pack` and `finer_pack_on_top_within_a_pass`, kept, now on `render_png`.
- `night_pack_never_white`, kept, now on `render_png`.
- Engine: `enc_hides_pack_in_headless_render`: `render_tile_with_vectors` at a tile with an ENC cell and a pack → an ENC-coloured pixel where the cell has data.

- [ ] **Step 2: Run them and check they fail**

Run: `cargo test -p dhruva-charts --test render` and the engine test → FAIL (the pack is not in `render_png`).

- [ ] **Step 3: Implement**

Follow the Interfaces above. Remove the dropped code and tests named above.

- [ ] **Step 4: Run them and check they pass**

Run: `cargo test --workspace`, `cargo clippy --workspace -- -D warnings`, `cargo fmt --check` → all clean.

- [ ] **Step 5: Commit**

Message: `Chart display: packs back under the official charts, by the user's choice`.

### Task 4c: Overlay packs on top of the charts

The user's call (design decision 12): `type=overlay` packs (see-through, like OpenSeaMap seamarks) go on top of the official charts, and start off. Start-off is Task 7's (session switches); until then an overlay pack shows when picked.

**Files:**
- Modify: `crates/dhruva-charts/src/render.rs`, `crates/dhruva-engine/src/engine.rs`
- Test: `crates/dhruva-charts/tests/render.rs`, `crates/dhruva-engine/tests/engine.rs`

**Interfaces:**
- `TileRenderer` keeps two quilts built from the same settings: the chart quilt, with every overlay pack added to `hidden`, and the overlay quilt, with every chart that is not an overlay pack added to `hidden`. So an overlay pack never limits or cuts another chart's range, and the reverse.
- `render_png(tile, mode)`: as in Task 4b, from the chart quilt; it never draws an overlay pack. The overlay pass of Task 4b goes away.
- `pub fn render_overlay_png(&self, tile: TileId, mode: ColourMode) -> Result<Option<Arc<Vec<u8>>>, ChartError>`: the overlay packs the overlay quilt picks, coarse to fine, on a transparent canvas, dimmed as other packs. `Ok(None)` when none is picked. Its own LRU of 256 entries keyed `(TileId, ColourMode)`. A pack that fails is skipped, as in `render_png`.
- `pub fn has_overlay_packs(&self) -> bool`: true when the overlay quilt has any chart.
- `Engine::render_overlay_tile(z: u8, x: u32, y: u32, mode: ColourMode) -> Result<Option<Vec<u8>>>` and `Engine::overlay_packs_on(&self) -> bool`.
- `render_tile_with_vectors` paints the overlay tile over the vectors when there is one.

- [ ] **Step 1: Write the failing tests**

- `overlay_pack_not_in_chart_tile`: a KAP (red) and an overlay pack (blue) over the same pixel → `render_png` is red, with no blue anywhere.
- `overlay_tile_has_overlay_pack`: same setup → `render_overlay_png` is `Some`, blue at that pixel.
- `overlay_tile_transparent_where_no_data`: alpha 0 outside the overlay pack's bounds.
- `overlay_tile_none_without_overlay_packs`: a KAP and a normal pack → `Ok(None)`.
- `overlay_pack_does_not_change_chart_pick`: a KAP alone and the KAP plus an overlay pack give the same `render_png` bytes, at a zoom past the KAP's own scale (overzoom).
- `overlay_tile_night_never_white`: a white overlay pack at Night → max channel ≤ 77.
- Engine: `overlay_pack_over_enc_in_headless_render`: `render_tile_with_vectors` with an ENC cell and an overlay pack → the overlay colour where both have data. And `overlay_packs_on` is true with one, false without.

- [ ] **Step 2: Run them and check they fail**

Run: `cargo test -p dhruva-charts --test render` and the engine test → FAIL.

- [ ] **Step 3: Implement**

Follow the Interfaces above.

- [ ] **Step 4: Run them and check they pass**

Run: `cargo test --workspace`, `cargo clippy --workspace -- -D warnings`, `cargo fmt --check` → all clean.

- [ ] **Step 5: Commit**

Message: `Chart display: overlay packs on top of the charts, by the user's choice`.

### Task 5: Auto groups in the engine

**Files:**
- Modify: `crates/dhruva-engine/src/engine.rs`
- Test: `crates/dhruva-engine/tests/engine.rs` (the chart groups module)

**Interfaces:**
- Consumes: Task 2's functions.
- Produces, on `Engine`:
  - `pub fn list_auto_chart_groups(&self) -> Vec<ChartGroup>`: empty while the switch is off.
  - `pub fn auto_chart_groups_on(&self) -> bool`.
  - `pub fn set_auto_chart_groups_on(&self, on: bool) -> Result<()>`:
    - It saves `chart_groups_auto` as `"true"` or `"false"`.
    - Turning the switch off while an auto group is active switches to All charts, saves that, and sends `ChartsChanged`.
  - `pub fn copy_auto_chart_group(&self, id: &str) -> Result<ChartGroup>`:
    - It saves a hand-made group with a new id and the same element.
    - Its name is the auto name, or `"{name} 2"`, `"{name} 3"` and so on when the name is taken (ignoring case).
- `Charts` gains `auto: Vec<ChartGroup>`, rebuilt in `install` from `dirs` and the catalog.
- Changes:
  - `set_active_chart_group(Some(id))` with an auto id looks the group up in `auto`. An auto id that is not listed is `InvalidInput`.
  - `group_covers` resolves auto ids the same way.
  - `save_chart_group` and `delete_chart_group` with an auto id are `InvalidInput`.
  - Restore in `open`: if the saved id `is_auto` and the switch is on, set `group` to a group built from `auto_group_folder(id)`, named by its last part. If the switch is off, the active group is `None`.

- [ ] **Step 1: Write the failing tests**

- `auto_groups_listed_after_scan`: chart dirs with `KAP/` and `MBTiles/` fixtures → three groups.
- `auto_group_active_survives_restart_and_is_named_before_scan`: on reopen with a FIFO-blocked first scan (as in `open_does_not_wait_for_the_chart_scan`), `active_chart_group()` is the auto id. When the scan finishes, the tiles hold only that folder's charts.
- `save_and_delete_refuse_auto_ids`.
- `switch_off_while_active_falls_back_to_all`.
- `saved_auto_id_ignored_while_switch_off`.
- `copy_with_taken_name_gets_2`.
- `group_covers_works_with_auto_ids`.

- [ ] **Step 2: Run them and check they fail**

Run: `cargo test -p dhruva-engine --test engine chart_groups` → FAIL.

- [ ] **Step 3: Implement**

Follow the Interfaces above.

- [ ] **Step 4: Run them and check they pass**

Run: `cargo test -p dhruva-engine` → PASS.

- [ ] **Step 5: Commit**

Message: `Chart display: automatic groups in the engine`.

### Task 6: When the active auto group goes away

**Files:**
- Modify: `crates/dhruva-engine/src/engine.rs` (`Scanned`, `scan`, both install sites, `EngineConfig`)
- Modify: `app/rust/src/api.rs` (`open` gains `storage_limited: bool`); `app/lib/main.dart`, `app/lib/engine/engine_api.dart` (`BridgeEngineApi.open`)
- Test: `crates/dhruva-engine/tests/engine.rs`

**Interfaces:**
- Consumes: `ScanReport.unreadable` from Task 1.
- Produces:
  - `EngineConfig.storage_limited: bool`, default false. The app sets it to `needsAllFilesAccess && !await hasAllFilesAccess()` before `open`.
  - `pub enum GroupNotice { Gone { name: String }, Unreadable { name: String } }`.
  - `pub fn take_group_notice(&self) -> Option<GroupNotice>`: it returns the last notice and clears it.
- Behaviour after each install, with the active group an auto one:
  - **Unreadable**: some `unreadable` path is at, above or below the folder; or `storage_limited` is set and the folder has no chart. Then set `group = None`, rebuild, keep the saved setting, and set the notice to `Unreadable`.
  - **Gone**: otherwise, the id is not in the new `auto`. Then set `group = None`, delete the setting `chart_group_active`, and set the notice to `Gone`. If the delete fails, keep `group = None` and push `(db_path, "could not save the chart group: {e}")` onto `errors`.
  - When a later install finds the saved auto id in `auto` again and the active group is `None` from an `Unreadable` fallback, make it active again. Keep `pending_auto: Option<String>` in `Charts` for this.
- Locks: in both `set_chart_dirs` and `first_scan`, take `core` and then `charts`, and do install, check and save while holding both. `scan()` itself still runs with no lock.

- [ ] **Step 1: Write the failing tests**

- `removed_folder_falls_back_to_all_and_saves`: `set_chart_dirs` without the folder → `active_chart_group() == None`, the notice is `Gone`, and after reopen it is still None.
- `unreadable_folder_keeps_saved_group_and_returns`:
  - Make the folder mode 0o000 (unix), then `set_chart_dirs` → the notice is `Unreadable`, active is None, and the stored setting still holds the id.
  - Restore the mode and rescan → the auto id is active again.
- `unreadable_subfolder_counts_as_unreadable`.
- `storage_limited_empty_folder_counts_as_unreadable`.
- `bad_basemap_in_folder_is_not_unreadable`.
- `fallback_save_failure_still_shows_all_and_reports`:
  - There is no store-failure hook today. Add `#[doc(hidden)] pub fn fail_store_writes(&self, on: bool)` on `Store`, reached through a hidden `Engine` test hook, following the `EngineConfig` test hooks.
  - With it on, the fallback must still show All charts and leave an `errors` entry.
- `pick_during_install_is_not_wiped`:
  - Run `set_active_chart_group(Some(hand))` on a thread while `set_chart_dirs` runs, released by a FIFO (as `set_chart_dirs_during_the_first_scan_wins` does).
  - Afterwards the store and memory agree on `hand`.

- [ ] **Step 2: Run them and check they fail**

Run: `cargo test -p dhruva-engine --test engine group` → FAIL.

- [ ] **Step 3: Implement**

Follow the Interfaces above. Run `flutter_rust_bridge_codegen generate` after the `open` change, then fix `main.dart` and `FakeEngineApi` if needed.

- [ ] **Step 4: Run them and check they pass**

Run: `cargo test --workspace` → PASS. In `app/`, `flutter analyze` → no issues.

- [ ] **Step 5: Commit**

Message: `Chart display: fall back to all charts when an auto group goes, keep it when unreadable`.

### Task 7: Session switches and "Charts here" in the engine

**Files:**
- Modify: `crates/dhruva-engine/src/engine.rs`
- Test: `crates/dhruva-engine/tests/engine.rs`

**Interfaces:**
- `Charts` gains `session_off: HashSet<PathBuf>`, the charts and normal packs switched off this session, and `overlay_on: HashSet<PathBuf>`, the overlay packs switched on this session. Every chart and normal pack starts on; every overlay pack starts off. `rebuild` passes `hidden ∪ failed_cells ∪ session_off ∪ (overlay packs − overlay_on)` to the renderer. On `install`, drop the paths no longer in the catalog from both.
- Produces, on `Engine`:
  - `pub fn set_chart_on(&self, path: &Path, on: bool, centre: LatLon) -> Result<()>`:
    - An unknown path is `InvalidInput`.
    - With `on == false`, if this chart is the only non-basemap chart of the active group that is on and whose bounds contain `centre`, it is `InvalidInput("only chart here")`.
    - It sends `ChartsChanged`.
  - `set_chart_on` on an overlay pack adds it to or removes it from `overlay_on`; the "only chart here" rule does not apply to overlay packs and they do not count as a chart under the centre.
  - `pub fn switch_all_back_on(&self)`: clears `session_off` (not `overlay_on`), rebuilds, sends `ChartsChanged`.
  - `pub fn any_chart_switched(&self) -> bool`: true when `session_off` is not empty.
  - `pub fn charts_here(&self, view: ViewArea) -> Vec<ChartHere>`, with these types:

    ```rust
    pub struct ViewArea { pub centre: LatLon, pub bounds: Bounds, pub z: u8 }
    pub struct ChartHere { pub info: ChartInfo, pub state: ChartHereState }
    pub enum ChartHereState { On, OnlyChartHere, NotDrawnAtThisZoom, OffThisSession, HiddenInSettings }
    ```

    - Listed: charts of the active group whose bounds contain the centre, plus every non-basemap chart that `charts_for` picks for the visible tiles at `z`.
    - Visible tiles: if more than 100 at `z`, step `z` down until ≤ 100.
    - Pick with a quilt in which only the Settings-hidden and failed charts are out. Cache it in `Charts` as `listing_quilt`; it equals the renderer's quilt while nothing is off, so no second `Quilt::new` is built then.
    - State precedence: `HiddenInSettings` > `OffThisSession` > `OnlyChartHere` > `NotDrawnAtThisZoom` > `On`.
    - Sort by scale, ascending (most detailed first).
    - Work with `Arc` clones taken under the lock and no lock held while picking.
- Changes:
  - `group_covers` skips charts in the effective hidden set (not only Settings-hidden).

- [ ] **Step 1: Write the failing tests**

- `switched_off_chart_not_drawn_not_saved_back_after_restart`.
- `cannot_switch_off_last_chart_at_centre`: the failure path.
- `switch_all_back_on_clears_and_any_chart_switched_reports`.
- `overlay_pack_off_at_start_then_on`: `render_overlay_tile` is `None` and `overlay_packs_on` false at start; after `set_chart_on(path, true, …)` it is `Some`; `switch_all_back_on` leaves it on; `any_chart_switched` stays false.
- `switched_off_pack_not_drawn_and_back_on`: a pack's pixel (where no KAP covers) is gone after `set_chart_on(false)` and back after `switch_all_back_on`.
- `group_covers_false_over_switched_off_pack`.
- `charts_here_states_and_order`: a KAP, an ENC, a pack and a Settings-hidden KAP at the centre.
- `charts_here_bounded`: with z 18 and world bounds the call returns, and it takes under 200 ms in `--release`. Mark it `#[ignore]` with a note. Without `--release`, only check that it returns.
- `anchor_alarm_unaffected_by_switches`: arm with a Boat GPS fix, switch every chart off and set an auto group, drag the fix past the radius → `AnchorState::Alarm`.

- [ ] **Step 2: Run them and check they fail**

Run: `cargo test -p dhruva-engine --test engine` → FAIL.

- [ ] **Step 3: Implement**

Follow the Interfaces above.

- [ ] **Step 4: Run them and check they pass**

Run: `cargo test --workspace` → PASS. Then run `cargo clippy --workspace -- -D warnings` → clean.

- [ ] **Step 5: Commit**

Message: `Chart display: session on/off for charts and packs, and "Charts here"`.

### Task 8: Bridge and EngineApi

**Files:**
- Modify: `app/rust/src/api.rs`, `app/lib/engine/engine_api.dart`, `app/test/fakes/fake_engine_api.dart`
- Generated: `app/lib/src/rust/` (by codegen only)
- Test: `app/test/engine_api_test.dart`

**Interfaces** (Dart names on `EngineApi`; Rust names are the snake_case forms on `DhruvaEngine`):
- `List<ChartGroupDto> listAutoChartGroups();`
- `bool autoChartGroupsOn();`
- `void setAutoChartGroupsOn(bool on);`
- `ChartGroupDto copyAutoChartGroup(String id);`
- `GroupNoticeDto? takeGroupNotice();` with `class GroupNoticeDto { GroupNoticeKind kind; String name; }` and `enum GroupNoticeKind { gone, unreadable }`.
- `void setChartOn(String path, bool on, double lat, double lon);`
- `void switchAllBackOn();`
- `bool anyChartSwitched();`
- `List<ChartHereDto> chartsHere(double lat, double lon, double south, double west, double north, double east, int z);` with `ChartHereDto { ChartInfoDto info; ChartHereStateDto state; }`.
- `bool overlayPacksOn();`
- `Future<Uint8List?> renderOverlayTile(int z, int x, int y, ColourModeDto mode);`

Each of these is `#[frb(sync)]`, except `renderOverlayTile`, which is async like `renderTile`. Errors are `BridgeError`, as today.

`FakeEngineApi` keeps these in fields that tests set: `autoGroups`, `autoOn`, `notice`, `sessionOff` (a `Set<String>`), `chartsHereList`, `anySwitched`, `overlayPacksOnValue`. It records calls in `calls` (the existing pattern).

- [ ] **Step 1: Write the failing test**

`engine_api_test.dart`: a test opens the bridge against fixture charts with the `KAP/` and `MBTiles/` subfolders, and expects `listAutoChartGroups()` to have length 3 and `chartsHere(...)` to be non-empty.

- [ ] **Step 2: Run it and check it fails**

Run: `flutter test -j 1 test/engine_api_test.dart` → FAIL.

- [ ] **Step 3: Implement**

Add the bridge methods and DTOs, run codegen, then update `BridgeEngineApi` and `FakeEngineApi`.

- [ ] **Step 4: Run it and check it passes**

Run the same command, then `flutter analyze` → PASS and clean.

- [ ] **Step 5: Commit**

Message: `Chart display: bridge the group and switch calls`.

### Task 9: The overlay pack layer in the app

**Files:**
- Modify:
  - `app/lib/map/engine_tile_provider.dart`: a layer in the key, and an overlay render.
  - `app/lib/map/chart_screen.dart`: the layer list.
- Test: `app/test/overlay_pack_layer_test.dart`

**Interfaces:**
- `enum EngineTileLayer { charts, overlayPacks }`. `EngineTileProvider` gains a `layer` constructor argument, default `charts`. `EngineTileImage` gains a `layer` field that is part of `==` and `hashCode`.
- For `overlayPacks`, `_load` calls `api.renderOverlayTile`. On `null` it returns the transparent stand-in and does not evict it, since "no overlay here" is a real result.
- `chart_screen.dart`: a second `TileLayer`, directly after `VectorChartLayer` and before the tide and other overlay layers, keyed `ValueKey(('overlayPacks', widget.mode, _chartsGeneration))`, present only while `_overlayPacksOn`. That is read from `api.overlayPacksOn()` on start and on each `ChartsChanged`.

- [ ] **Step 1: Write the failing tests**

- `chart_and_overlay_tiles_have_different_keys`: same z/x/y/mode/generation, layers `charts` and `overlayPacks` → not equal.
- `overlay_layer_absent_when_none_on`: `overlayPacksOnValue = false` → one `TileLayer`.
- `overlay_layer_above_vector_below_tides`: with `overlayPacksOnValue = true`, the overlay `TileLayer` comes after `VectorChartLayer` and before the tide layer in `FlutterMap.children`.
- Run each in both sizes.

- [ ] **Step 2: Run them and check they fail**

Run: `flutter test -j 1 test/overlay_pack_layer_test.dart` → FAIL.

- [ ] **Step 3: Implement**

Follow the Interfaces above.

- [ ] **Step 4: Run them and check they pass**

Run the same command → PASS.

- [ ] **Step 5: Commit**

Message: `Chart display: a tile layer for overlay packs, over the vector charts`.

### Task 10: The sheet

**Files:**
- Create: `app/lib/map/chart_sheet.dart`: the sheet, which replaces `showGroupSheet`.
- Modify:
  - `app/lib/map/group_button.dart`: the mark; delete `showGroupSheet` once nothing uses it.
  - `app/lib/map/chart_screen.dart`: `_openGroups`, `_readGroups`, `_onKey`, the notices; remove `TidesLayerSwitch` from `_openMenu`.
  - `app/lib/theme.dart`: `markDot` if a size is needed (Comfortable 12, Compact 10).
- Test: `app/test/chart_sheet_test.dart`, `app/test/group_switch_test.dart`, `app/test/chart_screen_test.dart`

**Interfaces:**
- `Future<String?> showChartSheet(BuildContext context, {required EngineApi api, required String? active, required LatLng centre, required LatLngBounds bounds, required int zoom, required TidePrefsController tidePrefs})`:
  - It pops with a group id, `allChartsChoice`, or `null`, as `showGroupSheet` does today.
  - Its constraints are `BoxConstraints(maxHeight: MediaQuery.sizeOf(context).height * 0.5)`.
  - It contains one `ListView.builder`, holding the section headings and rows:
    1. **Groups**:
       - `All charts`, the hand-made groups, the heading `From chart folders`, then the auto groups.
       - A row whose group does not cover the centre (`groupCovers(id, centre)`) is greyed (theme disabled colour) with subtitle `No charts here`, and is still tappable.
       - On Linux the row's leading is its key `0`–`9`, for the first ten rows only.
    2. **Overlays**: `TidesLayerSwitch` inside `ListTileTheme(data: ListTileThemeData(minTileHeight: sizes.sheetRow))`.
    3. **Charts here**:
       - If `anyChartSwitched()`, the first row is `Switch all back on`.
       - Then one `SwitchListTile` per `ChartHereDto`. Its title is the name. Its subtitle is `"{kind} · 1:{scale}"`, plus the state text where the state is not `On`.
       - `HiddenInSettings` rows have no switch; `OnlyChartHere` rows have a disabled switch.
       - A toggle calls `setChartOn(path, on, centre)` and then re-reads both lists. A `ChartsChanged` while the sheet is open does the same.
  - Kind text: `KAP`, `vector`, `pack`.
- `GroupButton` gains `bool marked`. When it is true, the icon is wrapped in a `Badge` (small dot), and the tooltip ends with `. Some charts switched off`.
- Keys: `_onKey` uses `[...listChartGroups(), ...listAutoChartGroups()]`; `n > length` does nothing.
- On `ChartsChanged`, `chart_screen.dart` calls `takeGroupNotice()` and shows the exact messages as a SnackBar.

- [ ] **Step 1: Write the failing tests**

Each test runs in Compact and Comfortable; the key tests also run as Linux.

- `sections_in_order`: Groups, Overlays, Charts here.
- `auto_groups_after_heading_and_greyed_when_not_here`: the greyed row is still tappable and pops its id.
- `keys_follow_combined_list_and_ignore_pan`: press `4` → `setActiveChartGroup` gets the first auto id. Then pan the fake view, press `4` again → the same id.
- `key_hints_on_linux_only`.
- `tides_switch_in_sheet_not_in_menu`: open the menu → no `tidesLayerSwitch`. Open the sheet → it is there, and toggling it changes `TidePrefs.layerOn`.
- `charts_here_rows_states`: the three state texts appear; `Hidden in Settings` has no `Switch`; `Only chart here` is disabled.
- `toggle_refreshes_rows`.
- `switch_all_back_on_shown_and_clears_mark`: the fake `anySwitched = true` → the button has a `Badge` and the sheet's first chart row is `Switch all back on`. Tapping it calls `switchAllBackOn`.
- `sheet_height_at_most_half`: in portrait and landscape, the sheet height is ≤ 0.5 × the screen height.
- `row_heights_meet_floors`: every row is ≥ 44 in Compact and ≥ 48 in Comfortable, the Tides row included.
- `night_has_no_white`: pump in Night and walk every `Text` and `Icon` colour in the sheet → none equal to `Colors.white`, and red ≥ green and blue.
- `group_notices_shown`: the fake notice is `gone`/`unreadable` → the exact messages.

- [ ] **Step 2: Run them and check they fail**

Run: `flutter test -j 1 test/chart_sheet_test.dart` → FAIL.

- [ ] **Step 3: Implement**

Follow the Interfaces above.

- [ ] **Step 4: Run them and check they pass**

Run the sheet, group switch and chart screen test files one at a time → PASS.

- [ ] **Step 5: Commit**

Message: `Chart display: one sheet for groups, overlays and charts here; Tides moves into it`.

### Task 11: Settings → Chart groups

**Files:**
- Modify: `app/lib/settings/chart_groups_screen.dart`
- Test: `app/test/chart_groups_test.dart`, `app/test/chart_groups_size_test.dart`

**Interfaces:**
- Below the hand-made groups:
  - A `SwitchListTile` `Make a group for each chart folder`, bound to `autoChartGroupsOn` and `setAutoChartGroupsOn`.
  - The heading `From chart folders`.
  - One row per auto group with a single action, `Copy to my groups`, which calls `copyAutoChartGroup` and reloads. There is no Rename or Delete.

- [ ] **Step 1: Write the failing tests**

- `auto_groups_have_copy_not_rename_or_delete`.
- `switch_off_hides_auto_rows`.
- `copy_adds_hand_made_group`.
- Size floors in both sizes, also as Linux.

- [ ] **Step 2: Run them and check they fail**

Run: `flutter test -j 1 test/chart_groups_test.dart` → FAIL.

- [ ] **Step 3: Implement**

Follow the Interfaces above.

- [ ] **Step 4: Run them and check they pass**

Run both test files one at a time → PASS.

- [ ] **Step 5: Commit**

Message: `Chart display: auto groups in Settings → Chart groups`.

### Task 12: Whole-branch check

- [ ] **Step 1: Run every gate in the Global Constraints**

Expected: all clean. Run `flutter test -j 1` over the whole of `app/test`.

- [ ] **Step 2: Run real-chart tests if chart folders are set**

If `DHRUVA_TEST_CHARTS` or `DHRUVA_TEST_ENC` is set, run `cargo test --release -p dhruva-engine --test real_charts -- --ignored` and `cargo test --release -p dhruva-engine charts_here_bounded -- --ignored`.

Expected: pass. A large ENC folder must give one auto group per chart folder and no more.

- [ ] **Step 3: Run `flutter build linux` and look at the app**

Then run the app on Linux with a KAP folder and a satellite MBTiles folder. Check:
- the sheet's three parts;
- the pack under the KAP, showing in the KAP's gaps and where the KAP is switched off for the session;
- an overlay pack (if one is at hand) off at start, and on top of the KAP and ENC once switched on;
- the button mark;
- Night;
- both sizes (Settings → UI size).

Record what was seen in the PR body.

- [ ] **Step 4: Commit any fixes**

Message: `Chart display: fixes from the whole-branch check`.
