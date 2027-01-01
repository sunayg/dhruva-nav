# Waiting at anchor Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:executing-plans, task by task, failing test first.

**Goal:** Routing may plan a wait at anchor where that arrives sooner.

**Architecture:** The rounds run as today. Only if that route is slow, short or
missing because of the wind or a limit, they run once more with waits allowed
as a move in the search; the better answer is kept. A wait splits the way into
pieces, each straightened and mended by itself; the proof sails all pieces in
order and checks every anchorage.

**Tech stack:** Rust, dhruva-routing (`crates/isochrone`, `passage`, `trip`, `plugin`).

**Spec:** `../specs/2027-01-01-waiting-at-anchor-design.md`

## Global constraints
- Off at first. With it off no result changes by a bit. `Deepest to anchor` 15 m at first, 3 to 50, step 1.
- A wait is 30 minutes or more, in charted depth from the safe depth to the deepest, clear at the safe depth within max(distance off, 5 × deepest) metres.
- Never on unknown depth, the base map, over a wind or wave limit, or past the forecast's end. No plugin API change.
- No chart files or danger positions in the repository. SPDX header on new files.
- Only `prove` lets a route out of `crates/passage`.

## Review focus
- A wait whose mask cell passes but whose place does not: refused by the proof, never shown.
- A gale or the forecast's end in the middle of a wait: no such wait.
- Boards to the anchorage take longer than searched: the wait gets shorter, and goes if under 30 minutes.
- Memory: hours × cells. Bounded by the first route's arrival and the budget; running out keeps the first route.
- Route points and over-limit leg numbers after a wait still match.

### Task 1: the search, the pieces and the proof (`isochrone`, `passage`)

**Files:** create `crates/passage/src/anchor.rs`; change `isochrone/src/{config,result}.rs`, `passage/src/{search,strip,proof,rounds,lib}.rs`; test `crates/passage/tests/anchor.rs`.

**Produces**
- `Config.anchor_deepest_m: Option<f64>` (`None`: never anchors; ignored for a power boat).
- `RoutePoint.anchored: bool`: a wait is two points at one place, the arrival, then the leaving with `anchored` true. The first has `leg: None`.
- `Track.waits: Vec<Wait>`, `Wait { point: usize, leave_ms: i64 }`.
- `Chart::may_anchor(at, deepest_m) -> bool`: masks only. The cell is open at the safe depth, and its cell in a second mask (`min_depth_m: deepest`, clearance 0) is `check`. Read through the same kept blocks.
- `Chart::anchorage(at, deepest_m) -> Result<bool, Stop>`: exact. Clear at the safe depth with the swing clearance, and `shallow` at the deepest with clearance 0 and not from the base map.
- `prove_with(points, waits, …)`; `prove` calls it with none. At a wait: leaves at max(arrival, `leave_ms`), no helm, weather looked at every 15 minutes, `anchorage` asked. New `Unproved::NoAnchor { at }`.

**Rules for the builder**
- Search: a taken point gives a child at its own place one hour later, before the calm check, if `steps.anchor_deepest_m` is set, `judge.may_anchor(place)` (sketch: within 10 nm of closed cells), and `Motion::look` is neither an error nor `over` at 0, 30 and 60 minutes. Such a point and all after it are kept for each hour (as `strong` is). Consecutive waits are one in `trace`.
- `Steps.before_s`: a point whose score is not under it is dropped. Set from the first route's weighed arrival.
- The second run starts when the first is not proved and the wind, a limit or the forecast stopped it, or when a leg of it makes under 1.5 kn over the ground or under 0.6 of its speed through the water.
- Pieces: `shape` takes its leaving time and its goal line (only the last piece has the line). A piece that is `Cut` ends the route there.
- After the proof, each wait is tried 30 and then 15 minutes shorter (not under 30) and kept if the whole route is proved and arrives sooner.
- `NoAnchor` shuts that place for anchoring (0.1 nm round, wider when repeated), not for sailing.

**Tests** (`tests/anchor.rs`, made-up charts with a shallow bank; wind and tide by formula)
- [ ] `waits_out_a_foul_tide`: 4 kn of wind, tide turning each 6 h at 2.5 kn. Arrives sooner than without, at least one wait ≥ 30 min, both chart rules hold at the place by the exact check.
- [ ] `reaches_what_the_tide_makes_impossible`: without: not reached; with: reached.
- [ ] `no_wait_where_it_is_too_deep`, `…_on_unknown_depth`, `…_with_a_rock_in_the_swing`, `…_in_a_gale`: no wait at such a place or time.
- [ ] `good_wind_is_the_same_route`: equal points and times with the setting on and off, and no second run in the tally.
- [ ] `the_forecast_ends_in_a_wait`: `ForecastEnded`, never an arrival.
- [ ] `points_and_legs_match_after_a_wait`.
- [ ] `off_is_off`: `golden_bits` unchanged.

### Task 2: the trip and the plugin (`trip`, `plugin`)

**Files:** change `trip/src/{plan,thin,lib}.rs`, `plugin/src/{job,boat_limits,text,layers,drafts}.rs`, `plugin/src/panel/{boat,details,results}.rs`, `tools/trip-timer`.

**Produces**
- `BoatLimits.anchor: bool` (false), `anchor_deepest_m: f64` (15). `RunSpec.anchor: Option<f64>`, missing in old plans reads as none; a change of it counts in `differ`.
- Draft: a wait is a `stop` point named "Anchor" with `stay_s`.
- Text: "Use anchor", "Deepest to anchor", "At anchor", "Anchor, under 15 m deep", "Check the bottom and no-anchoring areas on the chart."
- Chart: a mark with "Anchor 4 h". Result: figure "At anchor", and one row for each wait with from and to.
- Timer: `--anchor M`.

**Tests**
- [ ] The switch and the depth are kept for each boat, hidden for the motor boat, and survive a restart; an old file loads.
- [ ] A route with a wait: figure, rows, mark, draft stay; times under way and motor hours leave the wait out.
- [ ] Every panel passes `fit` with six waits; the page is one the app takes (kit).

### Task 3: review and real runs
- [ ] Fresh review of the whole diff for a route that could anchor or pass where it must not.
- [ ] Timer: real GFS trips with and without; the strong tide trip on real charts on the desktop.
- [ ] Emulator list to the coordinator.
