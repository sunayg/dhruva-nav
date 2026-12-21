<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Vector Charts: HPGL Line Styles and Patterns, Cells Across 180° — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Complex line styles and area patterns draw as OpenCPN draws them (issue #8), and ENC cells that cross 180° read, quilt, draw and pick correctly on both sides (issue #9).

**Architecture:**
- **#9.** `dhruva-core` gains wrap-aware helpers:
  - unwrap a run of longitudes;
  - a wrap-aware `Bounds::union`;
  - point-in-rings across 180°;
  - the world copies a shape needs on a tile.

  The S-57 reader, the S-52 builder and pick, and the raster mask in `render.rs` use them in place of per-point fixes.
- **#8.** `dhruva-s52` parses each line style's and pattern's HPGL once into strokes and fills. The builder expands each repeat into ordinary `Line` and `Triangles` items, following OpenCPN's rules. The draw-list format, both painters and the app are unchanged.

**Tech Stack:** Rust (edition 2024). OpenCPN `s52plib` at commit `6994b847` is the reference.

**Spec:** `docs/superpowers/specs/2026-12-21-vector-hpgl-and-180-design.md`. Read it and its OpenCPN citations first, with `CLAUDE.md`, the drawing design `2026-12-20-vector-chart-drawing-design.md`, and the rulings in `docs/superpowers/plans/2026-12-20-vector-charts-s57-decisions.md`.

## Global Constraints

- Every `cargo` command runs as:
  `export PATH="$HOME/.cargo/bin:$PATH" CARGO_BUILD_JOBS=4; flock /tmp/dhruva-build.lock nice -n 10 cargo …`
  Three build sessions share this 14 GB machine.
- Never `sleep`. Run long jobs in the background. No Android or APK builds. Any Flutter test is `flutter test -j 1`, under the same `flock … nice -n 10`.
- Chart readers and the builder never panic on bad input. A bad cell is reported by file name and skipped; one bad feature is dropped with a `log::warn!` naming the cell and the feature's class.
- Night follows S-52: colours are S-52 tokens resolved by the painters' colour tables. Never put an RGB value into a draw list.
- No draw-list format change (`DDL2` stays). No change to `app/` Dart code and no bridge change.
- Caches and per-tile output stay bounded. Keep `MAX_GRID_ANCHORS` = 4096, `MAX_REPEATS` = 4096 and `MIN_REPEAT_MM` = 1.0 as limits per feature per tile.
- Units go in names (`_mm`, `_px`, `_deg`, `_units` for HPGL 0.01 mm). An SPDX header goes on every new file. Code ported from OpenCPN keeps the line `Ported from OpenCPN s52plib.cpp (GPLv2+), Copyright (C) David S. Register` under the SPDX header.
- Write the failing test first. `cargo fmt --check`, `cargo clippy --workspace -- -D warnings` and `cargo test --workspace` pass at the end of every task.
- Commits: plain subject with a feature prefix ("Vector charts: …"), the why in the body, ending with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Real-ENC tests (`DHRUVA_TEST_ENC`) cannot run on this machine. Keep `#[ignore]`d tests compiling.

## Review Focus

1. **A cell crossing 180° viewed at zoom 0–2**, where one tile spans the crossing or the whole world. The fill must appear only near 180°, never as a band across the world. Tests: Task 3 `area_across_180_fills_only_near_180` at z0, z2, z4 and z12; Task 4 `coverage_mask_across_180`.
2. **A ring that wraps the world, or spans 180° or more.** It must be reported, never drawn across the map, never a panic. Tests: Task 2 `cell_wrapping_world_is_reported`, `wide_feature_is_dropped`; Task 3 `wide_feature_never_panics`.
3. **Asymmetric line styles on area edges.** Ticks must fall inside the area, both on rings and on the reader's edge strokes. Tests: Task 6 `lc_ticks_point_into_area` and `lc_ticks_inside_on_reader_strokes`.
4. **A repeat or pattern cell straddling a tile edge.** It must be drawn on both tiles, seamless, with no repeat dropped or doubled at the edge. Tests: Task 6 `lc_repeat_across_tile_edge_drawn_by_both`; Task 7 `pattern_cell_across_tile_edge_drawn_by_both`.
5. **A huge patterned area at high zoom, or malformed HPGL.** It must be capped, never hang or panic. Tests: Task 5 `bad_hpgl_never_panics`; Task 7 `huge_area_pattern_is_capped`.

---

### Task 1: Wrap-aware geometry helpers in dhruva-core

**Files:**
- Modify: `crates/dhruva-core/src/geo.rs`, `crates/dhruva-core/src/tiles.rs`, `crates/dhruva-core/src/lib.rs` (re-exports)

**Interfaces — Produces:**
- `pub fn norm_lon(lon: f64) -> f64` returns a value in `[-180, 180)`; a non-finite value is returned unchanged.
- `pub fn unwrap_lons(points: &[LatLon], reference_lon: f64) -> Vec<LatLon>`:
  - the first point is moved by whole turns to within 180° of `reference_lon`;
  - each later point is moved to within 180° of the one before it (same rule as `dhruva-s57 geometry::unwrap_lon`).
- `impl Bounds`:
  - `pub fn union(&self, o: &Bounds) -> Bounds` is the smallest box (wrap-aware, `west > east` allowed) holding both. When the boxes are disjoint, pick the shorter way round.
  - `pub fn lon_span_deg(&self) -> f64` is in `0..=360`.
- `pub fn rings_contain(rings: &[Vec<LatLon>], p: LatLon) -> bool` reads the rings even-odd, longitude as x:
  - each ring is unwrapped from its own first point;
  - each ring tests `p` at `p.lon + k·360`, for the k in −1..=1 that puts it in that ring's unwrapped longitude range (if any).

  An open ring is closed implicitly.
- `pub fn wrap_offsets(min_x: f64, max_x: f64, world: f64, view_min: f64, view_max: f64) -> Vec<f64>`, in `tiles.rs`: the offsets among `[-world, 0, world]` for which `[min_x+o, max_x+o]` meets `[view_min, view_max]`, in that order.

- [ ] **Step 1: Write the failing tests** (`geo.rs`, `tiles.rs` `#[cfg(test)]`):
  - `norm_lon_ranges`: 180 → −180; 190 → −170; −540 → −180.
  - `unwrap_lons_continuous`: `[179.9, -179.9, -179.8]` with ref 179.9 → lons `[179.9, 180.1, 180.2]`.
  - `union_across_180`: `{w:179,e:179.5} ∪ {w:-179.5,e:-179}` → `{w:179, e:-179}`; `{w:10,e:20} ∪ {w:30,e:40}` → `{10,40}`.
  - `rings_contain_across_180`: square 179.9E..179.9W, lat −17..−16. Points (−16.5, 179.95) and (−16.5, −179.95) → true. (−16.5, 0) → false. (−16.5, 179.8) → false.
  - `rings_contain_hole`: the same square with a hole → the point in the hole is false.
  - `wrap_offsets_z0`: world 4096. `(4000, 4200)` in view `(0, 4096)` → `[-4096, 0]`. `(100, 200)` → `[0]`.
- [ ] **Step 2: Run** `cargo test -p dhruva-core` → the new tests FAIL (not defined).
- [ ] **Step 3: Implement** the five items above. Make `Bounds::lon_ranges` `pub(crate)` if `union` needs it.
- [ ] **Step 4: Run** `cargo test -p dhruva-core` → PASS. Then run fmt and clippy.
- [ ] **Step 5: Commit** "Core: wrap-aware longitude helpers for cells across 180°".

### Task 2: S-57 reader — cells across 180°, and bad wrap reported

**Files:**
- Modify: `crates/dhruva-s57/src/cell.rs`, `crates/dhruva-s57/src/geometry.rs`, `crates/dhruva-s57/tests/support/s57_writer.rs`, `crates/dhruva-s57/tests/cell.rs`, `crates/dhruva-s57/src/prepared.rs` (tests only)

**Interfaces:**
- Consumes (Task 1): `unwrap_lons`, `Bounds::union`, `Bounds::lon_span_deg`, `rings_contain`, `norm_lon`.
- Produces:
  - `S57Cell::open` returns `S57Error::Corrupt("coverage wraps or spans 180° or more of longitude")` for a bad wrapped coverage.
  - Features whose unwrapped longitude span is ≥ 180° are left out of `features`.
- Writer (`CellSpec`):
  - Written longitudes are normalised with `norm_lon` before encoding, so `shift_deg` can move the square across 180°.
  - New field `coverage_override: Option<Vec<(f64, f64)>>` (default `None`): when set, the CATCOV 1 `M_COVR` is written on its own node and edge with these (lat, lon) points instead of the square.
  - New field `wide_line: Option<Vec<(f64, f64)>>`: when set, adds a `COALNE` line feature along these points on its own edge.

- [ ] **Step 1: Write the failing tests** in `tests/cell.rs`. Put the square across 180° with `shift_deg: (-57.0, 253.95)`, giving lon 179.95 to −179.95 and lat about −17.
  - `cell_across_180_reads`:
    - `bounds.west > bounds.east` and `bounds.lon_span_deg() < 1.0`;
    - the DEPARE ring's points keep their sign;
    - `PreparedCell::features_in` returns the DEPARE for one box at 179.96…179.99 and for another at −179.99…−179.96.
  - `cell_across_180_without_coverage_has_wrapped_bounds`: same cell with no M_COVR (use the writer's existing no-coverage option if there is one, else add `no_coverage: bool`) → `west > east`, span < 1°.
  - `no_coverage_area_across_180_cuts_coverage`: with `no_coverage_area: true` → the CATCOV 2 ring is kept in `coverage` (this exercises `in_rings` and `inner_point` across 180°).
  - `cell_wrapping_world_is_reported`: `coverage_override` = a band at lat 10..11 through lons −170, −50, 70, −170 (a ring that wraps the world) → `S57Cell::open` is `Err(S57Error::Corrupt(m))` with `m` containing "180°". No panic.
  - `wide_feature_is_dropped`: `wide_line` through lons −170, −50, 70, 150 → the cell opens and no feature has an unwrapped span ≥ 180.
  - `prepared.rs`: `grid_across_180_finds_features_on_both_sides`. This replaces the deferred "wrapped-grid branches untested" item.
  - In `real_cells_open` (`tests/cell.rs:474`), change `c.bounds.east > c.bounds.west` to `c.bounds.lon_span_deg() > 0.0`.
- [ ] **Step 2: Run** `cargo test -p dhruva-s57` → the new tests FAIL.
- [ ] **Step 3: Implement.** Change the writer. In `cell.rs`:
  - The bounds fallback uses `Bounds::union`, not min/max.
  - `in_rings` uses `rings_contain`.
  - `inner_point` works on rings unwrapped from the first ring's first point and returns `norm_lon` of the result.
  - Reject the cell when its unwrapped coverage spans ≥ 180° or any coverage ring, unwrapped, ends more than 180° from where it starts.

  In `geometry.rs`/`cell.rs`, drop a feature whose unwrapped span is ≥ 180° with `log::warn!("{cell}: {class} spans 180° or more of longitude; left out")`.
- [ ] **Step 4: Run** `cargo test -p dhruva-s57` → PASS. Check whether the reader change alters the prepared-form golden test: if the form changed, bump `PREPARED_VERSION` as that test says. It should not change.
- [ ] **Step 5: Commit** "S-57: read cells across 180°; report coverage that wraps the world".

### Task 3: S-52 builder and pick across 180°

**Files:**
- Modify: `crates/dhruva-s52/src/build.rs` (`Frame`, `Shape::new`, stroke paths, coverage and raster clip rings), `crates/dhruva-s52/src/pick.rs`, `crates/dhruva-s52/src/portray.rs`
- Test: `crates/dhruva-s52/tests/build.rs`, `crates/dhruva-s52/tests/pick.rs`

**Interfaces:**
- Consumes (Task 1): `unwrap_lons`, `wrap_offsets`, `rings_contain`.
- Produces (crate-private, used by Tasks 6 and 7): `Frame::world_paths(&self, paths: &[Vec<LatLon>], margin: f64) -> Vec<Vec<P>>`. It:
  - unwraps all paths in one phase: the first point near the tile centre's longitude, then point to point;
  - drops non-finite points and simplifies as `Frame::path` does today;
  - returns every path once per offset from `wrap_offsets` (the union box of all paths against the tile ± `margin`, in world units).

  Shapes, strokes, `Cover` rings and raster `clip_out` rings all come from it. `Frame::world_of` stays for single points.

- [ ] **Step 1: Write the failing tests** in `tests/build.rs`, using `hand_cell`:
  - `area_across_180_fills_only_near_180`: a DEPARE square at lat −17..−16, lon 179.9..−179.9, with coverage the same. For each of z0, z2, z4 and z12:
    - take the tile holding (−16.5, 179.95) and the one holding (−16.5, −179.95) (the same tile at low zoom);
    - assert the DEPDW (or the DEPARE's colour) triangle area in tile units equals `ring_area` of the square in that tile, within 1%;
    - at z4, assert the tile holding (−16.5, 0) has no triangles.
  - `line_across_180_is_continuous`: a COALNE from (−16.5, 179.9) to (−16.5, −179.9). At z8, each side's tile has a `Line` reaching its tile edge at x≈4096 or x≈0. No line is longer than the tile at z8.
  - `wide_feature_never_panics`: a hand-built LNDARE with lons −170, −50, 70, −170 (a band round the world). Build tiles z0 to z6 at its latitude with no panic.
  - `coverage_across_180_cuts_coarser_cell`: a fine cell across 180° and a coarse cell under it. In the tile at (−16.5, −179.95), z10, the coarse cell's fill is cut by the fine cell's `ClipOut`.
  - In `tests/pick.rs`, `pick_across_180_both_sides`: picking at (−16.5, 179.95) and at (−16.5, −179.95), z12, both return the DEPARE.
- [ ] **Step 2: Run** `cargo test -p dhruva-s52 --test build --test pick` → FAIL (z0 fills the world band, or the counts are wrong).
- [ ] **Step 3: Implement** `Frame::world_paths` and switch to it:
  - `Shape::new` (areas, lines), the `f.strokes` paths, `coverage` and `raster` rings in `build_draw_list`;
  - `pick.rs` `world_rings`, and `covers` (build its bounds ring with `bounds_ring`'s east+360 rule);
  - `portray.rs` `inside` becomes `rings_contain`.
- [ ] **Step 4: Run** `cargo test -p dhruva-s52` → PASS (every existing test included).
- [ ] **Step 5: Commit** "Vector charts: draw and pick cells across 180° at every zoom".

### Task 4: Raster mask, catalog and tap across 180°

**Files:**
- Modify: `crates/dhruva-charts/src/render.rs` (`coverage_clip`), `crates/dhruva-engine/src/engine.rs` (`objects_at`)
- Test: `crates/dhruva-charts/src/render.rs` (`#[cfg(test)]`), `crates/dhruva-charts/tests/enc.rs`, `crates/dhruva-engine/tests/` (the file that tests `objects_at`)

**Interfaces:** Consumes `unwrap_lons`, `wrap_offsets`, `norm_lon` (Task 1). The writer's `shift_deg` crossing 180° comes from Task 2.

- [ ] **Step 1: Write the failing tests:**
  - `render.rs` `coverage_mask_across_180`: a fake `ChartSource` with coverage of a square lat −17..−16, lon 179.9..−179.9. At z2, the tile holding (−16.5, 179.95) and the tile holding (−16.5, −179.95) give `Clip::Part`. The tile holding (−16.5, 0) gives `Clip::None` (today the ring sweeps across the world).
  - `tests/enc.rs` `enc_across_180_is_chosen_on_both_sides`: write a cell with `shift_deg: (-57.0, 253.95)` and scan it. `catalog.charts_for(tile, &quilt)` holds it for the z12 tile on each side.
  - Engine `objects_at_normalises_longitude`: with the crossing cell, `objects_at` at lon 180.05 and at −179.95 return the same cell and objects.
- [ ] **Step 2: Run** `cargo test -p dhruva-charts -p dhruva-engine` → the new tests FAIL.
- [ ] **Step 3: Implement.**
  - `coverage_clip` unwraps each ring (from its first point) and draws it once per `wrap_offsets` offset against the tile ± `MASK_MARGIN_PX` in world px.
  - `objects_at` applies `norm_lon` to `at.lon` before `tile_holding`.
- [ ] **Step 4: Run** `cargo test --workspace` → PASS.
- [ ] **Step 5: Commit** "Charts: raster mask and tap for cells across 180°".

### Task 5: HPGL parsed into drawings; bitmap patterns as symbols

**Files:**
- Create: `crates/dhruva-s52/src/hpgl.rs`
- Modify: `crates/dhruva-s52/src/library.rs`, `crates/dhruva-s52/src/lib.rs`
- Test: `crates/dhruva-s52/src/hpgl.rs` (`#[cfg(test)]`), `crates/dhruva-s52/tests/library.rs`

**Interfaces — Produces:**

```rust
/// One HPGL drawing in HPGL units (0.01 mm), y down, as written.
pub struct HpglDrawing { pub strokes: Vec<HpglStroke>, pub fills: Vec<HpglFill> }
/// A polyline. One point is a dot (`PD` with no arguments): drawn 1 px long, screen-horizontal.
pub struct HpglStroke { pub colour: usize, pub width_units: f32, pub points: Vec<[f32; 2]> }
/// A filled polygon (`PM0 … PM2; FP`, or a `CI` inside `PM`). `alpha` from `ST`.
pub struct HpglFill { pub colour: usize, pub alpha: u8, pub ring: Vec<[f32; 2]> }
impl HpglDrawing {
    pub fn parse(hpgl: &str, pens: &[char]) -> HpglDrawing;   // never panics; bad command logged and skipped
    /// Smallest box holding every point (circles included), or None if empty.
    pub fn bbox_units(&self) -> Option<[f32; 4]>;              // min_x, min_y, max_x, max_y
}
/// "ACHMGDBCHBLK" → [('A',"CHMGD"),('B',"CHBLK")]; groups of 6; a short tail is dropped.
pub fn parse_colour_ref(s: &str) -> Vec<(char, String)>;
```

- `colour` is an index into the definition's colour list. An unknown pen letter is 0. With no `SP` before the first draw, the colour is 0.
- `width_units` comes from the last `SW` (default 1).
- A `CI r` outline is a closed polyline about the current point, with at most 10° steps.
- `LineStyleDef` gains:
  - `colours: Vec<String>`
  - `drawing: HpglDrawing`
  - `repeat_mm: f32`, which is `(size.x + origin.x − pivot.x) / 100`. That is the vector `width` plus origin x minus pivot x; ACHARE51 gives 32.28.
- `PatternDef` gains:
  - `colours: Vec<String>`
  - `drawing: HpglDrawing`
  - `cell_mm: [f32; 2]`: the box (origin → origin + size, grown to the pivot) plus `distance.min` on both axes, in mm. AIRARE02: box x 435..2259 (pivot 2259), so (1824 + 2000) / 100 = 38.24 mm wide.
  - `box_min_units: [i32; 2]`
  - `raster_symbol: Option<u16>`: set for the 8 patterns with a bitmap, drawn from it (OpenCPN `preferBitmap`, `chartsymbols.cpp:322,572`). `<prefer-bitmap>no</prefer-bitmap>` on a pattern would keep it vector; none has it today.
- For each bitmap pattern, `Library` appends a `SymbolDef` to `symbols` (new id, `rotates: false`, `bitmap_angle_deg: 0`, size from its pixels). It is not added to the symbol name index.

- [ ] **Step 1: Write the failing tests.**
  - In `hpgl.rs`:
    - `parses_lines_and_pens`;
    - `pd_without_args_is_a_dot` (DRGARE01's HPGL gives two one-point strokes);
    - `backslash_pen` (DIAMOND1, colour ref `\DEPCN`);
    - `circle_outline` (`CI150` about (750,600) → closed, every point 150 ± 1 from the centre);
    - `pm_fp_fills_with_alpha` (PLNRTE03: at least one fill, and `ST` 2 gives alpha 128);
    - `unknown_pen_is_first_colour`;
    - `bad_hpgl_never_panics`: a fixed list including `"PD1,"`, `"PU,"`, `"SW-5"`, `"CI"`, `"PM0;PD1,2"` with no `PM2`, `"FP"` alone, 10 000 × `"PD1,1;"`, and non-ASCII bytes. Each returns without panic and with only finite numbers.
  - In `tests/library.rs`:
    - `every_line_style_has_a_drawing` (all 57 have ≥ 1 stroke);
    - `every_vector_pattern_has_a_drawing`;
    - `achare51_repeat_is_32_28_mm`;
    - `airare02_cell_is_38_24_mm_wide`;
    - `bitmap_patterns_have_symbols`: the 8 names (FOULAR01, FOULAR02, CROSSX01, CROSSX02, NODATA04, FSHFAC04, FSHHAV02, MARSHES1) have `raster_symbol`, their `SymbolDef.atlas_rect` equals the pattern's `atlas_rect`, and `lib.symbol("FOULAR01")` stays `None`;
    - `multi_colour_ref_parses` (a line style whose ref has two groups, if any; otherwise a direct `parse_colour_ref` test).
- [ ] **Step 2: Run** `cargo test -p dhruva-s52 hpgl --test library` → FAIL.
- [ ] **Step 3: Implement** `hpgl.rs`, a port of `RenderFromHPGL::Render`, `s52plib.cpp:12213-12339`, keeping the OpenCPN notice. Then the library fields.
- [ ] **Step 4: Run** `cargo test -p dhruva-s52` → PASS.
- [ ] **Step 5: Commit** "Vector charts: parse S-52 HPGL line styles and patterns".

### Task 6: Complex lines (LC) drawn from HPGL

**Files:**
- Modify: `crates/dhruva-s52/src/build.rs` (`complex_line`; a new helper to emit a drawing)
- Test: `crates/dhruva-s52/tests/build.rs`, plus `build.rs` `#[cfg(test)]` for the private-path tests

**Interfaces:** Consumes Task 5's `LineStyleDef.{drawing, colours, repeat_mm, pivot}` and Task 3's `Frame::world_paths`. Produces (crate-private, used by Task 7):

```rust
/// Emits `d` placed so its point `pivot_units` lands on world point `at`, turned
/// `angle_rad` (clockwise on screen) about it, scaled units_per_mm / 100 tile
/// units per HPGL unit: strokes as solid `Line`s (width = width_px(width_units)),
/// fills as `Triangles` (alpha from the fill). Strokes clipped to `clip_rings`
/// (tile-local, even-odd) when given; fills dropped unless wholly inside them.
fn emit_drawing(&mut self, d: &HpglDrawing, colours: &[u16], at: P, pivot_units: [f32; 2],
                angle_rad: f64, clip_rings: Option<&[Vec<P>]>, priority: u8, section: usize, rank: u8);
```

**The rule** (spec decision 3; OpenCPN `s52plib.cpp:6547-6646`):
1. Reduce each whole world path with Douglas-Peucker at tolerance `2 × UNITS_PER_PX`. Keep the first and last points.
2. Then, for each segment `a→b` of length `L`:
   - If `L < UNITS_PER_PX`, skip the segment.
   - If `L ≤ repeat`, draw a plain line `a→b`.
   - Otherwise place repeats at `a + k·repeat·dir` for `k = 0, 1, …` while `(k+1)·repeat < L`, each turned `atan2(dy, dx)`. Then draw a plain line from the last repeat's end, `a + n·repeat·dir`, to `b`.
3. Plain lines use `colours[0]`, `width_px(1.0)`, solid.
4. A repeat is emitted when its footprint (its anchor ± the drawing's largest distance from the pivot) meets the tile ± `BUFFER`.
5. There is no solid underline and no same-named symbol any more.
6. The cap is `MAX_REPEATS`.

- [ ] **Step 1: Write the failing tests.**
  - `lc_has_no_solid_underline`: a CBLSUB line (instruction `LC(CBLSUB06)`) of 100 mm at z16 is drawn as many short `Line`s. No single `Line` runs the whole length. Some lines leave the straight line by more than 0.5 mm (the wave).
  - `lc_repeat_length_follows_opencpn`: on a straight ACHARE51 edge (use an ACHARE feature with symbolized settings, or call the builder-private path in a unit test), the distance between first points of consecutive repeats is `32.28 × units_per_mm ± 1 unit`.
  - `lc_short_segment_is_plain`: a 2 mm line → exactly one plain `Line` in the style's first colour.
  - `lc_densely_digitised_line_gets_repeats`: a straight 100 mm line through 200 collinear points (0.5 mm apart) → the same repeats as the two-point line (DP removes them).
  - `lc_repeat_across_tile_edge_drawn_by_both`: a horizontal line crossing a tile edge. Draw both tiles and shift the right tile's items by −4096 x. The union of stroke endpoints near the edge matches when drawing one wide line. Concretely: a repeat starting 1 mm left of the edge appears in both lists.
  - `lc_ticks_point_into_area` (unit test in `build.rs`): ENTRES51 on a clockwise square ring (as the reader makes them). Every stroke point off the line's axis lies inside the square.
  - `lc_ticks_inside_on_reader_strokes` (`tests/build.rs`): a cell from the writer with an ARCSLN or CTNARE area. Its `f.strokes` give the same inside rule. If the reader's strokes run against the ring, fix it here and say so in the commit.
  - Day/Night: `lc_colours_are_tokens`: line colours equal the token ids of the style's colour ref.
- [ ] **Step 2: Run** `cargo test -p dhruva-s52` → FAIL.
- [ ] **Step 3: Implement** `emit_drawing`, Douglas-Peucker (a small private fn, iterative or with depth bounded by the point count), and the new `complex_line`. Use a `#[allow]` only where clippy needs it for argument count, as the file does today.
- [ ] **Step 4: Run** `cargo test -p dhruva-s52` → PASS. Update any old test that expected a solid underline or a same-named symbol along an LC, and give the reason in the commit body.
- [ ] **Step 5: Commit** "Vector charts: draw complex line styles from HPGL, as OpenCPN".

### Task 7: Area patterns (AP) from HPGL and bitmaps

**Files:**
- Modify: `crates/dhruva-s52/src/build.rs` (`pattern`), `crates/dhruva-s52/src/tessellate.rs`
- Test: `crates/dhruva-s52/tests/build.rs`, `tessellate.rs` `#[cfg(test)]`

**Interfaces:**
- Consumes `PatternDef.{drawing, colours, cell_mm, box_min_units, staggered, raster_symbol, atlas_pivot, distance_mm}` (Task 5) and `emit_drawing` (Task 6).
- Produces `pub(crate) fn clip_line_to_rings(path: &[P], rings: &[Vec<P>]) -> Vec<Vec<P>>`, in `tessellate.rs`: the parts of `path` inside `rings` read even-odd. It cuts at every crossing and keeps a piece when its midpoint is inside.

**Grid** (fixed to the world):
- Column step `cell_mm[0]`, row step `cell_mm[1]`, both × `units_per_mm`.
- Row `j` is shifted half a step only when `staggered` and `j` is odd.
- A vector cell at grid point `g` (its top-left) draws the drawing with HPGL point `box_min_units` landing on `g`. That is: anchor `g`, `pivot_units = box_min_units`, angle 0.
- A cell is drawn when its box meets the tile ± `BUFFER` and the area's tile-clipped rings' box.
- Strokes are clipped to the area's tile-clipped rings with `clip_line_to_rings`.
- A bitmap pattern puts `Symbol { id: raster_symbol, rotation 0 }` at `g` + its pivot (in mm × `units_per_mm`), only when that point is inside the area and owned by this tile. Its step is the bitmap size plus `distance_mm[0]`.
- `RANK_PATTERN` as today. Cap: `MAX_GRID_ANCHORS` cells per feature per tile.

- [ ] **Step 1: Write the failing tests.**
  - `tessellate.rs`:
    - `clip_line_to_rings_square`: a line through a square → one inside piece with the right ends;
    - `clip_line_to_rings_hole`: through a square with a hole → two pieces;
    - `clip_line_degenerate_never_panics`.
  - `tests/build.rs`:
    - `dredged_area_draws_dots`: a DRGARE area at z16 → `Line`s of DRGARE01's colour, every point inside the area (± width).
    - `pattern_lines_stay_inside_area`: an AIRARE area at z15 → every AIRARE02 stroke point is inside the area.
    - `pattern_spacing_follows_opencpn`: on a large AIRARE area, two horizontally neighbouring cells' first stroke points are `38.24 mm × units_per_mm` apart (± 1 unit). Odd rows are shifted half a cell (AIRARE02 is staggered).
    - `linear_pattern_not_staggered`: same check for DIAMOND1 (`L`) → no shift.
    - `foul_area_draws_bitmap_pattern`: an OBSTRN area whose CSP gives `AP(FOULAR01)` → `Symbol` items with FOULAR01's `raster_symbol` id.
    - `pattern_cell_across_tile_edge_drawn_by_both`: a cell straddling x = 4096 shows strokes in both tiles.
    - `huge_area_pattern_is_capped`: a DRGARE area of 1° × 1° at z18 builds in under 2 s (debug) with at most `MAX_GRID_ANCHORS` cells' strokes.
    - `same_named_symbol_not_used_for_vector_pattern`: AIRARE gives no `Symbol` with AIRARE02's symbol id from the AP.
- [ ] **Step 2: Run** `cargo test -p dhruva-s52` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p dhruva-s52` → PASS.
- [ ] **Step 5: Commit** "Vector charts: draw area patterns from HPGL and bitmaps, as OpenCPN".

### Task 8: Paint check in Day, Dusk and Night; docs and rulings

**Files:**
- Test: `crates/dhruva-s52/tests/paint.rs`
- Modify: `crates/dhruva-s52/src/drawlist.rs` (module docs only, if needed), `docs/superpowers/plans/2026-12-20-vector-charts-s57-decisions.md`

- [ ] **Step 1: Write the failing tests** in `tests/paint.rs`:
  - `hpgl_lines_and_patterns_paint_in_every_mode`: build one tile at z15 with a CBLSUB line, a DRGARE area and an OBSTRN foul area, then `paint` it in Day, Dusk and Night.
    - Day: pixels of CHMGD/CHGRD (the styles' colours) are present.
    - Night: no pixel has every channel ≥ 180, which is the existing "no white" bound used in `paint.rs` tests.
    - Each mode differs from the others.
  - This may already pass once Tasks 6 and 7 are in. If it does, keep it as a guard and say so.
- [ ] **Step 2: Run** `cargo test -p dhruva-s52 --test paint` → PASS, or FAIL and then fix.
- [ ] **Step 3: Docs.**
  - In the decisions doc, mark R13 as resolved by this plan.
  - Add rulings R37+ for the spec's decisions 1, 4, 5 (stagger), 6 and 11, each with its cost if wrong.
  - Remove the deferred items this work closes:
    - Task 2 `real_cells_open … 180°`;
    - Task 3 "wrapped-grid branches untested";
    - Task 6 "inside() ignores antimeridian";
    - Task 10 "rings near 180° may clip wrongly".
  - If a painter rule changed, update `drawlist.rs` docs. None should.
- [ ] **Step 4: Run** the full gate:
  - `cargo fmt --check`
  - `cargo clippy --workspace -- -D warnings`
  - `cargo test --workspace`

  All pass.
- [ ] **Step 5: Commit** "Vector charts: paint check for HPGL items; record rulings".
