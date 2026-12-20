# Vector Charts, Part 1 (S-57 Base Cells to Screen) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** S-57 ENC base cells (`.000`) open from the chart folders, take part in the quilt with raster charts, and draw with S-52 symbology: in the app through a GPU vector layer, and headless through the engine's own painter, from the same draw lists.

**Architecture:** Two new crates. `dhruva-s57` reads ISO 8211 / S-57 and keeps a prepared copy of each cell on disk. `dhruva-s52` holds the S-52 presentation library, turns features into a *draw list* per tile (geometry in tile units, areas already triangulated, labels already de-overlapped), encodes it as bytes, and paints it with `tiny-skia`. `dhruva-charts` adds ENC charts to the catalog and quilt and clips raster charts where a vector chart wins. The engine and bridge expose vector tiles, the symbol atlas and the S-52 settings; the Flutter app paints draw lists in a new map layer.

**Tech Stack:** Rust (edition 2024), new deps `lyon_tessellation` 1.x (triangulation), `quick-xml` 0.3x (chartsymbols.xml), `postcard` 1.x + `serde` (prepared cells). Flutter `dart:ui` (`Canvas.drawVertices`, `drawRawAtlas`, `ParagraphBuilder`), `flutter_map` 8.x.

**Spec:** `docs/superpowers/specs/2026-12-20-vector-chart-drawing-design.md` (approved 2026-12-20). Read it, and `CLAUDE.md`, before starting.

**Not in this plan (later plans):** S-57 update files and new editions, tapping an object for its details (part 2); CM93 (part 3); course-up view.

## Global Constraints

- All S-52 logic is in Rust. Dart only decodes and paints; it never chooses what is shown.
- A draw list holds only: triangles, lines, symbols, texts and clip-outs (Task 7). Painters follow it; no other input changes what they draw except the colour mode's colour table.
- Draw-list coordinates are tile units: 0..4096 across a 256 px tile, y down, `f32`.
- Symbol and text sizes come from S-52 in millimetres; `px_per_mm` turns them into pixels. The app passes its platform's logical pixels per mm (ruling R34): 96 / 25.4 on Linux (`LOGICAL_PX_PER_MM`, ≈ 3.78; Flutter's desktop logical pixel is about 1/96 inch) and 160 / 25.4 on Android (devicePixelRatio is the display density, dpi / 160). Headless images use `LOGICAL_PX_PER_MM` unless a caller gives another.
- Raster vs vector: the more detailed chart wins; at equal scale the vector chart wins. Only the winner draws in an area.
- S-52 display settings live in the engine, one set for all devices. Defaults: shallow 2 m, safety 3 m, deep 6 m, display category Standard, text on.
- Night for vector charts: the S-52 NIGHT colour table, with no colour whose three channels are all ≥ 180 (such a colour is scaled down so its largest channel is 120).
- Every cache is bounded: prepared cells on disk are re-creatable; in-memory draw lists at most 64 MiB; Dart vector tiles at most 256 entries.
- A chart that fails to open or prepare is reported by file name and skipped; readers never panic on bad input (wrap in the existing `catch_panic`).
- S-52 assets are copied from OpenCPN's `data/s57data/` (GPL), keeping its notice in `crates/dhruva-s52/data/NOTICE`.
- Every source file starts with `SPDX-License-Identifier: GPL-3.0-or-later`. Every UI change works in Compact and Comfortable.
- Performance target: a budget ₹10–15k Android tablet (e.g. Lenovo Tab M10): pan/zoom ≥ 30 fps (aim 60), a setting change shows within 1 s, a prepared chart opens within 2 s.

## Review Focus

1. **Features crossing a tile edge** → no seams, gaps or doubled lines at tile borders; a label near an edge appears exactly once. (Task 8: `area_split_across_tiles_has_no_gap`, `label_on_tile_edge_drawn_once`.)
2. **A truncated or non-S-57 `.000` file** → listed as an error by name, every other chart still loads, no panic. (Task 2: `truncated_cell_is_corrupt_not_panic`; Task 10: `bad_enc_is_reported_and_others_load`.)
3. **Changing the safety depth** → depth-area colours and the safety contour change on the next frame's tiles; no stale cached tile shows the old contour. (Task 11: `s52_settings_change_rebuilds_vector_tiles`.)
4. **A very dense cell (tens of thousands of soundings)** → memory stays inside the cache bounds and a tile's draw list is built in time. (Task 8: `draw_list_cache_is_bounded`; Task 14 timing.)
5. **Night mode** → no white in any vector colour, symbol or text. (Task 4: `night_has_no_white`; Task 9: `night_tile_has_no_white_pixel`.)

---

### Task 1: ISO 8211 reader (`dhruva-s57`)

**Files:**
- Create: `crates/dhruva-s57/Cargo.toml`, `src/lib.rs`, `src/error.rs`, `src/iso8211.rs`; add the crate to the workspace `Cargo.toml`
- Create: `crates/dhruva-s57/tests/support/iso8211_writer.rs`, `crates/dhruva-s57/tests/iso8211.rs`

**Interfaces — Produces:**
- `pub enum S57Error { Io(std::io::Error), Corrupt(String), Unsupported(String) }` (thiserror)
- `pub struct DdrField { pub tag: String, pub name: String, pub subfields: Vec<(String, SubfieldFormat)> }`; `pub enum SubfieldFormat { Ascii(Option<usize>), Int(usize), Float(Option<usize>), Binary { signed: bool, bytes: usize }, BitString(usize) }`
- `pub struct Record { pub fields: Vec<Field> }`, `pub struct Field { pub tag: String, pub data: Vec<u8> }`; `pub fn subfields(&self, ddr: &DdrField) -> Result<Vec<Vec<Value>>, S57Error>` (one inner `Vec` per repetition); `pub enum Value { Int(i64), Float(f64), Text(String), Bytes(Vec<u8>) }`
- `pub struct Iso8211 { pub fields: HashMap<String, DdrField> }`, `Iso8211::open(bytes: &[u8]) -> Result<(Iso8211, Vec<Record>), S57Error>`

Reference: ISO/IEC 8211 as used by S-57 Appendix B.1; OpenCPN's `libs/iso8211` (GDAL-derived) may be read for format details.

- [ ] **Step 1: Test-support writer** `write_iso8211(ddr: &[DdrSpec], records: &[Vec<(String, Vec<u8>)>]) -> Vec<u8>`, used only by tests (and by Task 2's S-57 writer).
- [ ] **Step 2: Failing tests** in `tests/iso8211.rs`:
  - `reads_ddr_and_two_records` — field tags, names and subfield formats round-trip.
  - `repeating_binary_subfields` — a field with `*` repeat of `(b24,b24)` returns 3 repetitions with the written values.
  - `unit_and_field_terminators` — variable ASCII subfields split on `0x1F`, fields end at `0x1E`.
  - `truncated_is_corrupt` — cut the bytes in half → `Err(S57Error::Corrupt(_))`, no panic.
  - `garbage_is_corrupt` — 4 KiB of random bytes → `Err(Corrupt)`.
- [ ] **Step 3: Run** `cargo test -p dhruva-s57 --test iso8211` → FAIL (not defined).
- [ ] **Step 4: Implement** `iso8211.rs`. All lengths read from the leader and directory are bounds-checked against the buffer before slicing.
- [ ] **Step 5: Run** → PASS. **Step 6: Commit** "S-57: ISO 8211 reader".

### Task 2: S-57 cell reader

**Files:** Create `crates/dhruva-s57/src/{cell.rs,geometry.rs,catalogue.rs}`, `crates/dhruva-s57/data/{s57objectclasses.csv,s57attributes.csv}` (from OpenCPN `data/s57data/`), `crates/dhruva-s57/tests/support/s57_writer.rs`, `crates/dhruva-s57/tests/cell.rs`.

**Interfaces — Consumes:** Task 1. `dhruva_core::{LatLon, Bounds}`. **Produces:**
- `pub enum Geometry { Point(LatLon), Soundings(Vec<(LatLon, f64)>), Line(Vec<Vec<LatLon>>), Area(Vec<Vec<LatLon>>) }` — areas: first ring outer, then holes; depths in metres.
- `pub struct Feature { pub class: String, pub prim: Prim, pub attrs: BTreeMap<String, String>, pub geometry: Geometry, pub bounds: Bounds, pub scamin: Option<u32> }`; `pub enum Prim { Point, Line, Area }`. `class` and attribute keys are the S-57 acronyms (`DEPARE`, `DRVAL1`), looked up in the CSV catalogues.
- `pub struct S57Cell { pub name: String, pub edition: u32, pub update: u32, pub compilation_scale: u32, pub coverage: Vec<Vec<LatLon>>, pub bounds: Bounds, pub features: Vec<Feature> }`; `S57Cell::open(path: &Path) -> Result<S57Cell, S57Error>`.

Rules: coordinates from SG2D/SG3D divided by `COMF` (DSPM), soundings' depth by `SOMF`. Lines and areas are built from edges (VRPT) and connected nodes, honouring ORNT (reverse) and USAG (exterior/interior). `coverage` is the union of `M_COVR` areas with `CATCOV=1`. `compilation_scale` = DSPM `CSCL`.

- [ ] **Step 1: Test-support writer** `write_cell(path, CellSpec)` producing a base cell with DSID/DSPM, isolated and connected nodes, edges and these features: `M_COVR` square, `DEPARE` with one hole (DRVAL1 0, DRVAL2 5), `DEPCNT` (VALDCO 5), `SOUNDG` with 3 soundings, `LNDARE` area, `BOYLAT` point (CATLAM 1, COLOUR 3).
- [ ] **Step 2: Failing tests** in `tests/cell.rs`:
  - `reads_dataset_parameters` — name, edition, compilation scale as written.
  - `area_with_hole` — DEPARE has 2 rings, the hole the reverse orientation of the outer; ring vertices within 1e-7° of the written ones.
  - `edge_reversed_by_ornt` — a line built from a reversed edge has its points in reverse order.
  - `soundings_scaled_by_somf` — three depths equal the written values.
  - `coverage_from_m_covr` — `coverage` equals the M_COVR square.
  - `attributes_by_acronym` — BOYLAT `attrs["COLOUR"] == "3"`.
  - `truncated_cell_is_corrupt_not_panic` — half a cell → `Err(Corrupt)`.
  - `real_cells_open` — `#[ignore = "needs DHRUVA_TEST_ENC"]`; opens every `*.000` under `DHRUVA_TEST_ENC`, asserts non-empty features and coverage.
- [ ] **Step 3: Run** `cargo test -p dhruva-s57 --test cell` → FAIL.
- [ ] **Step 4: Implement** `cell.rs`, `geometry.rs`, `catalogue.rs`.
- [ ] **Step 5: Run** → PASS; with a NOAA ENC folder: `DHRUVA_TEST_ENC=<dir> cargo test -p dhruva-s57 --test cell -- --ignored` → PASS.
- [ ] **Step 6: Commit** "S-57: read base cells".

### Task 3: Prepared cells

**Files:** Create `crates/dhruva-s57/src/prepared.rs`, `crates/dhruva-s57/tests/prepared.rs`.

**Interfaces — Consumes:** Task 2. **Produces:**
- `pub struct PreparedCell { pub cell: S57Cell, index: FeatureGrid }` with `fn features_in(&self, b: &Bounds) -> impl Iterator<Item = &Feature>` (grid index over feature bounds, 64 × 64 cells over the cell bounds).
- `pub fn open_prepared(path: &Path, cache_dir: &Path) -> Result<PreparedCell, S57Error>` — reads `cache_dir/<hash of canonical path>.dpc` if its header matches the source's size, mtime, edition and `PREPARED_VERSION`; otherwise reads the cell with `S57Cell::open`, writes the `.dpc` (postcard, written to a temp file then renamed), and returns it.
- `pub const PREPARED_VERSION: u32 = 1;`

- [ ] **Step 1: Failing tests:** `second_open_uses_prepared_file` (open twice; second open does not read the `.000`: delete it between opens → still `Ok`), `changed_source_is_reprepared` (rewrite the cell with a different edition → new edition returned), `corrupt_prepared_file_is_rebuilt` (overwrite the `.dpc` with garbage → `Ok`, rebuilt), `features_in_returns_only_intersecting`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** "S-57: prepared cells cached on disk".

### Task 4: S-52 presentation library (`dhruva-s52`)

**Files:** Create `crates/dhruva-s52/{Cargo.toml,src/lib.rs,src/library.rs,src/colours.rs}`, `crates/dhruva-s52/data/{chartsymbols.xml,rastersymbols-day.png,rastersymbols-dusk.png,rastersymbols-dark.png,NOTICE}` (from OpenCPN `data/s57data/`), `crates/dhruva-s52/tests/library.rs`; add the crate to the workspace.

**Interfaces — Consumes:** `dhruva_core::ColourMode`. **Produces:**
- `pub struct Library { … }`, `Library::builtin() -> &'static Library` (parsed once from the `include_bytes!` data).
- `fn colour(&self, token: &str, mode: ColourMode) -> [u8; 4]` — Day → `DAY_BRIGHT`, Dusk → `DUSK`, Night → `NIGHT`, then the night no-white rule (Global Constraints).
- `fn colour_tokens(&self) -> &[String]` (stable order; index = colour id in draw lists).
- `pub struct Lookup { pub class: String, pub prim: Prim, pub table: LookupTable, pub attr_match: Vec<(String, String)>, pub instruction: String, pub priority: u8, pub radar: bool, pub category: DisplayCategory, pub group: u32 }`; `pub enum LookupTable { Simplified, PaperChart, Lines, PlainBoundaries, SymbolizedBoundaries }`; `pub enum DisplayCategory { Base, Standard, Other }`; `fn lookups(&self, class: &str, table: LookupTable) -> &[Lookup]`.
- Symbols, patterns and line styles: `fn symbol(&self, name: &str) -> Option<&SymbolDef>` with `SymbolDef { id: u16, atlas_rect: [u16; 4], pivot: [i16; 2], size_mm: [f32; 2] }`; `fn atlas_png(&self, mode: ColourMode) -> &'static [u8]`; `fn line_style(&self, name: &str) -> Option<&LineStyleDef>`; `fn pattern(&self, name: &str) -> Option<&PatternDef>`.

- [ ] **Step 1: Failing tests:** `parses_colour_tables` (`colour("DEPDW", Day)` equals the value in chartsymbols.xml), `night_has_no_white` (every token in Night has some channel < 180), `lookup_for_depare` (`lookups("DEPARE", PlainBoundaries)` is non-empty and its first instruction contains `CS(DEPARE`), `symbol_boylat_exists` (`symbol("BOYLAT13")` has a non-empty atlas rect), `atlas_png_decodes` (each mode's PNG has the size the XML states).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement** with `quick-xml`. **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** "S-52: presentation library from OpenCPN's chartsymbols".

### Task 5: Portrayal: lookup matching and instructions

**Files:** Create `crates/dhruva-s52/src/{settings.rs,portray.rs,instruction.rs}`, `crates/dhruva-s52/tests/portray.rs`.

**Interfaces — Consumes:** Tasks 2, 4 (`dhruva-s52` depends on `dhruva-s57` and `dhruva-core`). **Produces:**
- `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct S52Settings { pub shallow_m: f64, pub safety_m: f64, pub deep_m: f64, pub category: DisplayCategory, pub text: bool }` with `Default` = 2.0 / 3.0 / 6.0 / Standard / true and `fn validate(&self) -> Result<(), String>` (requires `0 ≤ shallow ≤ safety ≤ deep ≤ 1000`).
- `pub enum Instruction { Symbol { name: String, rotation: Rotation }, Line { style: LineKind, width_px: f32, colour: String }, ComplexLine { style: String }, AreaFill { colour: String, transparency: u8 }, AreaPattern { name: String }, Arc { radius_mm: f32, from_deg: f32, to_deg: f32, colour: String, width_px: f32 }, Text { text: String, hjust: u8, vjust: u8, space: u8, font_mm: f32, colour: String, offset_mm: [f32; 2], group: u32 } }`; `pub enum Rotation { None, Degrees(f32), Attribute(String) }`; `pub enum LineKind { Solid, Dashed, Dotted }`.
- `pub fn portray(f: &Feature, lib: &Library, s: &S52Settings, ctx: &CellContext) -> Vec<(Instruction, u8)>` — the instructions to draw and the display priority of each. Picks the lookup whose attribute matches are all satisfied, the most matches winning, the first lookup with no matches as fallback; tables `PlainBoundaries` for areas, `Simplified` for points, `Lines` for lines. Drops features whose category is above `s.category`, and `Text` instructions when `!s.text`. `CS(...)` instructions are expanded by Task 6 through `pub fn conditional(name: &str, f: &Feature, s: &S52Settings, ctx: &CellContext) -> Vec<String>`; until Task 6, unknown procedures yield `SY(QUESMRK1)`.
- `pub struct CellContext` (features nearby that CSPs need, e.g. depth of the enclosing DEPARE); built per cell by `CellContext::new(&PreparedCell)`.

- [ ] **Step 1: Failing tests:** `boylat_gets_its_symbol` (BOYLAT CATLAM 1 COLOUR 3 → a `Symbol` named as in the lookup table), `more_matches_wins`, `other_category_hidden_in_standard`, `text_off_drops_text`, `settings_validate_order` (shallow 4, safety 3 → `Err`), `te_formats_attribute` (`TE('%s','OBJNAM',…)` fills the object name).
- [ ] **Step 2–4:** FAIL → implement → PASS. **Step 5: Commit** "S-52: lookups and instructions".

### Task 6: Conditional symbology procedures

**Files:** Create `crates/dhruva-s52/src/csp/{mod.rs,depare.rs,depcnt.rs,soundg.rs,obstrn.rs,wrecks.rs,lights.rs}`, `crates/dhruva-s52/tests/csp.rs`.

Port from OpenCPN `libs/s52plib/src/s52cnsy.cpp` (GPL), keeping its notice: `DEPARE02`, `DEPCNT02`, `SOUNDG02`, `OBSTRN07`, `WRECKS05`, `LIGHTS06` (sectors drawn as arcs, without the light-description text overlap logic), plus `SEABED01`, `SAFCON01`, `UDWHAZ05` that these call. Any other procedure: `SY(QUESMRK1)` and a `debug!` with its name.

**Interfaces — Consumes:** Task 5's `conditional` signature (this task fills it in).

- [ ] **Step 1: Failing tests** (settings default unless stated):
  - `depare_colours_by_depth` — DRVAL1 0 / DRVAL2 2 → `DEPVS`; 3 / 6 → `DEPMD`; 10 / 20 → `DEPDW`; with `safety_m = 10, deep_m = 20` the 3 / 6 area becomes `DEPMS`.
  - `safety_contour_is_bold` — DEPCNT VALDCO 3 → line instruction width 2 px colour `DEPSC`; VALDCO 5 → `DEPCN` width 1.
  - `soundg_shallow_in_bold_colour` — 2.4 m → digits in `SNDG2`; 12 m → `SNDG1`.
  - `isolated_danger_in_safe_water` — OBSTRN with VALSOU 2 inside a 10–20 m DEPARE → `SY(ISODGR01)`.
  - `wreck_depth_symbol` — WRECKS CATWRK 1 VALSOU 1 → the dangerous-wreck symbol.
  - `light_sector_arcs` — LIGHTS with SECTR1 0, SECTR2 90 → an `Arc` with `from_deg` 0 and `to_deg` 90 (Task 8 turns arcs into `Line` items).
  - `unknown_csp_is_question_mark`.
- [ ] **Step 2–4:** FAIL → implement → PASS. **Step 5: Commit** "S-52: conditional symbology for depths, dangers and lights".

### Task 7: Draw list format

**Files:** Create `crates/dhruva-s52/src/drawlist.rs`, `crates/dhruva-s52/tests/drawlist.rs`, `app/test/fixtures/draw_list_sample.bin`, `app/test/fixtures/draw_list_sample.json` (both written by the Rust test `writes_dart_fixture`).

**Interfaces — Produces:**
```rust
pub struct DrawList { pub items: Vec<DrawItem> }
pub enum DrawItem {
    Triangles { colour: u16, alpha: u8, vertices: Vec<[f32; 2]> },        // 3 per triangle
    Line { colour: u16, width_px: f32, dash: LineKind, points: Vec<[f32; 2]> },
    Symbol { id: u16, at: [f32; 2], rotation_deg: f32 },                   // screen-upright unless rotation_deg set
    Text { text: String, at: [f32; 2], offset_px: [f32; 2], size_px: f32, colour: u16, hjust: u8, vjust: u8 },
    ClipOut { rings: Vec<Vec<[f32; 2]>> },                                  // applies to all later items
}
impl DrawList { pub fn encode(&self) -> Vec<u8>; pub fn decode(b: &[u8]) -> Result<DrawList, String>; }
```
Binary layout (little-endian; ruling R35 later made it `b"DDL2"`, with a `u8 important` flag ending each Text item, see `drawlist.rs`): magic `b"DDL1"`, `u32` item count, then per item a `u8` kind (0 Triangles, 1 Line, 2 Symbol, 3 Text, 4 ClipOut) followed by its fields in the order above; vectors as `u32` length then data; strings as `u32` byte length then UTF-8. `colour` is the index into `Library::colour_tokens()`.

- [ ] **Step 1: Failing tests:** `round_trip_every_kind`, `decode_rejects_bad_magic`, `decode_rejects_truncated` (no panic), `writes_dart_fixture` (a list with one of each kind; writes the `.bin` and a JSON of the same list into `app/test/fixtures/`; the test fails if the committed files differ, so the Dart decoder test always matches).
- [ ] **Step 2–4:** FAIL → implement → PASS. **Step 5: Commit** "S-52: draw list format and Dart fixture".

### Task 8: Draw-list builder

**Files:** Create `crates/dhruva-s52/src/{build.rs,tessellate.rs,labels.rs,cache.rs}`, `crates/dhruva-s52/tests/build.rs`.

**Interfaces — Consumes:** Tasks 3, 5, 6, 7. `dhruva_core::{TileId, tile_bounds, lonlat_to_world_px}`. **Produces:**
- `pub struct VectorRequest { pub tile: TileId, pub settings: S52Settings, pub px_per_mm: f32, pub clip_out: Vec<Vec<LatLon>> }`.
- `pub fn build_draw_list(cells: &[&PreparedCell], req: &VectorRequest, lib: &Library) -> DrawList` — `cells` coarse to fine. Each cell's features in the tile (with a 64-unit buffer for symbols and labels that straddle the edge) are portrayed, projected to tile units, clipped to the tile plus buffer, and emitted in S-52 display-priority order. Areas are triangulated with `lyon_tessellation` (even-odd fill). A finer cell's coverage clips out the coarser cells under it. `req.clip_out` (finer raster coverage) becomes a leading `ClipOut`. SCAMIN: a feature is dropped when the tile's view scale is above its `scamin`.
- Labels: texts and symbols are placed in priority order; one whose box (from `size_px`/symbol size at `px_per_mm`) overlaps an already-placed box is dropped. A label belongs to the tile containing its anchor; neighbouring tiles see it only through the buffer and drop it, so it is drawn once.
- `pub struct DrawListCache` — LRU keyed by `(TileId, settings hash, px_per_mm bits, cells generation)`, bounded at 64 MiB of encoded bytes.

- [ ] **Step 1: Failing tests** (cells from Task 2's writer):
  - `depare_becomes_triangles_covering_area` — summed triangle area equals the projected DEPARE area within 0.5 %.
  - `area_split_across_tiles_has_no_gap` — an area spanning two tiles: the two tiles' triangle areas sum to the whole within 0.5 %.
  - `label_on_tile_edge_drawn_once` — a BOYLAT on the boundary between tiles: exactly one of the two lists has its `Symbol`.
  - `overlapping_labels_keep_higher_priority`.
  - `scamin_hides_feature_when_zoomed_out`.
  - `finer_cell_clips_coarser` — two cells overlapping, scales 1:50 000 and 1:10 000: in the overlap only the finer cell's DEPARE triangles appear.
  - `clip_out_from_raster_comes_first`.
  - `draw_list_cache_is_bounded` — inserting 200 MiB of lists leaves ≤ 64 MiB held.
- [ ] **Step 2–4:** FAIL → implement → PASS. **Step 5: Commit** "S-52: build draw lists per tile".

### Task 9: Engine painter

**Files:** Create `crates/dhruva-s52/src/paint.rs`, `crates/dhruva-s52/tests/paint.rs`.

**Interfaces — Consumes:** Tasks 4, 7. **Produces:** `pub fn paint(list: &DrawList, lib: &Library, mode: ColourMode, px_per_mm: f32, canvas: &mut tiny_skia::Pixmap)` — maps tile units to canvas pixels (`canvas.width() / 4096`), applies `ClipOut` with a mask, draws triangles, lines (dash patterns from `LineKind`), symbols from the atlas PNG for `mode`, and text with a built-in bitmap font (`crates/dhruva-s52/data/font/`, a GPL- or OFL-licensed font, *planner's call: DejaVu Sans Mono, rasterised with `fontdue`*).

- [ ] **Step 1: Failing tests:** `triangle_fills_pixels`, `clip_out_leaves_pixels_untouched`, `symbol_drawn_at_anchor` (atlas pixel colour appears at the anchor), `night_tile_has_no_white_pixel` (paint the Task 7 sample in Night; no pixel has all channels ≥ 180).
- [ ] **Step 2–4:** FAIL → implement → PASS. **Step 5: Commit** "S-52: engine painter for headless images".

### Task 10: ENCs in the catalog and quilt

**Files:** Create `crates/dhruva-charts/src/enc.rs`, `crates/dhruva-charts/tests/enc.rs`; Modify `crates/dhruva-charts/src/{source.rs,catalog.rs,quilt.rs,render.rs,bsb.rs,mbtiles.rs,lib.rs}`, `crates/dhruva-charts/Cargo.toml`.

**Interfaces — Consumes:** Tasks 3, 8. **Produces:**
- `ChartKind::Enc`. `ChartSource` gains `fn coverage(&self) -> Vec<Vec<LatLon>>` (default: the bounds rectangle; BSB returns its PLY polygon) and `fn as_vector(&self) -> Option<&EncChart> { None }`.
- `pub struct EncChart`, `EncChart::open(path: &Path, cache_dir: &Path) -> Result<EncChart, ChartError>` (via `open_prepared`); `info().scale` = compilation scale; `fn prepared(&self) -> &PreparedCell`; `render_into` draws nothing (vector charts are drawn from draw lists).
- `Catalog::scan` opens `*.000` files as `EncChart` (cache dir passed in a new `ScanOptions { prepared_dir: PathBuf }`; `scan` keeps its signature by using a temp dir, `scan_with_options` takes it).
- Quilt: ENCs use KAP ranges (native ÷ 4 zoom-in, × modifier zoom-out, × 24 for the least detailed) and join KAPs as candidates for the reference chart.
- `TileRenderer::render_png` clips each raster chart out where a selected ENC of equal or finer scale covers (mask from `coverage()`). New `pub fn vector_cells_for(&self, tile: TileId) -> (Vec<Arc<dyn ChartSource>>, Vec<Vec<LatLon>>)` — the selected ENCs coarse to fine, and the coverage of selected raster charts strictly finer than the coarsest of them (the draw list's `clip_out`).

- [ ] **Step 1: Failing tests:** `scan_finds_enc` , `bad_enc_is_reported_and_others_load` (a truncated `.000` beside a good KAP and ENC → 2 charts, 1 error naming the file), `finer_kap_wins_over_enc` (KAP 1:10 000 over ENC 1:20 000: the KAP's area is in `clip_out`; the KAP draws there), `equal_scale_enc_wins` (KAP 1:20 000 and ENC 1:20 000: the raster tile is clipped where the ENC covers), `enc_takes_part_in_reference_choice`.
- [ ] **Step 2–4:** FAIL → implement → PASS (also all existing `dhruva-charts` tests).
- [ ] **Step 5: Commit** "Charts: ENCs in the catalog and quilt beside raster charts".

### Task 11: Engine and bridge API

**Files:** Modify `crates/dhruva-engine/src/engine.rs`, `crates/dhruva-engine/Cargo.toml`, `crates/dhruva-engine/tests/engine.rs`, `app/rust/src/api.rs`; regenerate `app/lib/src/rust/` (`flutter_rust_bridge_codegen generate` in `app/`); Modify `app/lib/engine/engine_api.dart`, `app/test/fakes/fake_engine_api.dart`.

**Interfaces — Produces (engine):**
- `pub fn vector_tile(&self, z: u8, x: u32, y: u32, px_per_mm: f32) -> Result<Option<Arc<Vec<u8>>>>` — encoded draw list, `None` when no ENC is selected for the tile. Not tied to a colour mode (colours are indices).
- `pub fn s52_colours(&self, mode: ColourMode) -> Vec<[u8; 4]>` (index = colour id); `pub fn s52_atlas(&self, mode: ColourMode) -> Vec<u8>` (PNG); `pub fn s52_symbols(&self) -> Vec<(u16, [u16; 4], [i16; 2])>` (id, atlas rect, pivot).
- `pub fn s52_settings(&self) -> S52Settings`; `pub fn set_s52_settings(&self, s: S52Settings) -> Result<()>` — validates, persists setting `s52` (JSON), drops cached draw lists, emits `ChartsChanged`.
- `pub fn render_tile_with_vectors(&self, z: u8, x: u32, y: u32, mode: ColourMode, px_per_mm: f32) -> Result<Vec<u8>>` — the raster tile with the draw list painted on top (Task 9): the headless image path.
- Prepared cells live in `data_dir/prepared/`.

**Bridge:** mirror each as sync methods with DTOs `S52SettingsDto`, `DisplayCategoryDto`, `S52SymbolDto`; `vectorTile` returns `Uint8List?`.

- [ ] **Step 1: Failing tests** (`tests/engine.rs`): `vector_tile_none_without_enc`, `vector_tile_some_over_enc`, `s52_settings_persist_across_restart`, `invalid_s52_settings_rejected`, `s52_settings_change_rebuilds_vector_tiles` (tile bytes differ after `safety_m` 3 → 10 over a 3–6 m DEPARE; a `ChartsChanged` event arrives), `headless_tile_has_vector_content` (PNG over an ENC differs from the raster-only tile).
- [ ] **Step 2–4:** FAIL → implement → PASS; bridge codegen; `cargo build -p dhruva_bridge` OK; `FakeEngineApi` implements the new methods (returns the Task 7 fixture bytes for `vectorTile`).
- [ ] **Step 5: Commit** "Engine: vector tiles, S-52 settings and headless vector images".

### Task 12: Flutter vector layer

**Files:** Create `app/lib/map/vector/{draw_list.dart,vector_layer.dart,vector_painter.dart,symbol_atlas.dart}`, `app/test/draw_list_test.dart`, `app/test/vector_layer_test.dart`; Modify `app/lib/map/chart_screen.dart`.

**Interfaces — Consumes:** Task 11 (`EngineApi.vectorTile`, `s52Colours`, `s52Atlas`, `s52Symbols`), Task 7 fixture. **Produces:**
- `class DrawList { static DrawList decode(Uint8List b); final List<DrawItem> items; }` mirroring Task 7, with triangles and lines kept as `Float32List`.
- `double logicalPxPerMm([TargetPlatform? platform])`: 160 / 25.4 on Android, 96 / 25.4 elsewhere (rulings R29, R34)
- `class VectorChartLayer extends StatefulWidget { VectorChartLayer({required EngineApi api, required ColourModeDto mode, required int generation}); }` — placed in `chart_screen.dart` right after the `TileLayer` and before `TrackLayer`. For each visible tile at the camera's integer zoom it requests `vectorTile(z, x, y, kLogicalPxPerMm)` (at most 4 at once, like `RenderQueue`), caches results in an LRU of 256 keyed by `(z, x, y, generation)`, and paints with `VectorPainter`.
- `VectorPainter`: per tile, transforms tile units to screen with the camera (including rotation); `Triangles` → `canvas.drawVertices` (one `Vertices.raw` per item); `Line` → path with dash; `ClipOut` → `canvas.clipPath` with `PathFillType.evenOdd` of a tile rect minus the rings; `Symbol` → `canvas.drawRawAtlas` from the atlas image, upright (screen space) unless `rotation_deg` is set, which is added to the map rotation; `Text` → cached `ui.Paragraph`, upright.

- [ ] **Step 1: Failing tests:** `decodes_rust_fixture` (`DrawList.decode` of `draw_list_sample.bin` equals the JSON item by item), `decode_rejects_truncated`, `layer_requests_visible_tiles_once`, `generation_change_refetches`, `symbols_stay_upright_when_map_rotated` (with a rotated `MapCamera`, the painter's recorded symbol transform has rotation 0), `night_uses_night_colours` (painter asks for `s52Colours(night)`), `layer_below_route_overlays` (in the chart screen's `FlutterMap` children, `VectorChartLayer` comes before `ActiveRouteLayer` and `BoatLayer`).
- [ ] **Step 2: Run** `cd app && flutter test -j 1 test/draw_list_test.dart test/vector_layer_test.dart` → FAIL.
- [ ] **Step 3: Implement.** **Step 4: Run** → PASS; `flutter analyze` clean; `dart format`.
- [ ] **Step 5: Commit** "App: GPU vector chart layer".

### Task 13: "Vector charts" settings

**Files:** Create `app/lib/settings/vector_settings_section.dart`, `app/test/vector_settings_test.dart`; Modify `app/lib/settings/settings_screen.dart`.

Behaviour: a "Vector charts" section with Shallow, Safety and Deep depth fields (metres, one decimal), Display category (Base / Standard / All), and Text on/off. Saving calls `setS52Settings`; an invalid order shows "Shallow ≤ safety ≤ deep" under the fields and nothing is saved. Sizes from `DhruvaSizes.of(context)`.

- [ ] **Step 1: Failing tests** (each in Compact and Comfortable, as Linux and Android): `shows_engine_settings`, `changing_safety_depth_saves`, `wrong_order_is_refused`, `category_choice_saves`, `targets_at_least_40px`.
- [ ] **Step 2–4:** FAIL → implement → PASS. **Step 5: Commit** "Settings: vector chart display settings".

### Task 14: Real charts and performance check

**Files:** Create `crates/dhruva-s52/tests/perf.rs`; Modify `CLAUDE.md` (add `DHRUVA_TEST_ENC` to the test notes).

- [ ] **Step 1: Timing test** `dense_harbour_tile_builds_fast` — `#[ignore = "needs DHRUVA_TEST_ENC"]`; for the densest tile at z 15 of every cell under `DHRUVA_TEST_ENC`, `build_draw_list` (release build) takes < 50 ms and opening a prepared cell < 2 s. Run: `DHRUVA_TEST_ENC=<NOAA harbour cells> cargo test --release -p dhruva-s52 --test perf -- --ignored` → PASS.
- [ ] **Step 2: Linux check:** run the app with an ENC folder (for example a NOAA harbour such as New York, US5NY…), check Day/Dusk/Night, both sizes, KAP + ENC overlap, changing the safety depth. Note what you saw in the PR.
- [ ] **Step 3: Tablet check** on a ₹10–15k Android tablet, `flutter run --profile`: pan and zoom over the harbour with the performance overlay; frames ≥ 30 fps, a safety-depth change visible within 1 s, an already-prepared chart visible within 2 s of opening the app. Record the results in the PR; if a target is missed, stop and report the numbers instead of tuning blindly.
- [ ] **Step 4: Commit** "Vector charts: real-chart and performance checks".

---

## Done when

- `cargo test --workspace` and `cd app && flutter test -j 1` pass; CI green.
- On Linux and on the target tablet, NOAA ENC harbour cells show with S-52 symbology in Day, Dusk and Night, beside KAP and MBTiles charts by the raster/vector rule; the safety-depth setting changes the chart within 1 s; performance targets met or the shortfall reported with numbers.
