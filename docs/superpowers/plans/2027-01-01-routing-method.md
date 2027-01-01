# Routing method: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the isochrone search in the Routing plugin with "sketch the trip, then read and check the charts only along it", with tacks that are drawn and checked, and wind and wave limits for each boat.

**Architecture:** A new crate `crates/passage` in dhruva-routing takes the same request, weather, hazards and control as `isochrone::run::route` and gives the same `Outcome`, so `crates/trip` changes one call. It gets boat speed, currents, waves and weather from `crates/isochrone` through a small new public module. Nothing leaves the crate as a found route except through one function that checks every leg.

**Tech Stack:** Rust 2024, wasm32-wasip2, `libm`. No new outside crates.

**Spec:** `docs/superpowers/specs/2026-12-31-routing-method-design.md` (called "design"). Repository: dhruva-routing, branch `claude/project-thread-eaw2lh`.

**Guide, not source:** the test program at dhruva-routing commit `bab5478`, folder `scratch-search/` (a copy is in `/home/claude/scratch-search`). It shows what works. Write the code fresh, with tests first.

## Global Constraints

- GPL-3.0-or-later SPDX header on every source file. No chart files and no positions of real dangers in the repository.
- Engine crates: no clock, threads, random numbers, `std` trig/exp/log/pow or fused multiply-add (`libm` instead). No iteration over a `HashMap`/`HashSet` may affect a result. `crates/golden/tests/no_host_only.rs` covers `passage` too.
- Same inputs give the same route, on the host and in wasm.
- Never panic on input: NaN, infinity, empty or wrong-length answers end in a refused leg or a named reason.
- Units in names: `_nm`, `_kn`, `_deg` (true), `_m`, `_s`, `_ms`. 1 nm = 1852 m.
- Unknown water is never clear. Where it is allowed, `RoutePoint::depth_unchecked` is set.
- A leg is a great circle.
- The plugin API, the app and other plugins don't change. No existing text is reworded.
- Memory: the search holds at most 80 % of `Request::budget_bytes`, counted with `isochrone::budget::Budget`.
- Each task: failing test first, then code, then `cargo fmt --check`, `cargo clippy -p <crate> --all-targets -- -D warnings` and that crate's tests. The full suite runs in CI.

## Review Focus

1. A trip across 180° (Fiji to Samoa): a route the short way, longitudes −180…180 in the result. Task 3.
2. A start or end in a harbour the land map shows as land: still found, decided by the charts. Task 5.
3. A strait the coarse land map has closed (Dardanelles, Bosphorus): still tried. Task 2.
4. Start and end at the same place, or a few metres apart: reached at once, no division by zero. Task 3.
5. Flat calm, or wind that dies halfway, in a sailing boat with no motor: an honest "no route", not an endless search. Task 3.

## Files

| File in `crates/passage/src/` | What it does |
|---|---|
| `lib.rs` | `route(...)`, the rounds of sketch, strip and check |
| `land.rs` | the world land map: read, ask |
| `hint.rs` | the grid over the trip: land, closed cells, distance over water |
| `search.rs` | best-first search over place and time |
| `strip.rs` | chart blocks read when touched; is this leg open? |
| `water.rs` | can the sketch be followed by water? |
| `straighten.rs` | cut corners, move points |
| `tacks.rs` | tacks and gybes for a stretch that can't be held |
| `proof.rs` | the last pass: the only way to a found route |
| `fronts.rs` | lines of equal time from arrival times |

Also: `crates/isochrone/src/motion.rs` (new), `tools/make-landmap` (new), `tools/trip-timer` (new, outside the workspace), and in `crates/plugin`: `boat_limits.rs` (new), `panel/boat.rs`, `job.rs`, `text.rs`.

---

### Task 1: Ask the boat model one leg at a time

**Files:** Create `crates/isochrone/src/motion.rs`; modify `crates/isochrone/src/lib.rs`; test `crates/isochrone/tests/motion.rs`. First, merge `origin/main` and delete `scratch-search/`.

**Produces:**
```rust
pub enum Limits { Walls, Counted }          // over a wind/wave limit: refuse, or report
pub struct Motion<'a> { /* cfg, weather, limits */ }
pub struct Sea { pub tws_kn: f64, pub twd_deg: f64, pub hs_m: Option<f64>,
                 pub current_kn: f64, pub over: bool, /* private: WeatherData, t_ms */ }
pub struct Made { pub heading_deg: f64, pub cog_deg: f64, pub sog_kn: f64, pub stw_kn: f64,
                  pub twa_deg: f64 /* signed, + = wind on starboard */, pub polar: Option<usize>,
                  pub motor: bool }
pub enum Refusal { NoWind, OverLimit, OutsideRange, NoSpeed, Latitude, PowerLimit }
pub struct Sailed { pub arrival_ms: i64, pub turns: u32, pub over_s: f64, pub max_tws_kn: f64,
                    pub max_hs_m: Option<f64>, pub over_at: Option<(LatLon, i64)>, pub end: Helm,
                    pub motor_s: f64 }
pub enum LegEnd { Done(Sailed), Turned { at: LatLon, time_ms: i64, so_far: Sailed }, Refused(Refusal) }
pub struct Helm { pub twa_deg: Option<f64>, pub polar: Option<usize> }   // what it was last sailing on
impl<'a> Motion<'a> {
  pub fn new(cfg: &'a Config, weather: &'a dyn Weather, limits: Limits) -> Motion<'a>;
  pub fn look(&self, at: LatLon, t_ms: i64) -> Result<Sea, Refusal>;
  pub fn head(&self, sea: &Sea, heading_deg: f64, helm: Helm) -> Result<Made, Refusal>;
  pub fn hold(&self, sea: &Sea, course_deg: f64, helm: Helm) -> Result<Made, Refusal>; // crabs against current
  pub fn best_vmg(&self, sea: &Sea, toward_deg: f64, starboard: bool) -> Option<Made>;
  pub fn leg(&self, from: LatLon, to: LatLon, depart_ms: i64, slice_s: f64, helm: Helm) -> LegEnd;
  pub fn top_speed_kn(&self) -> f64;        // polar maximum (or cruise/motor) plus nothing for current
  pub fn turn_s(&self) -> f64;              // cfg.tacking_time_s, or 60 if it is 0
}
```
It wraps the crate's own `read_weather`, `best_polar_and_boat_speed` and `power_boat_speed`; it holds no second copy of the boat. The polar's range is `cfg.from_deg..=cfg.to_deg` with 2° of grace in `leg`; power boats and a boat with `use_motor` have no range. `leg` reads the weather at the start of each slice and reports `Turned` at the first slice that can't be held. A change of side between slices or from `helm` costs `turn_s`.

- [ ] Tests (uniform wind from `isochrone::wgrid::Grid::uniform`-style helpers used in `tests/`), each failing first:
  - `same_speed_as_propagate`: for 26 headings, `head().sog_kn × 1 h` equals the matching child distance of `propagate` within 1e-6 nm, with and without 2 kn of current.
  - `dead_upwind_is_outside_range`; `forty_degrees_is_inside`.
  - `hold_keeps_the_course_in_a_cross_current`: |cog − course| < 0.1°.
  - `a_leg_ends_where_the_wind_turns`: wind veers 60° after 1 h; `Turned` with `time_ms` within one slice of 1 h.
  - `a_tack_costs_a_minute`: helm on port, leg on starboard: 60 s later than with a starboard helm.
  - `over_the_limit_is_refused_or_counted`: 35 kn against 30: `Walls` refuses; `Counted` gives `over_s` equal to the leg's time.
  - `no_wind_and_nan_are_refused`.
- [ ] Implement; fmt, clippy, tests; commit "Isochrone: ask the boat model for one leg".

### Task 2: The land map and the grid over a trip

**Files:** Create `crates/passage` (add to workspace and to `no_host_only.rs`), `src/land.rs`, `src/hint.rs`, `data/land.bin`, `tools/make-landmap`, `data/README.md` (source, licence, command).

**Produces:**
```rust
pub struct Land; impl Land { pub fn world() -> &'static Land; pub fn is_land(&self, cell_deg: Res, row: u32, col: u32) -> bool }
pub enum Res { Fine /* 0.02° */, Coarse /* 0.1° */ }
pub enum Hint { Water, Land, Closed }
pub struct HintGrid { .. }
impl HintGrid {
  pub fn over(start: LatLon, end: LatLon, grow: f64) -> HintGrid;   // Fine when it fits 4,000,000 cells
  pub fn cell(&self, p: LatLon) -> Option<u32>;  pub fn centre(&self, c: u32) -> LatLon;
  pub fn close(&mut self, c: u32);  pub fn reopen_all(&mut self);
  pub fn measure(&mut self, start: LatLon, end: LatLon);            // distances, after any change
  pub fn to_end_nm(&self, p: LatLon) -> f64;                        // over water; infinity if none
  pub fn to_closed_nm(&self, p: LatLon) -> f64;
  pub fn within(&self, route: &[LatLon], width_nm: f64) -> Strip;   // Strip::holds(p), Strip::edge(p)
  pub fn bytes(&self) -> u64;
}
```
A cell is land **only if all of it is land**, at both sizes: a doubt is water, and the charts decide. Longitudes run on past ±180 inside the grid. The map is made from dhruva-nav's `crates/dhruva-charts/data/naturalearth/basemap_low.shp`, rows run-length coded, at most 2 MB. The cells at and next to the start and end count as water.

- [ ] Tests: `known_places` (Delhi land, mid-Arabian-Sea water, Panama isthmus closed: no water path of under 1,000 nm from 9.6 N 79.9 W to 8.7 N 79.6 W); `straits_are_open` (Gibraltar, Dardanelles, Bosphorus, Great Belt, Hormuz have a water path at `Fine` and at `Coarse`; if the source coast itself closes one, list it in `data/open.txt` as cells to open and say so); `distance_goes_round` (Mumbai to Chennai with Palk Strait closed is 1,350–1,600 nm); `box_over_180` (17.8 S 177.4 E to 13.8 S 171.8 W is under 800 nm); `same_answer_twice`; `file_under_2_mb`.
- [ ] Implement; fmt, clippy, tests; commit "Passage: a world land map, as a hint".

### Task 3: The search, on open water

**Files:** `src/search.rs`, `src/lib.rs`; test `tests/open_water.rs`.

**Consumes:** `Motion`, `HintGrid`. **Produces:**
```rust
pub struct Track { pub points: Vec<LatLon>, pub depart_ms: i64, pub arrival_ms: i64, pub cost_s: f64 }
pub trait Judge {                                   // what may be sailed
  fn maybe(&mut self, from: LatLon, to: LatLon) -> bool;      // cheap; asked when a point is made
  fn sure(&mut self, from: LatLon, to: LatLon) -> Verdict;    // asked only when the point is taken
}
pub enum Verdict { Open, Shut { at: LatLon, land: bool }, Stop(Stop) }
pub enum Stop { Cancelled, TooBig { needed_bytes: u64, limit_bytes: u64 }, NoAnswer }
pub enum Found { Track(Track), None { nearest_nm: f64, reached: Vec<u32>, forecast_ended: bool }, Stopped(Stop) }
pub struct Steps { pub longest_nm: f64, pub shortest_nm: f64, pub near_land_nm: f64, pub heading_step_deg: f64 }
pub fn search(motion: &Motion, hint: &HintGrid, goal: &End, start: LatLon, depart_ms: i64, helm: Helm,
              steps: &Steps, strict: bool, judge: &mut dyn Judge, watch: &mut dyn Watch) -> Found;
pub trait Watch { fn taken(&mut self, at: LatLon, time_ms: i64, to_go_nm: f64) -> bool /* stop? */; fn bytes(&mut self, held: u64) -> bool; }
```
Rules, from design §4 and `new.rs` in the guide:
- Order by `time so far + penalty + to_end_nm / top_speed_kn`. Ties by the number of the point, so the order is fixed.
- Step length: half the distance to closed cells, between `near_land_nm` and `longest_nm`, and never over half the distance to start or end (at least `shortest_nm`).
- One best point for each cell of half a step, at a power-of-two level. With current of 1 kn or more anywhere in the box (`Steps` gets it from a scan of the weather), also one for each hour.
- Each step uses the wind at its start, then again at its middle. With `strict`, a step whose middle or end can't be held is tried at ½ and ¼, else dropped.
- A change of side costs `turn_s`.
- Headings every `heading_step_deg` over the polar's range on both sides, plus one toward the way over water.
- `Limits::Counted`: each hour over a limit costs six.
- Sketch steps: longest = trip / 40, headings every 10°. Fine: trip / 120, 5°, shortest 0.05 nm, near land 0.25 nm.

- [ ] Tests: `reaching_is_a_straight_line` (within 0.5 % of distance over speed); `beat_has_few_tacks` (25 nm dead upwind in 15 kn: at most 24 turns, arrival within 3 % of the best VMG time plus turns); `goes_round_a_closed_cell_wall`; `meets_the_wind_shift` (two wind zones where the longer way is faster); `across_180`; `same_place_is_reached_at_once` and `five_metres_apart`; `flat_calm_gives_up` and `wind_dies_halfway_gives_up` (each under 2 s in release, `Found::None`); `forecast_too_short_says_so`; `stops_when_told` (within 4,096 points); `same_track_twice`; `held_bytes_never_pass_the_budget`.
- [ ] Implement; fmt, clippy, tests; commit "Passage: search over place and time".

### Task 4: The charts along the strip

**Files:** `src/strip.rs`, `src/water.rs`; test `tests/strip.rs`, support `tests/common/charts.rs`.

**Produces:**
```rust
pub struct BlockCache(/* RefCell */);  impl BlockCache { pub fn new() -> Self; pub fn forget_near(&self, at: LatLon); pub fn bytes(&self) -> u64 }
pub struct KeptBlocks<'a> { pub inner: &'a dyn Hazards, pub kept: &'a BlockCache }   // impl Hazards; mask() remembered by exact request
pub struct Chart<'a> { .. }
impl<'a> Chart<'a> {
  pub fn new(hazards: &'a dyn Hazards, options: CheckOptions, avoid_unknown: bool) -> Chart<'a>;
  pub fn leg(&mut self, from: LatLon, to: LatLon, ask: bool) -> LegSays;   // Open, Shut{at, land}, NotAsked
  pub fn exact(&mut self, legs: &[Segment]) -> Result<Vec<SegmentCheck>, Stop>;  // wrong length = NoAnswer
  pub fn bytes(&self) -> u64;
}
pub fn follow(hint: &HintGrid, chart: &mut Chart, sketch: &[LatLon], from: usize) -> Result<Vec<u32>, Stop>; // hint cells to close
```
Blocks of 0.25° with 0.01° cells; where such a cell says `Check`, a 0.05° block of 0.001° cells. A cell still `Check` at 0.001° is shut unless the exact check opens it near the start or end (within 1 nm). `OpenUncharted` is open, or shut with `avoid_unknown`. No mask at all (`None`): every cell is `Check`. Blocks lie on fixed lines so the host's own kept masks are reused. Farther than 12 nm from hint land (plus a block) the strip answers `NotAsked` and the search goes on.

`tests/common/charts.rs` makes `TestCharts` (implements `Hazards`): the land map's coast plus seeded rocks (0.05–0.3 nm) and shoals (0.3–2 nm), counts calls, can answer short, busy or not at all, and has **separate** code `touches(&[LatLon]) -> Option<LatLon>` that walks each leg every 20 m.

- [ ] Tests: `only_touched_blocks_are_read`; `second_departure_asks_nothing_new`; `circles_of_a_mark_are_not_remembered_for_the_next_leg` (`KeptBlocks` under `WithCircles`); `a_short_answer_is_no_answer`; `closed_strait_closes_the_hint`; `a_winding_channel_stays_open` (0.1 nm wide, bends); `unknown_follows_the_switch`; `forget_near_asks_again`.
- [ ] Implement; fmt, clippy, tests; commit "Passage: read the charts only where a leg goes".

### Task 5: Rounds and the proof

**Files:** `src/proof.rs`, `src/lib.rs`; test `tests/proof.rs`, `tests/trips.rs`.

**Produces:**
```rust
pub fn route(req: &Request, weather: &dyn Weather, hazards: &dyn Hazards, ctl: &mut dyn Control) -> Result<Outcome, Error>;
pub struct Proved { /* private fields */ }                // only proof.rs can make one
pub enum Unproved { Chart { at: LatLon, class: SegmentClass, leg: usize }, NotSailable { at: LatLon, leg: usize }, Stop(Stop) }
pub fn prove(points: &[LatLon], depart_ms: i64, motion: &Motion, chart: &mut Chart) -> Result<Proved, Unproved>;
```
`prove` cuts legs so no two points are over 1 h apart, sails them in 300 s slices (`Motion::leg`), and sends **those same legs** to `Chart::exact`. `Finish::Reached` and a route in `Outcome` are built only from a `Proved`. Points carry `Leg` data, `depth_unchecked`, `tacked`, `jibed`, fuel and warnings as `isochrone::run` gives them.

Rounds: sketch; `follow`; new sketch until it can be followed (no way left: open all, go on without `follow`); fine search in a strip two sketch steps wide; prove. A chart failure reads the blocks there (`forget_near`), closes what failed and searches again. A strip is doubled when over 10 % of the route lies in its outer 15 %, or it arrives over 3 % later than the sketch. At most 8 rounds, then `Finish::Blocked`.

- [ ] Tests: `nothing_unproved_gets_out` (a `Judge` that says open to all, charts with a rock on the line: the result goes round or is `Blocked`, never touches); `harbour_the_hint_calls_land`; `closed_strait_goes_round`; `rock_far_from_land_is_found_by_the_proof`; `charts_never_answer` and `charts_answer_short` (no route); `charts_change_halfway` (a rock appears before the proof); `legs_are_an_hour_at_most`; `thirty_random_trips_touch_nothing` (seeds 1–30, 10–300 nm, by `touches`).
- [ ] Implement; fmt, clippy, tests; commit "Passage: only a checked route gets out".

### Task 6: Tacks, gybes and straightening

**Files:** `src/tacks.rs`, `src/straighten.rs`; test `tests/tacks.rs`, `tests/straighten.rs`.

**Produces:**
```rust
pub fn tack(from: LatLon, to: LatLon, depart_ms: i64, helm: Helm, motion: &Motion, chart: &mut Chart) -> Result<Option<Track>, Stop>;
pub fn mend(route: &[LatLon], depart_ms: i64, motion: &Motion, chart: &mut Chart) -> Result<Mended, Stop>;
pub enum Mended { Route(Vec<LatLon>), Shut { from: LatLon, to: LatLon } }
pub fn straighten(route: &[LatLon], depart_ms: i64, motion: &Motion, chart: &mut Chart) -> Result<Vec<LatLon>, Stop>;
```
`tack` tries 2, 4, 8 and 16 equal boards and boards that run until the chart closes (less 0.02 nm) or the other tack reaches the end, starting on either side; the soonest whose every board passes the exact check wins. `None` when none does: **never the line it was given**. `mend` joins neighbouring legs that can't be held into one stretch. `Shut` closes that stretch and a new round starts. Order: fine search, straighten, mend, prove. `straighten` never makes the arrival later and a changed route is mended again.

- [ ] Tests: `line_across_land_gives_none`; `channel_too_narrow_gives_none`; `steady_beat_up_a_channel` (25 nm, 3.2 nm wide, seven shoals, 15 kn ahead: proved, at most 30 turns); `dead_downwind_gybes`; `boards_end_at_the_chart`; `wind_turns_on_a_board`; `hormuz_wind_has_no_unsailable_slice`; `a_shut_stretch_starts_a_new_round`; `motor_goes_straight`; `straighten_is_never_later` (20 random routes); `no_wobble_on_a_reach` (at most 4 points on 100 nm open water).
- [ ] Implement; fmt, clippy, tests; commit "Passage: tacks and gybes, drawn and checked".

### Task 7: Strong tide, gates, power boats

**Files:** `src/search.rs`, `src/lib.rs`; test `tests/tide.rs`, `tests/gates.rs`, `tests/power.rs`.

`End::Line` is a goal: reached where a step crosses the line in the allowed direction (`isochrone::end_line::LineGeom::crossing`); the distance to go is to the line's nearest point. Settle strict steps in strong tide (design §5): the guide filled 160 MiB there. Measure points and bytes for `strict` on and off; if on can't meet the budget, keep it off in current of 1 kn or more, where `mend` repairs the route, and write the numbers in `docs/DECISIONS.md`.

- [ ] Tests: `waits_for_the_tide_by_going_slower_round` (strait with 4 kn turning every 6.2 h: never more than 1 % later than the classic search at any of 4 leaving times); `tide_stays_in_budget` (128 MiB); `every_tide_leg_can_be_sailed`; `gate_is_crossed_the_right_way`; `mark_is_rounded` through `trip::plan`'s wrappers; `power_boat_goes_straight_and_counts_fuel`; `power_boat_slows_in_waves`; `motor_sailer_motors_in_a_calm`.
- [ ] Implement; fmt, clippy, tests; commit "Passage: tide, gates and motor boats".

### Task 8: Lines of equal time, progress, cancel, memory

**Files:** `src/fronts.rs`, `src/lib.rs`; `crates/plugin/src/{fronts,layers,progress}.rs` as needed; test `tests/fronts.rs`.

From the first arrival in each hint cell, `fronts(arrivals, every_s) -> Vec<Isochrone>`: for each time, the edge between cells reached before and after it, as smoothed lines; edges made only by the strip's or the map's limits are left out. About 12 to 40 lines a trip, on whole hours. `Control::isochrone` gets each once, in order of time; `best_so_far` the track to the nearest point, at most twice a second of work (by points taken, not a clock). `progress.fraction` never falls. `nm_to_go` is over water.

- [ ] Tests: `lines_are_in_order_and_do_not_cross`; `no_line_along_the_strip_edge`; `open_water_line_is_an_arc` (within 5 % of the right distance from the start); `progress_never_goes_back` over a run with three sketches; `cancel_is_quick` (at most 4,096 points or one chart call after); `too_big_is_said` (`Error::TooBig`, no route).
- [ ] Implement; draw one trip's lines to a picture and look at it; fmt, clippy, tests; commit "Passage: search lines and progress".

### Task 9: Limits for each boat

**Files:** Create `crates/plugin/src/boat_limits.rs`; modify `panel/boat.rs`, `job.rs`, `text.rs`, `panel/results.rs`, `panel/details.rs`, `layers.rs`, `docs/ui-strings.md`; tests beside the existing panel tests.

**Produces:**
```rust
pub struct BoatLimits { pub most_wind_kn: f64, pub highest_waves_m: f64 }   // default 30.0, 4.0; held to 10–60 and 0.5–15
pub fn load(files: &dyn Files, boat: &BoatSpec) -> BoatLimits;  pub fn save(files: &dyn Files, boat: &BoatSpec, l: BoatLimits) -> Result<(), String>;
// RunSpec gains: max_wind_kn: Option<f64>, max_waves_m: Option<f64>   (serde default: older plans still load)
// Summary gains: over: Option<Over { hours: f64, max_wind_kn: f64, max_waves_m: Option<f64>, at: Pos, at_ms: i64 }>, waves_unchecked: bool
```
Kept in `boat-limits.json` by boat (typical id, file name or motor). Rows on Your boat: "Most wind", "Highest waves". Result line first: "Over your limits for 4 h, up to 38 kn". Legs over a limit are drawn in the warning colour and dashed differently from "depth not checked". Waves are read whenever the forecast has them; "Use waves" decides only whether they slow the boat. With none: "Wave limit not checked". `passage::route` runs with `Limits::Walls` first; only if that finds no way, and not for a cancel, memory or a short forecast, again with `Limits::Counted`.

- [ ] Tests: `each_boat_keeps_its_own`; `unreadable_file_gives_the_usual_and_says_so`; `old_plan_still_loads`; `goes_round_the_storm_under_30`; `no_way_under_the_limit_says_where`; `over_limit_is_never_a_plain_result`; `no_wave_forecast_is_said`; `use_waves_off_still_keeps_the_limit`; `both_sizes` panel snapshots as the existing tests do.
- [ ] Implement; check the words with the ui-simplicity rules; fmt, clippy, tests; commit "Routing: wind and wave limits for each boat".

### Task 10: Switch over, and test for real

**Files:** `crates/trip/src/plan.rs`, `crates/trip/src/lib.rs`, `crates/plugin/src/job.rs`, `CHANGELOG.md`, `docs/perf-notes.md`, `docs/DECISIONS.md`, `README.md`; create `tools/trip-timer` (own workspace; from the guide's `host.rs`, `main.rs`, `scenarios.rs`); move `isochrone::run` behind feature `classic`, on for `golden` and as a dev-dependency only.

`trip::plan` calls `passage::route`. The second run with a retry step, `Capped` and `shut_off` go, with their settings. `run_batch` makes one `BlockCache` for all its runs. Trip tests that pin classic numbers get bounds (time within 1 %) or move to the golden crate; no test is dropped without the reason in the commit.

- [ ] `tests/yardstick.rs` in golden: on 20 test-chart trips of 20–150 nm the arrival is never over 1 % later than the classic search.
- [ ] `tests/many.rs`, `#[ignore]`, run in CI's release step: 200 random trips touch nothing, every 300 s slice sailable, arrival within 1 % of the last pass.
- [ ] `cargo tree -p routing-plugin` shows no `classic` feature; wasm and host digests match.
- [ ] Full suite green in CI; package built.
- [ ] Desktop, CM93: the six trips of design §3 and the six beats and runs; no slower than §3 by more than half; all clear.
- [ ] Emulator: Mumbai coast within 30 s, Chennai within 10 min, the two Newport trips, cancel, restart, both UI sizes, Day, Dusk and Night.
- [ ] Close PR 6 with the reason. Open the pull request when Sunay's standing word allows it.
