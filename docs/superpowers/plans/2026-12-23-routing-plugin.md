<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Routing plugin Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A weather-routing plugin for sail and power boats. It runs an
isochrone search ported from OpenCPN's `weather_routing_pi` 1.x, checks
legs against chart land and depths, plans multi-leg trips with stops and
via marks, and hands back a draft route the user approves. It works
offline on a budget Android tablet.

**Architecture:** There are two parts.
- **Part A** is plain Rust crates in a new `dhruva-routing` repo, plus a
  C++ reference runner. They need nothing from the plugin system, so they
  start now:
  - the polar and boat reader;
  - the isochrone engine;
  - the time step, via marks and trips;
  - the golden tests against the classic C++ code.
- **Part B** waits for stage 4 Tasks 21–26 and the weather plan's Part B
  (field store, chart time):
  - the `chart-query` service in `dhruva-nav`;
  - the plugin component;
  - its panel, layers and drafts;
  - the release, and the measurement on a real tablet.

**Tech Stack:**
- Rust 2024. The algorithm crates are `no_std`-friendly in spirit: no
  threads, no clock, no file system inside the engine. They use the
  `libm` crate for every transcendental function.
- C++20 for the reference runner, built with CMake against wxBase 3.2.
  It needs no OpenCPN and no display.
- Target `wasm32-wasip2` for the component (Part B), through
  `dhruva-plugin-sdk`.

**Spec:** `docs/superpowers/specs/2026-12-22-routing-plugin-design.md`
(scope agreed by the user, 2026-12-23), called "design §n". Research:
`2026-12-22-routing-research-notes.md` (R1–R3) and
`2026-12-22-weather-and-routing-research-notes.md` (W2). On branch
`claude/plugins-design-1a133b`: the stage 4 design §7.5 and
`plans/2026-12-21-plugin-system.md` Tasks 21–26.

## Global Constraints

- **Licence:** the routing repo is GPL-3.0-or-later. Every source file
  starts with `// SPDX-License-Identifier: GPL-3.0-or-later`. Code ported
  from `weather_routing_pi` keeps its upstream copyright lines in the
  ported file's header, under the SPDX line.
- **Create the repo locally only**, at `~/code/dhruva-routing`, with no
  GitHub remote. Creating the GitHub repo and pushing wait for the user.
- **The reference** is `rgleason/weather_routing_pi` at tag `v1.15.45.7`,
  commit `ed07e567c22e5c65d1711f7a4ded654101912043` (design §3.1).
  - Read it from a clone in `~/.cache/dhruva-scratch/wr-upstream/`.
  - Never vendor the whole repo. `reference/fetch-upstream.sh` checks out
    exactly that commit.
- **Not the vendor copy.** `vendor/original-routing-engine` is a
  reworked engine (R1 §2). Use it only as the spike's fallback (Task A2).
- **Units in names** (dhruva-nav CLAUDE.md): `_nm`, `_kn`, `_deg` (true),
  `_m`, `_ms` for UTC milliseconds, `_s` for seconds. TWA is an angle
  relative to the wind, never true or magnetic, so it is named `twa_deg`
  and documented as relative.
- **Maths:** sin, cos, tan, atan2, asin, acos, exp, log, pow and hypot
  all come from the `libm` crate, never `f64::sin` and its kin. No
  `mul_add`. This keeps host and wasm results bit-identical (design
  §7.3).
- **No panics on input:** the polar, boat, scenario and grid readers
  check every number and length. Bad input is an `Err` that names the
  file and line.
- **Bounded:**
  - every loop over points has a cap;
  - the engine counts the bytes it holds and stops with
    `Error::TooBig` at 80% of the budget it was given (design §7.3);
  - points per isochrone are capped (default 5,000).
- **Cancel and progress:** the engine takes a `&mut dyn Control` with
  `cancelled() -> bool` and `progress(Progress)`. It calls them between
  steps and every 2,000 candidates.
- **Weather and land come in through traits** (`Weather`, `Hazards`),
  so tests and the reference comparison feed plain grids and drawn land.
- **Local builds** go through `dhruva-build` (for example
  `dhruva-build cargo test -p isochrone`), with the target dir under
  `~/.cache/dhruva-scratch/`. Never `/tmp`.
- **Checks while working:** run only the tests of the crate you changed.
  The whole workspace runs once at the end of each task.

## Review Focus

These cases come from the design but no single feature test reaches
them. Each has a test in the task named.
1. **Isochrone merge with holes and crossings** (an island inside the
   front, two fronts meeting round it): inverted regions on and off. Tests
   in A6.
2. **Forecast ends mid-route, or wind is NaN over part of the front:**
   the route stops at the last step and says how far short; NaN candidates
   are rejected, never treated as calm. Tests in A7.
3. **A via mark whose gate line runs into land, or a stop arrival after
   its set departure time:** the gate is cut at the land; the leg leaves
   on arrival and warns. Tests in A10.
4. **Memory budget reached on a long ocean run:** a clean
   `Error::TooBig`, never a panic or an allocation failure. Tests in A7.
5. **Host and wasm agree:** the same scenario gives bit-identical
   output on the host and as `wasm32-wasip2` under Wasmtime. Test in B2.

---

## Part A: engine, trips and golden tests (in `~/code/dhruva-routing`, start now)

### Task A1: Repo, workspace and CI

**Files:** Create in `~/code/dhruva-routing/`:
- `Cargo.toml`: a workspace with members `crates/polar`,
  `crates/isochrone`, `crates/trip` and `crates/golden`;
- `rust-toolchain.toml` (as `dhruva-weather`);
- `LICENSE` (GPL-3.0 text);
- `README.md`;
- `.gitignore` (`target/`, `reference/upstream/`, `reference/build/`);
- `.cargo/config.toml` (comment suggesting a target dir under
  `~/.cache/dhruva-scratch/routing-target`);
- `.github/workflows/ci.yml`;
- `testdata/README.md`.

- [ ] **Step 1:** Run `git init`, then add the files with empty crates.
  Each `lib.rs` is just its SPDX line and a doc line.
- [ ] **Step 2:** `ci.yml` runs on push and PR:
  - `cargo fmt --check`;
  - `cargo clippy --workspace -- -D warnings`;
  - `cargo test --workspace`;
  - `cargo build --target wasm32-wasip2 -p polar -p isochrone -p trip`.
- [ ] **Step 3:** Run them locally. Expected: all pass.
- [ ] **Step 4: Commit** `Repo: workspace, licence and CI`.

### Task A2: Spike: the classic C++ code builds and runs without OpenCPN (gate)

**Goal:** design §3.1. Prove that the classic files at `v1.15.45.7` build
against wxBase, OpenCPN's plugin header and a few stubs, and route one
scenario.

**Files:**
- `reference/fetch-upstream.sh`: clones
  `https://github.com/rgleason/weather_routing_pi` into
  `reference/upstream/`, checks out the pinned commit, and checks the hash.
- `reference/CMakeLists.txt` builds these upstream files:
  - `RouteMap.cpp`, `Position.cpp`, `IsoRoute.cpp`, `RoutePoint.cpp`;
  - `ConstraintChecker.cpp`, `WeatherDataProvider.cpp`;
  - `Polar.cpp`, `Boat.cpp`, `georef.cpp`, `zuFile.cpp`;
  - plus whatever those need (find out by building).
- `reference/stubs/`:
  - `ocpn_plugin.h` is taken from OpenCPN's repo at a pinned commit and
    fetched by the script;
  - a small `ocpn_stubs.cpp` holds no-op or fixed answers for each API
    function the files call. GSHHS land answers "no land" (reference runs
    have land off, design §9.1);
  - stubs for `ODAPI.h`, `qtstylesheet.h` and `SunCalculator.h`, as needed.
- `reference/runner.cpp`: reads a scenario and a `.wgrid` file (Task A3),
  fills the weather the classic code reads, runs `RouteMap` step by step,
  and writes JSON: every isochrone's rings, the best route with times, and
  the per-reason rejection counts.
- `reference/README.md`: how to build, the compiler and the flags.

- [ ] **Step 1:** Fetch the upstream code and build with
  `-O2 -ffp-contract=off`. Note every missing symbol and stub it. Never
  edit upstream files; if one must change, copy it to `reference/patched/`
  with the change marked `// DHRUVA:` and say why in the README.
- [ ] **Step 2: Weather into the classic code.** Find the simplest of
  two ways:
  - (a) build `GribRecord`/`GribRecordSet` objects in memory from the
    grid;
  - (b) a runner version of `WeatherDataProvider.cpp` that samples the
    grid with the classic interpolation code copied unchanged.

  Write down which, and why.
- [ ] **Step 3:** Route the uniform-wind scenario: 6 m/s from 270°, 60 nm
  due east, a flat 6 kn polar, 1 h step.
  - Expected: arrival in about 10 h, and a sane JSON file.
- [ ] **Step 4: Gate.** Write the result to
  `~/.config/Claude/side-session-notes/local_c96517d4-aeac-4f28-99bc-ac54b6f5c230/routing-spike.md`
  (what built, what was stubbed, how long the build took).
  - If the gate fails after a fair try (half a day), switch the runner to
    `vendor/original-routing-engine` at master `4f05004`.
  - Widen every tolerance in Task A8 by 2×.
  - Record the change in the design's §3.1, then go on. Part A's Rust work
    does not wait on this gate.
- [ ] **Step 5: Commit** `Reference: classic v1.15.45.7 runner builds without OpenCPN`.

### Task A3: Grids, weather sampling and geodesy (`crates/isochrone`)

**Files:**
- `crates/isochrone/src/geo.rs`;
- `crates/isochrone/src/weather.rs`;
- `crates/isochrone/src/wgrid.rs`;
- `docs/wgrid.md`.

**Interfaces — Produces:**
- `geo`:
  - `gc_destination(from, bearing_deg, dist_nm) -> LatLon` (port of
    `ll_gc_ll`);
  - `gc_distance_nm`;
  - `gc_bearing_deg`;
  - Earth radius 3440.065 nm.
- `trait Weather`, all in m/s, u east and v north:
  - `wind(at, t_ms) -> Option<(u, v)>`;
  - `current(at, t_ms) -> Option<(u, v)>`;
  - `waves(at, t_ms) -> Option<Waves { hs_m, dir_from_deg }>`.
- `GridWeather`: bilinear in space and linear in time, with u and v
  interpolated separately. `None` outside the grid, outside the time
  range, or where a corner is NaN.
- `.wgrid` file: a little-endian header (magic `WGRD`, version, quantity,
  bbox, columns, rows, step times in ms), then `f32` values, as the field
  store holds them (weather design §5.1). The reader checks every size;
  the writer exists for tools and tests.

- [ ] **Step 1: Failing tests:**
  - `gc_destination_matches_known_points`: 60 nm due east at 50°N, and
    across 180°;
  - `bilinear_at_corners_and_centre`;
  - `time_interpolation_between_steps`;
  - `nan_corner_gives_none`;
  - `outside_time_gives_none`;
  - `wgrid_round_trip`;
  - `wgrid_truncated_is_err_not_panic` (fuzz-style: every prefix of a
    valid file).
- [ ] **Step 2: Interpolation.** Check the expected interpolation against
  the classic `WeatherDataProvider.cpp` (copy its formula and keep the
  notice), so A8 compares like with like.
- [ ] **Step 3:** Make the tests pass.
- [ ] **Step 4: Commit** `Engine: geodesy, wind grids and the wgrid file`.

### Task A4: Polars, boat files and power profiles (`crates/polar`)

**Files:**
- `crates/polar/src/{lib.rs,table.rs,polar.rs,boat.rs,power.rs}`;
- `testdata/polars/` (our own polars only, design §5.1).

**Interfaces — Produces:**
- `Table::parse(name, text) -> Result<Table, ParseError { file, line, msg }>`:
  - headers `TWA/TWS`, `TWA\TWS` or `TWA`, and `Hs\ANGLE`;
  - separators: space, `;`, `,` or tab;
  - wind speeds must increase.
- `Polar` (from a `Table`):
  - `speed_kn(twa_deg, tws_kn)`, interpolated bilinearly as the classic
    `Polar.cpp` does;
  - estimated cells, marked as the classic plugin marks them;
  - `best_vmg_angles(tws_kn) -> (up_deg, down_deg)`.
- `Boat`: boat XML with several `<Polar>` entries and cross-over contours;
  `best_polar(twa, tws) -> usize`.
- `.gz` and `.bz2` input, through pure-Rust `flate2` and `bzip2`.
- `PowerProfile` (design §5.2):
  - `cruise_kn` and `burn_l_h`;
  - an optional wave `Table` (`Hs\ANGLE`, factors) and an optional wind
    `Table`;
  - limits: max Hs, max Hs in head seas (within 45° of the bow), max Hs
    in beam seas (45–135°), max wind;
  - `tank_l` and `reserve_l`;
  - `speed_kn(heading_deg, wind, waves) -> Option<f64>`: `None` when over
    a limit or past the table's last row;
  - with no table there is no wave loss, and the result notes it.

- [ ] **Step 1: Failing tests:**
  - port the upstream `Polar_tests` cases with their expected numbers.
    Keep their notice; use our own polar files in place of theirs;
  - `bad_polar_names_the_line`;
  - `gz_and_bz2_read`;
  - `boat_xml_two_polars_cross_over`;
  - `power_no_table_no_loss`;
  - `power_wave_table_interpolates`;
  - `power_head_sea_limit`;
  - `power_beyond_last_row_is_none`;
  - `every_prefix_of_a_polar_is_err_or_ok_never_panic`.
- [ ] **Step 2:** Write 3 polars of our own: a 35 ft cruiser, a light
  racer, and a flat 6 kn test polar. Write a power profile with a wave
  table. List them in `testdata/README.md` as written for this repo,
  GPL-3.0-or-later.
- [ ] **Step 3:** Make the tests pass.
- [ ] **Step 4: Commit** `Polars: classic polar and boat files, power profiles`.

### Task A5: One step from one point: `Position::Propagate` (`crates/isochrone`)

**Files:**
- `crates/isochrone/src/{config.rs,boat_speed.rs,propagate.rs}`.

**Interfaces — Produces:**
- `Config`, with the classic fields and defaults (design §3.2):
  - integrator Newton or Runge-Kutta;
  - `from_deg`, `to_deg`, `by_deg`, and `use_optimal_angles`;
  - the limits: max diverted course, max course angle, max search angle,
    max true wind, max apparent wind, max swell, max latitude, wind
    against current;
  - tack, jibe and sail-change seconds;
  - up-, down- and night-wind efficiency;
  - motor threshold and motor speed;
  - currents and inverted regions;
  - `step: Step::Fixed(s) | Step::FollowWater { min_s, max_s }`;
  - `boat: BoatModel::Sail(Boat) | Power(PowerProfile)`.
- `propagate(point, dt_s, cfg, weather) -> Vec<Candidate>`, ported from
  `Position::Propagate`, `RoutePoint` and `ConstraintChecker` at the
  pinned tag:
  - the heading fan (TWA both tacks for sail; 0–360° for power);
  - the polar speed and efficiencies;
  - the current added;
  - Newton or RK4 (`rk_step`);
  - penalties and the motor;
  - every constraint;
  - rejection counts per reason;
  - "fewer than 3 children: dropped".

- [ ] **Step 1: Failing tests:**
  - `flat_polar_uniform_wind_fans_24_headings`;
  - `rk4_equals_newton_in_uniform_wind`;
  - `rk4_differs_in_veering_wind`;
  - `current_adds_to_ground_speed`;
  - `tack_penalty_shortens_step`;
  - `motor_below_threshold`;
  - `each_constraint_rejects_and_is_counted` (one case per constraint);
  - `nan_wind_rejects_never_calm`;
  - `power_headings_all_round`;
  - port the upstream `Position_tests` cases that need no OpenCPN.
- [ ] **Step 2:** Port, file by file, keeping notices. Keep a table in
  `crates/isochrone/PORTING.md`: upstream function → Rust function, and
  anything changed, with why.
- [ ] **Step 3:** Make the tests pass.
- [ ] **Step 4: Commit** `Engine: propagate one point (classic Position::Propagate)`.

### Task A6: Isochrone merging: `IsoRoute` (`crates/isochrone`), the hard part

**Files:** `crates/isochrone/src/{ring.rs,merge.rs,reduce.rs}`.

**Interfaces — Produces:**
- Rings of points stored in a `Vec` with index links (no linked
  pointers, no global state). Each point keeps its parent's index from
  the previous isochrone.
- `merge(a, b, inverted_regions) -> MergeResult`: the classic union,
  ported from `IsoRoute.cpp` (skip lists, `Normalize`, intersection).
- `reduce_list(routes) -> Vec<IsoRoute>`, plus
  `reduce_close_points`.
- The per-isochrone cap: thin evenly to `max_points`.

- [ ] **Step 1: Failing tests:**
  - port every upstream `IsoRoute_tests` case at the pinned tag that
    runs without OpenCPN;
  - `two_overlapping_squares_union`;
  - `disjoint_rings_stay_two`;
  - `ring_round_an_island_gets_a_hole_when_inverted_regions_on`;
  - `hole_dropped_when_off`;
  - `self_crossing_ring_normalised`;
  - `merge_order_does_not_change_area_more_than_1e_9`;
  - `cap_thins_evenly`;
  - a property test (proptest, 500 cases): the merged area ≥ each
    input's area, and every input point is inside or on the result.
- [ ] **Step 2:** Port. Note in `PORTING.md` every place where the C++
  relies on pointer identity or on list order.
- [ ] **Step 3:** Make the tests pass.
- [ ] **Step 4: Commit** `Engine: isochrone merging (classic IsoRoute)`.

### Task A7: The run: `RouteMap` (`crates/isochrone`)

**Files:** `crates/isochrone/src/{run.rs,result.rs,budget.rs}`.

**Interfaces — Produces:**
- `route(req: &Request, weather: &dyn Weather, hazards: &dyn Hazards, ctl: &mut dyn Control) -> Result<Outcome, Error>`.
  - `Request`: start, end, departure in ms, `Config`, and the memory
    budget in bytes.
  - `Outcome`: the isochrones (each with its time), the best route (with
    a time, a course, speed, TWS, TWA, Hs and fuel at each point),
    warnings, and the per-reason counts.
  - The outcome is `Reached`, or `ForecastEnded { short_by_nm, at_ms }`,
    or `Blocked { step, reasons }`.
  - `Error` is `Cancelled` (keeps the partial isochrones) or `TooBig`.
- The time step:
  - `Step::Fixed` is the classic `DetermineDeltaTime`: 10% within 40 nm
    of the start and end, at least 60 s, and a first step of 0.1 × dt;
  - `Step::FollowWater` is Task A9.
- `trait Hazards` (`check_segments`, `mask`), mirroring the design's G17
  shape. `NoHazards` is for reference runs.
- `Work`: counts of candidates tried and points merged (design §7.4).

- [ ] **Step 1: Failing tests:**
  - `uniform_wind_flat_polar_is_great_circle_within_0_1_percent` (design
    §9.3);
  - `dead_upwind_45_deg_polar_is_sqrt2_longer`;
  - `forecast_end_stops_and_says_short_by`;
  - `blocked_reports_reasons`;
  - `cancel_returns_partial_isochrones`;
  - `budget_stops_with_too_big_not_panic` (a tiny budget);
  - `progress_called_every_step_and_within_2000_candidates`;
  - `work_counts_are_deterministic` (two runs give equal counts).
- [ ] **Step 2:** Port, then make the tests pass.
- [ ] **Step 3: Commit** `Engine: a whole run (classic RouteMap)`.

### Task A8: Scenarios, golden files and the comparison (`crates/golden`, `scenarios/`, `golden/`)

**Files:**
- `scenarios/*.json` (design §9.2, about 20);
- `scenarios/README.md`;
- `tools/make-wgrid/`: a small Rust binary that writes the synthetic
  winds as `.wgrid`;
- `testdata/wgrid/`;
- `crates/golden/`, the comparison as a test;
- `golden/*.json`;
- `.github/workflows/regenerate-golden.yml` (manual: builds `reference/`
  in a pinned Ubuntu image with `libwxbase3.2-dev`, runs every scenario,
  and opens a PR).

**Weather for both sides is a `.wgrid`**, never GRIB (my call; design
§9.1 and §10.1 say so):
- the runner and the Rust tests read the same numbers;
- the routing repo needs no GRIB reader, even in tests.

The real NOAA cut-outs and the upstream
`ci/testdata/irish-sea-uniform-wind.grb` are turned into `.wgrid` once,
by hand, with a converter. The converter can live in `dhruva-weather`
as `tools/grib2wgrid` and use its GRIB crate. Its output is committed
here with its source noted in `testdata/README.md`.

Scenarios:
- uniform wind from 8 directions;
- a veering wind;
- a speed gradient;
- a light-wind hole;
- a cross current;
- the irish-sea file;
- a coastal and an ocean NOAA case, if a multi-step cut-out can be made
  from files already fetched; otherwise mark them "to add" and ask the
  user before downloading;
- each with Newton and RK4;
- penalties, motor, inverted regions and a binding max-wind limit;
- a boat with two polars;
- a flat 7 kn "power" polar with headings 0–180 by 10.

Every golden scenario uses `Step::Fixed`.

Comparison (design §9.3):
- the arrival time within max(1% of the passage, 10 min);
- the track within max(0.5 nm, 1% of the length), by Hausdorff
  distance;
- each isochrone within max(1 nm, 1% of its distance from the start),
  with its area within 2%;
- an equal number of isochrones;
- a failure names the scenario and the first step that diverged, and
  writes both rings to `target/golden-diff/`.

- [ ] **Step 1:** Write the scenario schema, then `make-wgrid`, then the
  scenarios.
- [ ] **Step 2:** Run the runner locally to make `golden/*.json`.
  - Each file names the upstream commit, the compiler and its version,
    and the flags.
  - Commit them.
- [ ] **Step 3:** Write the comparison test. Run it.
  - Fix differences in the port, never by widening a tolerance.
  - A difference that turns out to be an upstream bug is kept as upstream
    in the reference comparison. Write it in `PORTING.md`, with a
    separate `fixed_upstream_bug_*` test if the port fixes it behind a
    flag.
- [ ] **Step 4: Commit** `Golden: scenarios, reference outputs and the comparison`.

### Task A9: The safety mask, the distance grid and the step that follows the water

**Files:**
- `crates/isochrone/src/{mask.rs,follow_water.rs}`;
- `crates/isochrone/src/fake_hazards.rs` (behind the `test-hazards`
  feature).

**Interfaces — Produces:**
- `Mask` (open, land or check, 2 bits a cell) as `Hazards::mask` returns
  it.
- `DistanceGrid::from_mask`: the distance to the nearest land or check
  cell, computed in one pass. Bounded by the mask's own cap of 4 million
  cells.
- `FakeHazards`, from a GeoJSON file of land, depth areas (with
  `drval1_m`) and point dangers:
  - classes are land, shallow, unknown and clear, worst first;
  - plus the first failing point;
  - plus the base-map rule (2 nm clearance, unknown), as G17 describes.
- In `run.rs`: two passes, so segments whose cells are all open skip
  `check_segments`. Batches are at most 10,000.
- `Step::FollowWater`: dt = 0.5 × d / v, held to [min, max], with the
  classic start and end rule on top. Headings go every 5° where d is less
  than two longest steps' sailing (design §3.3).

- [ ] **Step 1: Failing tests** (design §9.4):
  - `channel_0_3_nm_found_with_follow_water_missed_with_fixed_1h`;
  - `first_steps_near_harbour_under_20_min`;
  - `open_water_fewer_steps_than_fixed_1h_arrival_within_1_percent`;
  - `shoal_shallower_than_depth_avoided`;
  - `unknown_kept_and_listed`;
  - `unknown_avoided_with_setting`;
  - `islet_hit_even_inside_open_looking_cells`;
  - `base_map_coast_gets_2_nm`;
  - `final_route_check_names_first_failing_point`.
- [ ] **Step 2:** Make the tests pass.
- [ ] **Step 3: Commit** `Engine: safety mask and a step that follows the water`.

### Task A10: Trips, stops, via marks and gates (`crates/trip`)

**Files:** `crates/trip/src/{lib.rs,via.rs,gate.rs,sun.rs,thin.rs}`.

**Interfaces — Produces:**
- `Trip { start, departure_ms, waypoints: Vec<Waypoint>, end }`.
- Each waypoint is one of:
  - `Stop { at, stay_s | leave_at_ms }`;
  - `PassThrough(at)`;
  - `Round { mark, side: Port | Starboard, clearance_nm }`;
  - `Between { a, b, clearance_nm }`.
- `plan(trip, ...) -> TripOutcome`: legs routed in turn (design §8.5).
  - `Round` adds a no-go circle for the legs before and after the mark.
  - Its gate runs from the circle's edge, on the passing side, square to
    the mean of the course in and the course out. It is 20 nm long, cut
    at the first land.
  - A leg ends at the first crossing in the right direction.
  - `Between` is the segment between `a` and `b`, less the clearance at
    each end.
- Sun times come from a NOAA-algorithm port in `sun.rs`, used for the
  night warnings and for the classic night efficiency.
- Memory: legs already routed keep their route and isochrones thinned to
  500 points each.
- The draft-shaped output: the thinned route (one point per course change
  over 10° or per 6 h, plus every stop and via point), with point names,
  notes and ETAs as in stage 4 Task 26.

- [ ] **Step 1: Failing tests** (design §9.4):
  - `two_legs_with_12h_stay_equal_two_runs`;
  - `leave_at_before_arrival_leaves_on_arrival_and_warns`;
  - `pass_through_point_hit_exactly`;
  - `round_to_port_keeps_side_and_clearance_against_the_wind`;
  - `gate_never_crossed_wrong_way`;
  - `between_crossed_between_ends`;
  - `gate_cut_at_land`;
  - `leg_past_forecast_not_routed`;
  - `night_arrival_warned`;
  - `sun_times_match_noaa_table` (3 places, 2 dates);
  - `thinned_route_keeps_stops_and_vias`.
- [ ] **Step 2:** Make the tests pass.
- [ ] **Step 3: Commit** `Trips: stops, via marks, gates and night warnings`.

### Task A11: Power-boat routing end to end

**Files:**
- `crates/isochrone/src/boat_speed.rs`;
- `crates/trip` (fuel per leg).

- [ ] **Step 1: Failing tests** (design §9.4):
  - `wave_table_halving_above_2m_skirts_3m_band_when_shorter`;
  - `head_sea_limit_never_broken`;
  - `fuel_equals_hours_times_burn`;
  - `reserve_warning_at_right_amount`;
  - `no_wave_field_runs_and_notes_no_wave_loss`.
- [ ] **Step 2:** Make the tests pass.
- [ ] **Step 3: Commit** `Power: wave and wind tables, limits and fuel`.

### Task A12: Work counts in CI and the wasm build

- [ ] **Step 1:** Write `golden/work.json`: the work counts per scenario.
  The comparison test fails when a count rises over 10%, unless
  `golden/work.json` is updated in the same change.
- [ ] **Step 2:** Check that `cargo build --target wasm32-wasip2` passes
  for `polar`, `isochrone` and `trip`. Add a test that no
  `std::time` or `std::thread` is used in them, by grep in CI.
- [ ] **Step 3:** Time the three design §7.2 cases natively on the
  laptop. Write the times in the spike notes; they are only a guide.
- [ ] **Step 4: Commit** `CI: work counts and the wasm build`.

---

## Part B: what waits for stage 4 (Tasks 21–26) and the weather plan's Part B

Part B is built on a branch cut from the stage 4 branch once Tasks 21–26
are in. The field store and chart time from the weather plan's Part B
(B1, B2) must also be there.

### Task B1: The `chart-query` service (in `dhruva-nav`)

**Files:**
- `crates/dhruva-engine/src/plugins/chart_query.rs`;
- in `crates/dhruva-charts` and `crates/dhruva-s52`: segment tests
  against `LNDARE`, `DEPARE`/`DRGARE` (`DRVAL1`), point dangers (`UWTROC`,
  `WRECKS`, `OBSTRN`, soundings), CM93 land and depth, coverage
  (`M_COVR`), and the base map.

**Interfaces — Produces:** G17 as stage 4 shaped it:
- `check-segments` with options (min depth, clearance), returning a
  class and the first failing point;
- `safety-mask`;
- `safety-depth-m`.

Rules:
- the finest chart covering each part decides (design §6.3);
- water covered only by the base map is `unknown`, and its land gets a
  2 nm clearance;
- worst class first;
- work runs on the plugin worker pool with its CPU budget, never under
  `core`, never on an alarm path.

- [ ] **Step 1: Failing tests:**
  - `harbour_cell_beats_general_cell`;
  - `drying_area_is_shallow`;
  - `wreck_within_clearance_is_shallow`;
  - `raster_only_area_is_unknown_never_clear`;
  - `base_map_land_gets_2_nm`;
  - `mask_open_only_where_all_charted_and_deep`;
  - `10001_segments_refused`;
  - `mask_over_cap_refused`;
  - `busy_budget_returns_busy_not_wrong`;
  - `alarm_not_delayed_while_chart_query_floods` (the stage 4 §6.7
    pattern).
  - Real-ENC tests are `#[ignore]` unless `DHRUVA_TEST_ENC` is set.
- [ ] **Step 2–4:** Make the tests pass.
- [ ] **Step 5: Commit** `Charts: chart-query land and depth checks for plugins`.

### Task B2: Plugin skeleton, manifest and the wasm check

**Files:**
- `crates/plugin/`;
- `plugin.toml`.

The manifest (design §11): id `org.dhruva.routing`; permissions
`fields-read`, `chart-query`, `routes-read`, `position`, `propose` and
`files`; no `network`; 256 MiB memory and 64 MiB storage.

- [ ] **Step 1:** Write the plugin skeleton and the manifest.
- [ ] **Step 2:** In the stage 4 testkit, run the uniform-wind scenario as
  the component. Its output must be bit-identical to the host run
  (Review Focus 5).
- [ ] **Step 3:** CI checks the component with `wasm-tools`.
- [ ] **Step 4: Commit.**

### Task B3: Weather from fields

- [ ] Write `FieldWeather`, built on `fields.read-grid`, copied once per
  run. It picks the dataset as design §4.1 says, with the publisher
  choice shown. It reacts to `fields-changed` and `field-replaced` with
  "Compute again?".
- [ ] **Tests:** in the testkit, with fake fields.

### Task B4: Panel, layers, drafts and trips UI

Each item below is tested in the testkit, in both sizes.

- [ ] The panel and settings page, sail and power (design §8.1).
- [ ] Progress and Cancel.
- [ ] Isochrones and the route as timed layers (Task 25).
- [ ] The result as data tables and charts (G18).
- [ ] Gates and circles drawn as soon as they are set.
- [ ] Save as route through `propose-route` with named points and ETAs
  (Task 26), or one draft per leg.
- [ ] The last result kept in the folder.

### Task B5: Release workflow and signing

As weather Task C4:
- the build is reproducible, the package is signed with the routing
  repo's own minisign key, and the key lives in a GitHub environment that
  needs the user's approval;
- **a release is blocked unless the golden comparison passes** in the
  release run.

This waits for the user to create the GitHub repo.

### Task B6: Measure on the reference tablet (needs the user's device)

- [ ] Run the three design §7.2 cases on a Snapdragon 680 or Unisoc T606
  tablet with 4 GB.
- [ ] If a case misses its target by more than 2×, take it back to the
  design (design §7.2).
- [ ] Measure the safety mask's cost near a coast with ENCs loaded.

---

## Order and parallel work

- **Order:** A1 first. Then A2 (the spike) runs beside A3 and A4. After
  those come A5, A6 and A7 in order, then A8. A9, A10 and A11 follow A7.
  A12 comes last.
- **Part B:** B1 can start as soon as stage 4 Task 21's G17 shape is in.
  B2–B5 need stage 4 Tasks 21–26 and the weather plan's Part B.
- **Blockers for the user:**
  - the GitHub repo (B5);
  - a reference tablet (B6);
  - any new download of NOAA test data (A8).

## Self-review notes

- **Design coverage:**
  - §3.1, §3.2 → A2, A5–A7;
  - §3.3 → A9;
  - §4 → B3;
  - §5.1 → A4;
  - §5.2 → A4, A11;
  - §6 → A9, B1;
  - §7 → A7, A12, B6;
  - §8 → A10, B4;
  - §9 → A8, A9–A11;
  - §10 → A1, A12, B5;
  - §11 → B2;
  - §12 → stage 4 Tasks 21–26 and B1.
- **Changed from the design:** scenario weather is a `.wgrid` file, not
  GRIB (A8). Design §9.1 and §10.1 already say so (updated with this
  plan).
