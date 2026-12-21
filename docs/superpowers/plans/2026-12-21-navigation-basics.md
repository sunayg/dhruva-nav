# Navigation basics (stage 3) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Man overboard, GPX import and export, and magnetic variation, as the
approved design says.

**Architecture:** All logic is in Rust. A small WMM model goes in
`dhruva-core`. MOB is a second watch beside the anchor watch, in
`dhruva-engine/src/mob.rs`, and the two share a `SignalWatch`. GPX is a new
pure crate, `dhruva-gpx`, with a streaming reader and writer on `quick-xml`.
The engine imports in chunks on its own connection. The Flutter app only
shows and asks. One Dart `AlarmHub` owns the Android service, the heartbeat
and the alarm sound for both watches.

**Tech Stack:** Rust 2024 (rusqlite, chrono, uuid, quick-xml 0.38),
flutter_rust_bridge 2.13.0, Flutter 3.50.3 (material_ui, flutter_map,
file_picker, flutter_foreground_task, flutter_local_notifications).

**Spec:** `docs/superpowers/specs/2026-12-21-navigation-basics-design.md`
(research: `2026-12-21-navigation-basics-research-notes.md`). Read the
design section named in each task before you start it. Section numbers below
(§1.4 etc.) are the design's.

## Global Constraints

These apply to every task. Copy them into every subagent brief.

- **Every build or test runs under the shared lock**, because another build
  session runs on this 14 GB machine:
  `flock /tmp/dhruva-build.lock nice -n 10 env CARGO_BUILD_JOBS=4 <command>`.
  This covers `cargo …`, `flutter test …`, `flutter build …` and
  `flutter_rust_bridge_codegen generate` (it runs cargo).
- Flutter tests run one file at a time: `flutter test -j 1`.
- Never run an Android/APK or Gradle build locally (CI builds the APK).
  Never use `sleep` to wait; run long jobs in the background.
- Write the failing test first, then the code.
- Rust: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings` and
  `cargo test --workspace` pass at the end of every task that touches Rust.
- Flutter, in `app/`: `flutter analyze`, `dart format --set-exit-if-changed lib test`
  and `flutter test -j 1` pass at the end of every task that touches Dart.
- A task that changes `app/rust/src/api.rs` runs
  `flutter_rust_bridge_codegen generate` in `app/` (version 2.13.0), then
  updates `EngineApi` (`app/lib/engine/engine_api.dart`), its real
  implementation and `FakeEngineApi` (`app/test/fakes/fake_engine_api.dart`)
  in the same task. Never edit `app/lib/src/rust/` by hand.
- Every source file starts with `// SPDX-License-Identifier: GPL-3.0-or-later`
  (`#` form in YAML/TOML/shell).
- Units in names: `_nm`, `_kn`, `_deg` (true), `_mag_deg` (magnetic), `var_deg`
  (east positive), `_m`. Nothing magnetic is stored. No alarm, route or
  arrival logic uses a magnetic value.
- No network access at runtime in engine or app code.
- Every widget, screen and control works in Compact and Comfortable. Sizes
  come from `DhruvaSizes.of(context)`. Widget tests run both densities and
  also as Linux (`debugDefaultTargetPlatformOverride = TargetPlatform.linux`).
  Tap targets ≥ 40 px (≥ 48 in Comfortable), instrument numbers ≥ 40 px.
- Night mode: no white anywhere; red on black.
- The MOB strip, alarm screens and the SIMULATOR banner never fold or hide.
- Anything near an alarm (MOB, anchor, the Android alarm service) gets tests
  for the failure paths, not only the happy path.
- Commit messages: short plain-English subject with a feature prefix
  ("MOB: …", "GPX: …", "Variation: …"), the why in the body, and the last
  line `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Plain, short English in UI text, docs and messages.

## Rulings made while planning

The design left these open, or the code forced them. Each is listed again in
the PR body.

1. **Bearing display mode** (True / Magnetic / Both) is an app display
   preference in `UiPrefs`. The **variation source** (Automatic / Manual
   value) is an engine setting (`variation` key), because `var_deg` is worked
   out in Rust.
2. **`var_deg` rides on the event, not on `PositionFix`**, because
   `PositionFix` is also `push_fix`'s input. `EngineEvent::Fix` becomes
   `Fix { fix, var: Option<Variation> }`. `FollowStatus` and MOB `Guidance`
   carry it too.
3. **Blackout is decided in Rust:** `Variation::to_magnetic(true_deg)` returns
   `None` in the blackout zone (unless the variation is manual), and the DTO's
   `*_mag_deg` is then null. Dart shows "—".
4. **MOB saves use a 250 ms busy timeout** set on the core connection just for
   that write (`Store::set_setting_quick`), then put back to 5 s. The busy
   timeout belongs to the connection, and `core` is held while it is changed,
   so no other write sees the short timeout.
5. **A second connection, `aux`** (its own `Mutex<Store>`, never taken while
   `core` is held), serves track reads, lists and deletes, the length
   backfill, GPX import and export. Lock order: never take `core` while
   holding `aux`'s guard and then wait for anything else. Take `core` only to
   read the recording id or send an event.
6. **Track length and point count** are kept up to date on every append (one
   `UPDATE … SET points = points + 1, length_nm = length_nm + ?`). Rows where
   the columns are NULL (data from before v3) are filled by a background
   thread on `aux`, started after the watches are restored. Until then
   `list_tracks` computes a NULL row's length on `aux` and stores it.
7. **Track point order across the two tables:** read all of a track's
   `track_points` rows (by `seq`), then its `track_points2` rows (by `seq`).
   After v4 every new point goes to `track_points2`, so old points always come
   first.
8. **Unfinished imports** are marked by a non-NULL `import_id` on `waypoints`,
   `routes` and `tracks`. Lists and the chart skip them. The last chunk sets
   `import_id = NULL` on those parent rows only (points stay tagged, harmless).
   After a restart a background thread deletes every parent row whose
   `import_id` is still set, points first, in chunks of 5,000.
9. **`activate_route` during an active MOB** is refused (`InvalidInput`
   "Clear the MOB first"). The route that was active at the press is kept
   suspended and offered back by `clear_mob`'s report;
   `Engine::resume_suspended_route()` brings it back.
10. **Route points do not store `sym` or `note`** (they stay plain copies, as
    today). `Waypoint`'s new fields are `None` on route points.
11. **A track point gets `segment: u32`.** The recorder always writes segment
    0.
12. **There is no Marks page today.** A simple one is added (list, delete,
    Import GPX, Export) so the design's "Marks page" exists.
13. **The MOB shortcut uses a global `HardwareKeyboard` handler**, not
    `Shortcuts`, so a focused text field or sheet cannot swallow it.
14. **A new error kind `BadFile(String)`** in `EngineError` and
    `BridgeErrorKind::BadFile` for whole-file GPX and `WMM.COF` errors. The
    message names the file.
15. **The MOB symbol is drawn with a `CustomPainter`** (no SVG package is
    added).
16. **Timing tests:** CI runs debug builds. The import-versus-tick test runs
    with 100,000 points by default; the full 2,000,000-point run is
    `#[ignore]`d and run with `--release`.
17. **GPX fixtures are written by hand** in the shape of OpenCPN, BaseCamp and
    OSM files. No third-party files are copied in.
18. **Dhruva's UUIDv5 namespace for GPX guids:**
    `3b8c9933-3a31-4954-9271-ab6232429486`.

## Review Focus

Inputs the design implies but no single test covered until this plan added
one. Each line names the task that owns its test.

1. **MOB pressed while a GPX import holds the write lock.** The alarm must
   start at once and the MOB save must still succeed. (Task 17.)
2. **A tablet whose clock reads 1970 or steps back during a MOB.** Elapsed time
   is never negative and variation uses the GPS date. (Tasks 2 and 7.)
3. **Variation at the geographic poles (lat ±90).** A finite value or a
   blackout, never NaN and never a panic. (Task 1.)
4. **GPX with a UTF-8 BOM, CRLF line ends, or in UTF-16.** The first two read;
   UTF-16 is a clear whole-file error, never a panic. (Task 15.)
5. **Non-ASCII names (é, ø, emoji) and a 5 KiB name.** They round trip, and the
   long name is cut to 4 KiB on a character boundary with a note. (Task 16.)

---

## Phase A: magnetic variation (design §3)

### Task 1: WMM model in `dhruva-core`

**Files:**
- Create: `crates/dhruva-core/src/wmm.rs`, `crates/dhruva-core/data/WMM.COF`,
  `crates/dhruva-core/data/README.md` (source, licence, sha256),
  `crates/dhruva-core/tests/wmm.rs`,
  `crates/dhruva-core/tests/data/WMM2025_TEST_VALUES.txt`
- Modify: `crates/dhruva-core/src/lib.rs`, `crates/dhruva-core/Cargo.toml`

**Interfaces:**
- Produces:
  ```rust
  pub struct WmmModel { /* epoch, name, coef_date, g/h/gdot/hdot */ }
  pub enum MagZone { Normal, Caution, Blackout }
  pub struct MagField { pub var_deg: f64, pub annual_change_deg: f64,
      pub h_nt: f64, pub zone: MagZone, pub uncertainty_deg: f64 }
  impl WmmModel {
      pub fn parse(text: &str) -> Result<WmmModel, WmmError>;
      pub fn bundled() -> &'static WmmModel;   // include_str!("../data/WMM.COF"), parsed once (OnceLock)
      pub fn epoch(&self) -> f64;              // 2025.0
      pub fn name(&self) -> &str;              // "WMM-2025"
      pub fn coef_date(&self) -> &str;         // "11/13/2024", header field 3
      pub fn valid_to_year(&self) -> f64;      // epoch + 5.0
      pub fn field(&self, lat_deg: f64, lon_deg: f64, height_km: f64, year: f64) -> MagField;
  }
  pub fn decimal_year(t: chrono::DateTime<chrono::Utc>) -> f64;
  #[derive(thiserror::Error)] pub enum WmmError { … }  // plain messages: "line 7: not a number", "degree 11, need 12", …
  ```
  Re-export `WmmModel, MagField, MagZone, WmmError, decimal_year` from
  `lib.rs`. Add `chrono` and `thiserror` (workspace) to `dhruva-core`.
  Dev-dependency: `world_magnetic_model = "1.2025"` (cross-check only).

- [ ] **Step 1: Add the data files.** Copy `WMM.COF` from
  `/tmp/claude-1000/s/281996713820/scratchpad/wmm-dl/unz/WMM2025COF/WMM.COF`
  and the test values from
  `/tmp/claude-1000/s/281996713820/scratchpad/wmm-dl/WMM2025_TEST_VALUES.txt`.
  If they are gone, download `https://www.ncei.noaa.gov/sites/default/files/2024-12/WMM2025COF.zip`
  and `https://www.ncei.noaa.gov/sites/default/files/2025-02/WMM2025_TEST_VALUES.txt`
  into a new empty folder. Check with `sha256sum`: `WMM.COF` must be
  `dfa8597825af4e0b87ff4198a5b4fb661b3c49f4cd090cd0164e0259b075582f`, 93
  lines, header `2025.0 WMM-2025 11/13/2024`. The README says: from NOAA
  NCEI, public domain ("The WMM source code is in the public domain and not
  licensed or under copyright"), the URL and the sha256.

- [ ] **Step 2: Write the failing tests** in `crates/dhruva-core/tests/wmm.rs`:
  - `noaa_test_values`: parse every non-`#` row of the test-values file
    (fields: year, height km, lat, lon, …, H col 8, D col 11, Ddot col 19).
    For each of the 12 rows, `field(lat, lon, h, year)`: `|var_deg − D| ≤ 0.01`,
    `|h_nt − H| ≤ 1.0`, `|annual_change_deg − Ddot| ≤ 0.01`.
  - `cross_check_against_world_magnetic_model`: a 10° grid from −80 to 80 lat,
    −180 to 170 lon, at 2026.5, sea level: `|ours − theirs| < 0.05°`.
  - `bundled_model_header`: name "WMM-2025", epoch 2025.0, coef_date
    "11/13/2024", valid_to_year 2030.0.
  - `blackout_near_north_magnetic_pole`: lat 86.5, lon 150, 2026.0 → `Blackout`.
    A point with 2000 ≤ H < 6000 (find one near the pole, e.g. lat 80, lon −120,
    and assert from its H) → `Caution`. Lat 50, lon 0 → `Normal`.
  - `uncertainty_formula`: `uncertainty_deg == sqrt(0.26² + (5417/H)²)` for
    lat 50 lon 0.
  - `poles_are_finite` (Review Focus 3): lat 90 and −90, lon 0, 2026.0 →
    `var_deg.is_finite()` or zone `Blackout`; no panic.
  - `bad_files`: truncated (first 40 lines), a row with `NaN`, degree 11 (rows
    for n=12 removed), empty text, header only → each `Err` with a
    non-empty message.
  - `decimal_year_values`: 2025-01-01T00:00Z → 2025.0; 2025-07-02T12:00Z →
    2025.5 ± 0.001; 2024-12-31T00:00Z (leap year) → 2024 + 365/366.

- [ ] **Step 3: Run to verify they fail.**
  `cd crates/dhruva-core && flock /tmp/dhruva-build.lock nice -n 10 env CARGO_BUILD_JOBS=4 cargo test -p dhruva-core --test wmm`
  Expected: compile errors (no `WmmModel`).

- [ ] **Step 4: Implement `wmm.rs`.** Follow NOAA's `MAG_Geomag` steps,
  f64 throughout: geodetic → geocentric spherical (WGS84 a = 6378.137 km,
  f = 1/298.257223563), reference radius 6371.2 km; Schmidt semi-normalised
  associated Legendre functions by recursion; time-adjusted coefficients
  `g + gdot·(year − epoch)` (also past expiry: never refuse); field in
  spherical then rotated to geodetic X, Y, Z; `var_deg = atan2(Y, X)`,
  `H = hypot(X, Y)`. Annual change from the secular-variation coefficients
  (NOAA's `MAG_SecVarSummation`), not by differencing. At |lat| = 90 use
  NOAA's pole special case (`MAG_SummationSpecial`) so nothing divides by
  cos(lat) = 0. Zones: `Blackout` H < 2000, `Caution` 2000 ≤ H < 6000.
  Parse: header (epoch, name, date), then `n m g h gdot hdot` rows until a
  line starting with `9999`; need every (n, m) for n 1..=12, finite values.

- [ ] **Step 5: Run the tests** (same command). Expected: PASS. Then
  `cargo clippy -p dhruva-core -- -D warnings` and `cargo fmt --check` under
  the lock.

- [ ] **Step 6: Commit** `Variation: World Magnetic Model 2025 in dhruva-core`.

### Task 2: Variation in the engine

**Files:**
- Create: `crates/dhruva-engine/src/variation.rs`,
  `crates/dhruva-engine/tests/common/mod.rs` (FakeClock, `config`, `open`,
  `fix_at`, `drain`: same as the helpers at the top of `tests/engine.rs`;
  leave `engine.rs`'s own copies alone), `crates/dhruva-engine/tests/variation.rs`
- Modify: `crates/dhruva-engine/src/{engine.rs,follow.rs,error.rs,lib.rs}`,
  `crates/dhruva-engine/tests/engine.rs` (the 5 `EngineEvent::Fix(..)` matches)

**Interfaces:**
- Consumes: Task 1 `WmmModel`, `MagField`, `MagZone`, `decimal_year`.
- Produces:
  ```rust
  // variation.rs
  pub enum VariationSource { Auto, Manual { var_deg: f64 } }   // serde, settings key "variation"
  pub enum ModelSource { Bundled, File }
  pub struct ModelInfo { pub name: String, pub epoch: f64, pub coef_date: String,
      pub valid_to_year: f64, pub source: ModelSource, pub file_error: Option<String> }
  pub struct Variation { pub var_deg: f64, pub annual_change_deg: f64,
      pub zone: MagZone, pub uncertainty_deg: f64, pub manual: bool,
      pub expired: bool, pub date_suspect: bool, pub model_name: String }
  impl Variation {
      /// (true + var) wrapped to [0, 360); None in Blackout unless manual.
      pub fn to_magnetic(&self, true_deg: f64) -> Option<f64>;
  }
  // engine.rs
  pub enum EngineEvent { Fix { fix: PositionFix, var: Option<Variation> }, … }
  impl Engine {
      pub fn variation_at(&self, at: LatLon) -> Variation;
      pub fn magnetic_model(&self) -> ModelInfo;
      pub fn load_magnetic_model(&self, src: &Path) -> Result<ModelInfo>;  // BadFile on a bad file
      pub fn remove_magnetic_model(&self) -> Result<ModelInfo>;
      pub fn variation_source(&self) -> VariationSource;
      pub fn set_variation_source(&self, s: VariationSource) -> Result<()>; // InvalidInput unless finite and |var| ≤ 180
  }
  // follow.rs: FollowStatus gains `pub var: Option<Variation>` (set by the engine, not the follower).
  // error.rs: EngineError::BadFile(String)  (Ruling 14)
  ```
  The model lives in `Inner` as `model: RwLock<Arc<WmmModel>>` plus its
  `ModelInfo` (no `core` needed to read it). The user's file is
  `data_dir/WMM.COF`.

- [ ] **Step 1: Write the failing tests** in `tests/variation.rs`:
  - `variation_at_matches_the_model`: at lat 50 lon 0 with the clock at
    2026-07-01 → equals `WmmModel::bundled().field(..).var_deg` (1e-9),
    `manual == false`, `expired == false`, `model_name == "WMM-2025"`.
  - `expired_after_2029`: clock 2030-01-01 → `expired`, still finite.
  - `bad_clock_uses_gps_date` (Review Focus 2): clock 1970-01-01, push a
    device fix with `time` 2026-07-01 → `date_suspect == false` and the value
    equals the 2026.5 value. With no fix and clock 1970 → `date_suspect`.
    Clock 2026-07-01 and fix time 2026-07-20 (< 30 days apart) → system date
    used.
  - `manual_source`: set `Manual { var_deg: -3.5 }` → `var_deg == -3.5`,
    `manual`, `to_magnetic` works in the blackout zone too; survives reopen;
    `Manual { var_deg: NaN }` and `200.0` → `InvalidInput`.
  - `to_magnetic_wraps`: var +5, true 358 → 3.0; var −5, true 2 → 357.0;
    blackout and not manual → None.
  - `fix_event_carries_var_at_boat`: push a fix → the `Fix` event's
    `var.unwrap().var_deg` equals `variation_at(fix.pos).var_deg`.
  - `follow_status_carries_var`: activate a route, push a fix → status `var`
    is Some.
  - `drop_in_model`: write a copy of the bundled file → `load_magnetic_model`
    → `source == File`; reopen → still File. Same epoch wins (equal epoch is
    used). An older epoch (header edited to `2020.0`) → `BadFile` naming the
    file, bundled stays. A truncated file → `BadFile`. A file that went bad on
    disk between runs → on open the bundled model is used and
    `file_error` names it. `remove_magnetic_model` → Bundled, file gone.

- [ ] **Step 2: Run to verify they fail.**
  `flock /tmp/dhruva-build.lock nice -n 10 env CARGO_BUILD_JOBS=4 cargo test -p dhruva-engine --test variation`
  Expected: compile errors.

- [ ] **Step 3: Implement.** Date rule (§3.5 "Date"): `Core` gains
  `last_device_fix: Option<(PositionFix, DateTime<Utc>)>` (fix and receive
  time), set in `handle_fix` for every device fix. Use the GPS date of that
  fix when it differs from the clock by more than 30 days; with no fix and a
  clock before the model's epoch, `date_suspect = true`. Read the date and
  the source under `core` briefly, then compute outside it. Fix the five
  `EngineEvent::Fix(f)` matches in `tests/engine.rs` and the one in
  `app/rust/src/api.rs` (`EngineEvent::Fix { fix, .. }`) so everything
  compiles (the DTO change is Task 3).

- [ ] **Step 4: Run** the new tests, then the whole workspace:
  `flock /tmp/dhruva-build.lock nice -n 10 env CARGO_BUILD_JOBS=4 cargo test --workspace`,
  clippy and fmt. Expected: PASS.

- [ ] **Step 5: Commit** `Variation: engine model, date rule, manual value and drop-in WMM.COF`.

### Task 3: Variation through the bridge, settings and colours

**Files:**
- Modify: `app/rust/src/api.rs`, `app/lib/engine/engine_api.dart`,
  `app/test/fakes/fake_engine_api.dart`, `app/lib/settings/ui_prefs.dart`,
  `app/lib/settings/settings_screen.dart`, `app/lib/theme.dart`
- Create: `app/lib/settings/magnetic_section.dart`,
  `app/test/magnetic_settings_test.dart`
- Generated: `app/lib/src/rust/*` (codegen)

**Interfaces:**
- Consumes: Task 2 engine API.
- Produces (Rust DTOs, Dart names follow codegen's camelCase):
  ```rust
  pub enum MagZoneDto { Normal, Caution, Blackout }
  pub struct VariationDto { pub var_deg: f64, pub annual_change_deg: f64, pub zone: MagZoneDto,
      pub uncertainty_deg: f64, pub manual: bool, pub expired: bool, pub date_suspect: bool,
      pub model_name: String }
  pub struct ModelInfoDto { pub name: String, pub epoch: f64, pub coef_date: String,
      pub valid_to_year: f64, pub from_file: bool, pub file_error: Option<String> }
  // EngineEventDto gains `pub var: Option<VariationDto>` (set for Fix).
  // FollowStatusDto gains `pub btw_mag_deg: Option<f64>` and `pub var: Option<VariationDto>`.
  // PositionFixDto is unchanged.
  // EngineEventDto also gains `pub cog_mag_deg: Option<f64>` (Fix only).
  // BridgeErrorKind gains BadFile.
  impl DhruvaEngine {
      pub fn variation_at(&self, lat: f64, lon: f64) -> VariationDto;
      pub fn magnetic_model(&self) -> ModelInfoDto;
      pub fn load_magnetic_model(&self, path: String) -> Result<ModelInfoDto, BridgeError>;
      pub fn remove_magnetic_model(&self) -> Result<ModelInfoDto, BridgeError>;
      /// None: automatic (WMM).
      pub fn manual_variation(&self) -> Option<f64>;
      pub fn set_manual_variation(&self, var_deg: Option<f64>) -> Result<(), BridgeError>;
  }
  ```
  Dart: `enum BearingMode { trueOnly, magnetic, both }` in `ui_prefs.dart`,
  saved like the Size choice, default `trueOnly` (decision 3).
  `DhruvaColors.warning` (new field): Day/Dusk an amber that reads on the
  panel, Night a brighter red (red tones only).
  Helpers in `app/lib/widgets/bearing_text.dart` (create):
  `String bearingLabel(double trueDeg, double? magDeg, BearingMode m)` →
  `"247°T"`, `"251°M"`, `"247°T / 251°M"`; magnetic with `magDeg == null` →
  `"—°M"`. `String formatVariation(double varDeg)` → `"1°12′ W"` / `"0°30′ E"`.
  `String? magneticNote(VariationDto v)` → the §3.5 texts: expired
  "Magnetic model out of date (WMM-2025, valid to 31 Dec 2029). Add a newer
  WMM.COF in Settings.", blackout "Compass unreliable near the magnetic
  pole", date "Device date looks wrong — magnetic values may be off",
  manual "Manual variation", caution "⚠ Compass may be unreliable here";
  null when none applies.

- [ ] **Step 1: Write the failing tests** (`app/test/magnetic_settings_test.dart`
  and a Rust unit test in `api.rs` for the DTO conversion):
  - Rust `follow_dto_has_magnetic_btw`: a `FollowStatus` with `var` +5 and
    btw 358 → `btw_mag_deg == Some(3.0)`; with a blackout `var` → None.
  - Dart `bearingLabel` table: the three modes, wrap, null magnetic.
  - Dart `formatVariation`: −1.2 → "1°12′ W"; 0.5 → "0°30′ E".
  - Settings widget test, both densities and as Linux: the Display section
    shows "Bearings" with True / Magnetic / Both (True selected by default),
    "Variation: Automatic (WMM)" / "Manual", the model line
    "WMM-2025, valid to 31 Dec 2029", and the fake's `file_error` text when
    set. Choosing Manual and typing "3.5 W" calls
    `setManualVariation(-3.5)`. "Load file" with a fake picker result calls
    `loadMagneticModel(path)`; a BadFile error shows its message.
  - Night: no `Colors.white` in the section's widgets (pattern of the
    existing night tests in `settings_test.dart`).

- [ ] **Step 2: Run to verify they fail**
  (`cd app && flock /tmp/dhruva-build.lock nice -n 10 env CARGO_BUILD_JOBS=4 flutter test -j 1 test/magnetic_settings_test.dart`
  and `cargo test -p rust_lib_dhruva` or the app crate's package name from
  `app/rust/Cargo.toml`). Expected: FAIL.

- [ ] **Step 3: Implement** the DTOs, codegen
  (`cd app && flock /tmp/dhruva-build.lock nice -n 10 env CARGO_BUILD_JOBS=4 flutter_rust_bridge_codegen generate`),
  `EngineApi` methods, the fake (stores values, records calls), the settings
  section, `warning` colour, and `BearingMode` in `UiPrefs`. Fix every Dart
  constructor of `FollowStatusDto` and `EngineEventDto` the new fields break
  (tests and fakes).

- [ ] **Step 4: Run** analyze, format and the full `flutter test -j 1`, plus
  the Rust workspace tests. Expected: PASS.

- [ ] **Step 5: Commit** `Variation: bridge, Bearings setting, model file and warning colour`.

### Task 4: Magnetic values on screen

**Files:**
- Modify: `app/lib/widgets/instrument_strip.dart`, `app/lib/map/chart_screen.dart`
  (pointer readout, mark sheet, position panel), `app/lib/routes/route_edit_mode.dart`,
  `app/lib/routes/routes_screen.dart`
- Create: `app/lib/widgets/position_panel.dart`
- Test: `app/test/instrument_strip_test.dart`, `app/test/routes_test.dart`,
  `app/test/chart_screen_test.dart`

**Interfaces:**
- Consumes: Task 3 helpers, `BearingMode`, `variationAt`, event `var` /
  `cogMagDeg`, `FollowStatusDto.btwMagDeg`.
- Produces: `PositionPanel({required PositionFixDto fix, required VariationDto var})`.

- [ ] **Step 1: Write the failing tests:**
  - Strip, Comfortable, Both: COG cell shows two lines "247°T" and "251°M";
    Compact, Both: the number is "247" with label "COG °T · 251°M"; the
    numeral's font size ≥ 40 in both. True: label "COG °T". Magnetic with a
    blackout var: "—" and the note "Compass unreliable near the magnetic pole".
    Same for BTW.
  - Expired var → the out-of-date note shows under the strip in `warning`
    colour; Night → no white.
  - Tapping the position cell opens `PositionPanel` with "Var 1°12′ W" and
    "WMM-2025".
  - Desktop pointer readout (Linux, mouse hover over the chart): range and
    bearing from the boat plus "Var …".
  - Mark sheet shows "Var …" at the mark.
  - Route editor leg bearing uses the variation at the leg's start point
    (fake `variationAt` returns different values per point; assert the right
    one is used).
  - Each in Compact and Comfortable, also as Linux.

- [ ] **Step 2: Run to verify they fail** (`flutter test -j 1 <file>` under the lock).

- [ ] **Step 3: Implement.** Labels always carry °T or °M whatever the
  setting (§3.6). Long-press on the chart stays "drop a mark".

- [ ] **Step 4: Run** analyze, format, `flutter test -j 1`. Expected: PASS.

- [ ] **Step 5: Commit** `Variation: °T/°M labels, position panel, pointer and route legs`.

---

## Phase B: man overboard (design §1)

### Task 5: `SignalWatch` shared by the anchor watch

**Files:**
- Create: `crates/dhruva-engine/src/signal.rs`
- Modify: `crates/dhruva-engine/src/anchor.rs`, `crates/dhruva-engine/src/lib.rs`

**Interfaces:**
- Produces:
  ```rust
  pub(crate) const SIGNAL_TIMEOUT: Duration = Duration::seconds(30);
  pub(crate) enum Signal { Ok, GpsLost { since: DateTime<Utc> }, PoorAccuracy { accuracy_m: f64 } }
  pub(crate) struct SignalWatch { /* started_at, clock, last_fix, last_good, last_poor_accuracy_m */ }
  impl SignalWatch {
      pub fn start(now: DateTime<Utc>) -> Self;
      /// Moves the clock; on a backward step returns Some(step) after shifting its own times.
      pub fn advance(&mut self, now: DateTime<Utc>) -> Option<Duration>;
      pub fn on_fix(&mut self, good: bool, accuracy_m: Option<f64>, now: DateTime<Utc>);
      pub fn evaluate(&self) -> Signal;        // GpsLost first, then PoorAccuracy, as anchor.rs does now
      pub fn last_good(&self) -> Option<DateTime<Utc>>;
  }
  ```
  `AnchorWatch` keeps its own drag run, latch and held alarm, and uses the
  returned step to shift `run` and `held`'s `since`.

- [ ] **Step 1: Write the failing unit tests** in `signal.rs`: GpsLost at
  exactly 30 s from start with no fix; PoorAccuracy after 30 s of poor fixes
  with the last poor accuracy; a good fix clears both; a NaN accuracy is
  `f64::MAX`; a backward clock step keeps elapsed times (GpsLost still at 30 s
  of elapsed time); a forward step can raise GpsLost.

- [ ] **Step 2: Run to verify they fail**
  (`cargo test -p dhruva-engine signal` under the lock).

- [ ] **Step 3: Implement** and move the anchor's timer fields onto it.
  **Do not change any test in `anchor.rs` or `tests/engine.rs`.**

- [ ] **Step 4: Run** `cargo test -p dhruva-engine` (all anchor tests must
  pass unchanged; `git diff --stat` shows no test lines changed in
  `anchor.rs`), clippy, fmt.

- [ ] **Step 5: Commit** `Anchor watch: move the GPS timers into a shared SignalWatch`.

### Task 6: Schema v3 and keeping `core` short

**Files:**
- Modify: `crates/dhruva-engine/src/{store.rs,model.rs,engine.rs}`,
  `app/rust/src/api.rs` (WaypointDto ripple only), every `Waypoint { … }`
  literal (14 today: `grep -rn 'Waypoint {' crates app/rust`)
- Test: `crates/dhruva-engine/src/store.rs` (unit), `crates/dhruva-engine/tests/engine.rs`
  (new tests only)

**Interfaces:**
- Produces:
  ```rust
  pub struct Waypoint { pub id: Uuid, pub name: String, pub pos: LatLon,
      pub sym: Option<String>, pub note: Option<String>, pub created: Option<DateTime<Utc>> }
  // TrackSummary gains `pub points: usize`.
  impl Store {
      pub fn set_setting_quick(&self, key: &str, value: &str) -> Result<()>;  // Ruling 4: 250 ms busy timeout
      pub fn clear_mob(&mut self, marks: &[Waypoint], key: &str) -> Result<()>; // upsert all + delete setting, one IMMEDIATE tx
      pub fn backfill_track_lengths(&self, max_tracks: usize) -> Result<usize>;  // fills NULL length_nm/points; returns how many
  }
  const MOB_BUSY_TIMEOUT: Duration = 250 ms;
  ```
  Migration v3 (`ALTER TABLE` only, no rebuilds): `waypoints` add `sym TEXT`,
  `note TEXT`, `created TEXT`; `tracks` add `length_nm REAL`, `points INTEGER`
  (NULL for old rows; `start_track` inserts 0 and 0.0). `append_track_point`
  updates the two columns in the same statement batch (Ruling 6; distance from
  the track's previous point, read by an indexed query on `(track_id, seq)`).
  `list_tracks` reads the columns; a NULL row is computed and stored.
  Engine: `Inner` gains `aux: Mutex<Store>` opened on the same file after
  `core`'s store (Ruling 5). `get_track`, `list_tracks` run on `aux` only.
  `delete_track` reads the recording id under `core` (short), clears the
  recording there if it matches, then deletes on `aux`. A background thread
  (`dhruva-backfill`), started after the tick thread, calls
  `backfill_track_lengths(50)` on `aux` until it returns 0.

- [ ] **Step 1: Write the failing tests:**
  - store unit `migration_from_v2_adds_columns_and_keeps_data`: build a v2
    file by hand (as `migration_from_v1_keeps_data` does), open → version 3,
    old waypoint reads with `sym None`, old track lists with the right length
    (computed lazily) and points count.
  - `waypoint_sym_note_created_round_trip`.
  - `append_keeps_length_and_count`: 3 points 1 nm apart → `length_nm ≈ 2.0`,
    `points == 3` without a full walk (assert the columns directly with SQL).
  - `clear_mob_is_atomic`: start a write lock from a second connection so the
    transaction fails → no waypoint written and the setting is still there;
    without the lock → both waypoints present, setting gone; calling it twice
    → still 2 waypoints (upsert by id).
  - `set_setting_quick_gives_up_fast`: a second connection holds
    `BEGIN IMMEDIATE`; `set_setting_quick` returns `Err` in under 1 s
    (`Instant`), and a normal `set_setting` afterwards (lock released) works.
  - engine `track_reads_run_beside_fixes`: record a track, then call
    `list_tracks` and `get_track` from another thread while `push_fix` runs in
    a loop; both finish (a smoke test for the `aux` connection: no deadlock).
    The timing bound itself is tested in Task 17.

- [ ] **Step 2: Run to verify they fail** (`cargo test -p dhruva-engine` under the lock).

- [ ] **Step 3: Implement**, including every `Waypoint` literal (new fields
  `None`) and `WaypointDto` (add `sym`, `note`, `created_ms` as optional
  fields in `api.rs`; codegen; fix the Dart constructors and the fake).

- [ ] **Step 4: Run** the Rust workspace and `flutter test -j 1`. Expected: PASS.

- [ ] **Step 5: Commit** `Store: schema v3 (mark symbol and note, kept track length) and a second connection`.

### Task 7: `mob.rs`, the MOB state machine

**Files:**
- Create: `crates/dhruva-engine/src/mob.rs` (pure: no store, no engine)
- Modify: `crates/dhruva-engine/src/lib.rs`

**Interfaces:**
- Consumes: Task 5 `SignalWatch`, `PositionFix`, `FixSource`.
- Produces:
  ```rust
  pub const MOB_FIX_MAX_AGE: Duration = 30 s;
  pub const MOB_FILL_WINDOW: Duration = 10 min;
  pub const MOB_HISTORY_MAX: usize = 10;
  pub enum MarkOrigin { Pressed }
  pub struct LastKnown { pub pos: LatLon, pub received_at: DateTime<Utc> }
  pub struct MobMark { pub id: Uuid, pub number: u32, pub origin: MarkOrigin,
      pub pressed_at: DateTime<Utc>, pub pos: Option<LatLon>,
      pub fix_time: Option<DateTime<Utc>>, pub fix_age_s: Option<f64>, pub accuracy_m: Option<f64>,
      pub filled_at: Option<DateTime<Utc>>, pub source: Option<FixSource>,
      pub last_known: Option<LastKnown>, pub history: Vec<LatLon> }
  pub enum MobCause { Press, GpsLost { since: DateTime<Utc> }, PoorAccuracy { accuracy_m: f64 }, StateLost }
  pub struct CauseState { pub cause: MobCause, pub acknowledged: bool }
  pub struct Guidance { pub distance_nm: f64, pub bearing_deg: f64,
      pub var: Option<Variation>, pub bearing_mag_deg: Option<f64>,   // filled by the engine
      pub boat: LatLon, pub cog_deg: Option<f64>, pub sog_kn: Option<f64>,
      pub fix_received_at: DateTime<Utc>, pub source: FixSource }
  pub struct MobActive { pub marks: Vec<MobMark>, pub target: Option<Uuid>,
      pub guidance: Option<Guidance>, pub causes: Vec<CauseState>, pub sounding: bool,
      pub elapsed_s: i64, pub save_error: Option<String>, pub restored: bool,
      pub simulator_note: bool, pub suspended_route: Option<String> }   // last three filled by the engine
  pub enum MobState { Inactive, Active(MobActive) }
  pub struct PressContext { pub device: Option<(PositionFix, DateTime<Utc>)>,  // newest device fix + receive time
      pub sim: Option<PositionFix>,          // only while the simulator runs and no device fix since it started
      pub last_known: Option<LastKnown> }
  #[derive(Serialize, Deserialize)] pub struct SavedMob { pub version: u32, pub marks: Vec<MobMark>,
      pub target: Option<Uuid>, pub silenced: bool }
  pub struct MobWatch { … }
  impl MobWatch {
      pub fn new() -> Self;                                    // Inactive
      pub fn is_active(&self) -> bool;
      pub fn press(&mut self, now: DateTime<Utc>, ctx: PressContext) -> Uuid;   // never fails
      pub fn on_fix(&mut self, fix: &PositionFix, now: DateTime<Utc>);
      pub fn on_tick(&mut self, now: DateTime<Utc>);
      pub fn silence(&mut self);                               // acknowledges every raised cause
      pub fn set_target(&mut self, id: Uuid) -> Result<(), EngineError>;          // NotFound
      pub fn move_mark(&mut self, id: Uuid, to: LatLon, now: DateTime<Utc>) -> Result<(), EngineError>; // NotFound / InvalidInput if not finite
      pub fn state(&self) -> MobState;
      pub fn saved(&self) -> SavedMob;
      pub fn restore(s: SavedMob, now: DateTime<Utc>) -> Self; // Press raised, acknowledged = s.silenced; timers from now
      pub fn state_lost(now: DateTime<Utc>) -> Self;           // Active, no marks, StateLost raised
  }
  ```
  Rules (copy from §1.4): a fix is *usable* for a mark when its position is
  finite and accuracy is None or ≤ 100 m (`MAX_NAV_ACCURACY_M`). Mark source:
  a usable device fix received ≤ 30 s ago → use it; else `ctx.sim` if usable
  → use it, `source Simulator`; else pending with `last_known`. A pending mark
  fills from the next usable fix received within 10 min of its `pressed_at`
  (`filled_at` = then); after 10 min it stays pending. Signal: one
  `SignalWatch` started at the first press (and at `restore`), good = usable.
  Causes: `Press` added unacknowledged on each press (re-raise on a second
  press); `GpsLost`/`PoorAccuracy` raised from `SignalWatch::evaluate`,
  removed when it says `Ok`; a cause raised again after removal is
  unacknowledged. `sounding` = any cause not acknowledged. Guidance from the
  latest usable MOB-path fix to the target (newest mark unless `set_target`),
  only when the target has a position. `elapsed_s` = `now − target.pressed_at`
  in whole seconds, never below 0 (Review Focus 2). A backward clock step
  shifts every stored receive time (marks' `pressed_at`, `filled_at`,
  `last_known.received_at`, the guidance fix time) by the step, as the anchor
  does.

- [ ] **Step 1: Write the failing unit tests** in `mob.rs` (failure paths
  first, names as listed):
  `press_with_no_fix_is_pending_then_filled_by_next_good_fix`,
  `poor_first_fix_does_not_fill`, `good_fix_after_10_minutes_does_not_fill`,
  `stale_device_fix_is_pending_with_last_known_kept_apart` (fix 31 s old),
  `device_fix_beats_simulator`, `simulator_used_only_when_no_device_fix`
  (source Simulator), `gps_lost_after_30s_sounds_again_after_silence`,
  `poor_accuracy_after_silence_sounds_again`,
  `good_fix_clears_gps_lost_without_hold`,
  `second_press_sounds_again_and_targets_newest`,
  `silence_is_not_clear` (marks and guidance stay),
  `set_target_switches_guidance`, `set_target_unknown_is_not_found`,
  `move_mark_keeps_history_max_10`, `move_mark_rejects_nan`,
  `clock_step_back_keeps_elapsed_and_alarms`,
  `clock_step_forward_raises_gps_lost_not_silence`,
  `elapsed_never_negative` (clock set before `pressed_at`),
  `restore_silenced_is_quiet_restore_unsilenced_sounds`,
  `state_lost_sounds_and_has_no_marks`,
  `saved_round_trips_through_json`.

- [ ] **Step 2: Run to verify they fail** (`cargo test -p dhruva-engine mob` under the lock).

- [ ] **Step 3: Implement** `mob.rs`.

- [ ] **Step 4: Run** the tests, clippy, fmt. Expected: PASS.

- [ ] **Step 5: Commit** `MOB: the watch state machine`.

### Task 8: MOB in the engine: fixes, events, track, route, ticks

**Files:**
- Modify: `crates/dhruva-engine/src/engine.rs`, `crates/dhruva-engine/src/lib.rs`
- Create: `crates/dhruva-engine/tests/mob.rs` (uses `tests/common`)

**Interfaces:**
- Consumes: Task 7 `MobWatch`, Task 2 `variation_at` logic.
- Produces:
  ```rust
  pub enum EngineEvent { …, Mob(MobState) }
  impl Engine {
      pub fn mark_mob(&self) -> MobState;          // never returns an error
      pub fn silence_mob(&self);
      pub fn set_mob_target(&self, id: Uuid) -> Result<()>;
      pub fn move_mob_mark(&self, id: Uuid, to: LatLon) -> Result<()>;
      pub fn mob_state(&self) -> MobState;
      #[doc(hidden)] pub fn inject_tick_panic(&self, stage: TickStage);  // test hook, one shot
  }
  #[doc(hidden)] pub enum TickStage { Anchor, Mob }
  ```
  `Core` gains: `mob: MobWatch`, `mob_sent: MobState`,
  `mob_sim_latched_out: bool`, `device_since_sim_start: bool`,
  `suspended: Option<RouteFollower>`.
  - `mark_mob`: builds `PressContext` from `last_device_fix`, the simulator
    (`sim` fix only if `!device_since_sim_start`) and `last_fix`; sets
    `mob_sim_latched_out = device_since_sim_start || sim is off`; on the first
    press moves `follower` into `suspended` and emits `Follow(None)`; starts a
    track named `MOB YYYY-MM-DD HH:MMZ` if none records (a failure is logged,
    never refuses); emits `Mob` **before** any store write (Task 9 adds the
    save).
  - `handle_fix`: device fix → `device_since_sim_start = true`; if MOB active
    → `mob_sim_latched_out = true` and `mob.on_fix`; a simulator fix reaches
    MOB only while `!mob_sim_latched_out`. Not gated on Boat GPS. While MOB is
    active, `record_track_point` runs from the MOB path only (usable fixes),
    not the display path, and the follower gets no fixes. `arm_anchor` and
    `set_simulator` must not touch `mob_sim_latched_out`.
  - `simulator_note` = simulator running and a device fix received in the
    last 30 s.
  - `activate_route` while MOB active → `InvalidInput("Clear the MOB first")`
    (Ruling 9).
  - Tick: split `Inner::tick` into stages: simulator fix, anchor
    (`on_tick` + send), MOB (`on_tick` + send each tick while active, so
    elapsed time moves once a second). Each stage in its own
    `catch_unwind(AssertUnwindSafe(..))`, logging which stage panicked.
  - When building the state for an event or `mob_state`, fill
    `guidance.var`/`bearing_mag_deg` with the variation at the boat.

- [ ] **Step 1: Write the failing tests** in `tests/mob.rs`:
  `press_never_refused_with_no_fix_no_boat_gps`,
  `non_boat_gps_device_fixes_reach_mob_and_no_gps_lost`,
  `arming_anchor_or_starting_sim_during_mob_keeps_sim_out`
  (sim running, device fix arrives, press, then `arm_anchor` and
  `set_simulator(None)`→`Some` → sim fixes never change guidance; no GpsLost
  while device fixes arrive),
  `press_while_sim_runs_and_device_fixes_arrive_uses_device` (+ `simulator_note`),
  `press_on_land_uses_simulator` (no device fix ever → mark source Simulator),
  `guidance_uses_one_source` (boat pos, cog, sog all from the same fix),
  `mob_event_sent_once_per_tick_while_active`,
  `press_starts_track_when_none_records` (name starts "MOB "),
  `press_keeps_running_track`,
  `mob_track_records_mob_path_fixes_only` (sim fixes after the latch are not
  recorded),
  `press_suspends_active_route` (`follow_status` None, `active_route_id`
  None, no Follow events from fixes) and `activate_route_refused_during_mob`,
  `anchor_and_mob_run_together` (both alarms raised by GPS loss),
  `panic_in_mob_tick_does_not_skip_anchor_tick` and the reverse
  (`inject_tick_panic`, then 31 s of ticks with no fix → anchor still goes
  GpsLost / MOB still raises GpsLost).

- [ ] **Step 2: Run to verify they fail**
  (`cargo test -p dhruva-engine --test mob` under the lock).

- [ ] **Step 3: Implement.**

- [ ] **Step 4: Run** the workspace tests, clippy, fmt. Expected: PASS, and
  `tests/engine.rs` unchanged except Task 2's match fixes.

- [ ] **Step 5: Commit** `MOB: engine wiring, MOB fix path, track and route suspend`.

### Task 9: MOB saving, restore and clear

**Files:**
- Modify: `crates/dhruva-engine/src/engine.rs`
- Test: `crates/dhruva-engine/tests/mob.rs`

**Interfaces:**
- Consumes: Task 6 `set_setting_quick`, `Store::clear_mob`; Task 7 `SavedMob`,
  `restore`, `state_lost`; Task 8.
- Produces:
  ```rust
  const KEY_MOB: &str = "mob";
  const KEY_MOB_UNREADABLE: &str = "mob_unreadable";
  const MOB_SAVE_RETRY: Duration = 10 s;
  pub struct MobClearReport { pub saved: Vec<Uuid>, pub skipped: Vec<u32>,  // mark numbers with no position at all
      pub resume_route: Option<(Uuid, String)> }
  impl Engine {
      pub fn clear_mob(&self) -> Result<MobClearReport>;
      pub fn mob_restore_error(&self) -> Option<String>;
      pub fn resume_suspended_route(&self) -> Result<()>;   // NotFound if none
      pub fn discard_suspended_route(&self);
  }
  ```
  - Save (`SavedMob` JSON under `mob`) after every change: press, silence,
    target, move, fill. Order in `mark_mob`: change state → emit `Mob` →
    `set_setting_quick`. On failure set `save_error` (shown text is the app's)
    and emit again; the tick retries only when `now ≥ next_retry` (10 s), so a
    stuck database never slows every tick.
  - Restore in `open`, after the anchor: readable → `MobWatch::restore`,
    `restored = true`. Unreadable → copy the raw JSON to `mob_unreadable`
    first (normal `set_setting`; a failed copy is added to
    `mob_restore_error`), then `state_lost`; `mob_restore_error` says
    "MOB STATE LOST ON RESTART — mark again if still needed". The `mob`
    setting is not touched until the user clears.
  - Clear: build one `Waypoint` per mark: name `MOB {n} {HH:MM}Z` (UTC of
    `pressed_at`), `sym Some("mob")`, `id` = mark id, `created` =
    `pressed_at`, note for a mark at `last_known`: "MOB position never fixed;
    last known position, {m} min old"; a mark with neither is skipped. Then
    `Store::clear_mob(&waypoints, KEY_MOB)` under `core`. On `Err` nothing
    changes, MOB stays active, the error is returned. On success: MOB
    inactive, emit `Mob(Inactive)`, report `resume_route` from `suspended`
    (kept until resume or discard; a restart drops it).

- [ ] **Step 1: Write the failing tests** (failure paths first):
  `locked_database_press_emits_first_and_tick_is_not_delayed`
  (second connection holds `BEGIN IMMEDIATE`; `mark_mob` returns within
  1 s; the `Mob` event is already in the channel when it returns;
  `save_error` is set; ticks at +1..+9 s each take < 1 s and do not retry
  (count attempts with a test hook or by checking the setting after the lock
  is released at +5 s: still absent until +10 s); at +10 s it is saved and
  `save_error` cleared),
  `unreadable_setting_then_silence_keeps_original_json`
  (`mob_unreadable` holds the original; `mob` holds the original too until
  clear),
  `unreadable_setting_sounds_state_lost`,
  `restore_after_kill_before_silence_sounds`,
  `restore_after_silence_is_quiet_with_restored_note`,
  `restore_keeps_pressed_at_and_fill_window` (a pending mark restored 11 min
  after the press is not filled by a good fix),
  `clear_with_pending_mark_uses_last_known_with_note`,
  `clear_with_no_position_at_all_skips_and_reports`,
  `clear_transaction_fails_no_waypoints_and_still_active`,
  `clear_offers_route_back_and_resume_works`,
  `two_marks_both_saved_as_waypoints_with_sym_mob`,
  `cleared_waypoint_ids_equal_mark_ids` (so a retried clear upserts, never
  duplicates).

- [ ] **Step 2: Run to verify they fail.**

- [ ] **Step 3: Implement.**

- [ ] **Step 4: Run** workspace tests, clippy, fmt. Expected: PASS.

- [ ] **Step 5: Commit** `MOB: save without delaying the alarm, restore after a kill, clear to marks`.

### Task 10: MOB through the bridge

**Files:**
- Modify: `app/rust/src/api.rs`, `app/lib/engine/engine_api.dart`,
  `app/test/fakes/fake_engine_api.dart`, `app/test/engine_api_test.dart`
- Generated: `app/lib/src/rust/*`

**Interfaces:**
- Produces:
  ```rust
  pub enum MobCauseKind { Press, GpsLost, PoorAccuracy, StateLost }
  pub struct MobCauseDto { pub kind: MobCauseKind, pub acknowledged: bool,
      pub since_ms: Option<i64>, pub accuracy_m: Option<f64> }
  pub struct MobMarkDto { pub id: String, pub number: u32, pub pressed_at_ms: i64,
      pub pos: Option<LatLonDto>, pub filled_late_s: Option<i64>,   // filled_at − pressed_at when > 0
      pub simulated: bool, pub accuracy_m: Option<f64>,
      pub last_known: Option<LatLonDto>, pub last_known_age_s: Option<i64> }
  pub struct MobGuidanceDto { pub distance_nm: f64, pub bearing_deg: f64,
      pub bearing_mag_deg: Option<f64>, pub var: Option<VariationDto>,
      pub boat: LatLonDto, pub cog_deg: Option<f64>, pub sog_kn: Option<f64> }
  pub struct MobStateDto { pub active: bool, pub marks: Vec<MobMarkDto>, pub target_id: Option<String>,
      pub guidance: Option<MobGuidanceDto>, pub causes: Vec<MobCauseDto>, pub sounding: bool,
      pub elapsed_s: i64, pub save_error: Option<String>, pub restored: bool,
      pub simulator_note: bool, pub suspended_route: Option<String> }
  pub struct MobClearReportDto { pub saved: u32, pub skipped: Vec<u32>,
      pub resume_route_name: Option<String> }
  // EngineEventKind::Mob; EngineEventDto gains `pub mob: Option<MobStateDto>`.
  impl DhruvaEngine { pub fn mark_mob(&self) -> MobStateDto; pub fn silence_mob(&self);
      pub fn set_mob_target(&self, id: String) -> Result<(), BridgeError>;
      pub fn move_mob_mark(&self, id: String, to: LatLonDto) -> Result<(), BridgeError>;
      pub fn mob_state(&self) -> MobStateDto; pub fn mob_restore_error(&self) -> Option<String>;
      pub fn clear_mob(&self) -> Result<MobClearReportDto, BridgeError>;
      pub fn resume_suspended_route(&self) -> Result<(), BridgeError>;
      pub fn discard_suspended_route(&self); }
  ```
  `mark_mob` in the bridge is a sync call (`#[frb(sync)]`, like the other
  quick ones) so the press is never queued behind a slow async call.
  `FakeEngineApi`: holds a `MobStateDto mob`, records `markMob`/`silenceMob`/
  `clearMob` calls, `clearMobError` to make clear fail, `emitMob(state)`.

- [ ] **Step 1: Failing tests:** Rust unit tests in `api.rs` for the DTO
  conversion (pending mark: `pos None`, `last_known` set; a filled-late mark:
  `filled_late_s == 120`; causes keep order); Dart `engine_api_test.dart`:
  the fake's `markMob` returns an active state and emits a `mob` event.
- [ ] **Step 2: Run to verify they fail.**
- [ ] **Step 3: Implement** + codegen + fix Dart constructors of
  `EngineEventDto`.
- [ ] **Step 4: Run** Rust workspace and `flutter test -j 1`. Expected: PASS.
- [ ] **Step 5: Commit** `MOB: bridge API`.

### Task 11: One Dart owner for the alarm service and sound

**Files:**
- Create: `app/lib/alarm/alarm_hub.dart`, `app/test/alarm_hub_test.dart`
- Modify: `app/lib/anchor/alarm_service.dart`, `app/lib/anchor/anchor_watch.dart`,
  `app/lib/app.dart`, `app/test/fakes/fake_alarm.dart`,
  `app/test/anchor_test.dart`, `app/test/alarm_service_test.dart`
  (construction only; no assertion is weakened)

**Interfaces:**
- Produces:
  ```dart
  enum AlarmKind { anchor, mob }
  class AlarmHub {
    AlarmHub({required AlarmService service, required AlarmPlayer player});
    /// The background service runs while any kind is active.
    void setActive(AlarmKind kind, bool active);
    /// Start (or keep) the sound for [kind] and show its notification.
    Future<void> sound(AlarmKind kind, String reason);
    /// Drop [kind]'s hold. The player stops only when no kind holds it;
    /// returns normally when [kind] no longer needs it (even if another
    /// kind keeps it on), throws when a needed stop failed.
    Future<void> silence(AlarmKind kind);
    bool holds(AlarmKind kind);
    Stream<void> get interrupted;  // forwarded from the player
    Future<void> moveToBackground(); Future<void> showOverLockScreen(bool on);
    String? serviceError; String? notificationWarning;  // moved from AnchorWatch, ChangeNotifier
  }
  // AlarmService changes:
  Future<void> setWatching(Set<AlarmKind> kinds);          // notification text + tells the watchdog
  Future<void> showAlarm(AlarmKind kind, String reason);
  Future<void> clearAlarm(AlarmKind kind);
  ```
  The service start/stop chain (`_syncService` / `_reconcileService`,
  timeouts, late start/stop handling, notification permission) moves from
  `AnchorWatch` into `AlarmHub` unchanged in behaviour, keyed on "any kind
  active". `AnchorWatch` takes `AlarmHub hub` instead of service and player
  and keeps its Stop logic (failed stops, `soundMayBeOn`, resound) by calling
  `hub.silence(AlarmKind.anchor)`.
  Android: MOB channel `mob_alarm_v1` "Man overboard" (same raw sound
  `anchor_alarm`, alarm usage, insistent, full-screen), notification id
  `4103`, title "MAN OVERBOARD", body "Man overboard — tap to open". The
  persistent notification: "Anchor watch on" / "MOB watch on" / "MOB and
  anchor watch on". The watchdog gets the kinds with the heartbeat
  (`sendDataToTask({'beat': true, 'kinds': [...]})`) and warns "MOB WATCH
  STOPPED — open Dhruva" when MOB is among them, else today's anchor text.

- [ ] **Step 1: Write the failing tests** in `alarm_hub_test.dart` (fake
  service and player from `fake_alarm.dart`):
  `anchor_disarmed_during_mob_keeps_service_up`,
  `anchor_stop_while_mob_sounds_leaves_mob_sound_on`
  (player `stop` never called; anchor notification cleared; MOB's kept),
  `mob_clear_with_anchor_armed_keeps_service_up`,
  `service_stops_when_last_kind_goes`,
  `silence_last_holder_stop_fails_throws` (player stop throws → `silence`
  throws, `holds` false),
  `sound_after_failed_stop_plays_again`,
  `set_watching_sends_kinds_in_order` (anchor, then mob → `{anchor, mob}`),
  `watchdog_text_for_mob` (unit test of the text chooser).
  All existing `anchor_test.dart` and `alarm_*_test.dart` tests pass with only
  their construction changed.

- [ ] **Step 2: Run to verify they fail** (`flutter test -j 1 test/alarm_hub_test.dart` under the lock).

- [ ] **Step 3: Implement.**

- [ ] **Step 4: Run** analyze, format and the full `flutter test -j 1`.
  Expected: PASS. `git diff app/test/anchor_test.dart` shows construction
  changes only.

- [ ] **Step 5: Commit** `Alarms: one owner for the service and the sound, for anchor and MOB`.

### Task 12: MOB button, Dart `MobWatch` and the shortcut

**Files:**
- Create: `app/lib/mob/mob_watch.dart`, `app/lib/mob/mob_button.dart`,
  `app/lib/mob/mob_symbol.dart` (CustomPainter, Ruling 15),
  `app/test/mob_button_test.dart`, `app/test/mob_watch_test.dart`
- Modify: `app/lib/theme.dart` (`mobButton`: Comfortable 64, Compact 48),
  `app/lib/map/map_buttons.dart`, `app/lib/app.dart`, `app/lib/map/chart_screen.dart`

**Interfaces:**
- Consumes: Task 10 API, Task 11 `AlarmHub`.
- Produces:
  ```dart
  const mobHoldDuration = Duration(seconds: 1);
  class MobWatch extends ChangeNotifier {
    MobWatch({required EngineApi api, required AlarmHub hub});
    void start();                       // reads mobState(), mobRestoreError(), subscribes
    MobStateDto state;  String? restoreError;
    bool get active; bool get sounding;
    bool showFullScreen;                // true on a new press or a new unacknowledged cause
    void press();                       // api.markMob(); never throws to the caller (errors logged + shown)
    void silence(); void showChart();   // showChart: full screen → strip
    Future<MobClearReportDto?> clear(); // null + error text on failure
    void setTarget(String id); String? moveMark(String id, LatLonDto to);
    bool handleKey(KeyEvent e);         // Ctrl+Space or Pause → press(); true if used
  }
  class MobButton extends StatefulWidget { const MobButton({required this.onPressed}); } // Key('mobButton'), tooltip "Man overboard: hold 1 s"
  ```
  `MobWatch` calls `hub.setActive(mob, active)` and
  `hub.sound(mob, …)`/`hub.silence(mob)` to follow `state.sounding`. The
  `DhruvaApp` state creates one `AlarmHub`, `AnchorWatch` and `MobWatch`, and
  registers `HardwareKeyboard.instance.addHandler(mobWatch.handleKey)`
  (removed in dispose). `MapButtons` gets `onMob` and shows `MobButton`
  first, outside anything that folds, in both densities. The button is round,
  red, with the MOB symbol; a ring fills over 1 s while held; release early →
  nothing.

- [ ] **Step 1: Failing tests:**
  - `hold_one_second_marks` / `release_before_one_second_does_nothing`
    (pump 900 ms → no call; 1000 ms → one `markMob`), in both sizes and as
    Linux; size ≥ 48 Comfortable, ≥ 40 Compact (`tester.getSize`).
  - `ctrl_space_marks_with_text_field_focused` and `pause_key_marks`
    (`simulateKeyDownEvent`), and plain Space in a text field does not.
  - `button_visible_with_instruments_folded_and_banners` (never folds).
  - `press_failure_still_shows_error_not_crash` (fake `markMob` throws).
  - MobWatch: `sounding_state_drives_hub` (fake hub/service records sound and
    silence), `new_cause_after_silence_reopens_full_screen`.
  - Night: button has no white.
- [ ] **Step 2: Run to verify they fail.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** analyze, format, full `flutter test -j 1`. Expected: PASS.
- [ ] **Step 5: Commit** `MOB: hold-to-mark button, Ctrl+Space and Pause`.

### Task 13: MOB screen, strip and chart mark

**Files:**
- Create: `app/lib/mob/mob_screen.dart` (`MobOverlay`, `MobScreen`),
  `app/lib/mob/mob_strip.dart`, `app/test/mob_screen_test.dart`
- Modify: `app/lib/app.dart` (MOB overlay above the anchor `AlarmOverlay`),
  `app/lib/map/chart_screen.dart` (strip at the top, with the other safety
  strips), `app/lib/map/overlays.dart` (MOB ring + boat-to-target line),
  `app/test/ui_size_screens_test.dart`

**Interfaces:**
- Consumes: Task 12 `MobWatch`, Task 3/4 bearing helpers and `BearingMode`.

Content per §1.4 "MOB screen" and "MOB strip". Exact texts:
"MAN OVERBOARD", "Marks where they went in — allow for drift", "SIMULATED",
"Position pending", "Marked {n} min after the press", "No position — place
the mark by hand", "Last known position, {n} min old", "SIMULATOR ON — MOB
uses the device GPS", "MOB NOT SAVED — will be lost if Dhruva closes",
"Restored after restart", "MOB STATE LOST ON RESTART — mark again if still
needed", buttons "Silence", "Chart", "Clear MOB" (hold 1 s, then a dialog
"Clear MOB? The marks are kept as waypoints." with "Clear" / "Cancel"), then
on a report with a route: "Resume route {name}?" ("Resume" / "Not now"). With
more than one mark: a "Target: MOB {n}" chooser. "Move mark here" from the
mark's sheet on the chart, with a confirm. Position as `12°34.567′ N
045°01.234′ W`. Arrow: relative to COG when SOG ≥ 0.5 kn and COG known,
otherwise north-up (label "North up"). Silence button uses the anchor Stop's
size (56 px in both densities: add `alarmButton` to `DhruvaSizes` if the
anchor screen does not already read one; it must be 56 in Compact too). On
Linux the strip shows the `alarmLimitation` text once.

- [ ] **Step 1: Failing tests** (each in Compact and Comfortable, also as
  Linux; Day and Night):
  `screen_shows_bearing_distance_elapsed_at_least_40px`,
  `silence_calls_engine_and_screen_stays`, `chart_shrinks_to_strip`,
  `strip_never_hides` (folded instruments, SIMULATOR banner, anchor strip all
  showing), `clear_needs_hold_and_confirm`, `clear_failure_keeps_screen_and_shows_error`,
  `clear_offers_route_back`, `pending_texts`, `save_error_text`,
  `state_lost_text`, `two_marks_target_switch`,
  `mob_screen_above_anchor_alarm` (both sounding → MOB on top; after MOB
  silence the anchor alarm screen shows and its Stop only disarms the anchor),
  `night_has_no_white`, `magnetic_bearing_shown_when_mode_both`.
- [ ] **Step 2: Run to verify they fail.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** analyze, format, full `flutter test -j 1`. Expected: PASS.
- [ ] **Step 5: Commit** `MOB: full screen, strip and chart mark`.

---

## Phase C: GPX (design §2)

### Task 14: Schema v4: optional track times, segments, hidden imports

**Files:**
- Modify: `crates/dhruva-engine/src/{store.rs,model.rs,engine.rs}`,
  `app/rust/src/api.rs` (TrackPointDto), every `TrackPoint { … }` literal
- Test: store unit tests, `crates/dhruva-engine/tests/engine.rs` (new tests only)

**Interfaces:**
- Produces:
  ```rust
  pub struct TrackPoint { pub pos: LatLon, pub time: Option<DateTime<Utc>>, pub segment: u32 }
  // Store: v4 migration (no rebuild):
  //   CREATE TABLE track_points2 (seq INTEGER PRIMARY KEY AUTOINCREMENT,
  //     track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  //     lat REAL NOT NULL, lon REAL NOT NULL, time TEXT, segment INTEGER NOT NULL DEFAULT 0,
  //     import_id TEXT);
  //   CREATE INDEX idx_track_points2_track ON track_points2 (track_id, seq);
  //   CREATE INDEX idx_track_points2_import ON track_points2 (import_id);
  //   ALTER TABLE waypoints/routes/tracks ADD COLUMN import_id TEXT;
  impl Store {
      pub fn delete_unfinished_imports(&self, chunk: usize) -> Result<usize>; // Ruling 8; rows deleted this call
  }
  ```
  Reads (Ruling 7): old table first, then the new one. All new points go to
  `track_points2`. `list_waypoints`, `list_routes`, `list_tracks`,
  `get_route`, `get_track` skip rows with `import_id IS NOT NULL`. The
  recorder sets `time: Some(fix.time)`, `segment: 0`. `TrackPointDto.time_ms`
  becomes optional; Dart callers that draw or list tracks handle null times.
  Engine: a thread (`dhruva-import-cleanup`), started after the tick thread,
  calls `delete_unfinished_imports(5000)` on `aux` until 0. Never inside
  `open`.

- [ ] **Step 1: Failing tests:** `migration_from_v3_keeps_points_and_order`
  (v3 file with 3 old points; open; append 2 → `get_track` gives old 3 then
  new 2 in order, even though the new table's `seq` restarts at 1),
  `point_without_time_round_trips`, `segments_round_trip`,
  `hidden_import_rows_not_listed`, `delete_unfinished_imports_in_chunks`
  (12,000 hidden points, chunk 5,000 → three calls delete points, then the
  track), engine `unfinished_import_cleaned_after_restart_not_in_open`
  (open returns before cleanup finishes: assert the watches tick first by
  checking `open` time is small with 200,000 hidden points).
- [ ] **Step 2: Run to verify they fail.**
- [ ] **Step 3: Implement** (+ codegen for `TrackPointDto`, Dart fixes).
- [ ] **Step 4: Run** Rust workspace and `flutter test -j 1`. Expected: PASS.
- [ ] **Step 5: Commit** `Store: schema v4 (optional track times, segments, hidden import rows)`.

### Task 15: `dhruva-gpx` reader

**Files:**
- Create: `crates/dhruva-gpx/{Cargo.toml,src/lib.rs,src/read.rs,src/model.rs,src/ids.rs}`,
  `crates/dhruva-gpx/tests/read.rs`, `crates/dhruva-gpx/tests/fixtures/*.gpx`
  (hand-written: `opencpn.gpx`, `basecamp.gpx`, `osm_trace.gpx`, `gpx10.gpx`,
  `no_namespace.gpx`, `billion_laughs.gpx`, `xxe.gpx`, `truncated.gpx`,
  `bad_points.gpx`, `bom_crlf.gpx`, `utf16.gpx`)
- Modify: root `Cargo.toml` (member; `uuid` features add `"v5"`)

**Interfaces:**
- Produces (`dhruva-gpx` depends on `dhruva-core`, `quick-xml` (workspace
  0.38), `chrono`, `uuid`, `thiserror`):
  ```rust
  pub struct Limits { pub file_bytes: u64, pub track_points: usize, pub marks: usize,
      pub routes: usize, pub route_points: usize, pub text_bytes: usize, pub depth: usize }
  impl Default for Limits   // 1 GiB, 2_000_000, 100_000, 10_000, 10_000, 4096, 64
  pub struct GpxPoint { pub pos: LatLon, pub name: Option<String>, pub time: Option<DateTime<Utc>>,
      pub sym: Option<String>, pub desc: Option<String>, pub cmt: Option<String>, pub guid: Option<String> }
  pub struct GpxRoute { pub name: Option<String>, pub guid: Option<String>, pub points: Vec<GpxPoint> }
  pub struct GpxTrackHead { pub name: Option<String>, pub guid: Option<String> }
  pub struct Problem { pub text: String }   // e.g. "route 3 \"Bay run\", point 12: longitude 200 out of range"
  pub trait GpxSink {
      fn waypoint(&mut self, index: usize, p: GpxPoint) -> Result<(), SinkStop>;
      fn route(&mut self, index: usize, r: GpxRoute) -> Result<(), SinkStop>;
      fn track_start(&mut self, index: usize, t: GpxTrackHead) -> Result<(), SinkStop>;
      fn track_point(&mut self, segment: u32, pos: LatLon, time: Option<DateTime<Utc>>) -> Result<(), SinkStop>;
      fn track_end(&mut self) -> Result<(), SinkStop>;
      fn problem(&mut self, p: Problem);
  }
  pub struct SinkStop(pub String);   // the sink can stop the read (e.g. a write failed)
  pub struct ReadSummary { pub truncated: Option<String> }  // "file ends early after track 2"
  #[derive(thiserror::Error)] pub enum GpxFileError { NotXml(String), NotGpx, Doctype, TooLarge(String),
      Malformed(String), Utf16, Io(String), Stopped(String) }
  pub fn read<R: std::io::BufRead>(r: R, limits: &Limits, sink: &mut impl GpxSink) -> Result<ReadSummary, GpxFileError>;
  pub fn read_file(path: &Path, limits: &Limits, sink: &mut impl GpxSink) -> Result<ReadSummary, GpxFileError>; // checks size first
  pub struct Collect { pub waypoints: Vec<GpxPoint>, pub routes: Vec<GpxRoute>,
      pub tracks: Vec<(GpxTrackHead, Vec<(u32, LatLon, Option<DateTime<Utc>>)>)>, pub problems: Vec<Problem> }
  impl GpxSink for Collect
  pub const DHRUVA_GPX_NAMESPACE: Uuid = uuid!("3b8c9933-3a31-4954-9271-ab6232429486");
  pub fn id_for(guid: Option<&str>) -> Uuid;   // parse UUID, else v5(namespace, guid), else v4
  ```
  Reader rules from §2.5: refuse `<!DOCTYPE` (message "GPX files never need
  a DTD"); match elements on local name; OpenCPN extensions by namespace URI
  `http://www.opencpn.org` or the `opencpn:` prefix; GPX 1.0 flat fields and
  in-place extension elements; `lon == 180` → −180; lat outside −90..90, lon
  outside −180..180, NaN, missing → the point (or the mark) is skipped with a
  problem; a bad time → dropped, point kept; a text field over 4 KiB is cut on
  a char boundary with a problem; a limit hit → `TooLarge` at once; depth > 64
  → `Malformed`; malformed XML after at least one complete item → `Ok` with
  `truncated` set, before any → `Malformed`. A track with fewer than 2 points
  is reported by the sink's caller, not here (the reader passes it on). A
  leading UTF-8 BOM is skipped; a UTF-16 BOM → `Utf16`.

- [ ] **Step 1: Failing tests** in `tests/read.rs`: one per fixture, plus
  `fuzz_random_bytes_never_panics` (10,000 seeded random buffers of 0–4 KiB and
  every prefix cut of `opencpn.gpx` → no panic; use a small LCG, no new
  dependency), `limits_fail_fast` (marks limit 3 on a 5-mark file →
  `TooLarge` after reading at most the 4th), `lon_180_is_minus_180`,
  `guid_rules` (UUID used as is; "abc" twice → same v5; none → differ),
  `bom_crlf_reads` and `utf16_is_a_clear_error` (Review Focus 4),
  `billion_laughs_refused_small_memory` (returns `Doctype`),
  `xxe_refused` (`Doctype`).
- [ ] **Step 2: Run to verify they fail** (`cargo test -p dhruva-gpx` under the lock).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** tests, clippy, fmt. Expected: PASS.
- [ ] **Step 5: Commit** `GPX: streaming reader crate`.

### Task 16: `dhruva-gpx` writer

**Files:**
- Create: `crates/dhruva-gpx/src/write.rs`, `crates/dhruva-gpx/tests/write.rs`

**Interfaces:**
- Produces:
  ```rust
  pub struct GpxWriter<W: std::io::Write> { … }
  impl<W: Write> GpxWriter<W> {
      pub fn new(w: W, creator: &str) -> std::io::Result<Self>;  // <gpx version="1.1" creator=… xmlns=1.1 xmlns:opencpn="http://www.opencpn.org">
      pub fn waypoint(&mut self, p: &GpxPoint) -> std::io::Result<()>;
      pub fn route(&mut self, r: &GpxRoute) -> std::io::Result<()>;
      pub fn begin_track(&mut self, t: &GpxTrackHead) -> std::io::Result<()>;
      pub fn track_point(&mut self, segment: u32, pos: LatLon, time: Option<DateTime<Utc>>) -> std::io::Result<()>; // a new segment value opens a new <trkseg>
      pub fn end_track(&mut self) -> std::io::Result<()>;
      pub fn finish(self) -> std::io::Result<W>;
  }
  ```
  Child order per the XSD (wpt: time, name, cmt, desc, sym, extensions with
  `opencpn:guid`); coordinates with 8 decimals; times RFC 3339 UTC with `Z`;
  all text escaped. All marks are written before routes, routes before
  tracks (XSD order); the writer returns an error if called out of order.

- [ ] **Step 1: Failing tests:** `round_trip_items_and_ids` (write marks,
  routes with guids and tracks with two segments and a point without time;
  read back with `Collect` → equal, ids equal via `id_for`),
  `xsd_child_order` (string positions: `<time>` before `<name>`, `<sym>`
  after `<desc>`), `opencpn_prefix_literal`, `unicode_and_long_names_round_trip`
  (Review Focus 5: "Côte d'Ørø 🚤" exact; a 5 KiB name comes back as ≤ 4096
  bytes on a char boundary with one problem), `escapes_markup` (`<&>"'` in a
  name), `out_of_order_is_an_error`.
- [ ] **Step 2: Run to verify they fail.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `GPX: writer with OpenCPN guids`.

### Task 17: GPX import and export in the engine

**Files:**
- Create: `crates/dhruva-engine/src/gpx.rs`, `crates/dhruva-engine/tests/gpx.rs`
- Modify: `crates/dhruva-engine/{Cargo.toml,src/engine.rs,src/store.rs,src/lib.rs}`

**Interfaces:**
- Consumes: Tasks 6, 9, 14, 15, 16.
- Produces:
  ```rust
  pub struct PreviewItem { pub index: usize, pub name: String, pub points: usize,
      pub duplicate: Option<String> }   // reason, e.g. "already in Dhruva"
  pub struct GpxPreview { pub file_name: String, pub waypoints: Vec<PreviewItem>,
      pub routes: Vec<PreviewItem>, pub tracks: Vec<PreviewItem>, pub problems: Vec<String>,
      pub truncated: Option<String> }
  pub struct GpxSelection { pub waypoints: Vec<usize>, pub routes: Vec<usize>, pub tracks: Vec<usize> }
  pub struct GpxImportReport { pub waypoints: usize, pub routes: usize, pub tracks: usize,
      pub skipped: Vec<String>, pub bounds: Option<Bounds> }
  pub struct ExportSelection { pub waypoints: Option<Vec<Uuid>>, pub routes: Option<Vec<Uuid>>,
      pub tracks: Option<Vec<Uuid>> }   // None = all
  pub enum EngineEvent { …, DataChanged }
  impl Engine {
      pub fn gpx_preview(&self, path: &Path) -> Result<GpxPreview>;            // BadFile for whole-file errors
      pub fn gpx_import(&self, path: &Path, sel: &GpxSelection) -> Result<GpxImportReport>;
      pub fn gpx_export_point_count(&self, sel: &ExportSelection) -> Result<usize>;
      pub fn gpx_export(&self, sel: &ExportSelection, path: &Path) -> Result<()>;
  }
  ```
  - Preview: parses with no lock, keeps only names and counts; duplicate
    flags per §2.5 "Duplicates" (checked against `aux`).
  - Import (Ruling 8, §2.5 "Locking"): its own `Store` connection opened for
    the import; an `import_id` (v4 UUID); rows written in transactions of at
    most 5,000 rows; after each commit the thread sleeps ≥ 50 ms (a yield to
    waiting writers; this is pacing, not waiting for a job); the last
    transaction clears `import_id` on the parent rows; then `core` only to
    emit `DataChanged`. On any error: delete this import's rows at once (same
    chunking) and return the error. Duplicates: mark same id + same position
    (1e-6°) → skipped and counted; same id elsewhere → new id, and with the
    same name renamed `{name}-Dup-{YYYY-MM-DD}`; route with known id → new id;
    track with known id, same point count, same first and last point →
    skipped; other known id → new id; a track with < 2 points skipped with a
    note. Names: empty mark name → "Mark {n}". `desc` then `cmt` → `note`.
    The selection is checked against a fresh count; a file that changed since
    the preview → `BadFile("… changed since the preview")`.
  - Export: streams from `aux` through `GpxWriter` to a temp file next to
    `path`, then renames (no half-written file); `creator = "Dhruva {CARGO_PKG_VERSION}"`.
- [ ] **Step 1: Failing tests** in `tests/gpx.rs`:
  `preview_counts_names_duplicates_problems`,
  `import_selected_only`, `import_twice_skips_duplicates`,
  `moved_mark_same_guid_gets_new_id_and_dup_name`,
  `failed_import_leaves_nothing` (sink write failure injected by making the
  file unreadable mid-way: truncate the file between preview and import →
  error or truncated; with a forced store error via a read-only DB copy →
  nothing listed),
  `export_round_trip_ids_and_segments`, `export_all_and_selection`,
  `export_never_leaves_partial_file` (target folder read-only → error, no
  file),
  `import_does_not_delay_ticks` (100,000 points, Ruling 16: while importing on
  another thread, a simulated MOB and an armed anchor tick every 100 ms on a
  real clock; assert each tick returns in < 1 s; an `arm_anchor` and a
  `mark_mob` (its save) during the import both succeed; then `list_tracks`,
  `get_track` and `delete_track` of the big track each keep the tick bound),
  `import_does_not_delay_ticks_2m` (same with 2,000,000 points, `#[ignore]`,
  run with `--release`),
  `mob_pressed_during_import_sounds_at_once` (Review Focus 1: `Mob` event
  received before `mark_mob` returns; `save_error` None at the end).
- [ ] **Step 2: Run to verify they fail**
  (`cargo test -p dhruva-engine --test gpx` under the lock).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** workspace tests, clippy, fmt; then once
  `cargo test --release -p dhruva-engine --test gpx -- --ignored` under the
  lock, in the background. Expected: PASS.
- [ ] **Step 5: Commit** `GPX: import in short chunks off the watch lock, and export`.

### Task 18: GPX in the app

**Files:**
- Create: `app/lib/gpx/gpx_import_sheet.dart`, `app/lib/gpx/gpx_actions.dart`
  (pick, copy to cache, preview, import, export, cache cleanup),
  `app/lib/marks/marks_screen.dart`, `app/lib/map/mark_symbols.dart`
  (sym → icon table; unknown → circle), `app/test/gpx_import_test.dart`,
  `app/test/marks_screen_test.dart`
- Modify: `app/rust/src/api.rs`, `engine_api.dart`, fake, `app/lib/routes/routes_screen.dart`,
  `app/lib/tracks/tracks_screen.dart`, `app/lib/map/chart_screen.dart` (menu
  item "Marks", "Show on chart", draw marks by `sym`),
  `app/android/app/src/main/AndroidManifest.xml` (VIEW intent filter for
  `.gpx`, `application/gpx+xml` and `application/octet-stream` with the path
  pattern), `app/lib/main.dart` (receive the opened file; delete cache copies
  on start)

**Interfaces:**
- Consumes: Task 17. DTOs mirror the Rust structs (`GpxPreviewDto`,
  `PreviewItemDto`, `GpxSelectionDto`, `GpxImportReportDto` with
  `bounds: Option<BoundsDto>`, `ExportSelectionDto`), event kind
  `dataChanged`. All four bridge calls are async (they run long).
  Paths, not bytes: on Android the picker's file is copied to
  `{cache}/gpx-import/` and that path is passed; the copy is deleted after
  import or cancel, and the folder is emptied on start.
  The Android "Open with" handler: if receiving the intent needs a native
  change in `MainActivity.kt`, keep it to passing the content URI to Dart
  over the existing method channel.

- [ ] **Step 1: Failing tests** (Compact and Comfortable, as Linux, Day and
  Night): `import_button_on_marks_routes_tracks_pages`,
  `preview_lists_counts_names_and_problems_with_file_name`,
  `duplicates_greyed_with_reason_and_unchecked`,
  `import_sends_only_checked_items`, `summary_text`
  ("12 marks, 2 routes, 1 track imported; 3 points skipped — show"),
  `show_on_chart_fits_bounds`, `bad_file_message_names_file`,
  `cancel_deletes_cache_copy`, `export_warns_over_2m_points`
  (fake count 2,000,001 → warning offers track by track),
  `marks_page_lists_and_deletes`, `night_preview_no_white_and_warning_colour`,
  `sym_icon_table` (OpenCPN "anchor", Garmin "Man Overboard" → mob icon,
  "xyz" → circle).
- [ ] **Step 2: Run to verify they fail.**
- [ ] **Step 3: Implement** + codegen.
- [ ] **Step 4: Run** analyze, format, full `flutter test -j 1`, and
  `flutter build linux` under the lock in the background. Expected: PASS.
- [ ] **Step 5: Commit** `GPX: import preview, export and a Marks page`.

---

### Task 19: Whole-branch check and PR

- [ ] **Step 1:** Run, under the lock, `cargo fmt --check`,
  `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`; in
  `app/`: `flutter analyze`, `dart format --set-exit-if-changed lib test`,
  `flutter test -j 1`, `flutter build linux`. All pass.
- [ ] **Step 2:** Whole-branch review on the most capable model; fix what it
  finds (each fix with its test).
- [ ] **Step 3:** Push and open the PR into `main` with `gh pr create`. The
  body lists: what is built, the Rulings above, the design's "my call"
  items as built, and what could not be checked here (Ctrl+Space under IBus
  and fcitx, the Android `.gpx` "Open with", the APK, which only CI builds,
  the 2,000,000-point timing test if not run in release). End with
  "🤖 Generated with [Claude Code](https://claude.com/claude-code)".
  Do not merge.
