<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Routing plugin (stage 5, part 2): first draft, parked

Date: 2026-12-22. Status: **replaced by
`2026-12-22-routing-plugin-design.md`.** Kept for history only; read the
new design instead.

Was: **parked first draft, not for review yet.** The
user split stage 5 on 2026-12-22: the weather plugin is designed first
(`2026-12-22-weather-plugin-design.md`); routing is worked on after it, in
its own session. This draft keeps what was found so that work need not
start again. Expect it to change.

Builds on the main design §8 stage 5, the plugin system design
(`2026-12-21-plugin-system-design.md`, called "stage 4 §n"), the weather
plugin design, and the research notes
`2026-12-22-weather-and-routing-research-notes.md` (W2 is about
`weather_routing_pi`).

## 1. Decided so far

- Routing is a plugin in its own repo (for example `dhruva-routing`),
  GPL-3.0-or-later, because it ports OpenCPN's `weather_routing_pi`.
  (decided)
- It reads weather only from the engine's field store, which the weather
  plugin fills. (proposed here)
- Its result is a draft route a person approves. (decided, stage 4 §9.5)
- Repo setup, CI, pinning and signing follow the weather design §7.
- **Routing ships in 1.0**, with the plugin system and the weather
  plugin (decided by the user, 2026-12-22).

## 2. Routing plugin

### 2.1 What is ported, and from which version

`weather_routing_pi` "1.x" is not one code base today (W2 §8):
- Sean D'Epagnier's original repo is dead.
- The live repo, `rgleason/weather_routing_pi`, is at 1.52.4 (2026-12-19)
  and holds about 76,000 lines: the classic isochrone engine plus six newer
  engines (Quick, Quick2, Atlas, Meridian, Corridor, Wayfinder), chart
  safety code and a headless runner for the newer engines.
- The **classic isochrone algorithm** is also kept as a standalone library
  with no wx or OpenCPN dependency, `vendor/original-routing-engine/`
  ("port of catalogue v1.15.45.7", GPL-3.0; `Contour.cpp` 1,420 and
  `Engine.cpp` 2,457 lines).

**The reference is the classic algorithm as in
`vendor/original-routing-engine/`, pinned to one commit of
`rgleason/weather_routing_pi`** (my call; the commit is recorded in the
routing repo). It matches catalogue v1.15.45.7, it builds without OpenCPN,
so it can produce reference results in CI (§2.7), and it is the "1.x" most
sailors used. The newer engines are not ported.

Port scope, first release:

| Part | Source (W2 §2) | Ported |
|---|---|---|
| Isochrone propagation: headings by true wind angle `From`…`To` by `By` on both tacks, polar speed, current added, Newton (great circle) or Runge-Kutta step | `Position.cpp`, `RouteMap.cpp`, `RoutePoint.cpp` | Yes |
| Isochrone merging (polygon union with skip lists, `Normalize`, close-point reduction), inverted regions | `IsoRoute.cpp` | Yes: the hard part (W2 §3) |
| Adaptive time step near start and end (10% within 40 nm, at least 60 s) | `RouteMap.cpp` | Yes |
| Constraints: max true wind, max apparent wind, max swell, max latitude, max course angle, max diverted course, max search angle, wind against current | `ConstraintChecker.cpp`, `Position.cpp` | Yes |
| Tacking, jibing and sail-plan-change time penalties; upwind, downwind and night efficiency; motor below a speed threshold | `RoutePoint.cpp` | Yes |
| Polars: text tables (`TWA/TWS` header; space, `;`, `,` or tab), bilinear interpolation, best VMG angles; several polars per boat with cross-over by TWS/TWA (boat XML) | `Polar.cpp`, `Boat.cpp` | Yes; `.gz`/`.bz2` too |
| Land check | `RoutePoint::CrossesLand` (GSHHS) | Replaced by `chart-query` (§2.4) |
| Depth check | none in the classic plugin (W2 §4) | **New** (§2.4) |
| Weather input by plugin messages and pointers | `WeatherDataProvider.cpp` | Replaced by fields (§2.2) |
| Climatology, departure-time optimisation, cyclone avoidance, boundaries (OCPN Draw), "Anchoring", comfort routes, the newer engines | — | **Later** (main design §8) |
| Configuration dialogs, plotting, report windows | `RouteMapOverlay.cpp`, `WeatherRouting.cpp` and others | No: Dhruva's own panel and layers |

Defaults are the classic plugin's (W2 §3): time step 1 h, Newton, true
wind angles 40…160 by 10 (24 headings a point), max diverted course 120°,
max course angle 180°, max search angle 120°, max true and apparent wind
50 kn, max swell 20 m, penalties 0, motor off.

Licence notes: the port is GPL-3.0-or-later. Files ported from GPLv2+ or
GPLv3+ sources keep their notices; any Apache-2.0 SuperCPN code that is
ported keeps its notice (main design §8; W2 §1).

**Polars are not bundled.** The ~700 polar files in the OpenCPN repo carry
no licence (W2 §5). The user opens their own polar or boat file
(`files.pick-file`, copied into the folder). The routing repo ships only a
few polars written for the tests under its own licence, and the panel
links nowhere (no network for polars). Asking the polar collection's
authors for a licence is a later, optional step (my call).

### 2.2 How routing gets weather: through the field store

Plugins cannot call each other (stage 4 §7.3), and should not: the engine's
**field store** is the typed channel between them (stage 4 §7.3, §9.3).

- The weather plugin publishes fields; the routing plugin, with
  `fields-read`, lists them and copies what it needs **once per run** with
  `fields.read-grid(field, area, from, to)`. It then samples in its own
  memory, with the same bilinear-in-space, linear-in-time interpolation the
  reference uses.
- Routing needs wind (required), current (optional, on by the "Currents"
  setting) and significant wave height (for max swell). If two publishers
  offer the same quantity for the area, the routing panel shows a choice
  (stage 4 §7.5: "no silent winner"); the default is the newest run.
- **Area and time** read: the box around start and end, grown so the max
  diverted course can be reached (start–end distance on each side, at
  most 20°), from the departure time to the end of the forecast.
- **Fields are read in parts** (gap G1): the reply to any one host message
  is capped at about 1.9 MiB, so the host splits a `read-grid` into time
  slices, as it already splits layers into parts. The plugin sees one call.
- **The GRIB plugin need not be running** while routing runs: the store
  answers from what was published (stage 4 §9.3).
- **No GRIB reader in routing** (my call). A user with a GRIB file opens it
  in the weather plugin, which publishes it, and routing reads it as any
  other field. One reader, one set of bugs, one place to fix them.
  Without the weather plugin, routing has no wind and says so: "Routing
  needs a wind forecast. Install or turn on a weather plugin."
- **The forecast runs out:** a route that reaches the last forecast step
  stops there and the panel says "Forecast ends Wed 06:00, 112 nm short of
  the end" (the classic plugin's behaviour without climatology).

### 2.3 Inputs, outputs and what the user sees

The routing panel (stage 4 widgets):
- **Start**: boat position, a mark, or a point on the chart; **End**: a
  mark or a point; or **"Along route"**: the start and end of a saved route
  (the route itself is not followed, as in the classic plugin).
- **Departure time** (date/time widget), default now.
- **Boat**: polar or boat file (opened once, kept in the folder), and
  settings: the constraints and penalties above, as a settings page
  (stage 4 §9.7), with the classic defaults.
- **Safety**: draft of the boat (m) plus a margin (m), and what to do with
  "unknown depth" (§2.4).
- **Compute** starts a job; a progress row shows the step, the time
  reached and a Cancel button. Isochrones appear on the chart as they grow
  (the layer is replaced at most once a second).

Results:
- **Isochrones** as a time-based vector layer (gap G4): one line per step
  in the ramp roles, labelled every 6 h, so the time bar shows the
  isochrone for the chart time in bold.
- **The best route** as a polyline in `primary`, with the boat's predicted
  position at the chart time as a `boat` symbol on it.
- **A table** (time, position, course, speed, TWS, TWA, waves) and a
  **chart** of TWS and boat speed against time, in the panel.
- **Warnings**: legs with unknown depth, legs over a limit the user
  relaxed, "data deficient" steps.
- **"Save as route"** proposes a **draft new route** (stage 4 §9.5): the
  route thinned to one point per course change of more than 10° or one per
  6 h, named "Weather route to <End> <date>". The engine writes the
  summary; the plugin's note carries the departure time and ETA ("Leaves
  Tue 08:00 UTC, arrives Thu 14:30 UTC. Depths not checked on 2 legs.").
  On Approve it is a saved route, nothing more. Activating it is the
  normal, separate step. Per-point times are kept in the plugin's own
  result file until the draft kinds can carry them (gap G7).

### 2.4 The safety check against chart depths

The classic plugin checks only land, on OpenCPN's GSHHS base map (W2 §4).
The main design asks for a check against chart depths. This is **new
work** with no reference result.

- Every candidate segment of every step is checked, as the classic land
  check is, but in two passes so the engine is not flooded:
  1. **Land mask first:** at the start of a run the plugin asks
     `chart-query.land-mask(area, cell)` once for the run's area (cell
     about 0.01°, about 1 km; finer near start and end is left to the
     plan) and keeps it in memory. A segment whose cells are all clear
     water, far from any land cell, needs no more checks.
  2. **Then `check-segments(segments, min-depth-m)`** in batches of up to
     10,000 for the rest, with `min-depth-m` = draft + margin. One answer
     each: land, shallow, clear or unknown.
- **land** and **shallow** reject the candidate, as land does in the
  classic plugin.
- **unknown** (no vector chart with depths there; raster charts only)
  is never treated as clear. Default (my call): the candidate is kept, and
  the final route lists those legs: "Depths not checked on 2 legs (no
  vector chart)". A setting "Avoid areas with unknown depth" rejects them
  instead. Land from the base map is always checked, whatever the depth
  answer.
- The final route is checked once more, leg by leg, and the result shown
  in the panel and in the draft's note.
- The app's "Not for primary navigation" notice applies. The panel says
  plainly that the check uses the charts installed on this device.

### 2.5 Run time and memory on a budget Android tablet

**Reference device** (my call): Android 10 or newer, 3–4 GB RAM, eight
Cortex-A53 or A55 cores near 2 GHz (the class of a low-cost 10-inch
tablet). The plugin runs at low priority in the plugin host (stage 4
§2.3), one job on one worker.

**Targets** (to be measured in the plan's first task, a spike):

| Case | Target time | Plugin memory |
|---|---|---|
| Coastal, 60 nm, 1 day, 1 h step | under 10 s | under 64 MiB |
| Passage, 300 nm, 3 days, 1 h step | under 60 s | under 128 MiB |
| Ocean, 1,500 nm, 10 days, 3 h step | under 5 min | under 256 MiB |

How the design stays inside them:
- **Weather in plugin memory:** a 20° × 20° box at 0.25° is 81 × 81
  points; wind u/v over 41 steps is 2.2 MB; with current and waves under
  10 MB. A 0.5° ocean box of 40° × 60° over 81 steps is about 25 MB.
- **Isochrones:** points are bounded by merging and close-point reduction
  (W2 §3). The plugin also caps points per isochrone (default 5,000, my
  call) by thinning evenly, and stops with "Route too big for this device:
  use a larger time step" if its own memory passes 80% of its cap.
- **Manifest memory ask: 384 MiB** (my call; stage 4 allows up to 512 MiB
  on Android and 1 GiB on Linux).
- **Land and depth checks** are the likely bottleneck near coasts; the land
  mask keeps open-water steps free of engine calls, and the engine's own
  CPU budget per second (stage 4 §7.5) keeps a run from starving the chart.
- **Parallel instances** (stage 4 §6.3) are not needed for the targets
  above; they come later if the spike says so (gap G11).
- **Android background:** the host may be frozen when the app is in the
  background (stage 4 §6.2). A run then pauses or is lost; the panel says
  "Routing stopped: Dhruva was in the background. Run again." It is never
  a strike.

### 2.6 Polar and boat files

- Read: the classic text format (W2 §5) and boat XML
  (`<OpenCPNWeatherRoutingBoat>` with one or more `<Polar>` entries and
  cross-over contours). Errors name the line ("polar.pol line 7: wind
  speeds must increase").
- Missing cells are estimated as the classic plugin does, and the panel
  says which cells were estimated.
- No network: polars come from files the user picks.

### 2.7 Checking results against the reference

There is **no golden output** for the classic engine in the upstream repo:
its 846 unit tests check pieces, and `testdata/scenarios/*.json` are inputs
only (W2 §7). So the routing repo makes its own:

1. **Reference runner** (`reference/` in the routing repo, GPL): a small
   C++ program that builds the pinned `vendor/original-routing-engine`
   (no wx, no OpenCPN) and runs a scenario file: start, end, departure,
   settings, a polar, and a GRIB file (decoded with the upstream
   `GribRecord` code). It writes every isochrone and the best route as
   JSON. Land detection is off in reference runs (it needs OpenCPN's
   GSHHS); land is tested separately (point 4).
2. **Scenarios** (about 15): uniform wind from 8 directions (the upstream
   synthetic `irish-sea-uniform-wind.grb` is one); wind turning with time;
   a wind-speed gradient; a light-wind hole; a current across the route;
   one real GFS file (US government work) for a coastal and an ocean passage;
   each with Newton and Runge-Kutta, with and without penalties and
   motor. Polars: the five upstream test polars and two of our own.
3. **Golden files** are produced by a manual CI job and committed, with
   the upstream commit and compiler noted in each. Normal CI never builds
   the C++ code; it compares the Rust port against the committed files.
4. **Tolerances** (my call; isochrone merge order is not stable, W2 §7):
   - arrival time within 1% of passage time or 10 min, whichever is larger;
   - the route's track within 0.5 nm of the reference (Hausdorff
     distance), or 1% of the passage length on ocean scenarios;
   - each isochrone within 1 nm of the reference (Hausdorff) and its area
     within 2%;
   - the number of isochrones equal.
   A scenario out of tolerance fails CI and names the first step that
   diverged.
5. **Land and depth** have no reference: their tests use the SDK test
   host's fake `chart-query` (gap G13) with drawn islands and shoals:
   the route goes round; `shallow` with the boat's draft is avoided;
   `unknown` is listed, or avoided with the setting on; a route through a
   one-cell gap is refused.
6. **Unit tests** port the upstream ones that check pieces (polar reading
   and interpolation, Runge-Kutta step, merge cases), with their expected
   numbers.

The port must pass 1–5 before the plugin is released (main design §8:
"must match them within tolerance before it replaces anything").

### 2.8 Manifest

| | Routing (`org.dhruva.routing`) |
|---|---|
| Permissions | `fields-read` (wind, current, waves), `chart-query` (land and depth), `routes-read` (start and end from marks and routes), `position` (start at the boat), `propose` (save as route, as a draft), `files` (open a polar or boat file) |
| Not asked | `network`: routing never goes online, so its install screen has no "can send your boat's position" line |
| Memory | 384 MiB |
| Storage | 64 MiB (polars, last results) |

## 3. Plugin-interface gaps for routing

Numbers match the weather design's list (§6 there).

| # | Gap | Who needs it | What to add | When |
|---|---|---|---|---|
| G1 | **Big data across the host boundary.** Every host message is capped at about 1.9 MiB (`MAX_HOST_MSG_BODY`), but `fields.publish(meta, list<grid>)` and `read-grid` are single calls. A 30° × 30° box at 0.25° with u/v over 40 steps is about 4.7 MB. | both | Split into parts by the host, as layers already are (`LayerPart`): the guest call stays one call. Same for any future big reply. Also a per-call limit stated in the WIT docs. | In 1.0 |
| G2 | **Permissions** `fields-read` and `chart-query` are not in the `permission` enum. | routing | Two enum cases. | **Before the freeze** (changes an enum) |
| G4 | **Time-based layers.** Stage 4 §9.2 says features may carry a time range; `feature` has none. | routing (isochrones, boat on route) | A new `set-timed-layer` function taking a new record (feature plus `from-ms`, `to-ms`). | In 1.0 (isochrones need it) |
| G7 | **Route drafts with names and times per point.** `route-data` is a name and points only; the engine's `Waypoint` has a name and a note. A weather route has an ETA per point. | routing | A new draft function with a richer record (points with name, note, ETA). | After 1.0 (ETAs go in the draft note until then) |
| G11 | **One job on several instances** (parallel routing), named in stage 4 §6.3 but not designed. | routing | Host-side; a `jobs.fan-out` call later. | After 1.0 |
| G12 | **Plugin sets chart time** ("show arrival"). | routing | `chart-time.set(utc-ms)` in a new interface; the time bar still shows "not now". | After 1.0 |
| G13 | **A test host for outside authors.** Plugin repos need to run their plugin in CI without the app: fake fields, fake `chart-query`, recorded network replies, and checks on layer and panel output. | both | A `dhruva-plugin-testkit` crate (Apache-2.0 OR MIT) beside the SDK. | In 1.0 |

Also: `chart-query` (`check-segments`, `land-mask`), reserved in stage 4
§7.5, is built in the main repo with routing, on the plugin worker pool
with its CPU budget.

## 4. Open for the routing session

- Pin the upstream commit of `vendor/original-routing-engine`.
- Spike: the merge port's speed on the reference tablet, and
  `check-segments` cost near a coast with ENCs loaded.
- Land-mask cell size and refinement near the coast.
