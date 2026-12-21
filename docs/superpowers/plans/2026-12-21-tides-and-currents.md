<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Tides and currents Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Tide and current stations on the chart, with a tide or current graph for any day, computed offline in the Rust engine from XTide TCD files and HARMONIC/IDX files, with two built-in data sets and user-added files.

**Architecture:** A new crate `crates/dhruva-tides` reads the files (TCD and IDX/HARMONIC), holds the stations, and predicts with XTide's formula and the node factor and equilibrium tables carried in each file. `dhruva-engine` writes the built-in files to the data folder, keeps the user's file list in its store, loads the library on a background thread and exposes it through `Engine`. The bridge (`app/rust/src/api.rs`) passes plain DTOs; the Flutter app draws markers, a graph panel and a Tide data settings screen.

**Tech Stack:** Rust 2024 (`thiserror`, `lru`, `chrono`, `chrono-tz` new), flutter_rust_bridge 2.13, Flutter with `flutter_map` 8, `file_picker`.

**Spec:** `docs/superpowers/specs/2026-12-21-tides-and-currents-design.md`. Research: `docs/superpowers/specs/2026-12-21-opencpn-tides-and-data-notes.md` (§2.2 holds the 2025 file check). Project rules: `CLAUDE.md`.

**Reference code to port (read, do not copy blindly):**
- OpenCPN master `6994b847`, `gui/src/tcmgr.cpp`, `gui/include/gui/tcmgr.h`, `gui/src/tcds_binary_harmonic.cpp`, `gui/src/tcds_ascii_harmonic.cpp`, `gui/src/tc_win.cpp`. libtcd (public domain) starts at `tcmgr.cpp:1122`: `read_tide_db_header` 4799, `unpack_partial_tide_record` 4686, `unpack_tide_record` 6401, `bit_unpack` 7335, `signed_bit_unpack` 7427. Prediction: `time2tide`/`blend_tide` 387–525, `BOGUS_amplitude` 67–82, `time2asecondary` 185–339.
- Local copies for the build sessions: the `tides-ref/` folder in the session notes folder (path given in each task brief). XTide and libtcd sources are not used (user's decision); OpenCPN's copy of libtcd and its port of XTide's code are the reference. Keep the GPL v2+ notice of OpenCPN/XTide code you port (David S. Register; David Flater; Jean-Pierre Lapointe algorithm) in a comment at the top of the ported file.

**Tolerances are fixed by the plan.** If a comparison with NOAA fails, find the cause first (systematic debugging). Do not widen a limit; if one truly must move, report it to the controller with the measured errors, and never past 15 min for the meridian or subordinate tests.

Already done before Task 1 (commit `7c2eb0a`): `crates/dhruva-tides/data/` (both TCD files, README, XTide COPYING) and `crates/dhruva-tides/tests/fixtures/noaa/` (NOAA predictions, `fetch.sh`, README).

## Global Constraints

- Every source file starts with `// SPDX-License-Identifier: GPL-3.0-or-later` (Dart and Rust); Markdown with `<!-- SPDX… -->`.
- Write the failing test first, then the code.
- Build commands always as: `CARGO_BUILD_JOBS=4 flock /tmp/dhruva-build.lock nice -n 10 <cargo|flutter …>`. `flutter test -j 1` only. Never `flutter build apk` or any Android/Gradle build. Never `sleep`; run long jobs in the background.
- Rust gates: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`. Flutter (in `app/`, Flutter at `~/development/flutter/bin`): `flutter analyze`, `dart format`, `flutter test -j 1`.
- Readers never panic on file data: no `unwrap`/`expect`/indexing that can go out of range on file bytes; every length and offset checked. A bad file gives an error naming the file and the record (TCD) or line (IDX).
- No network at runtime. Time zones come from a database compiled into the binary (`chrono-tz`, which includes the tz `backward` links such as `America/Montreal`).
- Units in names: `_m`, `_kn`, `_deg`, `_nm`, `_s`, `_ms`. Internally heights in metres, currents in knots, directions degrees true. 1 ft = 0.3048 m.
- Height = harmonic sum + the station's datum offset, nothing more (user decision 3): no datum label, warning or times-only mode.
- XTide-derived predictions are never labelled "NOAA predictions". Each graph shows the data source and "Predictions, not for primary navigation".
- Caches bounded: constants cache 256 stations (LRU).
- No `HARMONICS_NO_US` in the app; users may add it.
- App: every new size is a `DhruvaSizes` field (Compact and Comfortable value); every colour from `DhruvaColors`/the theme; Night is red on black, no white, no blue. Tap targets ≥ 40 px Compact, ≥ 48 px Comfortable. Safety strips and the SIMULATOR banner never hidden by the tide panel.
- Tides are information, not a safety alarm: no alarm, no sound.
- Plain short English in UI text.
- Commit message subject prefix "Tides: …", body says why, last line `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Real-data tests outside the repo are `#[ignore]`d and read `DHRUVA_TEST_TIDES` (a folder holding `harmonics-dwf-20210110-free.tcd`, `HARMONICS_NO_US`, `HARMONICS_NO_US.IDX`; on this machine `/usr/share/opencpn/tcdata`). The two shipped TCD files are in the repo, so tests on them are normal tests.

## Rulings (decisions this plan makes where the design is silent)

1. **Current or tide** by the record's level units (knots or knots² → current), not by the name (OpenCPN fault §1).
2. **TCD time fields** (`zone_offset`, `*_time_add`) are signed HHMM integers: −104 is −(1 h 04 min). A level multiplier of 0 means "not set" and is 1.0 (XTide does this; e.g. Ano Nuevo Island has 0 with height adds).
3. **Subordinate mapping:** `max_*` fields are high water / max flood, `min_*` low water / max ebb. `flood_begins`/`ebb_begins` are read but not used (OpenCPN ignores them too).
4. **Within-file duplicates are kept** (the TICON file has e.g. two "Aberdeen" records); the duplicate rule applies across files only. The map's thinning hides overlapping markers.
5. **Station id** is a string `"<source key>#<record number>"`; source key is `builtin:xtide`, `builtin:ticon`, or the user file's path in the data folder.
6. **User files are copied** into `<data dir>/user-tides/` on add (on Android the picker's path is a cache copy that may vanish). An IDX is copied with its HARMONIC file (same name without the extension) if that is in the same pick or beside it; otherwise the source shows "HARMONIC file not found for <name>". A file that copies but fails to read stays in the list with its error, so the user sees it and can remove it. New files go at the bottom of the user list; the user can move them up and down.
7. **Tides layer switch** lives in the chart screen's Menu sheet as a "Tides" switch (the app has no layers control yet); on by default.
8. **Markers:** hidden below map zoom 7; the engine returns at most 300 stations (reference stations first, then record order); the app thins by screen distance (marker tap size) keeping the earlier station.
9. **Map refresh:** station states are fetched when the map stops moving (300 ms debounce), every 5 minutes, and on `TidesChanged`. The fetch never runs on the UI thread: `tide_stations_in` and `tide_prediction` are async bridge calls (not `#[frb(sync)]`), and a reply for an older view is dropped. A 300-station fetch takes about 0.4 s in release on a desktop, so a slow tablet may take 2 s; a fetch already running is not started again. Markers need the level, direction and speed, so they use `stations_in`, not `list_in`.
10. **Loading:** the tide library loads on its own thread at engine open and after any source change; `EngineEvent::TidesChanged` follows. Queries before the first load return no stations; `tide_sources()` shows the sources as "Loading".
11. **Events** are high, low (tides), max flood, max ebb, slack (currents). A local maximum while ebbing (or minimum while flooding) is not reported.
12. **Station panel distance/bearing** come from the engine (last fix), so geodesy stays in Rust; none shown without a fix.
13. **Time zone choice** (device default, station, UTC) and **height units** (m default, ft) are app preferences in files beside `ui_size`, like `UiPrefs`. The engine does all zone maths: it returns event times in UTC ms plus the station's UTC offset at each event, and the UTC range of a station-time day.
14. **Year outside the tables:** the error text is exactly `No prediction for <year> in this data`; any other prediction error shows as `No prediction: <reason>`.

15. **Current stations at several depths** (names that differ only in "(depth N ft)", same position, e.g. Golden Gate `SFB1202_1`, `_12`, `_17`): all stay loaded and can be predicted, but `stations_in` puts the shallowest first among them, so thinning shows the surface current, as OpenCPN keeps the shallowest (`tcmgr.cpp:693–737`).

16. **TICON check without XTide** (user decision, 2026-12-21): XTide is not built or run. The TICON file is checked against NOAA's official predictions for Balboa, Panama (a NOAA station inside the TICON file) instead of against XTide's `tide` output for a TICON-4 station. The PR says so.

## Review Focus

1. **Chart view across 180° longitude** (`west > east`): stations on both sides must be returned. Test in Task 7 (`stations_in_crosses_antimeridian`).
2. **A day that changes summer time in station time** (23 or 25 h): the station-time day range must be the real local midnight to midnight. Test in Task 7 (`station_day_spans_dst_change`).
3. **A TCD whose subordinate record points at a missing or non-reference record** (or at itself): an error for that station, never a loop or panic; other stations predict. Test in Task 6 (`subordinate_with_bad_reference_errors`).
4. **A station with no constituents or all-zero amplitudes:** a flat line and no events, not a hang in the event search. Test in Task 5 (`flat_station_has_no_events`).
5. **The same user file added twice, or the data folder not writable:** added once; a write failure is an error naming the folder, and other sources still load. Tests in Task 9 (`add_same_file_twice_adds_once`, `builtin_unwritable_listed_other_loads`).

---

### Task 1: Crate, bit reader, TCD header and tables

**Files:**
- Create: `crates/dhruva-tides/Cargo.toml`, `crates/dhruva-tides/src/lib.rs`, `src/error.rs`, `src/bits.rs`, `src/tables.rs`, `src/tcd.rs`
- Modify: root `Cargo.toml` (add member `crates/dhruva-tides`; add `chrono-tz = "0.10"` to `[workspace.dependencies]`)
- Test: `crates/dhruva-tides/tests/tcd_header.rs`, unit tests in `bits.rs`

**Interfaces:**
- Produces:
  - `pub enum TideError` (thiserror): `Io { file: PathBuf, source: std::io::Error }`, `Format { file: PathBuf, place: Place, msg: String }`, `YearOutOfRange { year: i32 }`, `MissingReference { station: String }`, `NotFound(String)`, `InvalidInput(String)`. `pub enum Place { File, Header, Record(usize), Line(usize) }`. Display names the file and place, e.g. `bad.tcd, record 12: string runs past the end`. `YearOutOfRange` displays `No prediction for 2150 in this data`.
  - `pub struct BitReader<'a>` with `new(buf: &'a [u8], start_bit: u64)`, `unsigned(&mut self, bits: u32) -> Result<u32, BitsError>`, `signed(&mut self, bits: u32) -> Result<i32, BitsError>`, `cstring(&mut self, max_len: usize) -> Result<String, BitsError>` (Latin-1, NUL-terminated), `pos(&self) -> u64`. `BitsError` says "runs past the end" or "string too long". Bits are big-endian within bytes, as libtcd `bit_unpack`.
  - `pub struct Constituent { pub name: String, pub speed_deg_per_hr: f64 }`
  - `pub struct Tables { pub first_year: i32, pub constituents: Vec<Constituent>, equilibrium_deg: Vec<Vec<f32>>, node_factor: Vec<Vec<f32>> }` with `pub fn years(&self) -> RangeInclusive<i32>`, `pub fn equilibrium_deg(&self, c: usize, year: i32) -> Result<f64, TideError>`, `pub fn node_factor(&self, c: usize, year: i32) -> Result<f64, TideError>` (year outside → `YearOutOfRange`).
  - In `tcd.rs`: `pub(crate) struct TcdHeader` (every `[KEY] = value` from the ASCII header, plus the string tables: level units, direction units, datums, time zones, countries, restrictions, legaleses) and `pub(crate) fn read_header(file: &Path, bytes: &[u8]) -> Result<(TcdHeader, Tables, usize /* byte offset of record 0 */), TideError>`.
  - `pub fn is_tcd(bytes: &[u8]) -> bool` — starts with `[VERSION] =`.

- [ ] **Step 1: Write failing tests** in `tests/tcd_header.rs` using `include_bytes!` paths `../data/xtide/harmonics-dwf-20251228-free.tcd` and `../data/ticon/ticon-europe-global.tcd` (read with `std::fs::read` via `env!("CARGO_MANIFEST_DIR")`):
  - `xtide_2025_header`: `years() == 1700..=2100`; constituent count equals the header's `[CONSTITUENTS]`; constituent named `"M2"` has `speed_deg_per_hr` within 1e-6 of 28.9841042; node factor of M2 for 2027 within (0.9, 1.1).
  - `ticon_header`: `years() == 1700..=2100`; contains `"M2"`.
  - `zero_length_is_error`, `truncated_header_is_error` (first 2000 bytes), `truncated_tables_is_error` (first `header_size + 100` bytes), `not_tcd_is_error` (b"hello"): each an `Err(TideError::Format { file, .. })` whose `to_string()` contains the file name; none panic.
  - Unit tests in `bits.rs`: `unsigned` across a byte boundary, `signed` of an all-ones field is −1, reading past the end is `Err`, `cstring` without NUL is `Err`.
- [ ] **Step 2: Run** `CARGO_BUILD_JOBS=4 flock /tmp/dhruva-build.lock nice -n 10 cargo test -p dhruva-tides` → FAIL (crate missing).
- [ ] **Step 3: Implement.** Port `read_tide_db_header` (`tcmgr.cpp:4799`): ASCII header up to `[END OF ASCII HEADER DATA]` within `[HEADER SIZE]` bytes, then the binary part after the header: string tables (fixed-size entries of `[… SIZE]` bytes), constituent names, speeds (`SPEED BITS/SCALE/OFFSET`), equilibrium args and node factors per constituent per year (`… BITS/SCALE/OFFSET`). Support major rev 2 (both shipped files) and rev 1 where libtcd differs; reject others with a Format error. Use only `BitReader` and checked slicing.
- [ ] **Step 4: Run** the tests → PASS. Also `cargo clippy -p dhruva-tides -- -D warnings`, `cargo fmt --check`.
- [ ] **Step 5: Commit** `Tides: new dhruva-tides crate with the TCD header reader`.

### Task 2: TCD station records and constants

**Files:**
- Create: `crates/dhruva-tides/src/station.rs`
- Modify: `src/tcd.rs`, `src/lib.rs`
- Test: `crates/dhruva-tides/tests/tcd_records.rs`

**Interfaces:**
- Consumes: Task 1 (`BitReader`, `read_header`, `Tables`, `TideError`).
- Produces:
  - `pub enum Units { Feet, Metres, Knots, KnotsSquared }` with `pub fn is_current(self) -> bool`; `pub enum StationKind { Tide, Current }`.
  - `pub struct Offsets { pub reference: usize, pub high_time_min: i32, pub high_add: f64, pub high_mul: f64, pub low_time_min: i32, pub low_add: f64, pub low_mul: f64 }` (adds in station units; mul 0 → 1.0; ruling 2, 3).
  - `pub enum StationDetail { Reference { datum_offset: f64, meridian_s: i32 }, Subordinate(Offsets) }`.
  - `pub struct StationRecord { pub record: usize, pub name: String, pub pos: dhruva_core::LatLon, pub zone: String /* IANA, leading ':' removed */, pub kind: StationKind, pub units: Units, pub flood_dir_deg: Option<f64>, pub ebb_dir_deg: Option<f64> /* 361 → None */, pub data_source: String, pub station_id: String, pub detail: StationDetail }`.
  - `pub struct Constants { pub amplitude: Vec<f64> /* station units, per constituent */, pub phase_deg: Vec<f64> }`.
  - `pub struct TcdFile` with `pub fn open(path: &Path) -> Result<TcdFile, TideError>`, `pub fn stations(&self) -> &[StationRecord]`, `pub fn tables(&self) -> &Arc<Tables>`, `pub fn constants(&self, record: usize) -> Result<Constants, TideError>`. `open` reads all station records (not keeping the file bytes); `constants` re-reads that record from the file by its byte offset.

- [ ] **Step 1: Write failing tests** (`tests/tcd_records.rs`):
  - `xtide_counts`: 8064 stations; 4085 `Reference`; tide references 1293; every subordinate's `reference` is a `Reference` record (data check, notes §2.2).
  - `san_francisco_record`: station with `station_id == "9414290"`: name `"San Francisco, San Francisco Bay, California"`, lat 37.80631, lon −122.46589 (1e-5), zone `"America/Los_Angeles"`, units `Feet`, kind `Tide`, `Reference { datum_offset ≈ 3.12, meridian_s == 0 }`; its constants have M2 amplitude > 1.5 (feet) and a phase in 0..360.
  - `oyster_point_offsets`: `station_id == "9414392"` is `Subordinate` with `reference` = San Francisco's record, `high_time_min == 41`, `low_time_min == 60`, `high_mul ≈ 1.23`, `low_mul ≈ 1.0`.
  - `ano_nuevo_zero_mul_is_one`: `"9413878"` (stored multipliers 0) has `low_time_min == -64`, `high_time_min == -84`, `low_mul == 1.0`, `high_mul == 1.0`, `low_add ≈ -0.1`, `high_add ≈ -0.7`.
  - `golden_gate_current`: `station_id == "SFB1202_17"`: kind `Current`, units `Knots`, `flood_dir_deg == Some(52.0)`, `ebb_dir_deg == Some(238.0)`.
  - `ticon_counts`: 1690 stations, 1682 references, all `Metres`, Balboa (`"9812501"`) datum offset ≈ 2.569.
  - Failure paths on edited copies written to a `tempfile` dir: `truncated_in_records` (file cut mid-record → `Format` naming the file and `Record(n)`), `record_count_too_big` (header `[NUMBER OF RECORDS]` raised by editing the ASCII text, keeping the header size → error, no panic), `random_bytes_after_header` (header kept, 50 kB of xorshift bytes after it → `Err`, no panic), and `fuzz_style_truncations` (open every 997th prefix length of the TICON file: never panics).
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement** `unpack_partial_tide_record` + `unpack_tide_record` (`tcmgr.cpp:4686, 6401`) for rev 1 and 2, records walked by `record_size`. Record type other than 1 or 2 → Format error for that record (not `exit`).
- [ ] **Step 4: Run** → PASS (+ clippy, fmt).
- [ ] **Step 5: Commit** `Tides: read TCD station records and constants`.

### Task 3: IDX/HARMONIC reader and format detection

**Files:**
- Create: `crates/dhruva-tides/src/idx.rs`, `src/file.rs`
- Test: `crates/dhruva-tides/tests/idx.rs`; fixtures `tests/fixtures/idx/{small.IDX,small,feet_knots2.IDX,feet_knots2,bad_line.IDX,bad_line}` (hand-written, tiny: 2–3 constituents, years 2026–2028)

**Interfaces:**
- Consumes: Task 2 types (`StationRecord`, `Constants`, `Tables`, `Units`).
- Produces:
  - `pub struct IdxFile` with `pub fn open(idx: &Path) -> Result<(IdxFile, Vec<TideError>), TideError>` (whole-file failures are `Err`; bad lines come back in the `Vec`, each `Format { place: Line(n) }`, and the station is dropped), `stations()`, `tables()`, `constants(record)` (same meanings as `TcdFile`). The HARMONIC file is the IDX path without the extension; missing → `Err` "HARMONIC file not found for <name>".
  - `pub enum DataFile { Tcd(TcdFile), Idx(IdxFile) }` with `stations()`, `tables()`, `constants(record)`, and `pub fn open_data_file(path: &Path) -> Result<(DataFile, Vec<TideError>), TideError>` choosing by content (`is_tcd`), extension `.idx` (any case) only as the fallback hint; anything else → Format "not a tide file".
- Format: as `tcds_ascii_harmonic.cpp` reads it (index lines 232–290, constituent block 330–400, station block 470–533: name, meridian `±hh:mm`, zone, `DATUM units`, then per constituent `name amplitude epoch`), including `^` current-direction lines. IDX meridian `hh:mm` becomes `meridian_s` with the same sign convention as TCD `zone_offset` (−08:00 = −28800 s = TCD −800).

- [ ] **Step 1: Write failing tests:**
  - `small_reads`: stations count, names, units Metres, datum, constants values exactly as in the fixture.
  - `feet_and_knots2_units`: a feet station's `units == Feet`; a `knots^2` station's `units == KnotsSquared` and kind Current; a `^` line sets flood/ebb directions.
  - `bad_line_reported_rest_load`: fixture with one malformed index line (line 3) → one error naming `bad_line.IDX` and `line 3`; the other stations load.
  - `missing_harmonic_file`: IDX alone in a tempdir → `Err` naming the file.
  - `detect_by_content`: a TCD copied to `x.dat` opens as Tcd; an IDX fixture copied to `x.txt` with its HARMONIC → error "not a tide file" (no `.idx` hint, not TCD); random bytes → error; empty file → error.
  - `harmonics_no_us_loads` `#[ignore]` (`DHRUVA_TEST_TIDES`): > 3000 stations, reports any bad lines without failing, a station named with "Montreal"-style zone keeps zone `America/Montreal`.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement** `IdxFile` and `open_data_file`. No panics on any line.
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `Tides: read HARMONIC/IDX files, bad lines reported and dropped`.

### Task 4: Reference station heights and currents

**Files:**
- Create: `crates/dhruva-tides/src/predict.rs`, `tests/common/mod.rs` (NOAA fixture loading: `fn noaa_series(file) -> Vec<(i64 /*unix s*/, f64)>`, `fn noaa_hilo(file) -> Vec<(i64, char /*H|L*/, f64)>`, `fn noaa_currents(file) -> Vec<(i64, String /*flood|ebb|slack*/, f64)>`; `serde_json` dev-dependency)
- Test: `crates/dhruva-tides/tests/predict_reference.rs`

**Interfaces:**
- Consumes: Tasks 1–3.
- Produces:
  - `pub trait Curve { fn kind(&self) -> StationKind; fn value(&mut self, t_s: i64) -> Result<f64, TideError>; fn slope(&mut self, t_s: i64) -> Result<f64, TideError>; }` — value in metres (tides) or knots (currents, signed: + flood); slope per second.
  - `pub struct ReferencePredictor` with `pub fn new(tables: Arc<Tables>, station: &StationRecord, constants: Arc<Constants>) -> Result<Self, TideError>` (Err if the station is not a reference) implementing `Curve`.
- Maths (spec §Predicting): h(t) = Z₀ + Σ Aₙ fₙ(y) cos(ωₙ((t − t_y) + m) + (V₀+u)ₙ(y) − κₙ), t_y = 1 Jan 00:00 UTC of y; within 1 h of New Year blend the two years as `blend_tide` (`tcmgr.cpp:423`) so value and slope are continuous. Sign of m: pinned by the meridian test in Task 5. Knots²: ±√|v| as `BOGUS_amplitude`, then Z₀. Feet: ×0.3048 after Z₀. Slope: closed-form derivative (chain rule through √ for knots²). Cache per-year fₙ·Aₙ and phase terms inside the predictor.

- [ ] **Step 1: Write failing tests:**
  - `san_francisco_hourly_matches_noaa`, `battery_hourly_matches_noaa`: every point of `sf_9414290_hourly.json` / `battery_8518750_hourly.json` within 0.05 m (these span New Year 2027).
  - `no_step_at_new_year`: SF value at 2027-01-01T00:00:00Z ± 1 s differs by < 1e-4 m; slope likewise continuous (< 1e-6 m/s) at −30 min, 0, +30 min boundaries of the blend.
  - `slope_matches_finite_difference`: SF and Golden Gate: `slope(t)` vs `(value(t+30)−value(t−30))/60` within 1e-6 at 50 times.
  - `feet_converted_and_datum_added`: the IDX fixture feet station: value equals the hand-computed sum (in the test, from the fixture numbers) plus datum, × 0.3048.
  - `knots_squared_root`: the IDX knots² station: value equals sign(s)·√|s| + datum for the hand-computed sum s.
  - `year_outside_tables_errors`: SF at 2101-06-01 → `YearOutOfRange { year: 2101 }`, displaying `No prediction for 2101 in this data`.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** → PASS. Record the worst error seen in each NOAA test in a comment above it (tolerances may be tightened later, spec).
- [ ] **Step 5: Commit** `Tides: predict reference station heights and currents`.

### Task 5: Events (high, low, slack, max flood, max ebb) and the meridian test

**Files:**
- Create: `crates/dhruva-tides/src/events.rs`, `crates/dhruva-tides/examples/tcd_to_idx.rs` (dev-only: writes one TCD record and the years asked for as a HARMONIC/IDX pair), fixture `tests/fixtures/idx/golden_gate_2021.IDX` + `golden_gate_2021` (made by the example from `harmonics-dwf-20210110-free.tcd`, station `SFB1202_17`, years 2026–2028; add a line to `tests/fixtures/noaa/README.md`-style `tests/fixtures/idx/README.md` saying how it was made and that the data are NOAA public domain via XTide 2021-01-10)
- Test: `crates/dhruva-tides/tests/events.rs`

**Interfaces:**
- Consumes: Task 4 `Curve`.
- Produces: `pub enum EventKind { High, Low, Slack, MaxFlood, MaxEbb }`; `pub struct Event { pub t_s: i64, pub kind: EventKind, pub value: f64 }`; `pub fn find_events(curve: &mut dyn Curve, from_s: i64, to_s: i64) -> Result<Vec<Event>, TideError>` (sorted, only events inside [from, to)).
- Method: step 10 min looking for slope sign changes (extrema) and, for currents, value sign changes (slack); refine each by bisection on slope (extrema) or value (slack) to under 30 s. Tide extremum → High if slope goes + to −, Low otherwise. Current maximum with value > 0 → MaxFlood; minimum with value < 0 → MaxEbb; others dropped (ruling 11).

- [ ] **Step 1: Write failing tests:**
  - `sf_high_low_match_noaa`, `battery_high_low_match_noaa`: for each NOAA event in January 2027 there is an event of the same kind within 3 min and 0.05 m, and the counts are equal.
  - `golden_gate_current_events_match_noaa` (2025 file, `SFB1202_17`): each NOAA flood/ebb/slack within 3 min, flood/ebb speeds within 0.1 kn; counts equal.
  - `meridian_nonzero_matches_noaa`: the `golden_gate_2021` IDX fixture (meridian −08:00) events vs the same NOAA file within 10 min and 0.2 kn (older constants). A wrong sign is hours off and fails.
  - `meridian_2021_agrees_with_2025`: no NOAA involved: for 2027-01-01..07 the events of the `golden_gate_2021` IDX fixture (meridian −08:00) and of the 2025 TCD `SFB1202_17` (meridian 0) pair up within 10 min. A wrong or missing meridian sign is hours off.
  - `meridian_tcd_and_idx_agree` `#[ignore]` (`DHRUVA_TEST_TIDES`): the 2021 TCD record `SFB1202_17` and the IDX fixture give the same values (1e-6) at 100 times.
  - `flat_station_has_no_events`: a `Curve` stub returning a constant → `Ok(vec![])` quickly.
  - `events_inside_window_only`: no event outside [from, to).
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement** `find_events`; write and run the example once (`cargo run -p dhruva-tides --example tcd_to_idx -- /usr/share/opencpn/tcdata/harmonics-dwf-20210110-free.tcd SFB1202_17 2026 2028 tests/fixtures/idx/golden_gate_2021`), and commit its output.
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `Tides: find high and low water, slack and max current; meridian tested`.

### Task 6: Subordinate stations

**Files:**
- Create: `crates/dhruva-tides/src/subordinate.rs`
- Test: `crates/dhruva-tides/tests/subordinate.rs`

**Interfaces:**
- Consumes: `ReferencePredictor`, `Offsets`, `Curve`, `find_events`.
- Produces: `pub struct SubordinatePredictor` with `pub fn new(reference: ReferencePredictor, reference_record: &StationRecord, offsets: Offsets, units: Units) -> Self` implementing `Curve` (`slope` by central difference, ±30 s).
- Port `time2asecondary` (`tcmgr.cpp:185–339`, with `time2mean`, `next_big_event` as needed), keeping the Lapointe/Flater notice. Its static `lowtime/hightime` state becomes fields of the predictor (state per predictor, never global). Offsets are minutes (from Task 2), heights in station units (knots² offsets squared as there), feet → metres at the end. Note OpenCPN's `station_tz_offset` shift exists only because OpenCPN works in local time; here everything is UTC.

- [ ] **Step 1: Write failing tests:**
  - `oyster_point_high_low_near_noaa`: Oyster Point Marina (subordinate to San Francisco) January 2027 vs `oyster_point_9414392_hilo.json`: each event within 10 min and 0.15 m; counts equal.
  - `subordinate_current_events`: one subordinate current station of the 2025 file whose reference is `SFB1202_17` (pick in the test by `reference`): events exist every day of 2027-01-01..07 and alternate flood/ebb with slacks between (sanity, no NOAA fixture).
  - `subordinate_with_bad_reference_errors`: a `StationRecord` built in the test whose `reference` is out of range, is itself, or is another subordinate → `MissingReference`; write this test against a helper `fn build_curve(file: &DataFile, record: usize) -> Result<Box<dyn Curve>, TideError>` in `subordinate.rs` that Task 7 reuses.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement** `SubordinatePredictor` and `build_curve` (reference record → `ReferencePredictor`; subordinate → its reference's predictor wrapped; anything else → `MissingReference`).
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `Tides: subordinate stations by XTide's offset method`.

### Task 7: Station library: sources, duplicates, index, cache, zones

**Files:**
- Create: `crates/dhruva-tides/src/library.rs`, `src/zone.rs`
- Test: `crates/dhruva-tides/tests/library.rs`

**Interfaces:**
- Consumes: Tasks 2–6 (`open_data_file`, `build_curve`, `find_events`).
- Produces:
  - `pub struct SourceSpec { pub key: String, pub name: String, pub path: PathBuf }` (key per ruling 5).
  - `pub struct SourceStatus { pub key: String, pub name: String, pub stations: usize, pub error: Option<String>, pub warnings: Vec<String> }`.
  - `pub struct StationId(pub String)`.
  - `pub struct StationInfo { pub id: StationId, pub name: String, pub kind: StationKind, pub is_reference: bool, pub pos: LatLon, pub zone: String, pub zone_known: bool, pub source_name: String, pub data_source: String, pub reference_name: Option<String>, pub flood_dir_deg: Option<f64>, pub ebb_dir_deg: Option<f64> }`.
  - `pub struct StationState { pub info: StationInfo, pub value: f64 /* m or kn */, pub rising: bool, pub level_fraction: f64 /* tides: 0 at last low .. 1 at high, from events within ±13 h; 0.5 if none */, pub direction_deg: Option<f64> /* currents: flood dir if value ≥ 0 else ebb dir */, pub slack: bool /* |value| < 0.1 kn */ }`.
  - `pub struct Prediction { pub info: StationInfo, pub points: Vec<(i64, f64)> /* every 600 s from `from` to `to` inclusive */, pub events: Vec<Event>, pub utc_offset_s: i32 /* station zone at `from` */, pub event_offsets_s: Vec<i32> /* station zone at each event */ }`.
  - `pub struct TideLibrary` with `pub fn load(sources: &[SourceSpec]) -> (TideLibrary, Vec<SourceStatus>)` (order = priority; a failing source gets its error and the rest load), `pub fn stations_in(&self, bounds: Bounds, at_s: i64, max: usize) -> Vec<StationState>`, `pub fn station(&self, id: &StationId) -> Option<StationInfo>`, `pub fn predict(&self, id: &StationId, from_s: i64, to_s: i64) -> Result<Prediction, TideError>` (window ≤ 8 days and from < to, else `InvalidInput`), `pub fn station_day(&self, id: &StationId, y: i32, m: u32, d: u32) -> Result<(i64, i64), TideError>`.
  - `zone.rs`: `pub fn resolve_zone(name: &str) -> Option<chrono_tz::Tz>` (strips a leading ':'), unknown → None (then UTC and `zone_known = false`).
- Duplicates (spec): a station with the same name and within 0.01 nm (`dhruva_core::geo::distance_nm`) of a station in a higher source is dropped. Index: 1°×1° grid of station indices; antimeridian per `Bounds::contains`. `max`: references first, then record order (ruling 8). Constants cache: `lru::LruCache` of 256 `(source, record) → Arc<Constants>` behind a `Mutex` (the library is `Send + Sync`).

- [ ] **Step 1: Write failing tests:**
  - `loads_both_builtin`: counts 8064 and 1690, no errors.
  - `bad_source_listed_others_load`: specs [garbage file, TICON] → first status has an error naming the file, TICON loads 1690.
  - `duplicate_higher_wins`: the TICON file loaded twice under two keys → second has 0 visible stations listed in `stations_in` for Europe, first has them; `SourceStatus.stations` counts stations loaded (1690 each).
  - `stations_in_bounds_and_max`: SF Bay box returns San Francisco; `max = 5` returns 5 with references first.
  - `stations_in_crosses_antimeridian`: bounds west 170, east −170 around Fiji/Samoa (lat −20..−10): includes Apia (TICON, lon −171.8) and Suva (lon 178.4).
  - `shallowest_depth_first`: `stations_in` around Golden Gate Bridge 0.88 nmi NE (37.8292, −122.4620 ± 0.01°, the position in the data) lists `SFB1202_17` (21 ft) before `SFB1202_12` and `SFB1202_1` (ruling 15).
  - `state_of_tide_and_current`: at 2027-01-01T03:13Z SF is near high (`level_fraction > 0.9`); Golden Gate at a NOAA flood time has `direction_deg == Some(52.0)`, value > 1 kn.
  - `predict_window_points_and_events`: SF one day → 145 points, 3–4 events, `utc_offset_s == -28800` in January.
  - `station_day_spans_dst_change`: SF on 2027-03-14 → end − start == 23 h; on 2027-11-07 → 25 h; normal day 24 h.
  - `unknown_zone_is_utc`: `resolve_zone(":Nowhere/Foo") == None`; `resolve_zone(":America/Montreal")` is Some.
  - `cache_bounded`: predicting 300 different stations leaves ≤ 256 cached (expose `cached_constants() -> usize` for tests).
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `Tides: station library with sources, duplicates, index and bounded cache`.

### Task 8: TICON check and fuzz target

**Files:**
- Create: `crates/dhruva-tides/tests/ticon.rs`, `crates/dhruva-tides/fuzz/Cargo.toml`, `fuzz/fuzz_targets/tcd.rs`, `fuzz/README.md`
- Modify: root `Cargo.toml` (`exclude = ["crates/dhruva-tides/fuzz"]`), `src/tcd.rs` (add `pub fn parse_bytes(name: &str, bytes: &[u8]) -> Result<…>` used by `open` and the fuzz target)

- [ ] **Step 1: Write failing tests:**
  - `balboa_high_low_near_noaa`: TICON file station `9812501` January 2027 vs `balboa_9812501_hilo.json`: within 10 min and 0.15 m, counts equal (an independent check of the TICON path; heights on the file's datum).
  - No comparison with XTide's `tide` program: the user declined building XTide (ruling 16). Balboa is the TICON check.
  - `parse_bytes_never_panics`: 2000 xorshift-random mutations (flip bytes after the header) of the TICON file: `parse_bytes` returns, never panics.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement** `parse_bytes`; fuzz target calls it (`cargo fuzz run tcd` documented in the README; CI does not run it). **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `Tides: TICON file checked against NOAA; TCD fuzz target`.

### Task 9: Engine: built-in files, user sources, settings, API

**Files:**
- Create: `crates/dhruva-engine/src/tides.rs`
- Modify: `crates/dhruva-engine/Cargo.toml` (dep `dhruva-tides`), `src/engine.rs` (field, open, `EngineEvent::TidesChanged`, methods), `src/lib.rs` (re-exports), `crates/dhruva-tides/src/lib.rs` (`pub fn builtin_files() -> [(key, name, file_name, &'static [u8]); 2]` with `include_bytes!` of both data files)
- Test: `crates/dhruva-engine/tests/tides.rs`

**Interfaces:**
- Consumes: Task 7 `TideLibrary`.
- Produces on `Engine` (times `DateTime<Utc>`; ids `&str`):
  - `pub struct TideSourceInfo { pub key: String, pub name: String, pub builtin: bool, pub enabled: bool, pub loading: bool, pub stations: usize, pub error: Option<String>, pub warnings: Vec<String> }`
  - `tide_sources(&self) -> Vec<TideSourceInfo>` — user sources first (in order), then built-in XTide, then TICON.
  - `add_tide_files(&self, paths: &[PathBuf]) -> Result<()>` (ruling 6; same file content already in the list → not added again), `remove_tide_source(&self, key: &str) -> Result<()>` (user only; deletes the copy), `move_tide_source(&self, key: &str, up: bool) -> Result<()>`, `set_builtin_tides_enabled(&self, key: &str, on: bool) -> Result<()>`; each persists and starts a reload.
  - `tide_stations_in(&self, bounds: Bounds, at: DateTime<Utc>, max: usize) -> Vec<StationState>`
  - `tide_prediction(&self, id: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<(Prediction, Option<(f64 /*nm*/, f64 /*deg*/)>)>` — distance and bearing from the last usable fix (ruling 12).
  - `tide_station_day(&self, id: &str, date: NaiveDate) -> Result<(DateTime<Utc>, DateTime<Utc>)>`
  - `EngineEvent::TidesChanged` after each load. Test hook `#[doc(hidden)] pub fn wait_for_tides(&self, timeout: Duration) -> bool`.
  - Store keys `tide_files` (JSON list of copied paths) and `tides_builtin_off` (JSON list of keys). Folders `<data>/builtin-tides/` (written like `builtin_basemap::open`: write beside then rename, rewrite if missing or different) and `<data>/user-tides/`.
- The tide library is behind its own `RwLock<Arc<TideLibrary>>`, never held with the `core` or `charts` locks; tide errors never touch the anchor watch. Bad stored settings fall back to defaults with a message, like the chart settings.

- [ ] **Step 1: Write failing tests** (`EngineConfig` with a tempdir, `no_tick_thread`):
  - `builtin_sources_load`: after `wait_for_tides`, two built-in sources with 8064 and 1690 stations and the files exist in `builtin-tides/`.
  - `damaged_builtin_rewritten`: truncate the written XTide file, reopen the engine → loads 8064 again.
  - `builtin_unwritable_listed_other_loads`: make `builtin-tides` a regular file before open → both built-ins show an error naming the folder, engine opens, charts still scan, `tide_sources()` still lists both; then a user TCD (copy of TICON) added still loads.
  - `add_remove_move_persist`: add an IDX fixture with its HARMONIC → copied into `user-tides/`, listed first, survives reopen; move; remove deletes the copy.
  - `add_same_file_twice_adds_once`.
  - `bad_user_file_listed_by_name`: a garbage file → listed with an error naming it; built-ins still load.
  - `builtin_switch_off`: XTide off → no San Francisco in `tide_stations_in`; persists across reopen.
  - `prediction_with_distance`: push a fix at the Golden Gate, predict SF → distance > 0 and < 5 nm.
  - `tides_changed_event_sent` after an add.
- [ ] **Step 2: Run** `cargo test -p dhruva-engine --test tides` → FAIL. **Step 3: Implement.** **Step 4: Run** the whole workspace tests, clippy and fmt → PASS.
- [ ] **Step 5: Commit** `Tides: engine loads built-in and user tide files`.

### Task 10: Bridge and Dart engine API

**Files:**
- Modify: `app/rust/Cargo.toml` (dep `dhruva-tides` only if types are needed), `app/rust/src/api.rs` (a `// Tides.` section: DTOs, `DhruvaEngine` methods, `EngineEventKind::TidesChanged`, unit tests), generated `app/lib/src/rust/*` and `app/rust/src/frb_generated.rs` (regenerate with `flutter_rust_bridge_codegen generate` in `app/`; never edit by hand), `app/lib/engine/engine_api.dart` (abstract methods + real implementation), `app/test/fakes/fake_engine_api.dart` (fake with settable results and recorded calls)
- Test: Rust unit tests in `api.rs`; `app/test/engine_api_test.dart` additions

**Interfaces (Dart names; Rust in snake_case):**
- `TideSourceDto { key, name, builtin, enabled, loading, stations, error?, warnings }`
- `TideStationKindDto { tide, current }`, `TideEventKindDto { high, low, slack, maxFlood, maxEbb }`
- `TideStationInfoDto { id, name, kind, isReference, lat, lon, zone, zoneKnown, sourceName, dataSource, referenceName?, floodDirDeg?, ebbDirDeg? }`
- `TideStationStateDto { info, value, rising, levelFraction, directionDeg?, slack }`
- `TideEventDto { tMs, kind, value, stationOffsetS }`
- `TidePredictionDto { info, pointsMs: Int64List, values: Float64List, events, stationOffsetS, distanceNm?, bearingDeg? }`
- `EngineApi`: `List<TideSourceDto> tideSources()`, `Future<void> addTideFiles(List<String> paths)`, `void removeTideSource(String key)`, `void moveTideSource(String key, bool up)`, `void setBuiltinTidesEnabled(String key, bool on)`, `Future<List<TideStationStateDto>> tideStationsIn(double south, double west, double north, double east, int atMs, int max)`, `Future<TidePredictionDto> tidePrediction(String id, int fromMs, int toMs)`, `(int, int) tideStationDay(String id, int year, int month, int day)` (as a small DTO if frb cannot return a record). Errors are `BridgeError`; prediction errors keep the engine's message text (ruling 14).

- [ ] **Step 1: Write failing tests:** Rust: DTO conversions (event kinds, optional directions, `TidesChanged` event kind). Dart `engine_api_test.dart`: the fake records `addTideFiles` paths and returns configured predictions.
- [ ] **Step 2: Run** `cargo test -p dhruva_bridge` and `flutter test -j 1 test/engine_api_test.dart` → FAIL.
- [ ] **Step 3: Implement**, run codegen, `flutter analyze`.
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `Tides: bridge and Dart engine API`.

### Task 11: Theme, preferences and station markers on the chart

**Files:**
- Modify: `app/lib/theme.dart` (DhruvaColors: `tideCurve`, `tideFill`, `tideNow`, `tideMarker`, `tideMarkerOutline`, `currentMarker`; DhruvaSizes: `tideMarker` (Comfortable 48, Compact 40), `tideGraphHeight` (220, 160), `tideEventText` (22, 16), `tidePanelWidth` (420, 360)), `app/lib/map/chart_screen.dart` (layer, Menu switch, refresh per ruling 9, tap opens the panel from Task 12 — until then a no-op callback)
- Create: `app/lib/tides/tide_prefs.dart` (`enum TideTimeZone { device, station, utc }`, `enum HeightUnit { metres, feet }`, `class TidePrefs { bool layerOn; HeightUnit unit; TideTimeZone zone; }` with a file store like `FileUiPrefsStore`, defaults on, metres, device), `app/lib/tides/tide_layer.dart` (`TideStationsLayer`, `List<TideStationStateDto> thinStations(List<TideStationStateDto>, Offset Function(double lat, double lon) toScreen, double minPx)`, `String formatHeight(double m, HeightUnit u)`)
- Test: `app/test/tide_layer_test.dart`, `app/test/tide_prefs_test.dart`

Marker drawing (spec): tide — a small vertical bar filled to `levelFraction` with an up or down mark (`rising`); current — an arrow along `directionDeg`, length growing with speed (log scale, capped), speed text at zoom ≥ 12, a dot when `slack` or no direction. Tap target `DhruvaSizes.tideMarker`. Night colours red on black.

- [ ] **Step 1: Write failing tests:** `thinStations` keeps the first of two stations closer than `minPx`, keeps both when farther; in both densities (also as Linux) the marker's tap box is ≥ 40 (Compact) and ≥ 48 (Comfortable); tapping a marker calls `onTap` with its id; the layer shows nothing below zoom 7; the Menu "Tides" switch (key `tidesLayerSwitch`) hides the layer and is saved; night mode: no painted colour or text colour in the layer is bright (all of r, g, b ≥ 180/255) or blue (b > r); prefs load defaults on a missing or garbage file.
- [ ] **Step 2: Run** `flutter test -j 1 test/tide_layer_test.dart test/tide_prefs_test.dart` → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS, plus `flutter analyze`, `dart format`.
- [ ] **Step 5: Commit** `Tides: stations on the chart, with a Tides switch`.

### Task 12: Station panel with the graph

**Files:**
- Create: `app/lib/tides/tide_panel.dart` (`TidePanel` widget, `TideGraphPainter`, `showTidePanel(...)`)
- Modify: `app/lib/map/chart_screen.dart` (Comfortable: modal bottom sheet, `DraggableScrollableSheet` able to reach full height but never covering the safety strips and SIMULATOR banner; Compact: a side panel of width `tidePanelWidth` beside the chart, closed by a close button)
- Test: `app/test/tide_panel_test.dart`

Panel contents (spec): name, kind, distance and bearing from the boat (when known); the day's curve with a now line, high/low marks (tides) or flood/ebb/slack marks (currents) with times and values; the day's event list at `tideEventText`; previous day, next day and Today buttons (each ≥ tap floor); units and time zone shown (device time default; station time and UTC choices change `TidePrefs.zone`; unknown station zone says "times are UTC"); source file name, data source and, for subordinate stations, the reference station; "Predictions, not for primary navigation". Day range: device zone → local midnight to midnight from Dart `DateTime`; station → `tideStationDay`; UTC → UTC midnights. Error from the engine → the panel shows the message (`No prediction: …` / `No prediction for 2150 in this data`), not an empty graph. Heights in the chosen unit; currents in kn with flood/ebb direction or "direction unknown".

- [ ] **Step 1: Write failing tests** (FakeEngineApi prediction for one tide and one current station, both densities, Day/Dusk/Night, also as Linux): events listed with times in the chosen zone (fixture with known offsets); next day asks the fake for the next range; the error text is shown; the disclaimer and source are shown; units switch to feet; tap targets meet the floors; Compact shows a side panel and the chart stays visible; Comfortable bottom sheet leaves the SIMULATOR banner visible when simulating; night: no bright or blue colour in texts and in the painter's paints (expose the painter's colours for the test).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS (+ analyze, format).
- [ ] **Step 5: Commit** `Tides: station panel with the tide and current graph`.

### Task 13: Settings → Tide data, and credits

**Files:**
- Create: `app/lib/tides/tide_settings_screen.dart`, `app/lib/tides/tide_credits_screen.dart`
- Modify: `app/lib/settings/settings_screen.dart` (a "Tide data" entry, key `tideDataTile`), `app/lib/settings/settings_platform.dart` (`Future<List<String>?> pickFiles()` — multiple files, real paths; throws `PickerUnavailable` like `pickDirectory`), `app/test/fakes/fake_settings_platform.dart`
- Test: `app/test/tide_settings_test.dart`

Screen: the source list (name, Built in / Your file, station count, or the error in error colour; "Loading" while loading), switches for built-in sets, add (picker; on `PickerUnavailable` a path text field as the chart folders screen does), remove (confirm dialog) and move up/down for user files, height units, time zone choice, a "No tide data: every set is off and no files are added" line when nothing is on, and a "Credits" link. Credits page: each set with its licence and attribution — XTide/NOAA ("Data from NOAA's National Ocean Service via XTide (David Flater). Public domain. Not official NOAA predictions." and the liability notice text from `data/xtide/COPYING`), TICON (DGFI-TUM, CC BY-SA 4.0) and the licence caveat in one plain line.

- [ ] **Step 1: Write failing tests** (both densities ×3 modes for layout; Linux too): lists sources from the fake incl. an error row with the file name; add calls `addTideFiles` with the picked paths; remove asks then calls `removeTideSource`; move calls `moveTideSource`; built-in switch calls `setBuiltinTidesEnabled`; empty state text; credits page shows "CC BY-SA 4.0" and "Not official NOAA predictions"; night: no bright or blue text colour; tap targets meet the floors.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `Tides: Tide data settings and credits`.

### Task 14: Docs and the whole-branch check

**Files:**
- Modify: `CLAUDE.md` (layout line for `crates/dhruva-tides`; the `DHRUVA_TEST_TIDES` rule beside the other real-data rules), `docs/superpowers/specs/2026-12-21-tides-and-currents-design.md` status line → "Approved 2026-12-21; built (see plan)".

- [ ] **Step 1:** Full gates: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`; with `DHRUVA_TEST_TIDES=/usr/share/opencpn/tcdata cargo test -p dhruva-tides -- --ignored`; in `app/`: `flutter analyze`, `dart format --set-exit-if-changed lib test`, `flutter test -j 1`. The Linux and APK builds are left to CI (memory on the shared machine).
- [ ] **Step 2:** Commit `Tides: CLAUDE.md and design status`.
