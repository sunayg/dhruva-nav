# Vector Charts, Part 2 (Updates, New Editions, Object Details) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ENC cells open with their S-57 update files (`.001`, `.002`, …) applied, a new edition replaces the old one cleanly, and tapping a vector chart lists the objects under the finger with their details.

**Architecture:** `dhruva-s57` merges update files into the raw records of a base cell before building features, keeps per-edge data (masks, cell-limit edges, QUAPOS) and true coverage (holes, CATCOV=2), and writes a prepared `.dpc` whose small metadata block comes first and whose freshness covers the base and all its update files. `dhruva-charts` scans from that metadata only, reports update problems by file name, and the engine prunes stale `.dpc` files after each scan. `dhruva-s52` adds a pick (hit test) using the same chart choice and visibility rules as the draw lists; the engine exposes it with decoded attribute names and values; the app shows a "Chart objects" sheet on tap.

**Tech Stack:** Rust (edition 2024), `postcard` + `serde` (already used). Flutter, `flutter_map` 8.x. Reference for update rules: IHO S-57 Edition 3.1 Part 3 §8 (updating), and GDAL's `ogr/ogrsf_frmts/s57/s57reader.cpp` (`ApplyRecordUpdate`, `ApplyUpdates`; MIT) or OpenCPN's copy of it (GPL).

**Spec:** `docs/superpowers/specs/2026-12-20-vector-chart-drawing-design.md`, section "Updates and object details" (approved 2026-12-20). Part 1 plan: `docs/superpowers/plans/2026-12-20-vector-charts-s57.md`; part 1 rulings R1–R36 are in `.superpowers/sdd/2026-12-20-vector-charts-s57/progress.md` on branch `vector-chart-drawing`. Read the spec section and `CLAUDE.md` first.

**Not in this plan:** CM93 (part 3); watching chart folders for new files (updates take effect at the next scan: app start or a chart-folder change, as for any new chart); highlighting a picked object on the map; course-up view.

## Global Constraints

- "Showing a chart without its updates is showing a stale chart" (spec). A cell whose updates could not all be applied is still shown, with every update that did apply, and is listed in the chart errors by the update file's name with the words "may be out of date". Never silently stale.
- An update file is applied whole or not at all. A cell is never left half-updated.
- A bad base or update file never panics a reader and never stops other charts loading (`catch_panic` stays around cell loading).
- All chart logic, the hit test and attribute decoding included, is in Rust. Dart only shows the result.
- Caches stay bounded. The `.dpc` folder is a cache: pruning may delete any file in it that no scanned cell uses.
- Every change of the `S57Cell` serialised form bumps `PREPARED_VERSION` and adds a new golden file (Task 1's test enforces it).
- Units in names (`_m`, `_nm`, `_deg`, `_px`, `_mm`). SPDX header on every new file. OpenCPN data files keep their notice in `crates/dhruva-s57/data/NOTICE`.
- UI: Compact and Comfortable, Day/Dusk/Night (Night: no white), sizes from `DhruvaSizes.of(context)`, tap targets ≥ 40 px (≥ 48 px Comfortable).
- App changes stay out of `app/lib/map/vector/vector_layer.dart` and `vector_painter.dart` (another session is editing them).
- Shell: `export PATH="$HOME/.cargo/bin:$HOME/development/flutter/bin:$PATH" TMPDIR=<worktree>/target/tmp`. Never `sleep`; long jobs in the background. Test charts: `DHRUVA_TEST_ENC=$HOME/Documents/Charts/ENC-test` (US5NY1BE has `.001`/`.002`, US3NY1AE has `.001`/`.002`). Never commit them or data copied from them.

## Review Focus

1. **An update that fails halfway** (bad RVER, a record it modifies is missing, truncated file) → the cell shows base + earlier updates, nothing of the failed one, and the failed file is named. (Task 2: `failing_update_is_not_half_applied`, `truncated_update_is_reported`.)
2. **A new edition dropped in beside the old edition's update files** → the old updates are ignored and named, the `.dpc` is rebuilt, the new edition shows. (Task 5: `new_edition_reprepares`; Task 6: `new_edition_ignores_old_updates`.)
3. **An update file added after the cell was prepared** → the next scan applies it; the stale `.dpc` is not reused. (Task 5: `added_update_file_reprepares`.)
4. **Tapping where a finer raster chart wins, or under a finer cell's coverage** → only what is drawn there is listed (nothing from the coarse cell, nothing where the raster wins). (Task 7: `pick_uses_finest_cell_at_point`, `pick_under_finer_raster_is_empty`.)
5. **Pruning while the app runs** → never deletes the `.dpc` of a scanned cell, nor this process's own temp file mid-write. (Task 5: `prune_keeps_live_cells_and_own_temp`.)

---

### Task 1: Golden prepared form, and raw records kept whole

The reader today drops what updates need (RVER, RUIN, FOID, the full VRPT list, FSPT MASK, ATTV, DSID dates). Keep it all, with no change to the output.

**Files:**
- Modify: `crates/dhruva-s57/src/cell.rs` (split the record reading out to a new `crates/dhruva-s57/src/raw.rs`)
- Create: `crates/dhruva-s57/tests/golden/` and `crates/dhruva-s57/tests/golden.rs`

**Interfaces — Produces (crate-private, used by Tasks 2–4):**
- `raw.rs`: `pub(crate) struct Raw { name, edition: u32, update: u32, issue_date: String /* DSID ISDT */, nall, cscl, comf, somf, vectors: HashMap<(u8, u32), RawVector>, features: Vec<Option<RawFeature>>, feature_index: HashMap<u32 /* RCID */, usize> }` — features in file order; a deleted feature becomes `None` so order is kept.
- `RawVector { rver: u16, attrs: Vec<(u16, String)> /* ATTV */, sg2d: Vec<(i64, i64)>, sg3d: Vec<(i64, i64, i64)>, pointers: Vec<VectorPointer> }`, `VectorPointer { target: (u8, u32), ornt: u8, usag: u8, topi: u8, mask: u8 }`; begin/end node now come from `pointers` (TOPI 1, 2).
- `RawFeature { rcid: u32, rver: u16, prim: u8, objl: u16, attrs: Vec<(u16, String)>, pointers: Vec<Pointer> }`, `Pointer { target: (u8, u32), ornt: u8, usag: u8, mask: u8 }`.
- `Raw::read(iso, records) -> Result<Raw, S57Error>` unchanged in meaning.

- [ ] **Step 1: Golden test** `tests/golden.rs::s57cell_postcard_is_pinned`: build an `S57Cell` with `S57Cell::open` on the writer's default cell (`support/s57_writer.rs`), `postcard::to_stdvec(&cell)`, compare with `tests/golden/s57cell_v{PREPARED_VERSION}.bin`. If the file is missing: write it when `UPDATE_GOLDEN=1`, else fail. If bytes differ: fail with "S57Cell's serialised form changed: bump PREPARED_VERSION and run with UPDATE_GOLDEN=1". Never overwrite an existing file (so a changed form needs a new version). Run with `UPDATE_GOLDEN=1` once → creates `s57cell_v1.bin`; run again without → PASS.
- [ ] **Step 2: Failing unit tests** in `raw.rs` (`#[cfg(test)]`, cells from the writer bytes): `keeps_rver_and_rcid`, `keeps_all_vector_pointers_with_mask`, `keeps_fspt_usag_and_mask`, `keeps_dsid_issue_date`. Run `cargo test -p dhruva-s57 raw` → FAIL.
- [ ] **Step 3: Implement** `raw.rs`; `cell.rs` builds from it as before.
- [ ] **Step 4: Run** `cargo test -p dhruva-s57` (all existing tests and the golden) → PASS; `DHRUVA_TEST_ENC=… cargo test -p dhruva-s57 -- --ignored` → PASS.
- [ ] **Step 5: Commit** "S-57: keep whole raw records; pin the prepared form".

### Task 2: Apply update files

**Files:**
- Create: `crates/dhruva-s57/src/update.rs`, `crates/dhruva-s57/tests/update.rs`
- Modify: `crates/dhruva-s57/src/cell.rs`, `src/lib.rs`, `tests/support/s57_writer.rs` (update-file mode), golden (`s57cell_v2.bin`, `PREPARED_VERSION = 2`)

**Interfaces — Produces:**
- `pub fn update_files(base: &Path) -> Vec<(u32, PathBuf)>` — files beside `base` with the same stem and a 3-digit extension `001`–`999` (any case), sorted by number.
- `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct UpdateIssue { pub file: String /* file name, e.g. "US5NY1BE.003" */, pub message: String }`
- `S57Cell` gains `pub issue_date: String` (ISDT of the base or the last applied update) and `pub update_issues: Vec<UpdateIssue>`. `S57Cell::update` is the last update number applied.
- `S57Cell::open_updated(base: &Path) -> Result<S57Cell, S57Error>` — base plus its updates. `S57Cell::open` stays base-only.

Rules (check each against S-57 Part 3 §8 / GDAL `ApplyRecordUpdate`; where they disagree, follow S-57 and note it in the report):
- Next expected number is the base's UPDN + 1 (a re-issued base has UPDN > 0). Files numbered ≤ base UPDN are skipped silently.
- An update's DSID EDTN must equal the base's; otherwise the file is ignored with issue "belongs to edition N, not edition M; ignored" and does not count.
- Missing next number while a later one exists: issue "update K is missing", stop.
- Records by RUIN: 1 insert (the key must not exist; a feature is appended in file order); 2 delete (must exist, RVER = old + 1); 3 modify (must exist, RVER = old + 1, then: ATTF/NATF/ATTV rows set the value, and a value of a single DEL byte `0x7F` removes the attribute; FSPC (FSUI, FSIX 1-based, NSPT), SGCC (CCUI, CCIX, CCNC) and VRPC (VPUI, VPIX, NVPT) with their following rows: 1 insert before index, 2 delete count from index, 3 replace count from index). FFPC/FFPT are ignored (feature-to-feature links are not read).
- Each update is applied to a copy of `Raw`, committed only if every record applied. A failure gives the issue "<reason>; chart shown up to update K and may be out of date" and stops; later files are not tried.

- [ ] **Step 1: Writer update mode** `pub fn update_bytes(spec: &UpdateSpec) -> Vec<u8>` and `write_update(path, &UpdateSpec)`: `UpdateSpec { name, edition, update, records: Vec<UpdateRecord> }`, `UpdateRecord::{InsertPoint { rcid, objl, attrs, at }, DeleteFeature { rcid, rver }, ModifyAttrs { rcid, rver, set: Vec<(u16, String)> }, MoveNode { rcnm, rcid, rver, to } /* SGCC modify index 1 */, Raw(Vec<(String, Vec<u8>)>) }`. Export the base cell's RCIDs as constants (e.g. `BOYLAT_RCID`).
- [ ] **Step 2: Failing tests** `tests/update.rs`:
  - `insert_adds_feature` — `.001` inserts a BOYCAR → present, `cell.update == 1`.
  - `delete_removes_feature` — `.001` deletes the BOYLAT → absent.
  - `modify_sets_and_deletes_attributes` — COLOUR set to "4"; OBJNAM removed by `0x7F`.
  - `modify_moves_node` — moved isolated node changes the point's position.
  - `updates_apply_in_order` — `.001` sets COLOUR 4, `.002` sets 5 → "5", `update == 2`.
  - `failing_update_is_not_half_applied` — `.002` with one good modify then a modify with wrong RVER → none of `.002` applied, `.001` kept, one issue naming `DH5TEST1.002` and containing "may be out of date".
  - `truncated_update_is_reported` — `.001` cut in half → base only, issue names it, no panic.
  - `gap_stops` — `.001` and `.003` → `update == 1`, issue "update 2 is missing".
  - `other_edition_update_ignored` — `.001` with EDTN 6 on an edition-7 base → ignored, issue mentions edition.
  - `reissued_base_skips_old_updates` — base UPDN 2, `.001`–`.003` present → only `.003` applied.
  - `real_updates_match_gdal` — `#[ignore = "needs DHRUVA_TEST_ENC"]`; for every `.000` with updates under `DHRUVA_TEST_ENC`, if `ogrinfo` is on the PATH: run `ogrinfo -ro -so -al -oo UPDATES=APPLY <base>` and compare the feature count per class for DEPARE, DEPCNT, SOUNDG, LNDARE, COALNE, LIGHTS, BOYLAT, BOYCAR, BCNLAT, WRECKS, OBSTRN with `open_updated`; also `update_issues` is empty and `update` equals the last file's number. Skip with a message if `ogrinfo` is missing.
- [ ] **Step 3: Run** `cargo test -p dhruva-s57 --test update` → FAIL.
- [ ] **Step 4: Implement** `update.rs` (merge into `Raw`), `open_updated`; bump `PREPARED_VERSION` to 2 and create the v2 golden.
- [ ] **Step 5: Run** `cargo test -p dhruva-s57` → PASS; the ignored tests with `DHRUVA_TEST_ENC` → PASS.
- [ ] **Step 6: Commit** "S-57: apply update files".

### Task 3: Edge details: masked and cell-limit edges, QUAPOS

Area outlines must not be stroked along the cell limit (FSPT USAG=3) or masked edges (MASK=1), and low-accuracy edges (edge ATTV QUAPOS, ruling R10) must reach the line-style procedures.

**Files:**
- Modify: `crates/dhruva-s57/src/{cell.rs,geometry.rs,lib.rs}`, `crates/dhruva-s52/src/build.rs`, tests `crates/dhruva-s57/tests/cell.rs`, `crates/dhruva-s52/tests/build.rs`, writer; golden v3

**Interfaces — Produces:**
- `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct StrokePart { pub points: Vec<LatLon>, pub quapos: Option<u8> }`
- `Feature` gains `pub strokes: Option<Vec<StrokePart>>`: the parts a line instruction strokes, edges in feature order joined while they continue and have equal QUAPOS. For areas, edges with USAG=3 or MASK=1 are left out. `None` when the parts would equal the geometry and no edge has QUAPOS (saves memory; the builder then strokes the geometry as today).

- [ ] **Step 1: Failing tests:**
  - s57 `area_skips_cell_limit_edges` — an area with one USAG=3 edge: `strokes` has no point pair from that edge; fill rings unchanged.
  - s57 `masked_edge_not_stroked` — MASK=1 edge left out.
  - s57 `edge_quapos_reaches_parts` — COALNE over two edges, one with ATTV QUAPOS 4: two parts, `quapos` `Some(4)` and `None`.
  - s52 `cell_limit_edge_draws_no_line` — DEPARE with a USAG=3 edge: no `Line` item point lies on that edge (within 1 tile unit).
  - s52 `low_accuracy_coastline_is_dashed` — the COALNE above: the QUAPOS-4 part draws `LineKind::Dash`, the other `Solid` (SLCONS03).
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement.** Builder: `Shape::strokes()` uses `strokes` when present; when parts carry different QUAPOS, the line instructions are portrayed once per distinct QUAPOS value with that value set in the feature's attributes, each stroking only its parts. Bump `PREPARED_VERSION` to 3, v3 golden.
- [ ] **Step 4: Run** `cargo test -p dhruva-s57 -p dhruva-s52` → PASS.
- [ ] **Step 5: Commit** "S-57: masked and cell-limit edges not stroked; QUAPOS from edges".

### Task 4: True coverage: M_COVR holes and CATCOV=2

**Files:**
- Modify: `crates/dhruva-s57/src/cell.rs`, `crates/dhruva-charts/src/{enc.rs,render.rs}`, `crates/dhruva-s52/src/build.rs`; tests in `crates/dhruva-s57/tests/cell.rs`, `crates/dhruva-charts/tests/enc.rs`, `crates/dhruva-s52/tests/build.rs`; golden v4

**Interfaces — Produces:** `S57Cell::coverage` (and `ChartSource::coverage()` for ENCs) becomes *rings read even-odd*: the rings of `M_COVR` CATCOV=1 areas (outer and holes) plus the outer rings of CATCOV=2 areas. Documented on the field. Every consumer fills or tests one chart's rings together, even-odd; different charts' coverages are unioned (never even-odd across charts).

- [ ] **Step 1: Failing tests:**
  - s57 `coverage_has_holes_and_catcov2` — M_COVR CATCOV=1 square with a hole, plus a CATCOV=2 square elsewhere inside: coverage has 3 rings; point-in (even-odd) is false in the hole and in the CATCOV=2 square, true elsewhere inside.
  - charts `raster_shows_through_coverage_hole` — KAP 1:50 000 under an ENC 1:20 000 with a hole: tile pixels inside the hole are the KAP's, outside are clipped.
  - s52 `coarse_cell_draws_in_finer_cell_hole` — coarse and fine cell, the fine cell's coverage has a hole: the coarse DEPARE's triangles fill the hole.
  - s52 `overlapping_finer_cells_both_cover` — two finer cells whose coverage overlaps: a coarse label anchored in the overlap is dropped (today an even-odd test across both cells counts it as uncovered).
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement:** `render.rs::coverage_clip` fills each chart's rings as one even-odd path; `build.rs` emits one `ClipOut` per cell with all its rings, and the "under finer coverage" test checks each finer cell separately; bump `PREPARED_VERSION` to 4, v4 golden.
- [ ] **Step 4: Run** `cargo test --workspace` → PASS.
- [ ] **Step 5: Commit** "ENC coverage: holes and CATCOV=2 areas".

### Task 5: Prepared cells v2: metadata first, update-aware freshness, pruning

**Files:**
- Modify: `crates/dhruva-s57/src/{prepared.rs,lib.rs}`, `crates/dhruva-s57/tests/prepared.rs`, golden (`tests/golden/meta_v5.bin` beside the cell golden)

**Interfaces — Produces:**
- `.dpc` layout: `b"DHRUVAPC"`, `u32` LE `PREPARED_VERSION`, `u32` LE meta length, postcard `CellMeta`, postcard `S57Cell`. `PREPARED_VERSION = 5`.
- `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct SourceStamp { pub file: String, pub size: u64, pub mtime_ns: u64 }`
- `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct CellMeta { pub sources: Vec<SourceStamp> /* base first, then every file update_files() lists */, pub name: String, pub edition: u32, pub update: u32, pub issue_date: String, pub compilation_scale: u32, pub bounds: Bounds, pub coverage: Vec<Vec<LatLon>>, pub update_issues: Vec<UpdateIssue> }` with `pub fn scale(&self) -> u32` (as `S57Cell::scale`).
- `pub fn prepared_meta(path: &Path, cache_dir: &Path) -> Result<CellMeta, S57Error>` — reads only the prefix (header + meta) when fresh; otherwise prepares (`open_updated`, write `.dpc`) and returns the new meta.
- `open_prepared` keeps its signature; it now applies updates and uses the same freshness rule. `PreparedCell` gains `pub meta: CellMeta`.
- Fresh means: magic and version match, and `sources` equals the current stamps of the base and of every update file now beside it (so an added, removed or changed update, or a new `.000`, rebuilds).
- `pub fn prune_prepared(cache_dir: &Path, keep: &[PathBuf]) -> usize` — deletes `*.dpc` not named for a `keep` source, and `*.tmp` not made by this process (pid in its name); returns files removed; I/O errors are ignored per file.

- [ ] **Step 1: Failing tests** (`tests/prepared.rs`):
  - `meta_read_without_features` — after a first open, replace the `.dpc`'s cell part with garbage (keep the prefix): `prepared_meta` still returns the right name/edition/scale/coverage.
  - `added_update_file_reprepares` — prepare, then write `.001` → `open_prepared` returns `update == 1`.
  - `removed_update_file_reprepares` — prepare with `.001`, delete it → `update == 0`.
  - `new_edition_reprepares` — prepare edition 7, rewrite base as edition 8 → edition 8.
  - `update_issues_survive_in_meta` — a bad `.001`: issue in `prepared_meta` on the second (cached) read too.
  - `prune_keeps_live_cells_and_own_temp` — dir with live A.dpc, orphan B.dpc, a `.tmp` with our pid and one with another pid: after `prune_prepared(dir, [A])` only A.dpc and our `.tmp` remain, returns 2.
  - `meta_postcard_is_pinned` — golden for `CellMeta`, same rules as Task 1.
  - existing `second_open_uses_prepared_file`, `corrupt_prepared_file_is_rebuilt` still PASS.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test -p dhruva-s57` → PASS.
- [ ] **Step 5: Commit** "Prepared cells: metadata first, updates in the freshness check, pruning".

### Task 6: Scan from metadata, report update problems, prune

**Files:**
- Modify: `crates/dhruva-charts/src/{enc.rs,catalog.rs}`, `crates/dhruva-charts/tests/enc.rs`, `crates/dhruva-engine/src/engine.rs`, `crates/dhruva-engine/tests/engine.rs`

**Interfaces — Consumes:** Task 5. **Produces:**
- `EncChart::open_in` uses `prepared_meta` (no feature decode); `EncChart::meta(&self) -> &CellMeta`.
- `Catalog::scan*`: a cell with `update_issues` is in the catalog **and** has one entry per issue in `ScanReport.errors`: path = the update file beside the base, error `ChartError::Corrupt("<file>: <message>")`.
- Engine: after installing each scan (first scan and `set_chart_dirs`), with no lock held, `prune_prepared(data_dir/prepared, <paths of every ENC in the catalog>)`.

- [ ] **Step 1: Failing tests:**
  - charts `scan_does_not_decode_features` — after one scan, corrupt the cell part of each `.dpc` (prefix kept): a second scan lists the ENC with no error.
  - charts `update_issue_reported_and_cell_loaded` — base + bad `.001`: 1 chart, 1 error whose path ends `.001` and message contains "may be out of date".
  - charts `new_edition_ignores_old_updates` — edition-8 base beside an edition-7 `.001`: chart edition 8, error names the `.001`.
  - charts `scan_applies_updates` — `.001` deletes the BOYLAT: the prepared cell has no BOYLAT.
  - engine `rescan_prunes_prepared` — scan a folder with an ENC, switch chart dirs to an empty folder: `data_dir/prepared` has no `.dpc`.
  - engine `update_issue_in_chart_errors`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test --workspace` → PASS; ignored ENC tests with `DHRUVA_TEST_ENC` → PASS.
- [ ] **Step 5: Commit** "Charts: scan ENCs from metadata, report update problems, prune prepared cells".

### Task 7: Pick: objects under a point, with readable details

**Files:**
- Create: `crates/dhruva-s52/src/pick.rs`, `crates/dhruva-s52/tests/pick.rs`, `crates/dhruva-s57/data/s57expectedinput.csv` (from `/usr/share/opencpn/s57data/`, unchanged; add to `NOTICE`)
- Modify: `crates/dhruva-s57/src/catalogue.rs`, `crates/dhruva-s57/tests/cell.rs` (or a new `tests/catalogue.rs`), `crates/dhruva-s52/src/{lib.rs,build.rs}` (make the visibility helpers `pub(crate)` and shared, not copied)

**Interfaces — Produces:**
- `catalogue::object_class_name(acronym: &str) -> Option<&'static str>` ("DEPARE" → "Depth area"), `catalogue::attribute_name(acronym) -> Option<&'static str>`, `catalogue::describe_value(acronym: &str, raw: &str) -> String`: enumerated (E) values decoded by `s57expectedinput.csv` ("COLOUR","3" → "red"), list (L) values decoded per item and joined with ", " ("1,3" → "white, red"); unit added for `DRVAL1, DRVAL2, VALSOU, VALDCO, HEIGHT, VERCLR, VERCCL, VERCOP, HORCLR, HORLEN, HORWID, ELEVAT` (" m"), `VALNMR` (" nm"), `SIGPER` (" s"), `ORIENT, SECTR1, SECTR2` ("°"); else the raw value.
- `pub struct PickRequest { pub at: LatLon, pub zoom: f64, pub radius_px: f32, pub px_per_mm: f32, pub settings: S52Settings, pub clip_out: Vec<RasterClip> }`
- `pub struct Picked { pub cell: usize /* index into cells */, pub feature: usize /* index into cell.features */, pub depth_m: Option<f64> /* the hit sounding */ }`
- `pub fn pick(cells: &[&PreparedCell], req: &PickRequest, lib: &Library) -> Vec<Picked>` — `cells` coarse to fine as for `build_draw_list`.

Rules: use the finest cell whose coverage contains `at` (even-odd); none → empty. If a raster in `clip_out` finer than that cell covers `at` → empty. In that cell, a feature is listed when the builder would draw it at this zoom (`tile` = the tile at `floor(zoom)` holding `at`; same lookup, category, SCAMIN and `scamin_exempt` rules as `build.rs`) and it is hit: point/sounding within `radius_px` (in world pixels at `zoom`), line within `radius_px` of a segment, area containing `at`. Order: points, then lines, then areas; within each, higher display priority first, then file order. At most 50.

- [ ] **Step 1: Failing tests:**
  - s57 `describes_classes_and_values` — `object_class_name("DEPARE") == Some("Depth area")`; `describe_value("COLOUR","1,3") == "white, red"`; `describe_value("VALSOU","2.4") == "2.4 m"`; unknown → raw.
  - s52 `pick_point_within_radius` — BOYLAT hit at 10 px, missed at 30 px with radius 20.
  - s52 `pick_area_containing_point` — inside DEPARE → listed; inside its hole → not.
  - s52 `pick_orders_points_lines_areas`.
  - s52 `pick_uses_finest_cell_at_point` — coarse and fine cell overlapping: only fine-cell features in the overlap; coarse ones outside it.
  - s52 `pick_under_finer_raster_is_empty`.
  - s52 `pick_respects_scamin_and_category` — a feature hidden by SCAMIN at this zoom or by the display category is not listed.
  - s52 `pick_sounding_reports_depth`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test -p dhruva-s57 -p dhruva-s52` → PASS.
- [ ] **Step 5: Commit** "S-52: pick the objects under a point".

### Task 8: Engine and bridge: `objects_at`

**Files:**
- Modify: `crates/dhruva-engine/src/engine.rs`, `crates/dhruva-engine/tests/engine.rs`, `app/rust/src/api.rs`; regenerate `app/lib/src/rust/` (`flutter_rust_bridge_codegen generate` in `app/`); `app/lib/engine/engine_api.dart`, `app/test/fakes/fake_engine_api.dart`, `app/test/engine_api_test.dart` if it lists methods.

**Interfaces — Consumes:** Task 7, Task 5 (`CellMeta`). **Produces:**
- Engine types: `pub struct ObjectAttribute { pub acronym: String, pub name: String, pub value: String }`, `pub struct ChartObject { pub class: String, pub class_name: String, pub name: Option<String> /* OBJNAM */, pub prim: Prim, pub attributes: Vec<ObjectAttribute> /* by acronym, OBJNAM included */, pub text: Option<String> /* TXTDSC/NTXTDS file text */ }`, `pub struct CellSummary { pub name: String, pub edition: u32, pub update: u32, pub issue_date: String, pub scale: u32, pub warning: Option<String> /* set when update_issues is not empty: "Some updates could not be applied; this chart may be out of date." */ }`, `pub struct ObjectsAt { pub cell: Option<CellSummary>, pub objects: Vec<ChartObject> }`.
- `pub fn objects_at(&self, at: LatLon, zoom: f64, radius_px: f32, px_per_mm: f32) -> Result<ObjectsAt>` — cells and clip from `vector_cells_for` of the tile at `floor(zoom)` (clamped to `MAX_ZOOM`), the current S-52 settings; no lock held while loading cells; a cell that fails to load is handled like in `vector_tile`. A sounding's `attributes` hold its depth as `VALSOU`. TXTDSC/NTXTDS: the named file in the cell's folder, first 16 KiB, read lossily; missing file → `None`.
- Bridge: async `objects_at(lat, lon, zoom, radius_px, px_per_mm) -> ObjectsAtDto` with `ChartObjectDto`, `ObjectAttributeDto`, `CellSummaryDto` (prim as `String` "point"/"line"/"area"). Dart: `Future<ObjectsAtDto> objectsAt(double lat, double lon, double zoom, double radiusPx, double pxPerMm)` on `EngineApi`; `FakeEngineApi` returns a settable `ObjectsAtDto` and records calls.

- [ ] **Step 1: Failing tests** (engine): `objects_at_lists_buoy_with_decoded_colour` ("Colour" → "red"), `objects_at_empty_without_enc`, `objects_at_reports_out_of_date_cell` (bad `.001` → `warning` set), `objects_at_reads_txtdsc` (a TXTDSC file beside the cell → `text`).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement**, codegen, Dart API and fake. **Step 4: Run** `cargo test --workspace`, `cd app && flutter analyze && flutter test -j 1 test/engine_api_test.dart` → PASS.
- [ ] **Step 5: Commit** "Engine: objects under a point, for the app".

### Task 9: App: tap a vector chart to see its objects

**Files:**
- Create: `app/lib/map/chart_objects_sheet.dart`, `app/test/chart_objects_test.dart`
- Modify: `app/lib/map/chart_screen.dart` (the `onTap` only), `app/lib/theme.dart` (`pickRadius`: Comfortable 24, Compact 20)

Behaviour:
- With no route being edited, a tap on the map calls `objectsAt(lat, lon, camera zoom, sizes.pickRadius, logicalPxPerMm())`. While editing a route, a tap still adds a point. A tap on a mark still opens the mark.
- Only the answer to the latest tap is shown. No cell → nothing happens. A cell → a modal bottom sheet titled "Chart objects" with a line `"<cell> · edition E · update U · 1:<scale>"`, the warning (if any) in the theme's error colour above the list, then one expandable row per object: title = name, else class name; subtitle = class name when a name is shown. Expanded: one row per attribute "Name: value", then the text. Rows at least `sizes.sheetRow` tall.
- Night: colours only from the theme (no white).

- [ ] **Step 1: Failing tests** (each in Compact and Comfortable, as Linux and Android): `tap_shows_objects_sheet`, `tap_while_editing_route_adds_point_not_sheet`, `no_cell_no_sheet`, `only_latest_tap_shown` (two taps, first answer arrives last → second's objects shown), `expanding_shows_attributes_and_text`, `warning_shown_for_out_of_date_cell`, `rows_at_least_tap_target`, `night_sheet_has_no_white` (no `Text` colour with all channels ≥ 180).
- [ ] **Step 2: Run** `cd app && flutter test -j 1 test/chart_objects_test.dart` → FAIL.
- [ ] **Step 3: Implement.** **Step 4: Run** → PASS; `flutter analyze`, `dart format --set-exit-if-changed lib test`, full `flutter test -j 1` → PASS.
- [ ] **Step 5: Commit** "App: tap a vector chart to see its objects".

### Task 10: Real charts check

**Files:** none required; fix-ups as found.

- [ ] **Step 1:** `DHRUVA_TEST_ENC=$HOME/Documents/Charts/ENC-test cargo test --workspace -- --ignored` (includes `real_updates_match_gdal` and part 1's perf test in release: `cargo test --release -p dhruva-s52 --test perf -- --ignored`) → PASS; perf numbers within part 1's (densest z15 tile ≤ 50 ms, prepared open ≤ 2 s).
- [ ] **Step 2:** Headless check: render `render_tile_with_vectors` PNGs for one z14 tile over US5NY1BE before and after updates and at a cell edge; look at them (no outline stroked along the cell limit; updated objects show).
- [ ] **Step 3:** Full checks: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`; in `app/`: `flutter analyze`, `dart format --set-exit-if-changed lib test`, `flutter test -j 1`.
- [ ] **Step 4: Commit** any fix-ups, "Vector charts part 2: real-chart checks".

---

## Done when

- Update files and new editions apply on scan; problems are named in the chart errors; prepared cells rebuild when the base or any update changes, and stale ones are pruned.
- Tapping a vector chart lists the objects drawn there with readable details, in both sizes and all colour modes.
- All checks in Task 10 Step 3 pass, and the ignored ENC tests pass with `DHRUVA_TEST_ENC`. Work committed on `vector-charts-part2`, not pushed.
