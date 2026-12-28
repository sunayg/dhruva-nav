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
  - permissions `network`, `files`, `routes-read`, and never `position` (`notices` dropped 2026-12-28: the app's job chip covers a closed panel);
  - hosts `grib.bosun.io` and `nomads.ncep.noaa.gov`;
  - memory 256 MiB, storage 256 MiB;
  - the plugin's own dataset limit defaults to 200 MiB.
- **Field store budget** (spec G15): 256 MiB on disk and 64 MiB in RAM on Linux; 128 MiB on disk and 32 MiB in RAM on Android; at most half of it per plugin.
- **The sailing set only** (spec §5.2): wind, gust, MSL pressure, wave height, wave direction and period, rain, current. Other parameters are listed as "in the file, not shown yet".
- **Licence text per model** comes from spec §3.2. It is shown in the Overlays row and in the panel.
- **Checks to pass.**
  - Rust: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`.
  - Flutter in `app/`: `flutter analyze`, `dart format`, `flutter test -j 1`.
  - Every cargo and flutter build or test runs through `JOBS=2 dhruva-build …` (Wasmtime is in the workspace), one heavy run at a time. Gradle runs with `--no-daemon`. Local checks stay targeted to what changed; CI runs the full suite.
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

**Branch:** `claude/weather-part-b`, cut from `origin/main` after stage 4 was merged (PR #185, 2026-12-28). Main is the 1.0 line (Android min API 29). `release/0.x` is not touched.

**What stage 4 already gives** (checked against the code on 2026-12-28; file:line notes are in the shared notes, `weather-part-b-code-map.md`):
- **The `fields` WIT** is fully shaped in `crates/dhruva-plugin-api/wit/reserved.wit` (`@unstable(feature = fields)`), with its rules in the doc block at the top: grid layout, antimeridian `part`s, bad numbers, limits and big calls. It is not in the `plugin` world. Only the test kit links it, through `dhruva-plugin-host/wit-testkit/world.wit`, and answers it with `FakeFields` (`dhruva-plugin-testkit/src/fields.rs`).
- **`time-events`** (`reserved.wit`, `@unstable(feature = chart-time)`) is only a variant type. No guest export delivers it.
- **The protocol** already has these: `Request::Reserved(ReservedService::Fields)`, which the engine answers `Unavailable`; `EventKind::ChartTime` and `FieldsChanged`; `TimeEvent`; and `Permission::FieldsRead` (manifest name `fields_read`). `PROTOCOL_VERSION` is 4.
- **Big requests** are split as layers are: `caps::layer_requests` gives `LayerPart` messages and a `LayerCommit`. Replies are never split today.
- **Timed layers** (stage 4 Task 25) give `plugin_layers_at(Option<i64>)`, `plugin_layer_tile_at(…, chart_time_ms)`, `plugin_layer_times` and `plugin_time_steps()` in `engine_api.rs`. There is no stored chart time, and the app calls `plugin_layer_tile` (now).
- **Drawing:** `DDL2` draw lists, the plugin palette (`dhruva-s52/src/plugin_palette.rs`: DAY, DUSK and NIGHT with roles `ramp0`–`ramp9`), a 2-worker tile pool with a 500 ms budget, and its own `DrawListCache`. The fill caps are `FILL_ALPHA_CAP` 128 and `FILL_ALPHA_CAP_NIGHT` 89. There is no raster (PNG) path for plugins.
- **App:** plugin layers are painted by `app/lib/plugins/plugin_layer.dart`. Their rows are `_PluginLayerRow` under "Layers" in `app/lib/map/chart_sheet.dart`. There is no "Overlays" sheet: every "Overlays row" in the spec means these rows. The object sheet is `showChartObjectsSheet` in `chart_objects_sheet.dart`. Safety strips are laid out by `_SafetyStrips` and `_SafetyLayout` in `chart_screen.dart`.
- **Anchor-safety tests** for plugins live in `crates/dhruva-engine/tests/plugin_supervisor.rs` (`Rig`, `hostile_host_never_delays_anchor`, `a_storage_flood_on_a_stuck_disk_never_delays_the_anchor`).

**Rulings for Part B** (taken 2026-12-28; each is in the ledger):
- **Step limit:** at most 241 steps per field, as the WIT says. The 500 this plan once had is wrong.
- **Licence:** the frozen `field-meta` has no licence. The plugin puts the short licence in `source`, for example "ECMWF IFS 0.25° · CC BY 4.0". Rows and "Weather here" show `source`.
- **Time events** reach a plugin through a new exported interface, `time-guest { on-time-event: func(e: time-event) }`, at `@since(version = 1.0.0)`. The export is optional: the host looks it up when it loads the component. A plugin that asks for the `chart-time` or `fields-changed` event kinds without exporting it gets a named load problem. The SDK gives a default handler that does nothing.
- **The field store is not kept across restarts** (spec §5.4). Its disk part is a spill folder, `<data_dir>/field-cache/`, emptied when the engine starts.
- **Shading** gets a new raster path: the engine returns an RGBA PNG tile, and the app paints it with a tile provider like `map/engine_tile_provider.dart`.

### Task B1: The field store and the `fields` host services

**Files:**
- Create `crates/dhruva-engine/src/plugins/fields.rs` (the store) and a sample guest `plugins/field-probe/` that publishes, lists, samples and reads fields through the SDK.
- Modify:
  - `crates/dhruva-plugin-api/wit/` (`fields` out of `@unstable`, `import fields;` in `world.wit`);
  - `wit-testkit/world.wit` (`fields` removed there; `chart-query` stays);
  - `crates/dhruva-plugin-host/src/{linker.rs,caps.rs}` (a `fields::Host` impl; `publish` and `replace` split like layers; `read-grid` replies in parts);
  - `crates/dhruva-plugin-protocol/src/msg.rs`;
  - `supervisor.rs` (wiring);
  - the test kit (it now answers the main world's `fields` with `FakeFields`);
  - `dhruva-plugin-sdk` (a `fields` wrapper);
  - `scripts/build-plugins.sh` (adds `field-probe`).
- Test: `crates/dhruva-engine/tests/plugin_fields.rs`, plus anchor tests in `plugin_supervisor.rs`.

**Interfaces:**
- Protocol, at version 5:
  - `Request::FieldPart{seq, …}` and `FieldCommit{…}` for `publish` and `replace`, each part at most `MAX_HOST_MSG_BODY`;
  - `Request::FieldsRead{id, area, from_ms, to_ms, part}`, whose reply is one part of the grid set plus how many parts there are; the host asks for parts until it has them all, and the guest sees one call;
  - `FieldsList`, `FieldsSample`, `FieldRemove` and `FieldRemoveDataset`.
- `FieldStore` in `fields.rs`:
  - `publish(plugin, meta, grids) -> Result<FieldId>`;
  - `replace(plugin, id, meta, grids)`;
  - `list(reader, may_read_others) -> Vec<FieldInfo>`;
  - `read_grid(id, area, from_ms, to_ms) -> GridSet`;
  - `sample(ids, points, time_ms) -> Vec<Vec<f32>>`;
  - `remove(plugin, id)`;
  - `remove_dataset(plugin, dataset)`;
  - `values_at(lat, lon, time_ms)`, which B4 uses.
- **Rules:** every check and limit in the `fields` doc block of `reserved.wit`, word for word. Plugins publish and remove only their own fields. `fields_read` is needed to see or read another plugin's fields. Field ids are made by the engine and the publisher is stamped by the engine. Two plugins that publish the same quantity are both listed.
- **Budget (G15):**
  - On disk: 256 MiB on Linux, 128 MiB on Android. In RAM: 64 MiB on Linux, 32 MiB on Android.
  - Each plugin gets at most half, which is the WIT's 128 or 64 MiB.
  - The least recently used dataset is evicted first, never one that is shown at the chart time.
  - An evicted field's owner and its readers get `field-dropped`, once B2's delivery exists. Until then they get the stage 4 `fields-changed` kind.
- **Sampling:** bilinear in space and linear in time. Vectors are sampled as u and v. Wave directions are interpolated as angles. Outside the area or time range the value is NaN. Parts 0 and 1 are joined at 180°.
- **Threads:** store work runs on the plugin worker threads (`file_pool` or a new bounded pool), never under `core` and never on an alarm path.

- [ ] **Step 1: Write the failing tests:**
  - `publish_large_field_arrives_in_parts_and_reads_back_equal`: 4.7 MB through `field-probe`.
  - `read_grid_reply_in_parts_equals_store`.
  - `store_evicts_lru_within_budget_and_tells_owner`.
  - `shown_dataset_never_evicted`.
  - `bad_grid_refused_with_reason`: a size mismatch, NaN bounds, longitude 200, times going backwards, and 242 steps.
  - `sample_between_steps_is_linear`.
  - `sample_wave_direction_wraps_through_north`.
  - `sample_outside_range_is_nan` (Review Focus 3).
  - `parts_joined_at_antimeridian` (Review Focus 1).
  - `fields_read_needs_permission`.
  - `publisher_stamped_by_engine`.
  - `field_cache_emptied_at_start`.
  - `host_flooding_field_parts_never_delays_anchor_alarm` (in `plugin_supervisor.rs`, with the same `Rig`), a failure path next to the alarm, as CLAUDE.md asks.
- [ ] **Step 2–4:** Fail, implement, pass. The stage 4 test `fields_read_and_chart_query_answer_unavailable_in_stage_4` changes: `fields` now answers, and `chart-query` still answers `Unavailable`.
- [ ] **Step 5: Commit** `Plugins: field store and fields services`.

### Task B2: Chart time and time events

**Files:**
- Create `crates/dhruva-engine/src/plugins/chart_time.rs`.
- Modify:
  - `engine_api.rs`;
  - `reserved.wit` (`time-events` out of `@unstable`; a new `time-guest` export at `@since(version = 1.0.0)`);
  - the host's optional-export lookup and its `Call::TimeEvent`;
  - `supervisor.rs` (`PQueue` gets a latest-only `chart_time` slot, like `colour`);
  - the SDK's default handler.
- Test: `crates/dhruva-engine/tests/plugin_chart_time.rs`.

**Interfaces:**
- `Engine::chart_time() -> ChartTime { utc_ms, is_now: bool }`.
- `Engine::set_chart_time(Option<i64>)`, where `None` means now.
- `Engine::chart_time_steps() -> Vec<i64>`: the union of `plugin_time_steps()` and the valid times of the field layers that are on, sorted with no duplicates.
- Every tile and layer call that already takes a chart time is given the stored one.
- A plugin that asked for the `chart-time` kind gets `chart-time-changed(ms)` or `chart-time-now`, coalesced to the latest. A reader of a field gets `field-replaced` and `field-dropped`.

- [ ] **Step 1: Write the failing tests:**
  - `default_is_now`.
  - `set_then_now`.
  - `steps_are_union_of_shown_fields_and_timed_layers`.
  - `event_sent_only_to_wanting_plugins_and_coalesced`.
  - `asking_chart_time_without_export_is_a_load_problem`.
  - `reader_told_when_field_replaced_or_dropped`.
- [ ] **Step 2–4.** **Step 5: Commit** `Plugins: chart time and time events`.

### Task B3: Field tiles: the tile call, ramps and shading

**Files:**
- Create in `crates/dhruva-engine/src/plugins/field_render/`:
  - `mod.rs`: field layers, looks, the tile call and the cache;
  - `ramps.rs`: Day, Dusk and Night tables per quantity, built on the plugin palette;
  - `shading.rs`: RGBA PNG with a transparent background.
- Test: `crates/dhruva-engine/tests/plugin_field_render.rs`.

**Interfaces:**
- **Field layers:** a field layer is one (publisher, dataset, quantity, level), with its parts joined. It has an id, an on/off pref and a look pref, stored like `LayerPref`. `Engine::field_layers() -> Vec<FieldLayerInfo{id, quantity, source, run_ms, valid_times, on, look, looks, in_range_at_chart_time}>` and `set_field_layer(id, on, look)`.
- `Engine::field_tile(layer, z, x, y, px_per_mm, mode) -> Result<Option<FieldTile>>`, at the stored chart time, where `FieldTile` is `DrawList(Arc<Vec<u8>>)` (DDL2, plugin palette) or `Png(Arc<Vec<u8>>)`.
- `look` is one of `barbs | arrows | isolines | shading | numbers`. This task builds `shading` and `numbers`; B3b builds the others.
- **Defaults per quantity** (spec §5.2 table): wind barbs; gust shading; pressure isolines; wave-height shading; wave direction and period arrows; rain shading with nothing below 0.1 mm/h; current arrows. Until B3b lands, a default it hasn't built falls back to `numbers`.
- **Night:** at most 6 bands, dark red on black, no white and no hue.
- **Opacity:** shading is capped at the plugin caps (`FILL_ALPHA_CAP` 128, `FILL_ALPHA_CAP_NIGHT` 89).
- **Cache:** a byte-bounded cache of its own (8 MiB, or 4 MiB on Android), keyed by layer, look, chart time, tile, `px_per_mm` and mode. It is never the chart's cache.
- **Threads:** tiles render on the existing plugin tile pool, under its 500 ms budget.

- [ ] **Step 1: Write the failing tests:**
  - `night_tables_have_no_white_and_at_most_6_bands`: no channel above the plugin NIGHT palette's ceiling.
  - `shading_alpha_capped`.
  - `rain_below_0_1_mm_h_transparent`.
  - `tile_across_180_has_no_gap` (Review Focus 1).
  - `outside_time_range_draws_nothing` (Review Focus 3).
  - `field_cache_never_touches_chart_cache`.
  - `field_cache_is_bounded`.
  - `numbers_in_knots_for_wind`.
- [ ] **Step 2–4.** **Step 5: Commit** `Plugins: field tiles, ramps and shading`.

### Task B3b: Field tiles: barbs, arrows and isobars

**Files:**
- Create in `field_render/`:
  - `barbs.rs`;
  - `arrows.rs`;
  - `isolines.rs`: contours, labels, and H and L marks. The contour approach may be ported from grib_pi, keeping its GPL notice.
- Test: in `plugin_field_render.rs`.

**Interfaces:**
- **Wind barbs:** WMO style, in knots (5 kn half, 10 kn full, 50 kn pennant), at a fixed spacing in mm.
- **Pressure:** isobars every 4 hPa (2 hPa as an option), labelled, with H and L marks.
- **Arrows:** waves from their direction, with length by period; current coloured by speed.

- [ ] **Step 1: Write the failing tests:**
  - `barb_for_25_kn_has_two_full_one_half`.
  - `barb_for_65_kn_has_pennant_one_full_one_half`.
  - `barbs_spacing_fixed_in_mm_at_two_zooms`.
  - `isobars_every_4_hpa_labelled`.
  - `high_and_low_marked`.
  - `wave_arrow_points_away_from_from_direction`.
  - `app_and_headless_paint_same_lists`.
- [ ] **Step 2–4.** **Step 5: Commit** `Plugins: barbs, arrows and isobars`.

### Task B4: Tap to read

**Files:** Modify `engine_api.rs`. Test in `plugin_fields.rs`.

**Interfaces:**
- `Engine::weather_at(lat, lon) -> Vec<WeatherValue>`, at the stored chart time.
- `WeatherValue { quantity, value: f32 or (u, v), source, run_ms, valid_ms, step_offset_h }`, in SI units.
- Only field layers that are on are read. The app converts the values to the user's units.

- [ ] **Step 1:** Write the failing tests `weather_at_point_reads_every_shown_field` and `weather_at_outside_dataset_is_empty`.
- [ ] **Step 2–4.**
- [ ] **Step 5: Commit** `Plugins: weather values at a point`.

### Task B5: App: time bar, field rows and "Weather here"

**Files:**
- Create `app/lib/plugins/time_bar.dart`, `app/lib/plugins/field_layer.dart` (paints field tiles: DDL2 through the existing painter, PNG through a tile provider) and `app/lib/plugins/field_layer_row.dart`.
- Modify:
  - `app/lib/map/chart_screen.dart` (mounts the time bar and the field layers);
  - `app/lib/map/chart_sheet.dart` (field rows under "Layers");
  - `app/lib/map/chart_objects_sheet.dart` ("Weather here");
  - `app/lib/plugins/plugin_layer.dart` (uses the chart time);
  - `app/lib/theme.dart` (new `DhruvaSizes` fields `timeBarHeight` and `timeBarButton`, with Compact and Comfortable values);
  - `app/rust/src/api.rs` plus the generated code;
  - `app/lib/engine/engine_api.dart`;
  - `app/test/fakes/fake_engine_api.dart`.
- Test: `app/test/plugins/time_bar_test.dart`, `field_layer_row_test.dart` and `weather_here_test.dart`.

**Interfaces:**
- **Time bar** (spec §5.3):
  - Previous, Next, Now, Play, and a slider with day ticks.
  - It shows local time and "+N h from now".
  - When the chart time is not now it shows "Showing Tue 14:00, not now" in the `caution` role.
  - Play moves 1 h of forecast every 0.5 s.
  - It shows only while a time-based layer is on.
  - It sits above the instrument strip, inside the page, and never covers a safety strip, the SIMULATOR banner, the alarm screen or the MOB screen.
- **Field row:**
  - a switch;
  - a choice of look;
  - a legend in the user's units;
  - `source` (with the licence), the run and age ("run 06Z, 9 h ago");
  - "(stopped)";
  - "No forecast for …" outside the range;
  - `caution` when the step shown is more than 3 h from any step, or the run is more than 24 h old.
- **"Weather here":** a block in the object sheet, filled from `weather_at`.
- **UI check:** use the ui-simplicity skill for the time bar and the rows. Check on the Android emulator in Compact and Comfortable, and in Day, Dusk and Night.

- [ ] **Step 1: Write the failing tests:**
  - `time_bar_never_covers_safety_strips` (all strips up, both sizes).
  - `not_now_caution_shown`.
  - `play_steps_one_hour_per_half_second`.
  - `buttons_meet_tap_floor_in_both_sizes`.
  - `field_row_shows_source_and_age`.
  - `no_forecast_text_outside_range` (Review Focus 3).
  - `weather_here_in_knots_and_hpa`.
  - `Night: no white` for all three widgets.
- [ ] **Step 2–4:** run codegen, then `flutter analyze`, `dart format` and `flutter test -j 1` on these files.
- [ ] **Step 5: Commit** `App: time bar, weather rows and Weather here`.

---

## Part C: the plugin (in `~/code/dhruva-weather`, after Part B)

Part C was rewritten on 2026-12-28, after stage 4 and Part B were merged (main b13912c). The API facts below come from the merged code (notes: `weather-part-c-sdk-map.md`).

### What the merged plugin system gives, and what it doesn't

- **WIT and SDK:**
  - The WIT is `dhruva:plugin@0.1.0`, which stays 0.x until stage 5 ends, so the plugin checks for `dhruva:plugin@0.1.0`, not `@1`.
  - Export with `export_plugin_with_time!`, because the plugin listens for `field-dropped`/`field-replaced`.
  - The SDK pins wit-bindgen `=0.64.1` and needs edition 2024.
- **The manifest holds no settings or commands.** Commands, jobs (`is-job`, `effect`), the settings JSON schema, `wants` and the panel all come in `init`'s offers.
- **Permission names in `plugin.toml`:** `network`, `files`, `routes_read`, with `[network] hosts`, `memory_mib = 256`, `storage_mib = 256`.
- **`org.dhruva.weather` is reserved.** A package installs only when it is signed with a shipped project key (`crates/dhruva-engine/assets/plugin-keys/dhruva-plugins.pub`).
- **Panel widgets:**
  - `area` exists (a west edge greater than the east edge means the area crosses 180°), and so do `choice`, `number` (slider), `toggle`, `row`, `section`, `status`, `progress` (a `job` shows Cancel) and `button` (normal, primary or danger).
  - There is no dialog node and no list with per-item actions. Confirmations are asked in the panel: rows of text plus buttons.
  - A panel changes only when the plugin calls `set-panel` or `update-node`.
- **One call at a time per plugin.** A running job blocks `on-ui`. The panel shows progress while a download runs, and Cancel goes through the engine (`is-cancelled`).
- **`net.fetch`:**
  - An in-memory reply is limited to about 1.9 MiB. `to-file` streams the reply to storage under a flat name of at most 128 bytes, is atomic, and is limited by the storage quota.
  - With `to-file`, a non-2xx reply drops the body.
  - There is no gzip and no pacing helper. At most 4 requests run at once per plugin.
- **`files.pick-file`** returns a handle that is read at most 1 MiB at a time.
- **Storage:**
  - Calls are read, write, size, list, remove and rename, with names of up to 8 `/` parts and parts of at most 1 MiB.
  - A full store answers "no room" (the SDK's `ErrorKind::StorageFull`).
- **Fields:**
  - Calls are `list-fields`, `publish`, `replace`, `remove` and `remove-dataset`.
  - Per plugin: at most 64 fields, 4,000,000 points per grid, 241 valid times per field, and 128 MiB of grid data (64 MiB on Android).
  - The store is emptied when the app starts.
  - The app shows the newest complete run for each (plugin, `source`, quantity, level).
- **Notices** are limited to 1 a minute per plugin.
- **Test kit:**
  - It runs the real host in-process, with recorded replies, `picked_file`, `storage_bytes`, `active_route`, `panel(id)`, `notices()` and `progress()`.
  - Gaps fixed in C0: published fields can't be read back, and a non-2xx `to-file` reply keeps its body, which the engine doesn't.

### Rulings for Part C

- **SDK and kit come in as git dependencies** on `sunayg/dhruva-nav`, pinned to a commit (`rev`). The SDK finds its WIT through a path relative to the checkout, so a git dependency works. The pin moves to C0's merge commit once C0 lands.
- **A second PR in `dhruva-nav`** holds C0 and C4's guide section. The weather PR stays one PR in `dhruva-weather`.
- **`source` text is stable per model** and carries the licence wording, for example "GFS 0.25° · NOAA" or "ECMWF IFS 0.25° · ECMWF, CC BY 4.0 · via grib.bosun.io". `field-meta` has no licence slot. Each run gets a new dataset id, `<model>-<yyyymmddhh>-<8-hex area/length hash>`, or `file-<8-hex content hash>` for an opened file.
- **What is published at start, and when.** A plugin can't start a job of its own, and `init` gets 5 s (10 s after an install). So decoding never happens at start:
  - a download or an opened file stores its decoded grids next to the GRIB file (`datasets/<id>/grids.bin`, with the field metas in `index.json`), and `keep_mb` counts both;
  - `init` publishes from `grids.bin`, newest run per (model, quantity, level) first, then older runs only where they cover times the newest doesn't, until the store answers too-large or the field count is reached, and within a 3 s budget;
  - whatever is left waits in a backlog that the next calls drain (`on-event`, `on-time-event`, `on-ui`, about 1 s each);
  - datasets that don't fit stay saved and are listed as "saved, not on the chart";
  - old runs leave the store only when the plugin deletes them; the app already shows only the newest.
- **A grib.bosun.io 400 needs its reason.** With `to-file` the body is lost, so on a 400 (and only a 400) the plugin repeats the same GET once in memory to read the reason. This is one extra request, not a retry. On 403 or 429 it stops and names the source.
- **Download files:**
  - `to-file` lands under a flat name, `dl-<dataset>-<n>`.
  - The plugin checks that the head starts with `GRIB` (`check_reply`), then renames the file into `datasets/<id>/<n>.grib`.
  - Resume skips the parts already in `datasets/<id>/`.
- **Pacing:** NOMADS gets at most one request a second, and the job checks `is-cancelled` between fetches. A real WASI sleep works in the host. The pacing goes through a small `Pacer` trait, so native tests use a fake. Kit tests use short downloads, a few steps each, so they don't wait long.
- **Notices:** none. The app's job chip shows a finished or failed download when the panel is closed (plugin protocol v8), so the plugin asks for no `notices` permission (decided 2026-12-28 in the final review).
- **The panel waits for the user.** The panel (C1b) is built only after the user OKs the prototype, which the Widgetbook session is redoing with the real panel code. Everything else is built first, with panel-free logic behind plain Rust functions that are tested natively, and the job and command paths tested under the kit.

### Task C0 (dhruva-nav): test kit gaps

**Files:** `crates/dhruva-plugin-testkit/src/{session.rs,fields.rs}` and its tests. The kit is Apache-2.0 OR MIT.

- Add `Kit::published_fields() -> Vec<PublishedField>`, giving the identity, meta, grid shapes and value count of every field the plugin published, replaced or removed.
- A non-2xx reply to a `to-file` fetch writes no file and returns `file-bytes: none`, as the engine does (net.rs:817-823).

- [ ] Write the failing tests `kit_lists_published_fields` and `kit_to_file_non_2xx_writes_nothing`, then build. Commit `Test kit: read published fields, match the engine on failed downloads`.

### Task C1a: Plugin skeleton, manifest, offers and settings

**First step:** prove that the git dependencies resolve and build (`cargo tree` and one kit test through `JOBS=2 dhruva-build`), before anything is built on them.

**Files:** create `crates/plugin/{Cargo.toml,src/lib.rs,src/offers.rs,src/settings.rs}`, `plugin.toml` and `scripts/build-plugin.sh` (builds wasm32-wasip2 in release). Test: `crates/plugin/tests/skeleton.rs`, under the kit.

- **Offers:**
  - jobs `download` (effect `network`), `open-file` (`reads`) and `delete-dataset` (`computes`);
  - the settings schema `ask_above_mb` (number, default 10, `x-unit` none) and `keep_mb` (number, default 200);
  - `wants` = field-dropped and field-replaced;
  - the panel `weather`, a placeholder until C1b.
- **Tests:**
  - `manifest_has_no_position_permission`;
  - `manifest_hosts_are_bosun_and_nomads`;
  - `offers_jobs_and_settings`;
  - `wasm_exports_dhruva_plugin_0_1_0` (runs `wasm-tools component wit`).
- Commit `Plugin: skeleton, manifest and settings`.

### Task C2: Datasets: open a file, keep, publish at start

**Files:** create `crates/plugin/src/{datasets.rs,publish.rs}`. Tests: `crates/plugin/tests/open_file.rs` (kit), plus unit tests in `datasets.rs` against a fake `Parts` storage.

**Interfaces:**
- **`open-file` job:**
  - It calls `pick-file("Open GRIB file", ["grb","grb2","grib","grib2","gz","bz2"])` and copies the file in 1 MiB reads into `datasets/<id>/file.grib`, with an `index.json` that holds the model or file name, run, area, size, the time it was saved, and the skipped and not-shown parameters.
  - Then it runs `grib::read_file` and publishes every field under the dataset id (part 0/1 at 180°).
  - The panel reports what was skipped or isn't shown yet.
- **Publishing saved datasets at `init`:** follows the ruling above, calling `list-fields` first, then `replace` what exists and `publish` the rest, from `grids.bin`, with no decoding.
- **`keep_mb`:**
  - When the folder goes over it, the result says which dataset is oldest and not shown, so the panel can offer it.
  - Nothing is deleted without `delete-dataset`.
  - `delete-dataset` calls `remove-dataset` and deletes the files.
- **Errors:**
  - "No room" from storage, or a too-large answer from fields, comes back as a plain reason, with the oldest dataset as the offer.
  - A bad message is named and skipped.
- **Tests:**
  - `open_file_publishes_wind_and_pressure`;
  - `file_with_bad_messages_loads_good_and_names_bad` (Review Focus 2);
  - `datasets_published_again_at_init`;
  - `publish_saved_stops_at_store_limit_newest_first`;
  - `publish_at_android_budget_prefers_newest_run`, a 64 MiB budget with two runs of one model;
  - `init_publishes_without_decoding_within_budget`;
  - `backlog_drained_by_later_calls`;
  - `over_keep_limit_offers_oldest_never_shown`;
  - `quota_full_says_so`;
  - `antimeridian_file_publishes_two_parts`.
- Commit `Plugin: open GRIB files, keep datasets`.

### Task C3: Downloads

**Files:** create `crates/plugin/src/download.rs`. Test: `crates/plugin/tests/download.rs`, with recorded replies for NOMADS steps, bosun `/models`, a bosun file, a bosun 400 (plus its in-memory repeat), an HTML 200 and a 429.

**Interfaces:**
- **Order of work:**
  1. `estimate_bytes`; above `ask_above_mb`, the job needs `confirmed=true` in its args, or it returns `needs-confirm` with the size;
  2. for bosun, `latest_run` from `/models` (if the run is not newer than the saved one, say so and fetch nothing);
  3. `plan`;
  4. fetches as in the rulings, with `jobs.progress` after each ("12 of 41 steps");
  5. `read_file`, then publish under the new dataset id.
- **The shown forecast stays** until the new one has published.
- **On a bosun failure** (no answer, 5xx, outdated, or a 400 with its reason), the result carries the reason and `offer-gfs`.
- **The area** comes from the job args, as a geo-box. "Around the active route" is computed in `area.rs`: the route's box plus 2°, crossing 180° where needed.
- **Tests:**
  - `nomads_download_41_steps_paced`;
  - `bosun_download_single_file_published`;
  - `ask_above_10_mb_needs_confirm`;
  - `cancel_keeps_finished_steps_and_old_forecast` (Review Focus 4);
  - `resume_fetches_only_missing`;
  - `bosun_400_reason_shown_and_gfs_offered` (Review Focus 5);
  - `bosun_outdated_offers_gfs`;
  - `html_reply_refused`;
  - `429_stops_no_retry`;
  - `no_request_without_lastrun_change`;
  - `route_area_plus_2_deg_crosses_180`.
- Commit `Plugin: downloads from NOAA and grib.bosun.io`.

### Task C1b: The panel (approved 2026-12-28, with short wording)

The user approved the panel in Widgetbook on one condition: every label, status line and message uses the fewest words that still say it. Phrases, not sentences, and nothing the layout already shows. Use this wording:

| Place | Text |
| --- | --- |
| Section headings | "Get forecast", "Saved" |
| Area label | "Area" (with a route: "Area · around route") |
| Area unset | "Not set" |
| Model label | "Model"; caption "0.25° · 16 days · NOAA" (bosun models add "· community server") |
| Length | "Length: 3 days" |
| Extra choices toggle | "More" (Step: "Every 3 h"; "Gusts", "Pressure", "Waves", "Rain") |
| Size and privacy | "About 6.6 MB" / caption "NOAA sees the area" |
| Buttons | "Download", "Open file…" |
| Ask above the limit | "34 MB. Download?" with "Download" and "Cancel" |
| Progress | "12 of 41 steps", or for one-file models "4.1 of 9 MB"; "Cancel" |
| Done | "Forecast ready: GFS 06Z" |
| Stopped | "Stopped. 12 of 41 steps kept." with "Resume" |
| Server refused | "grib.bosun.io: <reason as given>" with "Use NOAA GFS" |
| No answer | "No answer from grib.bosun.io" with "Use NOAA GFS"; currents add "No other source" and no button |
| Rate limit | "NOAA: too many requests. Try later." |
| Storage full | "Storage full" |
| Up to date | "Up to date" |
| Opened file | "Opened: wind, pressure"; "Not shown: air temp, humidity"; "Unreadable: messages 14, 15" |
| Saved row | title "GFS 0.25°", caption "06Z · 3 h ago · 8.4 MB", plus "· on chart" when shown; "Delete" asks in place: "Delete?" with "Delete" and "Keep" |
| Over the keep limit | "Over 200 MB. Delete oldest (ECMWF 00Z, 41 MB)?" with "Delete" |
| Not published | "Saved, not on chart" |
| Footer | "49 of 200 MB" |

<!-- original heading kept below for the test list -->
#### Files and tests

**Files:** create `crates/plugin/src/panel.rs`. Test: `crates/plugin/tests/panel.rs`.

- It builds the approved design from the panel widgets and wires its actions to the C2 and C3 jobs and their results.
- The approved Widgetbook version is the spec. The HTML is `docs/superpowers/specs/2026-12-28-weather-panel-prototype.html` in `dhruva-nav`.
- **Tests:**
  - `panel_has_download_and_open_side_by_side`;
  - `area_defaults_to_route_when_active_else_pick`;
  - `gfs_from_noaa_default_bosun_labelled`;
  - `above_limit_asks_in_panel`;
  - `failure_offers_gfs_one_tap`;
  - `delete_asks_in_place`;
  - `no_duplicate_node_ids` (`kit.problems()` is empty).
- Commit `Plugin: weather panel`.

### Task C4: Release workflow, signing and the guide

**Files:**
- In `dhruva-weather`: `.github/workflows/release.yml`, `scripts/pack.sh` (wraps `dhruva-nav`'s `scripts/pack-plugin.sh`), `docs/user-guide.md` and `CHANGELOG.md`.
- In `dhruva-nav` (the C0 PR): one section, "Weather", in the user guide, linking to the plugin's release page.

**Interfaces:**
- A tag `vX.Y.Z` builds with the pinned toolchain and `--locked`, with `SOURCE_DATE_EPOCH` set.
- It packs and signs with the project key (`dhruva-plugins.pub`). The secret is in the GitHub environment `release`, which needs the user's approval; the user sets it up, using the steps in `docs/releasing.md`.
- It attaches the package to the GitHub Release.
- No new key is added: the reserved id needs the shipped project key.

- [ ] A failing check, `pack_hashes_and_signature_verify`, packs the built plugin with a throwaway minisign key, then checks that every `[files]` sha256 matches and that `minisign -V` verifies against the throwaway public key. The engine's own package and reserved-id checks are already tested in `dhruva-nav`. The real install is checked in C5, on a debug build that trusts the throwaway key through a test-hooks key folder; if there is no such hook, C5 installs an unsigned build under a test id.
- [ ] Commit `Release: signed packages and the user guide`.

### Task C5: Check with real data on the emulator

- Download a real small GFS forecast and a real grib.bosun.io ECMWF file (once each, by hand), and install the built plugin on the emulator through the e2e rig (a `weather-real` e2e test, like `weather-ui`).
- Shading must draw for wind, pressure, waves and rain in Day, Dusk and Night, in both sizes, with screenshots.
- Also check the time bar, Weather here, and the panel flows (once C1b is in).
- Findings go back into the PR. Anything for the app goes to dhruva-nav issues.

---

## Order and parallel work

- **Now:** A1, then A2. A3 and A7 can run in parallel after A2 (A7 doesn't depend on A2). Then A4, A5, A6.
- **Part B (stage 4 merged 2026-12-28):** B1, B2, B3, B3b, B4, B5, in that order, one at a time.
- **Part C (Part B merged 2026-12-28):** C0 (dhruva-nav), C1a, C2, C3, then C1b once the user OKs the panel, C4, C5. One at a time.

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
