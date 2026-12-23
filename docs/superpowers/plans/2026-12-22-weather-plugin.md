<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Weather plugin Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A weather plugin that downloads forecasts from NOAA and from
grib.bosun.io, or opens any GRIB file the user has. The engine draws the
sailing set (wind, gusts, pressure, waves, rain, currents) in Day, Dusk and
Night, with a time bar, and everything works offline.

**Architecture:** There are three parts.
- **Part A** is two plain Rust crates in a new `dhruva-weather` repo: a
  GRIB reader and a source/request planner. They need nothing from the
  plugin system, so they start now.
- **Part B** is the engine and app side in `dhruva-nav`: field store,
  chart time, field renderers, time bar and tap-to-read. It is built on a
  branch cut from the stage 4 branch once stage 4's Tasks 21–24 (the 1.0
  API changes) are in.
- **Part C** is the plugin component itself, in `dhruva-weather`, built on
  Parts A and B and the stage 4 test kit.

**Tech Stack:** Rust 2024; target `wasm32-wasip2` with `wit-bindgen`
through `dhruva-plugin-sdk`; `flate2` and `bzip2` (pure-Rust features) for
`.gz`/`.bz2`; a CCSDS and a JPEG2000 decoder chosen in Task A4. Main repo:
the engine's existing draw-list format and painters, Flutter 3.50.3 and
`flutter_rust_bridge` 2.13.0.

**Spec:** `docs/superpowers/specs/2026-12-22-weather-plugin-design.md`
(decisions all taken by the user, 2026-12-22). Research:
`2026-12-22-weather-and-routing-research-notes.md` (W1, W3, W4). The stage
4 design and plan, on branch `claude/plugins-design-1a133b`:
`2026-12-21-plugin-system-design.md` §7.5, §9.3, §9.4 and
`plans/2026-12-21-plugin-system.md` Tasks 21–24.

## Global Constraints

- The weather repo is GPL-3.0-or-later. Every source file starts with `// SPDX-License-Identifier: GPL-3.0-or-later`.
- Main-repo code follows CLAUDE.md:
  - all logic lives in Rust;
  - Dart only shows;
  - sizes come from `DhruvaSizes` with Compact and Comfortable values;
  - tap targets are ≥ 40 px (≥ 48 px in Comfortable);
  - Night has no white;
  - safety strips, the SIMULATOR banner and the alarm screen are never covered.
- **The `dhruva-weather` repo** is at `~/code/dhruva-weather`, with its GitHub remote at `sunayg/dhruva-weather` (public, made 2026-12-23). Work there goes on branches, with PRs into `main`, as in dhruva-nav.
- **Nothing a plugin does can delay an alarm.**
  - Field store and renderer work runs on the engine's plugin worker pool.
  - It never runs under the `core` lock.
  - It never runs on an alarm path.
- **The GRIB reader never panics on any input.**
  - Every offset and length is checked.
  - A bad message is skipped and named; the other messages still load.
- **Field units are fixed** (spec §5.1):
  - wind and current: m/s, as u towards east and v towards north;
  - pressure: Pa; wave height: m; wave period: s;
  - wave direction: degrees true, the direction waves come from;
  - rain: kg m⁻² s⁻¹.
- **Grids** are regular lat/lon, west to east, with longitude in −180…180.
  - NaN means "no data".
  - All times are UTC milliseconds.
- **Sources** (spec §3.2):
  - NOAA NOMADS (`nomads.ncep.noaa.gov`) is the default and the fallback: GFS 0.25° and GFS-Wave 0.25°.
  - grib.bosun.io (`grib.bosun.io`) is labelled "community server, best effort": ecmwf0p25, ecmwf0p1, ecmwfaifs0p25, dwdicon0p25, dwdicon0p125, gdps0p15, arpege0p25, rtofs0p25, rtofs0p1, smoc0p083.
  - GFS always comes from NOMADS, never from grib.bosun.io.
- **Downloads** (spec §5.4):
  - The size is always shown before a download.
  - Above the user's limit (default **10 MB**) the plugin asks once more; it never blocks.
  - NOMADS is paced at ≤ 1 request per second.
  - Every reply must start with `GRIB`.
  - On 403 or 429, stop and name the source.
  - Never retry in a loop.
  - Never poll grib.bosun.io; check `lastrun` in `/models` first.
- **Manifest** (spec §5.6):
  - id `org.dhruva.weather`;
  - permissions `network`, `files`, `routes-read`, `notices`, and never `position`;
  - hosts `grib.bosun.io` and `nomads.ncep.noaa.gov`;
  - memory 256 MiB, storage 256 MiB;
  - the plugin's own dataset limit defaults to 200 MiB.
- **Field store budget** (spec G15): 256 MiB on disk and 64 MiB in RAM on Linux; 128 MiB on disk and 32 MiB in RAM on Android; at most half of it per plugin.
- **The sailing set only** (spec §5.2): wind, gust, MSL pressure, wave height, wave direction and period, rain, current. Other parameters are listed as "in the file, not shown yet".
- **Licence text per model** comes from spec §3.2. It is shown in the Overlays row and in the panel.
- **Checks to pass.**
  - Rust: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`.
  - Flutter in `app/`: `flutter analyze`, `dart format`, `flutter test -j 1`.
  - Heavy local builds run as `flock /tmp/dhruva-build.lock nice -n 10 …` with `CARGO_BUILD_JOBS=4`.
  - No build output goes in `/tmp`: target folders go under `~/.cache/dhruva-scratch/`.
- **Tests stay offline.** No test touches the network: network tests use recorded replies (the stage 4 test kit) or fixtures in `testdata/`.

## Review Focus

These cases come from the spec but no single feature test reaches them. Each has a test in the task named.
1. **An area or a file that crosses the 180° meridian, or a file in 0…360 longitudes:** fields come out in −180…180 and draw on both sides with no gap or smear. Tests in A6 and B3.
2. **A GRIB file mixing good messages with damaged or unsupported ones**, for example a PNG-packed message: the good ones load and each bad one is named. Tests in A2 and C2.
3. **Chart time outside a dataset's range, or between two steps far apart:** nothing is drawn outside the range, the Overlays row says "No forecast for …", and between steps the value is interpolated linearly. Tests in B2 and B3.
4. **A download cut part-way through** (no signal, cancel, or the app killed): the forecast already shown stays, finished NOMADS steps are kept, and "Resume" fetches only the rest. Tests in C3.
5. **grib.bosun.io answers 400 with a reason** ("requested area is too large"), or is down, or marks the model "outdated": the reason is shown as given, and GFS from NOAA is offered in one tap. Tests in C3.

---

## Part A: the GRIB reader and the source planner (in `~/code/dhruva-weather`, start now)

### Task A1: Repo, workspace and CI

**Files:**
- Create in `~/code/dhruva-weather/`:
  - `Cargo.toml` (workspace with members `crates/grib` and `crates/sources`);
  - `rust-toolchain.toml` (same channel as `dhruva-nav`);
  - `LICENSE` (GPL-3.0 text);
  - `README.md`;
  - `.github/workflows/ci.yml`;
  - `crates/grib/{Cargo.toml,src/lib.rs}` and `crates/sources/{Cargo.toml,src/lib.rs}`;
  - `testdata/README.md`, which lists each fixture's source and licence.

- [ ] **Step 1:** Run `git init` and add the files. Set `CARGO_TARGET_DIR=~/.cache/dhruva-scratch/weather-target` in a `.cargo/config.toml` comment, as a suggestion for local runs.
- [ ] **Step 2:** In `ci.yml`, on push and PR, run `cargo fmt --check`, `cargo clippy --workspace -- -D warnings` and `cargo test --workspace`.
- [ ] **Step 3:** Run all three locally. Expected: they pass on the empty crates.
- [ ] **Step 4: Commit** `Repo: workspace, licence and CI`.

### Task A2: GRIB2 messages, sections and the parameter table

**Files:**
- Create in `crates/grib/src/`: `scan.rs`, `grib2/sections.rs`, `params.rs`, `error.rs`.
- Test: `crates/grib/tests/grib2_sections.rs`.

**Interfaces:**
- Produces:
  - `pub fn scan(bytes: &[u8]) -> Vec<Result<RawMessage<'_>, MsgError>>`: finds each `GRIB` start, reads the edition and total length, checks that `7777` ends the message, and skips to the next `GRIB` after a bad one.
  - `pub struct RawMessage<'a> { pub edition: u8, pub offset: usize, pub bytes: &'a [u8] }`.
  - `pub fn decode_grib2_meta(m: &RawMessage) -> Result<Grib2Meta, MsgError>`. `Grib2Meta` holds:
    - `ref_time_ms`;
    - `grid: GridDef`;
    - `product: ProductDef { discipline, category, number, level: Level, forecast_end_ms, interval: Option<(i64,i64)>, ensemble: Option<u16> }`;
    - `drs: DrsDef { template: u16, .. }`;
    - `bitmap: Option<Range<usize>>`;
    - `data: Range<usize>`.
  - `pub enum GridDef { LatLon { ni, nj, lat1, lon1, lat2, lon2, di, dj, scan }, Gaussian { .. }, Unsupported(u16) }`.
  - `pub enum Quantity { WindU, WindV, Gust, PressureMsl, WaveHeight, WaveDirFrom, WavePeriod, RainRate, RainAccum, CurrentU, CurrentV, Other(String) }`.
  - `pub fn quantity(meta: &Grib2Meta) -> Quantity`. It covers WMO codes plus the NCEP and ECMWF locals grib_pi knows. The `Other` text names the parameter.
  - `pub struct MsgError { pub index: usize, pub reason: String }`, used for messages like "message 7 uses PNG packing, not supported".

- [ ] **Step 1: Write the failing tests:**
  - `scan_finds_three_messages_in_nomads_sample`: `testdata/nomads_gfs_f024_10x10.grb2` from W3, cut to three messages.
  - `scan_skips_truncated_message_and_keeps_the_rest`: a fixture with message 2's last 100 bytes cut; the result is `[Ok, Err(index 1), Ok]`.
  - `scan_never_panics_on_random_bytes`: 10,000 random buffers of 0–4 KB with `proptest`.
  - `meta_of_nomads_ugrd`: discipline 0, category 2, number 2; level 10 m above ground; grid `LatLon` 41×41, step 0.25.
  - `apcp_has_interval_and_quantity_rain_accum`: template 4.8.
  - `unknown_parameter_is_other_with_its_codes`.
- [ ] **Step 2:** Run `cargo test -p grib --test grib2_sections`. Expected: FAIL, the items are not defined.
- [ ] **Step 3:** Implement the items listed under Interfaces. Use plain byte reads with checked slicing and no `unsafe`. Read product templates 4.0, 4.1, 4.8 and 4.11; any other template is an error that names it.
- [ ] **Step 4:** Run the tests. Expected: PASS.
- [ ] **Step 5: Commit** `GRIB: GRIB2 messages, sections and parameters`.

### Task A3: GRIB2 values: simple, complex and IEEE packing, and bitmaps

**Files:** Create `crates/grib/src/grib2/unpack.rs`. Test: `crates/grib/tests/grib2_unpack.rs`.

**Interfaces:**
- Consumes `Grib2Meta`, `RawMessage` (Task A2).
- Produces `pub fn unpack(m: &RawMessage, meta: &Grib2Meta) -> Result<Vec<f32>, MsgError>`. It returns `ni*nj` values in scan order, with NaN where the bitmap says missing. Templates: 5.0, 5.2, 5.3 (with spatial differencing of order 1 and 2), and 5.4.

- [ ] **Step 1: Write the failing tests:**
  - `nomads_prmsl_values_in_range`: every value is between 90,000 and 110,000 Pa, and the value at (45 °N, 5 °W) matches the value `wgrib2 -lon` printed for the fixture, stored in `testdata/expected.toml`, within 1 Pa.
  - `complex_packing_matches_reference`: a 5.3 fixture cut from a raw NOMADS file, checked against stored values at five points.
  - `bitmap_marks_land_nan`: a GFS-Wave HTSGW fixture whose land points are NaN.
  - `bad_bit_count_is_error_not_panic`.
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement `unpack`. Port the bit-unpacking order from the WMO template definitions. grib_pi's `grib_v2_record.cpp` (GPL) may be read as a reference; keep its notice on any ported part.
- [ ] **Step 4:** Run the tests. Expected: PASS.
- [ ] **Step 5: Commit** `GRIB: simple, complex and IEEE packing, bitmaps`.

### Task A4: CCSDS (5.42) and JPEG2000 (5.40)

**Files:** Create `crates/grib/src/grib2/{ccsds.rs,jpeg2000.rs}`. Test: `crates/grib/tests/grib2_codecs.rs`. Add a section on the decoder choice to `crates/grib/README.md`.

**Interfaces:** `unpack` (Task A3) also handles templates 5.42 and 5.40. `pub fn supported_packings() -> &'static [u16]`.

- [ ] **Step 1: Choose the decoders.** For each codec, look for a pure-Rust crate that builds for `wasm32-wasip2`, has a licence compatible with GPL-3.0, and decodes the fixtures.
  - If there is no such CCSDS crate, port libaec's decoder (BSD-2, keep its notice).
  - If there is no such JPEG2000 crate, compare porting OpenJPEG's decoder with building it under `wasi-sdk`, and pick the one that builds reproducibly in CI.
  - Write the choice and the reasons in the README.
- [ ] **Step 2: Write the failing tests:**
  - `bosun_ecmwf_ccsds_matches_reference`: `testdata/bosun_ecmwf0p25_ccsds_small.grb2` (a 2°×2°, 6 h cut), checked at five points.
  - `bosun_ecmwf_jpeg_matches_reference`: the same request with `encoding=jpeg`.
  - `png_packing_is_named_not_supported`.
  - `cargo build -p grib --target wasm32-wasip2` succeeds (CI step).
- [ ] **Step 3:** Implement. **Step 4:** Run the tests and the wasm build. Expected: PASS.
- [ ] **Step 5: Commit** `GRIB: CCSDS and JPEG2000 packing`.

### Task A5: GRIB1, Gaussian grids, and .gz/.bz2 files

**Files:** Create `crates/grib/src/{grib1.rs,gaussian.rs,compress.rs}`. Test: `crates/grib/tests/grib1_and_more.rs`.

**Interfaces:**
- Produces `pub fn open(bytes: &[u8]) -> Result<Vec<u8>, OpenError>`. It unwraps gzip or bzip2 by their magic bytes, whatever the file is called. Output is capped at 512 MiB; above that it returns `OpenError::TooBig`.
- GRIB1 messages give the same `Quantity`, values and grid as GRIB2, so the GRIB1 path also yields `Grib2Meta`-like data through a shared `MessageMeta` trait or struct. Grid type 0, simple packing, and parameter table 2 plus ECMWF table 128 for wind, pressure and waves.
- Produces `pub fn gaussian_to_latlon(meta, values) -> (GridDef::LatLon, Vec<f32>)`: bilinear regridding at the source's longitude step.

- [ ] **Step 1: Write the failing tests:**
  - `irish_sea_grib1_uniform_wind`: the upstream synthetic file, from `weather_routing_pi` `ci/testdata/irish-sea-uniform-wind.grb`, GPL test data, credited in `testdata/README.md`. U is 6 m/s and V is 0 everywhere, on a 41×31 grid with 0.2° spacing, at 9 steps 3 h apart.
  - `gz_and_bz2_open_the_same_bytes`.
  - `gzip_bomb_refused` (output over the cap).
  - `gaussian_regridded_matches_known_point`.
- [ ] **Step 2–4:** Fail, implement, pass.
- [ ] **Step 5: Commit** `GRIB: GRIB1, Gaussian grids, compressed files`.

### Task A6: From messages to fields

**Files:** Create `crates/grib/src/fields.rs`. Test: `crates/grib/tests/fields.rs`. Add `fuzz/` with a `cargo-fuzz` target `read_file`.

**Interfaces:**
- Produces `pub fn read_file(bytes: &[u8]) -> FileResult`.
- `FileResult` holds:
  - `fields: Vec<Field>`;
  - `skipped: Vec<MsgError>`;
  - `not_shown: Vec<String>`, the parameters outside the sailing set;
  - `model: Option<String>`;
  - `run_ms: i64`.
- `pub struct Field { quantity: FieldQuantity, vector: bool, height_m: Option<f32>, lat_south, lat_north, lon_west, lon_east: f64, columns, rows: u32, valid_ms: Vec<i64>, grids: Vec<Vec<f32>> }`. For a vector field each grid holds u then v.
- `pub enum FieldQuantity { Wind, Gust, PressureMsl, WaveHeight, WaveDirFrom, WavePeriod, Rain, Current }`. These names match the stage 4 Task 22 `field-quantity` enum; use that enum's names once it exists.
- Rules:
  - U and V of the same level and time pair into one vector field.
  - Accumulated rain becomes a rate between steps: (acc[t] − acc[t−1]) / Δt, never negative.
  - Rows are flipped to south→north as the store expects.
  - Longitudes in 0…360 are moved to −180…180.
  - A grid that crosses 180° is split into two `Field`s.
  - Steps are sorted, and duplicate steps are dropped, keeping the first.

- [ ] **Step 1: Write the failing tests:**
  - `nomads_sample_gives_wind_pressure_gust_rain`.
  - `wind_is_one_vector_field_from_u_and_v`.
  - `rain_rate_from_accumulation_never_negative`.
  - `lon_0_360_file_comes_out_minus180_180`.
  - `grid_crossing_180_splits_in_two` (Review Focus 1).
  - `cape_listed_as_not_shown`.
  - `mixed_good_and_bad_messages_load_the_good` (Review Focus 2).
- [ ] **Step 2–4:** Fail, implement, pass. Then run `cargo fuzz run read_file -- -max_total_time=300` and expect no crash. CI runs it for 60 s on each PR.
- [ ] **Step 5: Commit** `GRIB: fields from messages, longitudes, rain rate`.

### Task A7: Sources, request planner and size estimate

**Files:**
- Create `crates/sources/src/{catalogue.rs,plan.rs,size.rs,reply.rs}` and `crates/sources/catalogue.toml`.
- Test: `crates/sources/tests/plan.rs`.

**Interfaces:**
- `catalogue.toml` has one entry per model:
  - `id`, `server` (`nomads` | `bosun`), `title`, `resolution_deg`, `max_hours`, `steps_h`, `area_limits`;
  - `licence_text`, copied from spec §3.2;
  - `group` (`wind` | `currents`), `community: bool`.

  It is read at build time with `include_str!`. Order: ecmwf0p25, gfs (NOMADS), dwdicon0p25, ecmwfaifs0p25, arpege0p25, gdps0p15, ecmwf0p1, dwdicon0p125; then the currents group, smoc0p083 and rtofs0p25 and rtofs0p1. GFS-Wave goes with GFS.
- `pub struct Request { pub model: String, pub area: Area, pub hours: u32, pub step_h: u32, pub params: ParamSet }`.
- `pub struct Area { pub south, north, west, east: f64 }`; west > east means the area crosses 180°.
- `pub fn plan(req: &Request, cat: &Catalogue, run: RunInfo, link_bps: Option<f64>) -> Result<Vec<Fetch>, PlanError>`, where `pub struct Fetch { pub url: String, pub file: String, pub expect_bytes: u64 }`.
  - **NOMADS:** one `Fetch` per step, using `filter_gfs_0p25.pl` and `filter_gfswave.pl` with `dir=/gfs.YYYYMMDD/HH/atmos` (or `/wave/gridded`) and `leftlon`, `rightlon`, `toplat`, `bottomlat`.
  - **grib.bosun.io:** one `Fetch` (`/grib?model=…&latmin=…&latmax=…&lonmin=…&lonmax=…&length=…&encoding=ccsds`). It is split into area tiles when `expect_bytes / link_bps` is over 300 s.
  - `PlanError::AreaTooLarge` comes before any request, from the catalogue's limits; for 72 h or more the limit is 20,000 square degrees.
- `pub fn estimate_bytes(req, cat) -> u64`: grid points × fields × steps × bytes per point (2.6 KB per field and step for a 10°×10° box at 0.25° as the calibration point, W1), plus 25 %.
- `pub fn latest_run(models_json: &str, model: &str) -> Result<RunInfo, ReplyError>`, which reads `/models` and refuses `status: outdated`.
- `pub fn nomads_cycle(now_ms: i64) -> [RunInfo; 2]`: the newest 00, 06, 12 or 18 UTC cycle, then the one before it.
- `pub fn check_reply(status: u16, body_start: &[u8]) -> Result<(), ReplyError>`.
  - 200 must start with `GRIB`; otherwise it is `NotGrib`, with an HTML title when there is one.
  - A 400 from bosun is `ServerSaid(text)`, the plain text trimmed to 300 characters.
  - 403 and 429 are `Refused(source)`.

- [ ] **Step 1: Write the failing tests:**
  - `nomads_plan_one_fetch_per_step_with_area`: 5 days at 3 h gives 41 fetches.
  - `bosun_plan_single_url_with_ccsds`.
  - `area_over_20000_sq_deg_for_72h_refused`.
  - `slow_link_splits_into_tiles`: at 300 bit/s, a 580 KB request becomes at least 6 tiles.
  - `area_crossing_180_gives_lonmin_gt_lonmax_for_bosun_and_two_requests_for_nomads`.
  - `estimate_10x10_5days_about_half_mb`: 0.4–0.7 MB.
  - `html_200_is_not_grib`.
  - `bosun_400_text_shown`.
  - `outdated_model_refused`.
  - `gfs_never_from_bosun`.
- [ ] **Step 2–4:** Fail, implement, pass.
- [ ] **Step 5: Commit** `Sources: catalogue, request plans, size estimates, reply checks`.

---

## Part B: the engine and app side (in `dhruva-nav`)

Branch: cut `claude/stage5-weather-host` from `claude/plugins-design-1a133b` once that branch's Tasks 21–24 are done. Those tasks give the 1.0 enum cases, the `fields` WIT shape, the reserved-id and slow-download rules, and the test kit. Stage 4 stays unmerged until the user says (memory: stage 4 no merge), and this branch rides on top of it.

### Task B1: The field store and the `fields` host services

**Files:**
- Create `crates/dhruva-engine/src/plugins/fields.rs`.
- Modify `crates/dhruva-plugin-protocol/src/msg.rs` (`FieldPart`, `FieldsRead`, `FieldsReadPart`), the host's `fields` imports, and `crates/dhruva-plugin-api/wit/` (move `fields` out of `@unstable` into the world).
- Test: `crates/dhruva-engine/tests/plugin_fields.rs`.

**Interfaces:**
- Produces:
  - `FieldStore::publish(plugin, meta, parts)`.
  - `list(filter) -> Vec<FieldMeta>`.
  - `read_grid(id, area, from_ms, to_ms) -> parts iterator`.
  - `sample(ids, points, time_ms) -> Vec<Vec<f32>>`.
  - `remove(plugin, id)`.
  - `remove_dataset(plugin, dataset)`.
- **Big data is split into parts (G1).** The host splits `publish` and `read-grid` into parts no larger than `MAX_HOST_MSG_BODY`, as `LayerPart` does, and the guest sees one call.
- **Budget (G15).** Fields are kept on disk in app cache with a RAM cache (sizes in Global Constraints). The least recently used datasets are evicted first, never the dataset shown at the chart time. When a field is evicted its owner gets `fields-changed`.
- **Checks.** Every grid must have `columns*rows` values matching its byte count, finite bounds, longitudes in −180…180, `valid_ms` strictly increasing, and at most 500 steps.
- **Times.** Times are interpolated linearly. Vectors are interpolated as u and v.

- [ ] **Step 1: Write the failing tests:**
  - `publish_large_field_arrives_in_parts_and_reads_back_equal`: 4.7 MB.
  - `store_evicts_lru_within_budget_and_tells_owner`.
  - `shown_dataset_never_evicted`.
  - `bad_grid_refused_with_reason`: a size mismatch, NaN bounds, longitude 200, or times going backwards.
  - `sample_between_steps_is_linear`.
  - `sample_outside_range_is_nan` (Review Focus 3).
  - `fields_read_needs_permission`.
  - `publisher_stamped_by_engine`.
  - `host_flooding_field_parts_never_delays_anchor_alarm`, a failure path next to the alarm, as CLAUDE.md asks.
- [ ] **Step 2–4:** Fail, implement, pass.
- [ ] **Step 5: Commit** `Plugins: field store and fields services`.

### Task B2: Chart time

**Files:**
- Create `crates/dhruva-engine/src/plugins/chart_time.rs`.
- Modify `engine_api.rs` and the host event path (`time-events`, export `on-time-event`).
- Test: `crates/dhruva-engine/tests/plugin_chart_time.rs`.

**Interfaces:**
- Produces:
  - `Engine::chart_time() -> ChartTime { utc_ms, is_now: bool }`.
  - `set_chart_time(Option<i64>)`, where `None` means now.
  - `chart_time_steps() -> Vec<i64>`: the union of `valid_ms` across the fields that are on.
  - A `chart-time` event to plugins that want it, coalesced to the latest.

- [ ] **Step 1: Write the failing tests:**
  - `default_is_now`.
  - `set_then_now`.
  - `steps_are_union_of_shown_fields`.
  - `event_sent_only_to_wanting_plugins_and_coalesced`.
- [ ] **Step 2–4.** **Step 5: Commit** `Plugins: chart time`.

### Task B3: Field renderers

**Files:**
- Create in `crates/dhruva-engine/src/plugins/`:
  - `field_render/mod.rs`;
  - `field_render/barbs.rs`;
  - `field_render/arrows.rs`;
  - `field_render/isolines.rs` (contours, labels, H and L marks; the contour approach may be ported from grib_pi, keeping its GPL notice);
  - `field_render/shading.rs` (raster tiles with a transparent background);
  - `field_render/ramps.rs` (Day, Dusk and Night tables per quantity).
- Test: `crates/dhruva-engine/tests/plugin_field_render.rs`.

**Interfaces:**
- Produces `Engine::field_tile(layer, look, z, x, y, px_per_mm, mode) -> Result<Option<Arc<Vec<u8>>>>`. Lines, barbs and labels come back as a `DDL2` draw list using the plugin palette; shading comes back as an RGBA PNG.
- `look` is one of: `barbs | arrows | isolines | shading | numbers`.
- **Defaults per quantity** (spec §5.2 table):
  - Wind: barbs, WMO style, in knots (5 kn half, 10 kn full, 50 kn pennant), at a fixed spacing in mm.
  - Pressure: isobars every 4 hPa with labels and H and L marks.
  - Wave height: shading.
  - Wave direction and period: arrows (from direction), length by period.
  - Rain: shading, with nothing below 0.1 mm/h.
  - Current: arrows coloured by speed.
  - Gust: shading.
- **Night:** at most 6 bands, dark red on black, no white and no hue.
- **Opacity:** shading is capped at 50 % (Day, Dusk) and 35 % (Night).
- **Cache:** tiles have a byte-bounded cache of their own, keyed by dataset, look, time, tile, `px_per_mm` and mode. It is never the chart's cache.

- [ ] **Step 1: Write the failing tests:**
  - `barb_for_25_kn_has_two_full_one_half`.
  - `barbs_spacing_fixed_in_mm_at_two_zooms`.
  - `isobars_every_4_hpa_labelled`.
  - `high_and_low_marked`.
  - `night_tables_have_no_white_and_at_most_6_bands`: no channel of any colour is above the night ceiling the S-52 night table uses.
  - `shading_alpha_capped`.
  - `tile_across_180_has_no_gap` (Review Focus 1).
  - `field_cache_never_touches_chart_cache`.
  - `app_and_headless_paint_same_lists`.
- [ ] **Step 2–4.** **Step 5: Commit** `Plugins: field renderers for the sailing set`.

### Task B4: Tap to read

**Files:** Modify `engine_api.rs` (`weather_at(lat_lon, chart_time) -> Vec<WeatherValue>`). Test in `plugin_fields.rs`.

**Interfaces:** `WeatherValue { quantity, value: f32 or (u, v), model, run_ms, step_offset_h, licence }`, in SI units. The app converts them to the user's units.

- [ ] **Step 1:** Failing tests `weather_at_point_reads_every_shown_field` and `weather_at_outside_dataset_is_empty`. **Step 2–4.** **Step 5: Commit** `Plugins: weather values at a point`.

### Task B5: App: time bar, field rows and "Weather here"

**Files:**
- Create `app/lib/plugins/time_bar.dart` and `app/lib/plugins/field_overlay_row.dart`.
- Modify `app/lib/map/{chart_screen.dart,overlays.dart,chart_objects_sheet.dart}`, `app/lib/theme.dart` (new `DhruvaSizes` fields `timeBarHeight` and `timeBarButton`, both sizes), `app/rust/src/api.rs` plus the generated code, `engine_api.dart`, and `fake_engine_api.dart`.
- Test: `app/test/plugins/time_bar_test.dart`, `field_overlay_row_test.dart`, `weather_here_test.dart`.

**Interfaces:**
- **Time bar** (spec §5.3): Previous, Next, Now, Play and a slider with day ticks; local time and "+N h from now". When the chart time is not now it shows "Showing Tue 14:00, not now" in the `caution` role. Play moves 1 h of forecast every 0.5 s. It shows only while a time-based layer is on.
- **Field row:** a switch, a choice of look, a legend in the user's units, the model, run and age ("run 06Z, 9 h ago"), the licence text, "(stopped)", and "No forecast for …" outside the range.
- **"Weather here" block** in the object sheet, from `weather_at`.

- [ ] **Step 1: Write the failing tests:**
  - `time_bar_never_covers_safety_strips` (all strips up, both sizes).
  - `not_now_caution_shown`.
  - `play_steps_one_hour_per_half_second`.
  - `buttons_meet_tap_floor_in_both_sizes`.
  - `field_row_shows_licence_and_age`.
  - `no_forecast_text_outside_range` (Review Focus 3).
  - `weather_here_in_knots_and_hpa`.
  - `Night: no white` for all three widgets.
- [ ] **Step 2–4** (run codegen, then `flutter analyze`, `dart format` and `flutter test -j 1` on these files). **Step 5: Commit** `App: time bar, weather rows and Weather here`.

---

## Part C: the plugin (in `~/code/dhruva-weather`, after Part B and stage 4 Task 24)

The SDK and test kit are pinned to the git commit of the Part B branch (spec §7.3); this moves to crates.io at 1.0.

### Task C1: Plugin skeleton, manifest, panel and settings

**Files:** Create `crates/plugin/{Cargo.toml,src/lib.rs,src/panel.rs,src/settings.rs}` and `plugin.toml`. Test: `crates/plugin/tests/panel.rs`, run under the test kit.

**Interfaces:**
- `init` offers one panel, `weather`, with:
  - **Area:** "Around the active route" when one is active, otherwise "Pick an area", using the `area` widget from stage 4 Task 21.
  - **Model:** grouped Wind / Currents, each showing resolution, longest forecast, licence and "(community server)".
  - **Length:** days up to the model's maximum.
  - **Step:** NOAA only.
  - **What to get:** NOAA only; all on.
  - **Estimated size.**
  - **Download** and **Open GRIB file…**, side by side.
  - **Datasets:** model, run, area, size, age and Delete for each.
- Settings: `ask_above_mb` (number, 10), `keep_mb` (number, 200).
- Commands (jobs): `download` (effect `network`), `open-file` (`reads`), `delete-dataset` (`computes`).
- Manifest: per Global Constraints.

- [ ] **Step 1: Write the failing tests:**
  - `panel_has_download_and_open_side_by_side`.
  - `area_defaults_to_route_when_active_else_pick`.
  - `gfs_listed_under_noaa_not_bosun`.
  - `community_models_labelled`.
  - `manifest_has_no_position_permission`.
- [ ] **Step 2–4:** Including `cargo build -p plugin --target wasm32-wasip2 --release` and `wasm-tools component wit`, which must show `dhruva:plugin@1`.
- [ ] **Step 5: Commit** `Plugin: manifest, panel and settings`.

### Task C2: Open a GRIB file, keep datasets, publish at start

**Files:** Create `crates/plugin/src/{datasets.rs,publish.rs}`. Test: `crates/plugin/tests/open_file.rs`.

**Interfaces:**
- **`open-file` job:** `files.pick-file("Open GRIB file", ["grb","grb2","grib","grib2","gz","bz2"])`. The file is copied into `datasets/<id>/` with 1 MB reads, then `grib::read_file` runs on it, then every field is published under the dataset id, and the panel lists the parameters it skipped or doesn't show.
- **On `init`, a job publishes every dataset already in the folder again**, because the store does not keep them across restarts.
- **`keep_mb`:** when the folder goes over it, the plugin offers to delete the oldest dataset (never the one shown). It never deletes without a tap.
- **Files go through `dhruva:plugin/storage`** (stage 4 protocol 4, df9422e): the plugin has no folder for `std::fs`. Kept datasets are read and written with the SDK's `storage::StorageFile` (Read, Write, Seek; parts of at most 1 MiB), by name under `datasets/<id>/`. `to-file` downloads land in the same storage. `grib::read_file` takes the bytes read from storage. When storage answers `unavailable("no room")`, or a download answers too-large, the panel says so and offers to delete the oldest dataset.

- [ ] **Step 1: Write the failing tests:**
  - `open_file_publishes_wind_and_pressure`.
  - `file_with_bad_messages_loads_good_and_names_bad` (Review Focus 2).
  - `datasets_published_again_at_init`.
  - `over_keep_limit_offers_oldest_never_shown`.
  - `quota_full_says_so`.
- [ ] **Step 2–4.** **Step 5: Commit** `Plugin: open GRIB files, keep datasets`.

### Task C3: Downloads

**Files:** Create `crates/plugin/src/download.rs`. Test: `crates/plugin/tests/download.rs`, with recorded replies for NOMADS steps, bosun `/models`, a bosun file, a bosun 400 and an HTML 200.

**Interfaces:**
- **Order of work:**
  1. `estimate_bytes`;
  2. if the estimate is above `ask_above_mb`, a confirm node ("This download is about 34 MB. Download anyway?");
  3. for bosun, `latest_run` from `/models`;
  4. `plan`;
  5. one `net.fetch` per `Fetch` with `to-file`, with `check_reply` on the first bytes, NOMADS paced at ≤ 1 per second, and progress after each fetch;
  6. `is-cancelled` checked between fetches;
  7. `read_file`, then publish.
- **The dataset shown stays until the new one has published.**
- **Resume:** fetches whose files are already complete are skipped.
- **On a bosun failure** (no answer, 5xx or outdated), the panel shows the reason and a one-tap "Get GFS from NOAA instead". On 403 or 429 it stops and names the source; there are no retries.
- **Privacy line** under Download: "<server> will see the area you ask for."
- **When the panel is closed,** a `notices` notice says the download finished or failed.

- [ ] **Step 1: Write the failing tests:**
  - `nomads_download_41_steps_paced`.
  - `bosun_download_single_file_published`.
  - `ask_above_10_mb_then_proceed`.
  - `cancel_keeps_finished_steps_and_old_forecast` (Review Focus 4).
  - `resume_fetches_only_missing`.
  - `bosun_400_reason_shown_and_gfs_offered` (Review Focus 5).
  - `bosun_outdated_offers_gfs`.
  - `html_reply_refused`.
  - `429_stops_no_retry`.
  - `no_request_without_lastrun_change` (no polling).
- [ ] **Step 2–4.** **Step 5: Commit** `Plugin: downloads from NOAA and grib.bosun.io`.

### Task C4: Release workflow, signing and the guide

**Files:**
- Create `.github/workflows/release.yml`, `scripts/pack.sh`, `docs/user-guide.md` and `CHANGELOG.md`.
- In `dhruva-nav`: add one section, "Weather", to the user guide, linking to the plugin's release page.

**Interfaces:**
- A tag `vX.Y.Z` builds with the pinned toolchain and `--locked`, with `SOURCE_DATE_EPOCH` set.
- It packs `org.dhruva.weather-X.Y.Z.dhruvaplugin` (`plugin.toml` with the sha256 of each file, plus `plugin.wasm`), signs `plugin.toml` with minisign using a secret from the GitHub environment `release`, which needs the user's approval, adds `plugin.toml.pub`, and attaches everything to the GitHub Release.
- The public key is added to `dhruva-nav`'s shipped keys (stage 4 Task 23).

- [ ] **Step 1:** Write a failing check, `scripts/pack.sh` followed by an install of the package in the test kit: `package_installs_with_project_key`.
- [ ] **Step 2–4.** Generating the signing key and setting up the GitHub environment are done **by the user** (the steps are written in `docs/releasing.md`); the plan never handles the secret key.
- [ ] **Step 5: Commit** `Release: signed packages and the user guide`.

---

## Order and parallel work

- **Now:** A1, then A2. A3 and A7 can run in parallel after A2 (A7 doesn't depend on A2). Then A4, A5, A6.
- **After stage 4 Tasks 21–24:** B1, then B2. B3 follows B1. B4 follows B1 and B2. B5 follows B2, B3 and B4.
- **After B and stage 4 Task 24:** C1, C2, C3, C4.

## Self-review notes

- **Spec coverage:**
  - §3 → A7, C1, C3; §4 → A2–A6; §5.1 → A6, B1; §5.2 → B3, C1; §5.3 → B2, B5; §5.4 → C2, C3; §5.5 → C1; §5.6 → C1.
  - §6 gaps: G1 and G15 → B1; G3 → B2; G5, G6, G8, G9, G13 and G14 are stage 4 Tasks 21–24.
  - §7 → A1, C4; §8 → B1–B5; §9 → C2, C3 tests.
- **Not in this plan** (spec "later"): user-added servers (G16), Saildocs requests, auto-refresh (G10), regional fixed files, and temperatures, CAPE and cloud.

## Build ledger (Part A, 2026-12-22/23)

Small decisions taken while building, in `~/code/dhruva-weather` (Part A was built locally; the repo went to GitHub on 2026-12-23).

- **A2:** `RawMessage` gained `index`. `quantity()` ignores the level; A6 filters wind to 10 m.
- **A3:** no `wgrib2` here. Values are checked by hand calculation and, from A4 on, against GDAL (`gdallocationinfo`, installed) as an independent decoder.
- **A4:** CCSDS uses `fieldglass-aec` 0.6.2; JPEG2000 uses `hayro-jpeg2000` 0.6.0 (no default features). Both are pure Rust, MIT OR Apache-2.0, with no `unsafe`, so there was no libaec or OpenJPEG port. The fallback for CCSDS is `tensogram-szip`. Speed on a large area is not measured yet.
- **A5:** GRIB1 decodes into the same `Grib2Meta`, with parameters mapped to GRIB2 codes. ECMWF GRIB1 rain is converted from m to kg m⁻². Wave direction and period are table 2 codes 107/108. The reduced-Gaussian GRIB1 path is untested on a real file.
- **A6:**
  - Rain: each total becomes a mean rate over its own period; where several totals end at the same time, the shortest period wins.
  - ECMWF GRIB2 rain (0.1.193, centre 98) is in metres, so it is multiplied by 1000.
  - ECMWF wave codes 10.0.14 and 10.0.15 map to wave direction and period.
  - Ensemble members are not told apart.
  - Fuzzing runs in CI (nightly with cargo-fuzz, 60 s). Locally, proptest stands in.
- **A7:**
  - `check_reply` takes the `Server`. `RunInfo` carries the server's `maxlength`.
  - GFS-Wave is part of the `gfs` entry.
  - grib.bosun.io `lastrun` is `YYYYMMDDHH`, and `0000000000` means no run.
  - Model lengths come from the real `/models` reply (ECMWF 0.1° 360 h, SMOC 239 h).
  - ECMWF 0.1° and SMOC area × hours limits are not published, so the server's own 400 text is shown instead.
- **Review of Part A** (one fresh reviewer; its decoded values agree with GDAL on every fixture). All its findings are fixed, each with a failing test first:
  - RTOFS `lastrun` is `YYYYMMDD` (8 digits).
  - ECMWF GRIB1 10 m wind on level type 1 is now read.
  - Memory is bounded: one 50 M point limit, and 24 M values per file (`MAX_TOTAL_VALUES`, which fits the 256 MiB plugin cap). A huge request no longer loops.
  - A regional grid ending at 180° keeps +180.
  - (0,1,52) uses the statistical process.
  - Gaussian latitudes are cached, with N ≤ 8000.
  - ECMWF GRIB1 tables 128 and 140 are told apart.
  - u and v from different runs or members are never paired; the first run in the file is shown.
  - The NOMADS surface level is not repeated, and zero-width areas are refused.
  - grib.bosun.io size: about 200 B per message plus 0.58 B per point. Only ECMWF 0.25° is measured (12 messages per step); the other wind models assume 12, so the estimate errs high.
- **Not done in Part A:** the 300 s `cargo fuzz` run (it needs nightly and runs in CI); the template 4.1 ensemble path, which has no test encoder; a real reduced-Gaussian GRIB1 file; JPEG2000 and CCSDS speed on a large area.
- **Untested against the live servers:** the NOMADS gust and rain level filters, and a NOMADS area split at ±180°. Both are checked in C3.
- **Stage 4 `fields` WIT (Task 22, draft 3a8c630), answered 2026-12-23:** total sea has mean and peak; C1 maps NOAA `DIRPW`/`PERPW` to the peak cases and ECMWF `mwd`/`mwp` to the mean cases. Wind sea and swell need one direction and one period. Rain is a rate (Part A already turns totals into rates). The limits fit Part A (24 M values = 96 MiB per file, under 128 MiB). Asked for: a way to tell GFS-Wave's swell partitions 1–3 apart, and to confirm large `publish` calls are split under the 2 MiB message cap.
- **Stage 4 `storage` WIT (protocol 4, df9422e), 2026-12-23:** the plugin reaches files only through `dhruva:plugin/storage`, so C2 and C3 use `StorageFile` and never `std::fs`. Part A's crates take bytes and use no files, so nothing in Part A changes. The quota counts 4 KiB per file, which is small next to GRIB sizes.
