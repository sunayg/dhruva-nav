<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Routing plugin (stage 5, part 2): design

Date: 2026-12-22. Status: **scope agreed by the user for 1.0 (2026-12-23)**; all its
questions are answered. No code until approved (CLAUDE.md, "Design docs and notes").

This replaces the parked first draft,
`2026-12-22-routing-plugin-design-draft.md`.

Builds on:
- the main design, `2026-12-19-dhruva-nav-design.md` §8 stage 5;
- the plugin system design, `2026-12-21-plugin-system-design.md` (branch
  `claude/plugins-design-1a133b`), called **"stage 4 §n"**, its WIT
  package `crates/dhruva-plugin-api/wit/` and its plan
  `2026-12-21-plugin-system.md`, whose tasks 21–24 hold the 1.0 interface
  changes already agreed;
- the weather plugin design, `2026-12-22-weather-plugin-design.md`,
  called **"weather §n"**; its gap numbers G1–G16 are kept here;
- research with sources: `2026-12-22-weather-and-routing-research-notes.md`
  (W-numbers) and `2026-12-22-routing-research-notes.md` (R-numbers).

Marks: **(decided)** comes from the user, CLAUDE.md, the main design or an
earlier design. **(my call)** was chosen by the designer and can change at
review. **(pending)** waits for the user's answer.

## Decided before this design

- Routing is a **plugin** in **its own GitHub repo**
  (`dhruva-routing`), built against the published SDK like any outside
  author. **GPL-3.0-or-later**, because it ports OpenCPN's
  `weather_routing_pi`. (decided)
- **1.0 ships the plugin system with the weather and routing plugins.** The
  plugin API (WIT) freezes at 1.0, after both have used it. (decided)
- It installs from its repo's GitHub Releases, not bundled; the reserved id
  `org.dhruva.routing` is accepted only when signed by a project key the
  app ships (weather §7.6, G9). (decided)
- Routing is **rewritten in Rust** with `weather_routing_pi` 1.x as the
  reference; the port must match the reference within tolerance before it
  ships (main design §8). (decided)
- **A computed route is a draft a person approves.** The plugin cannot
  change the active route, alarms or settings (stage 4 §9.5). (decided)
- **Safety never depends on a plugin or the internet.** Routing is a
  planning aid; nothing in the anchor watch, MOB, route following or
  alarms waits on it. (decided)

---

## 1. What routing delivers

A skipper, **under sail or under power** (§5.2), can:
1. pick a start (the boat, a mark or a point), an end, a departure time
   and their boat (a sail polar, or a power boat's cruise speed and wave
   table);
2. press Compute and watch isochrones grow on the chart, with progress
   and Cancel, on a budget Android tablet as well as a laptop, offline;
3. read the result (arrival time, the route, wind and waves along it, and
   which legs were checked against chart depths) and step through it with
   the time bar;
4. plan a **trip of several legs** with stops (a night in harbour, a
   stay at anchor) and via points, over several days (§8.5);
5. save the best route as a **draft**, approve it, and then use it as any
   other saved route.

Not in 1.0 (each is its own later decision, §3.4): climatology,
departure-time optimisation, several routes compared side by side,
re-routing on a timer, ensembles, motion-comfort models and
minimum-fuel routing for power boats, the newer engines.

## 2. Where the work lives

| Piece | Repo | Licence |
|---|---|---|
| Isochrone engine (port), polar reader, weather sampling, routing panel, result layers | `dhruva-routing` | GPL-3.0-or-later |
| Reference runner (C++, builds the pinned upstream engine) and golden files | `dhruva-routing` (`reference/`) | GPL-3.0-or-later (upstream code keeps its notices) |
| `chart-query` service (land and depth checks), time-based layers, typed panel tables, field store | `dhruva-nav` (engine, app, `crates/dhruva-plugin-*`) | GPL-3.0-or-later; WIT, SDK, testkit "Apache-2.0 OR MIT" (stage 4 §11) |

The plugin never draws pixels and never reads chart files: it asks the
engine for weather (fields) and for land and depth (`chart-query`), and
hands back layers, a panel and a draft.

---

## 3. What is ported

### 3.1 The reference

`weather_routing_pi` "1.x" is not one code base today (W2 "Key finding"):
the live repo, `rgleason/weather_routing_pi`, is at 1.52.4 and holds the
classic isochrone engine plus six newer engines. The classic algorithm
is also kept on its own, with no wx or OpenCPN dependency, in
`vendor/original-routing-engine/` ("port of catalogue v1.15.45.7").

The parked draft took `vendor/original-routing-engine/` as the reference.
Reading it showed that it is not the classic code (R1 §2): its README
calls it a "Hardened Original" that keeps the classic contour merging but
searches with cheap Euler steps and then repairs and replays each route
with a validator; it has no Runge-Kutta option and no inverted regions,
and it ships upstream as the "Quick" engine. Its numbers would not be the
1.x numbers.

**So the reference is the classic code at tag `v1.15.45.7`
(`ed07e567c22e5c65d1711f7a4ded654101912043`) of
`rgleason/weather_routing_pi`** (my call): `RouteMap.cpp`, `Position.cpp`,
`IsoRoute.cpp`, `Polar.cpp`, `Boat.cpp` and the files they need (R1 §1).
That is the catalogue release the vendor copy itself names, and the 1.x
most sailors used. The core files use non-GUI wxWidgets types (`wxString`,
`wxDateTime`, `wxFile`, `wxMutex`), and `weather_routing_pi.h` pulls in
OpenCPN's plugin API header (`ocpn_plugin.h`) (R1 §1). So the reference
runner (§9) is **expected** to build against wxBase, OpenCPN's plugin
header and stubs of the few API functions it calls, without OpenCPN or a
display. That is **proved in the spike** (§7.2): the runner must build and
run one scenario. If it cannot, the fallback is the vendor copy as a
close relative, with tolerances widened and the difference written down
(my call).
The newer engines, the vendor copy among them, are not ported.

### 3.2 Port scope for 1.0

| Part | Source (W2 §2–3) | 1.0 |
|---|---|---|
| Isochrone propagation: headings by true wind angle `From`…`To` by `By` on both tacks (or the polar's best-VMG angles), polar speed, current added, Newton (great circle) or Runge-Kutta step | `Position.cpp`, `RouteMap.cpp`, `RoutePoint.cpp` | Yes |
| Isochrone merging (polygon union with skip lists, `Normalize`, close-point reduction), inverted regions | `IsoRoute.cpp` | Yes: the hard part |
| Adaptive time step near start and end (10% within 40 nm, at least 60 s; first step 0.1 × dt) | `RouteMap.cpp` | Yes, and extended by region (§3.4) |
| Constraints: max true wind, max apparent wind, max swell, max latitude, max course angle, max diverted course, max search angle, wind against current | `ConstraintChecker.cpp`, `Position.cpp` | Yes |
| Tacking, jibing and sail-plan-change time; upwind, downwind and night efficiency; motor below a speed threshold | `RoutePoint.cpp` | Yes |
| Polars: text tables, bilinear interpolation, best VMG angles; boat XML with several polars and cross-over by TWS/TWA | `Polar.cpp`, `Boat.cpp` | Yes (§5) |
| Land check | `RoutePoint::CrossesLand` (GSHHS) | Replaced by `chart-query` (§6) |
| Depth check | none in the classic plugin (W2 §4) | **New** (§6) |
| Weather by plugin messages and memory pointers | `WeatherDataProvider.cpp` | Replaced by fields (§4) |
| Configuration dialogs, plotting, report windows | `RouteMapOverlay.cpp`, `WeatherRouting.cpp` | No: Dhruva's own panel and layers (§8) |

Defaults for a new route are Dhruva's own; they are not the classic
`DefaultConfiguration` (0…180 by 5, max diverted course 90°, checked at the
tag, `WeatherRouting.cpp` line 3552), which the golden tests use. Apart from
the step (§3.3) they are: Newton, true
wind angles 40…160 by 10 (26 headings a point, both tacks), max diverted course 120°,
max course angle 180°, max search angle 120°, max true and apparent wind
50 kn, max swell 20 m, penalties 0, motor off, currents off.

Licence: the port is GPL-3.0-or-later. Files ported from GPLv2+ or GPLv3+
sources keep their notices; any Apache-2.0 SuperCPN code that is ported
keeps its notice (main design §8; W2 §1).

### 3.3 New: the time step follows the water (not in the classic plugin)

**From the user (2026-12-23):** the classic plugin uses one time step for
the whole passage, shrinking it only within 40 nm of the start and end.
In open water a long step would do; near a harbour or in a narrow
passage a short one is needed, or the route cannot turn round a headland
or thread a channel within one step. LuckGrib does this: its solver
starts at 5 to 20 minutes depending on how close the start is to land,
keeps the step small while many candidates hit land, and lengthens it in
open water ([LuckGrib manual, time
step](https://routing.luckgrib.com/manual/settings/time-step.html)).

So each step's length is chosen from the water ahead (my calls; the
spike tunes the numbers):
- At the start of a run the plugin turns the safety mask (§6.2) into a
  **distance-to-hazard grid**: for each open cell, the distance to the
  nearest `land` or `check` cell (one pass over the grid; about 8 MB for
  4 million cells).
- Before each step it finds the smallest distance to a hazard, *d*, over
  the newest isochrone's points, and the fastest the boat can go in this
  step's wind and current, *v*. The step is
  **dt = 0.5 × d / v**, held between a **shortest step** (default
  5 min) and a **longest step** (default 3 h). In words: no boat can
  cover more than half the gap to the nearest hazard in one step.
- The classic rule near the start and the end still applies on top.
- **Near hazards the fan of headings gets finer**: where *d* is less than
  two longest steps' sailing, headings go by 5° instead of 10°.
- A step never jumps a thin spit or islet: each candidate segment is
  checked whole by `chart-query` (§6), whatever its length. The short
  step is what lets the route bend round it.
- Isochrones are then not evenly spaced in time; each is labelled with
  its time, and the time bar steps through them.

Settings: **"Step: follow the water"** (default) or **"Fixed step"**
(the classic behaviour, with its own step length). The golden tests
(§9) run in Fixed step, since the reference has no such rule; the
adaptive rule has its own tests (§9.4).

### 3.4 Left for later

What other routers do (R3) shaped this list. Nearly every product has
isochrones from GRIB wind and a polar, land avoidance with a clearance,
motoring, wind and wave limits, tack and gybe penalties, currents, a
roadbook table and a route as output: all in 1.0. **Few check chart
depths**: qtVlm (only with S-57 charts on, and it ignores point dangers
such as wrecks), TimeZero (a minimum depth, default 0) and the newest
`weather_routing_pi` fork (only with a special chart host) (R3). None
documents what happens where charts have no depths; Dhruva says it
loudly (§6). Ensembles, departure planning, planned-arrival routing and
reverse isochrones are sold as advanced features: later here too. Unlike
most of them, Dhruva's land check cannot be switched off (my call): the
safety mask (§6.2) keeps it cheap instead.

| Later | Why not in 1.0 |
|---|---|
| Climatology (wind and current beyond the forecast) | Needs a climatology data set and its own design; the classic plugin takes it from a separate plugin (W2 §6) |
| Departure-time optimisation (one run per departure, compared) | Several runs per request; waits for parallel jobs (G11) |
| Several routes kept and compared; ensembles and model comparison | UI and memory; 1.0 keeps one result |
| Re-route from the boat when a new forecast arrives | Needs timers and self-started jobs (G10) |
| Boundaries and exclusion zones drawn by the user | Needs a plugin-readable area store; later |
| Cyclone avoidance, "anchoring" (waiting in place), comfort routes | Rarely used; newer code |
| Tidal current stations from `dhruva-tides` as a current source | Points, not grids; needs a field made from stations (later, in the main repo) |
| The newer engines (Quick, Atlas, Meridian, …) | Not "1.x"; no reference for them |

---

## 4. How routing gets weather

### 4.1 Through the field store

Plugins cannot call each other (stage 4 §7.3), and should not: the engine's
**field store** is the typed channel between them (stage 4 §7.5, §9.3).

- The weather plugin publishes fields; routing, with `fields-read`, lists
  them and copies what it needs **once per run** with
  `fields.read-grid(field, area, from, to)`. It then samples them in its
  own memory, with the same interpolation the reference uses (bilinear in
  space, linear in time; vectors as u and v).
- **What it reads:** wind (required under sail; under power, for the wind
  limit and the table); current (when "Use currents" is on, the default
  under power); significant wave height (when max swell is set below its
  default, and always under power) and mean wave direction (under power).
  Gust, pressure and rain are not used for routing.
- **No waves in the forecast** (a wind-only GRIB): under power the run
  still goes, the wave table is not applied, and the result says "No wave
  forecast: speed not reduced for waves, wave limits not checked".
- **Which forecast:** when more than one dataset covers the area
  (two models, or a download and an opened file), the routing panel shows
  a choice, as stage 4 §7.5 asks ("no silent winner"). Default: the newest
  run that covers the start (my call). The panel always names the model
  and run ("Wind: ECMWF IFS 0.25°, run 06Z, 9 h ago").
- **Area and time read:** the box around start and end, grown by the
  start–end distance on each side (at most 20°) so that the max diverted
  course can be reached; from the departure time to the end of the
  forecast.
- **Big reads are split by the host** (G1, as in the weather design): the
  plugin makes one call.
- **The weather plugin need not be running** during a run: the store
  answers from what was published (stage 4 §9.3).
- **The forecast runs out:** a route that reaches the last forecast step
  stops there, and the panel says "Forecast ends Wed 06:00, 112 nm short
  of the end", as the classic plugin does without climatology.
- **The forecast changes:** when a field routing read is replaced or
  dropped (`fields-changed`, G3), the panel says "The forecast has been
  updated. Compute again?" It never re-runs by itself.

### 4.2 GRIB files the user opens

Routing has **no GRIB reader of its own** (my call). A sailor with a GRIB
file (Saildocs, a club, USB stick) opens it with "Open GRIB file…" in the
weather plugin (weather §5.4), which decodes and publishes it; routing
reads it as any other field. One reader, one set of bugs, one place to fix
them, and the sailor sees on the chart the very wind the route is computed
on. The routing panel has an "Open GRIB file…" button too that opens the
weather plugin's panel at that action.

Without the weather plugin (or another plugin publishing wind), routing has
no wind and says so: "Routing needs a wind forecast. Install or turn on a
weather plugin." Any plugin that publishes wind fields serves; routing
does not depend on `org.dhruva.weather` by name.

### 4.3 Data quality

- A step with NaN wind at a point rejects that candidate, as the
  classic plugin's "wind data failed" does; if a whole isochrone fails,
  the run ends with "No wind data at …".
- Wind older than 24 h at departure, or steps more than 6 h apart, give
  a warning in the result (my call), not a refusal.

---

## 5. Boats: sail and power

### 5.1 Sailboats and polars

- **Read:** the classic polar text format (header `TWA/TWS`, `TWA\TWS` or
  `TWA`; space, `;`, `,` or tab; `.gz` and `.bz2`) and boat XML
  (`<OpenCPNWeatherRoutingBoat>` with one or more `<Polar>` entries and
  cross-over contours) (W2 §5). Errors name the line ("polar.pol line 7:
  wind speeds must increase"). The reader never panics (fuzzed in CI).
- Missing cells are estimated as the classic plugin does; the panel says
  which cells were estimated.
- The user opens a polar or boat file with `files.pick-file`; it is
  copied into the plugin's own storage (`dhruva:plugin/storage`; plugins
  have no folder and no `std::fs`) and kept. Several boats can be kept;
  one is chosen per run.
- A **polar view** in the panel (a line chart: boat speed against TWA, one
  series per wind speed) lets the user see the file was read right.
- **No polars are bundled** (my call). The ~700 polar files in the OpenCPN
  repo carry no licence (W2 §5), and the upstream test polars have no
  source note either (R1 §4). The panel says where polars usually come
  from (the boat's designer or builder, ORC certificates, other routing
  software) without linking anywhere, and the routing repo ships only the
  test polars it wrote itself. Asking the polar collection's authors for a
  licence is a later, optional step.

### 5.2 Power boats

**From the user (2026-12-23):** routing is not only for sail. A power boat
is routed on the same isochrone engine; only the boat's speed model and
some limits differ (decided by the user, 2026-12-23: a **basic power
mode in 1.0**). Other routers do the same: PredictWind's power routing
asks for an economic speed, RPM and fuel burn and uses "wave polars" for
the boat's motion ([PredictWind: power routing set-up](https://help.predictwind.com/en/articles/8594114-powerboat-routing-set-up-use));
qtVlm uses a wave polar that raises or lowers speed by wave height and the
angle of the waves to the heading ([David Burch on qtVlm routing](https://davidburchnavigation.blogspot.com/2021/02/qtVlm-routing.html));
TimeZero's routing takes wave height and direction into account and has
an engine speed ([TimeZero routing options](https://userguide.mytimezero.com/tz-navigator/Options_Routing.htm)).

A **power boat profile** (my calls on the shape):
- **Cruise speed** (kn, through the water in flat water) and **fuel burn
  at that speed** (L/h).
- **Wave table** (optional): a factor on the cruise speed by significant
  wave height (rows, m) and the angle between the heading and the
  direction the waves come from (columns, 0° head seas to 180° following),
  in the same text layout as a sail polar, so the same reader serves
  (`Hs\ANGLE` header). Between rows and columns it is interpolated
  bilinearly; beyond the last row the boat may not go (it counts as over
  the limit). **Without a table the speed is not reduced for waves** and
  the panel says so: Dhruva does not invent a speed-loss model for a
  boat it does not know (my call).
- **Wind table** (optional): the same, by true wind speed and the angle
  of the wind to the heading, for boats that slow in a head wind.
- **Limits** (constraints, as the sail ones): max significant wave
  height; max wave height in head seas (within 45° of the bow) and in
  beam seas (45°–135°); max true wind. Defaults: none set; the panel asks
  for them on first use, with "Hs 2.5 m" pre-filled as a common comfort
  limit for small craft (my call, to be set by the user).
- **Fuel:** tank size and reserve (L). The result shows the fuel used,
  as hours under way × burn (the burn per hour is taken as fixed, even
  when waves slow the boat; my call) and **warns when the route
  needs more than the tank minus the reserve**: "This route needs 410 L;
  you have 380 L above your reserve." The warning is planning advice,
  never an alarm.
- **Headings** all round, every 10° (36 a point; 5° near hazards, §3.3);
  there is no tacking or jibing, so the tack, jibe and sail-change
  penalties, the TWA fan and the up- and downwind efficiencies do not
  apply. Currents are on by default: at 6 to 8 kn they matter.
- The same safety check (§6), adaptive step (§3.3), draft route (§8) and
  limits on memory and time (§7) apply. A planing hull's speed in waves is
  exactly what the wave table is for.

**Sail with an engine** stays as in the classic plugin: under sail, the
motor runs when the polar speed falls below a threshold (§3.2).

**Testing:** a power profile with no tables is a sail polar with the
same speed at every angle and wind, so the classic reference covers the
core (a golden scenario with a "flat" polar at 7 kn, headings 0–180 by
10). The wave and wind tables, the limits and the fuel sum have their own
tests with answers worked out by hand (§9.4).

Later (not in 1.0): **minimum-fuel routing** (choosing the throttle as
well as the heading, one more dimension in the search); **motion
comfort** from a vessel model (roll, vertical acceleration and slamming,
as PredictWind's comfort routing does
([PredictWind: comfort routing](https://help.predictwind.com/en/articles/15582091-power-routing-comfort-routing))),
which needs boat data most owners do not have; speed and fuel by RPM
curves.

---

## 6. The safety check against land and chart depths

The classic plugin checks only land, on OpenCPN's coarse GSHHS base map
(W2 §4). The main design asks for a check against chart depths. This is
**new work**: no reference result exists for it.

### 6.1 What the engine answers (`chart-query`)

`chart-query` (reserved in stage 4 §7.5, built in stage 5 in the main
repo) answers from what is installed on the device:
- **land**: the segment touches land in a vector chart (S-57 `LNDARE`,
  CM93 land), a fixed structure above the water (below), or, where no
  vector chart covers it, the base map;
- **shallow**: the segment crosses a depth area (`DEPARE`, `DRGARE`)
  whose shallow bound (`DRVAL1`) is less than the asked depth, or passes
  within the clearance of a point danger (`UWTROC`, `WRECKS`, `OBSTRN`,
  sounding) shallower than it, or of a depth contour line that marks it;
- **fixed structures** a vessel can hit count too, as a point, a line or
  an area: `OFSPLF`, `PILPNT`, `MORFAC`, `SLCONS`, `DAMCON`, `FSHFAC`,
  `PONTON`, `PYLONS`, `CAUSWY`, `HULKES`, `FLODOC`, `GATCON`, `FORSTC` and
  the beacons (`BCNCAR`, `BCNISD`, `BCNLAT`, `BCNSAW`, `BCNSPP`). With a
  `VALSOU`, or a `WATLEV` of 3, 4 or 5, one is a danger of that depth, as
  above; with neither it is taken as above water and counts as land. Not
  counted: `BRIDGE` (its span is meant to be sailed under; its piers are
  `PILPNT`), `CRANES`, buildings and landmarks (on land), and lock
  basins;
- **unknown**: some part of the segment has no vector chart with depths
  (raster charts and the base map only);
- **clear**: everything else. **Unknown is never reported as clear**
  (stage 4 §7.5).

The worst answer along a segment wins: land, then shallow, then unknown,
then clear. Depths are chart depths (chart datum, usually lowest
astronomical tide); the tide is not added, which errs on the safe side.

**Which depth:** by default the **safety depth the user set for the
chart** (S-52 safety depth, `S52Settings::safety_m`), so the route check
and the safety contour on screen agree (my call). The routing settings
can raise it for this run. Reading the safety depth needs a host call
(G17).

**The base map is coarse.** The built-in base map is Natural Earth land
1:50m (`crates/dhruva-charts/data/naturalearth/`, module
`builtin_basemap`), good to a few km; GSHHG's low level, for comparison,
drops islands under 100 km² (R2 §6). Where only the base map covers a coast, a route can
cut a headland or miss an island. So land from the base map is checked,
but such legs are also reported as **unknown depth**: the route never
says "checked" where only the base map was used.

### 6.2 How the plugin uses it

Every candidate segment of every step is checked, as the classic land
check is, in two passes so the engine is not flooded:
1. **A safety mask first.** At the start of a run the plugin asks
   `chart-query` once for a coarse grid over the run's area (G17), each
   cell marked **open** (all water, all charted, deeper than the asked
   depth), **land**, or **check**. A segment whose cells are all open
   needs no engine call. Cell size: about 1/100 of the area's width,
   between 0.005° and 0.05° (my call; the plan's spike tunes it). The mask only filters; it never decides that a segment hits land (§6.3).
2. **Then `check-segments`** in batches of up to 10,000 for the rest. One
   answer each.

- **land** and **shallow** reject the candidate, as land does in the
  classic plugin.
- **unknown** (decided by the user, 2026-12-23): the candidate is
  **kept**, the leg is drawn dashed in `caution`, and the
  result and the draft's note list it: "Depths not checked on 2 legs (no
  vector chart)". A setting "Avoid areas with unknown depth" rejects them
  instead. Land from the base map is always checked either way.
- The **final route** is checked once more, leg by leg, with the first
  point where each leg fails (G17), and the result is shown in the panel
  and in the draft's note.
- The panel says plainly: "Checked against the charts on this device, at
  chart depth 3.0 m. Not for primary navigation."

### 6.3 How fine the land is

**From the user (2026-12-23):** the classic plugin's land detection is
very coarse. It asks OpenCPN's GSHHS base map (W2 §4), and users report
routes cutting across land near shore and GSHHS not matching the charts
(R3 §2). Dhruva's check differs in three ways (my calls):
- **The finest chart on the device decides.** For each part of a
  segment the engine uses the most detailed vector chart covering it, as
  chart quilting picks cells: an ENC harbour cell (metres), then
  approach, coastal and general cells, then CM93 (worldwide for those who
  have it), and only then the base map.
- **Exact shapes, not a grid.** The safety mask (§6.2) only says where
  no check is needed. Any segment that touches a `land` or `check` cell
  is tested against the chart's own polygons and lines, so a narrow
  channel stays open and a small islet is still hit.
- **Base-map coasts get a wide berth.** Where only the base map covers a
  coast, the clearance from its land is raised to 2 nm (my call; Natural
  Earth 1:50m is good to a few km), the leg is reported as unknown depth,
  and the panel says "Coast from the world map only: keep well off."

**Finer land where there is no vector chart** (decided by the user,
2026-12-23): **no new land data in 1.0.** Vector charts are used where
present; elsewhere the world map with the 2 nm berth and the "unknown"
warning above. An optional download of finer land (OpenStreetMap land
polygons, ODbL, or GSHHG full, LGPL) is a later main-repo decision; it
would serve the chart as well as routing.

### 6.4 Limits of the check

- It is a check against installed charts, nothing more: a missing chart,
  an old edition, an uncharted rock or a raster-only area is not seen.
- Clearance from land and dangers is a setting (default 0.1 nm, my call;
  the classic `SafetyMarginLand` defaults to 0).
- Tide, squat and swell are not modelled.

---

## 7. Run time and memory on a budget Android tablet

### 7.1 The reference tablet

**A Snapdragon 680 or Unisoc T606 tablet with 4 GB of RAM** (my call;
for example a Redmi Pad SE, R2 §1). This is the low end a sailor plausibly
uses today. Android 8 (API 26) stays the minimum for running at all; the
reference tablet is only the one the targets are measured on.

What that means (R2 §2–3):
- One fast core is about **1/5 to 1/6 of a current laptop core**
  (Geekbench 6 single-core about 370–415 against about 2,100 for an
  i5-1235U).
- Wasmtime's Cranelift code runs about **1.2 to 2 times slower than
  native**, with aarch64 at the slow end of published numbers. The design
  budgets 2×.
- So a run is roughly **6 to 12 times slower on the reference tablet**
  than the same code built natively on a laptop. Numbers from a laptop
  say little; the spike measures on the tablet.

### 7.2 Targets

A run happens beside a plotter that stays fully usable (§7.4): the
sailor keeps panning, zooming and navigating while the route is built.
So the firm targets are about **never looking stuck and never getting in
the way**, and the total times are soft goals, loose on purpose for a
budget tablet. Research and sources: `docs/superpowers/routing-wait-targets.md`.

**Firm, for every run, on the reference tablet:**

| Rule | Limit |
|---|---|
| A stage line ("Loading weather…", "Checking charts…") after Compute | within 1 s |
| The first isochrone on the chart | within 5 s (2 s for a short hop) |
| Longest time with nothing changing on screen | 2 s |
| Cancel takes effect | within 1 s |
| A time-left estimate, once a run will pass 10 s | shown from then on |
| The chart while a run is going | pans and zooms as smoothly as with no run (spike measures the frame rate both ways) |

**Soft, total time on the reference tablet** (design review if over the
second number; both are my call, guided by what sailors report for
qtVlm and Expedition, not by a study):

| Route | Goal | Review if over | Plugin memory |
|---|---|---|---|
| Short hop, under 20 nm | 20 s | 40 s | under 64 MiB |
| Coastal day, 20–80 nm, step follows the water | 60 s | 2 min | under 64 MiB |
| Passage, 80–500 nm, 3 days | 2 min | 4 min | under 128 MiB |
| Ocean, 1,500 nm, 10 days (steps up to 3 h) | 3 min | 6 min | under 192 MiB |

Until G19 is built, a run over about a minute is only safe while Dhruva
stays on screen (§7.4).

The first task of the plan is a **spike** (§16) that ports the merge and
measures these on the reference tablet. A firm rule missed, or a total
over its review number, brings the design back for review before the
port goes on (my call).

### 7.3 How the design stays inside them

- **Weather in plugin memory**, as `f32`: a 40° × 60° box at 0.25° is
  161 × 241 points; wind u and v over 81 steps is about 25 MB, about
  60 MB with current and waves. The plugin reads only the steps up to the
  longest passage the settings allow, and at the source's resolution, never
  finer.
- **Isochrones:** points are bounded by merging and close-point reduction
  (W2 §3). The plugin also caps points per isochrone (default 5,000, my
  call) by thinning evenly. Every isochrone is kept for the route's
  back-track and the layer: about 48 bytes a point, so 240 isochrones of
  5,000 points is about 58 MB.
- **Its own budget:** the plugin counts what it holds and stops with
  "Route too big for this device: use a larger time step or a smaller
  area" at 80% of its cap. It never relies on `memory.grow` failing.
- **Manifest memory ask: 256 MiB** (my call; the draft said 384). Stage 4
  allows up to 512 MiB on Android, but on a 4 GB tablet Android's
  low-memory killer acts on memory pressure, not on a per-app limit, and a
  large background process is an early victim (R2 §5). The weather
  plugin asks 256 MiB too; both fit in the host's budget.
- **Land and depth checks** are the likely bottleneck near coasts: the
  safety mask (§6.2) keeps open-water segments free of engine calls, and
  the engine's own CPU budget per second (stage 4 §7.5) keeps a run from
  starving the chart.
- **One worker.** Parallel instances (stage 4 §6.3) are not needed for
  these targets; they come with departure-time optimisation (G11).
- **Same maths everywhere:** the port calls the `libm` crate for sin, cos,
  atan2 and the rest, never the platform's maths library (my call). So the
  host build that runs the golden tests and the `wasm32-wasip2` component
  that ships compute the same numbers bit for bit (Rust never fuses a
  multiply and an add unless asked; R2 §4), and the tests test what ships.

### 7.4 Progress, cancel and the background

- **Progress** after every step: the fraction is the share of the
  start–end distance covered by the nearest point, and the text says the
  step's time and the distance left ("Wed 14:00, 182 nm to go"). The
  isochrone layer is replaced at most once a second.
- **Cancel** is checked between steps and every 2,000 candidates inside a
  step, so it acts in well under a second on the reference tablet. On
  cancel the isochrones so far stay on the chart, marked "cancelled".
- **The plotter comes first.** The plugin host runs at low CPU priority
  with at most cores − 1 workers (stage 4 §6.3), and routing uses one
  worker, so the chart, alarms and route following never wait for it;
  chart queries from the router go through the engine's CPU budget
  (stage 4 §7.5). If the spike shows jerky panning on the reference
  tablet, the router also yields between steps while the user is
  touching the chart (my call).
- **Minimisable.** The routing panel can be closed or shrunk while a run
  goes on; the run keeps going and a small job chip stays on the chart
  ("Routing · Wed 14:00 · 182 nm to go", with Cancel), never covering
  the chart and never hiding a safety strip. Tapping it opens the panel
  again. When the run ends the chip says "Route ready" (or why it
  stopped) until tapped. This needs G21.
- **Stage line and time left.** Before the first isochrone the progress
  row says what is happening ("Loading weather…", "Checking charts…").
  Once a run will pass 10 s it adds a time-left estimate, from the
  distance still to go and the time per step so far, rounded ("about
  2 min left").
- **Android background:** when the app leaves the screen, Android 14 and
  later freeze a cached process about 10 seconds later (R2 §5), and the
  plugin host is bound so it never raises its own importance (stage 4
  §6.2). So a run may stop when the user switches apps. In 1.0 it then
  says "Routing stopped: Dhruva was in the background. Run again." and is
  never a strike. Keeping a run alive in the background needs a visible
  "Routing running" notification held by the app (G19, after 1.0).
- **The perf check in CI** (§10.2) counts work, not seconds: the number of
  candidates tried and points merged for each golden scenario is stored,
  and a change that raises it by more than 10% fails CI unless the PR
  says why. Wall time on a CI machine is logged, not judged.

---

## 8. The result: a draft route the user approves

### 8.1 The panel

The routing panel (stage 4 widgets; both sizes):
- **Start**: boat position (needs `position`), a mark, or a point on the
  chart; **End**: a mark or a point; or **"Along route"**: the first and
  last points of a saved route (the route itself is not followed, as in
  the classic plugin).
- **Stops and via points** (§8.5): Add stop, Add via point, each a mark
  or a point on the chart, in order between start and end.
- **Departure**: date and time, default now.
- **Boat**: sail (the chosen polar or boat file, with Open… and the polar
  view) or power (the power profile, §5.2, with its tables shown as
  charts).
- **Weather**: the wind (and current, wave) dataset in use, with model,
  run and age; a choice when several cover the area (§4.1).
- **Settings** (a settings page, stage 4 §9.7): the constraints,
  penalties and step above, with the classic defaults; the depth and
  clearance (§6).
- **Compute** starts a job. A progress row shows the step, the time
  reached ("Wed 14:00, 182 nm to go"), the time left once known, and
  **Cancel**. The panel can be closed while the job runs (§7.4).

### 8.2 On the chart while it runs and after

- **Isochrones** as a **time-based layer** (G4): one line per step, in
  the ramp roles, labelled every 6 h; the one at the chart time in bold.
  While a run is going the layer is replaced at most once a second
  (stage 4 §6.6).
- **The best route** as a polyline in `primary`, with the boat's predicted
  position at the chart time as a `boat` symbol on it, so the time bar
  steps the boat along the route.
- Legs with **unknown depth** dashed in `caution`; this never hides the
  route.

### 8.3 The result in the panel

- **Summary**: departure, arrival, passage time, distance, average speed,
  fuel used and left above the reserve (power),
  and the worst wind and waves met ("Max 27 kn true wind, 2.8 m waves").
- **Table** per step: time, position, course, speed, TWS, TWA, waves.
  Numbers are passed with their quantity, so the app shows them in the
  user's units and time zone (G18).
- **Chart**: TWS and boat speed against time (G18 for the y unit).
- **Warnings**: legs with unknown depth; steps with "data deficient"
  wind; a limit the user relaxed; "Forecast ends … short of the end".

### 8.4 Save as route: a draft

- **"Save as route"** proposes a **draft new route** (stage 4 §9.5): the
  route thinned to one point per course change of more than 10° or one
  every 6 h, and always at the first and last points; named "Weather route
  to <End> <date>".
- The engine writes the summary ("New route 'Weather route to Horta 3 Jan',
  9 legs, 412 nm"). The plugin's note (at most 300 characters) carries the
  times and the check: "Leaves Tue 08:00 UTC, arrives Thu 14:30 UTC.
  Depths not checked on 2 legs."
- The draft shows on the chart dashed in `caution` until Approve or
  Dismiss. **On Approve it is a saved route, nothing more.** Activating
  it is the normal, separate step.
- Per-point times are kept in the plugin's own result file until a route
  draft can carry them (G7).
- Routing never proposes activating a route, even after stage 6 adds that
  draft kind (my call).

### 8.5 Trips with several legs, stops and via points

**From the user (2026-12-23):** a trip is often several days and several
legs, with stops on the way. **Decided by the user, 2026-12-23:** stops
and via points in 1.0; choosing the stops automatically comes later.

- **A stop** is a mark or a point with either a **stay** ("12 h") or a
  **departure time** ("leave Wed 07:00", picked with the date-time
  widget, shown in the user's time zone). If the boat arrives after that
  time, it leaves on arrival and the result says "Arrived at Horta after
  the planned 07:00 departure".
- **A via point** is a place to pass without stopping, of one of three
  kinds (from the user, 2026-12-23; the shapes are my calls). Racing and
  cruising routers do the same: qtVlm "can route around a course of
  marks, or through specific gateways", and Expedition keeps a side for
  each mark ([David Burch on qtVlm](https://davidburchnavigation.blogspot.com/2021/02/qtVlm-routing.html);
  [Expedition forum](https://expedition.boardhost.com/viewtopic.php?id=1875)).
  - **Pass through** a point (a channel mouth): a stop with no stay.
  - **Leave to port** or **leave to starboard** a mark (a buoy, a rock, a
    headland), **with a clearance** (default 0.2 nm, set per mark). The
    mark gets a no-go circle of that radius for the legs before and after
    it, checked like land. A **gate line** runs out from the edge of that
    circle on the side the boat must pass, square to the mean of the
    course in and the course out, for 20 nm or to the first land; the leg
    ends where the route first crosses that line in the right direction.
    So "leave Cape X to port at 1 nm" keeps the route at least 1 nm off
    and on the seaward side, whatever way the wind pushes it.
  - **Pass between** two points (a channel with two buoys, a gap between
    an island and the mainland): the gate line is the segment between
    them, less the clearance at each end.
- The gate line and clearance circle are drawn on the chart as soon as a
  via point is set, so the user sees which way round it goes before
  computing, and can flip the side. The next leg starts where the route
  crossed the gate.
- Clearance is also a single **trip-wide setting** for every via mark
  (§6.4 keeps its own clearance from charted dangers).
- **Each leg is routed in turn**: leg 2 starts at the stop at leg 1's
  arrival time plus the stay (or at the departure time). Each leg is a
  normal run, with its own isochrones, adaptive step (§3.3) and safety
  check (§6). Routing each leg for the earliest arrival is right as long
  as arriving early never hurts, which holds when the boat may wait at the
  stop; with a fixed stay it is close enough for planning (my call).
- **Night:** the result warns for any arrival or departure in the dark
  ("Arrives at Ponta Delgada 23:40, after dark"), with sun times worked
  out in the plugin (the classic plugin has a sun calculator for its
  night efficiency already). It does not change the route.
- **The forecast runs out:** legs past the end of the forecast are not
  routed; the result says "Legs 3 and 4 are past the end of the forecast
  (Fri 06:00)" and shows the ones that were.
- **Progress** names the leg: "Leg 2 of 4: Wed 14:00, 38 nm to go".
  Cancel keeps the legs done so far.
- **Memory:** only the leg being routed keeps all its isochrones; legs
  done keep their route and their isochrones thinned to at most 500
  points each, so a trip costs little more than its longest leg (my
  call).
- **The result** lists the legs (from, to, leave, arrive, distance,
  hours, worst wind and waves, fuel under power) and the stops with their
  times, and the time bar steps through the whole trip.
- **The draft** is **one route for the whole trip** (my call), named
  "Weather route to <End>, 3 legs, <date>", with every stop and via point
  kept as a route point. The note lists the stops and times as far as 300
  characters allow; the panel has them all. "Save each leg as a route"
  makes one draft per leg instead ("Leg 2: Horta to Ponta Delgada, Wed
  07:00"). A stop point cannot be named in the draft until G7, which this
  makes worth having in 1.0 (§12.2).

Later (not in 1.0): **choosing the stops automatically** ("sail in
daylight only, pick a harbour or anchorage each night"), which needs a
list of places to stop and a search over them; waiting at a stop for
better weather ("leave when the wind drops below 20 kn").

### 8.6 The last result

The last run (inputs and result) is kept in the plugin's folder, so it is
still there after a restart, marked with its age. Older results are not
kept in 1.0.

---

## 9. Checking results against the reference

There is **no golden output** for the classic engine upstream: its unit
tests check pieces and `testdata/scenarios/*.json` are inputs only (W2 §7).
So the routing repo makes its own.

### 9.1 The reference runner

`reference/` in the routing repo: a small C++ program that builds the
classic files at tag `v1.15.45.7` (§3.1) against wxBase, with a stub for
`PlugIn_Waypoint` and the GSHHS land call. It reads a scenario file
(start, end, departure, settings, polar or boat file, and the weather
as a `.wgrid` file: a plain grid in the field store's layout), feeds that
weather to the classic code, runs the classic `RouteMap`, and writes
every isochrone and the best route as JSON. (Changed in the plan,
2026-12-23: weather is a `.wgrid`, not GRIB, so both sides read the very
same numbers and the routing repo needs no GRIB reader even in tests.)

- Built with `-O2 -ffp-contract=off` (GCC fuses multiply-adds by default,
  R2 §4) by a pinned compiler in a pinned container image.
- Land detection is off in reference runs (it needs OpenCPN's GSHHS);
  land and depth are tested on their own (§9.4).

### 9.2 Scenarios and golden files

About 20 scenarios (my call), each a small JSON file in `scenarios/`:
- uniform wind from 8 directions; wind veering with time; a wind-speed
  gradient; a light-wind hole; a current across the route;
- two real forecasts cut small, a coastal and an ocean passage, from NOAA
  GFS (US government work, no licence needed);
- each run with Newton and Runge-Kutta; with and without penalties,
  motor, inverted regions and a binding max-wind limit; one boat file with
  two polars and a cross-over.

The synthetic GRIB files are made in the regeneration container with
ecCodes, as the upstream test file was (R1 §4). **Polars are our own**,
written for the tests and licensed with the repo: the upstream test
polars carry no licence or source note (R1 §4).

**Upstream test data** (R1 §3–4): the synthetic
`ci/testdata/irish-sea-uniform-wind.grb` (made with ecCodes, "contains no
operational forecast data") is one of the scenarios, with its source noted
in `testdata/README`. The upstream `testdata/scenarios/*.json` are inputs
for the newer engines (safety modes, departure optimisation) and carry no
expected outputs; their start and end points are reused where they suit
the classic engine, but their settings are not.

The manual "Regenerate golden files" workflow (§10.2) writes
`golden/<scenario>.json`, each naming the upstream tag, the compiler and
the flags.

### 9.3 Comparing, within tolerance

The C++ and the Rust code can never agree bit for bit: the trig functions
come from different maths libraries (R2 §4), and the order in which
isochrones merge is not stable (W2 §7). So the comparison is by
tolerance (my calls):
- **arrival time** within 1% of the passage time or 10 minutes, whichever
  is larger;
- **the route's track** within 0.5 nm of the reference (Hausdorff
  distance), or 1% of the passage length on ocean scenarios;
- **each isochrone** within 1 nm (or 1% of its distance from the start)
  of the reference, and its area within 2%;
- **the number of isochrones** equal.

A scenario out of tolerance fails CI and names the first step that
diverged, with both isochrones written out for a look.

Because both sides could share a bug, the Rust port is also checked
against **answers worked out by hand**: in uniform wind with a flat polar
(the same speed at every angle) the route is the great circle and the
arrival time is distance over speed, within 0.1%; with a polar that cannot
point higher than 45°, a dead-upwind leg tacks and is √2 longer.

### 9.4 What has no reference

- **Trips** (§8.5): a two-leg trip with a 12 h stay equals two single
  runs, the second starting 12 h after the first arrives; a departure
  time earlier than the arrival leaves on arrival and warns; a via point
  is passed exactly; a mark left to port is passed on that side at no
  less than its clearance, even when the wind favours the other side; a
  route never crosses a gate the wrong way; a gate between two points is
  crossed between them; a leg past the forecast is not routed; a night
  arrival is warned.

- **Power boats** (§5.2): a wave table that halves speed above 2 m makes
  the route skirt a band of 3 m seas when the detour is shorter than the
  slow way through; a head-sea limit is never broken; fuel used equals
  time × burn; the reserve warning shows at the right amount.

- **The step that follows the water** (§3.3), with the fake
  `chart-query`: a channel 0.3 nm wide that a fixed 1 h step cannot
  thread is found; near a harbour the first steps are under 20 minutes;
  in open water the run takes fewer steps than a fixed 1 h step, with
  the arrival time within 1% of it.

- **Land and depth** use the testkit's fake `chart-query` (G13) with
  drawn islands and shoals: the route goes round; a shoal shallower than
  the asked depth is avoided; `unknown` is listed and drawn; a gap
  narrower than the clearance is refused; the final route check names the
  first failing point.
- **The plugin around the engine** (panel, layers, draft, cancel, the
  out-of-memory stop) is tested in the testkit with fake fields.

### 9.5 Unit tests

The upstream unit tests that check pieces (polar reading and
interpolation, the Runge-Kutta step, merge cases) are ported with their
expected numbers, keeping their GPL notices.

**The port must pass §9.3 and §9.4 before a release** (main design §8:
"must match them within tolerance before it replaces anything"); the
release workflow runs them (§10.3).

---

## 10. Repo setup

Follows weather §7 point by point; only the differences are written here.

### 10.1 Layout

```
dhruva-routing/
  Cargo.toml (workspace)
  plugin.toml            manifest template
  crates/polar/          polar and boat-file reader
  crates/isochrone/      the port: propagation, merging, constraints
  crates/weather-grid/   sampling copied fields (bilinear, linear in time)
  crates/plugin/         the component: panel, layers, jobs, chart-query use
  reference/             C++ reference runner (CMake), pinned upstream source
  scenarios/             scenario files (inputs)
  golden/                reference outputs, with upstream commit and compiler
  testdata/              small GRIBs and polars, with sources and licences
  tests/                 testkit tests (fake fields and chart-query)
  LICENSE (GPL-3.0)
```

The algorithm crates have no plugin dependency and test on the build
machine with plain `cargo test`; only `crates/plugin` imports the SDK.
`crates/isochrone` takes weather and land through traits, so tests and
the reference comparison give it plain grids and a fake land check.

**Weather in tests** is `.wgrid` files (§9.1). Real GRIB cut-outs (NOAA,
the upstream irish-sea file) are converted once, by hand, with a small
tool in the weather repo, and the output is committed with its source
noted. No GRIB reader in the routing repo at all (§4.2).

### 10.2 CI

On every PR: `cargo fmt --check`, `cargo clippy -- -D warnings`,
`cargo test` (host target, includes the golden comparison, §9), the
component build for `wasm32-wasip2`, the `wasm-tools` API check against
`plugin.toml`'s API version, testkit tests that load the component in the
test host (G13), a fuzz run of the polar reader, and the **perf check**
(§7.4).

Manual workflow **"Regenerate golden files"**: builds `reference/` with a
pinned compiler in a pinned container image, runs every scenario, and
opens a PR with the new files. Normal CI never builds the C++ code.

The main repo's downstream job (weather §7.4) builds and tests this repo
too, so a WIT change that breaks routing is seen in the main repo's PR.

### 10.3 Release and signing

As weather §7.6: a tag `v1.2.3` builds reproducibly, packs
`org.dhruva.routing-1.2.3.dhruvaplugin`, signs `plugin.toml` with the
routing repo's own minisign key (held in a GitHub Actions environment that
needs the user's approval per release), and attaches the package and its
sha256 to a GitHub Release. Users install it from there. **A release is
blocked unless every golden scenario passes** in the release run itself.

---

## 11. Manifest

| | Routing (`org.dhruva.routing`) |
|---|---|
| Permissions | `fields-read` (wind, current, waves), `chart-query` (land and depth), `routes-read` (start and end from marks and routes), `position` (start at the boat), `propose` (save as route, as a draft), `files` (open a polar or boat file) |
| Not asked | `network`: routing never goes online, so its install screen has no "can send data out" line; `notices` |
| Memory | 256 MiB (§7.3) |
| Storage | 64 MiB (polars, the last result) |

---

## 12. Plugin-interface gaps

Same rule and columns as weather §6: after the 1.0 freeze an existing
record, enum or variant never changes; **Before the freeze** means it
changes a type; **In 1.0** means additive but needed by the first
release; **After 1.0** means additive and not needed yet.

### 12.1 Already planned (stage 4 tasks 21–24, or the stage 5 plan)

| # | What routing uses it for | Where |
|---|---|---|
| G1 | Reading big wind grids in parts | Stage 5 plan |
| G2 | `fields-read` and `chart-query` permissions | Task 21 |
| G3 | `fields-changed`: "The forecast has been updated" (§4.1); `chart-time`: the boat on the route | Task 21 |
| G5 | The `fields` shape: quantities with units, datasets, publisher stamped by the engine | Task 22 |
| G6 | `angle-rel-deg` (TWA), `height-m` (waves), `percent` (efficiency), `speed-mps` (renamed from `speed-ms` in the stage 4 final review) | Task 21 |
| G9 | `org.dhruva.routing` installed from a file, signed by a project key | Task 23 |
| G13 | Testkit with fake fields and fake `chart-query` | Task 24 |

Task 24's fake `chart-query` must follow G17's shape, and the testkit
needs a way to draw land, depth areas and dangers for it (a small GeoJSON
file is enough).

### 12.2 New gaps from routing

| # | Gap | What to add | When |
|---|---|---|---|
| G4 | **Time-based layers.** Stage 4 §9.2 says features may carry a time range; `feature` has none. Isochrones and the boat-on-route need it. | A new `set-timed-layer` function in a new interface, taking a new record (feature plus `from-ms`, `to-ms`); the engine shows the features at the chart time and adds their times to the time bar's steps. | In 1.0 (additive; main repo, stage 5) |
| G17 | **`chart-query` shape before it leaves `@unstable`.** The reserved interface (stage 4 `reserved.wit`) cannot express what §6 needs, and once frozen its records and enums can't change. | (a) `check-segments` takes an options record: `min-depth-m` and `clearance-m`; (b) it returns, per segment, the class **and the first point where it failed** (`option<lat-lon>`), so the final check can say where; (c) `land-mask` becomes a **safety mask**: it takes `min-depth-m` and returns two bits a cell: `open`, `land`, `check` (a land-only mask still needs a depth check for every segment); (d) a `safety-depth-m()` call returning the chart's S-52 safety depth, so the route check and the safety contour agree; (e) the rules written in the WIT docs: worst class wins; chart datum; base-map-only water is `unknown` and its land gets at least a 2 nm clearance; the finest chart covering each part decides; at most 10,000 segments a call and a cap on mask cells (4 million) a call. | **Before the freeze** |
| G18 | **Typed results in panels.** `ui-table` cells are strings, so a plugin must format speeds, positions and times itself, without knowing the user's units, position format or time zone; `ui-chart` has no unit for its y axis; there is no quantity for a time of day (ETA) or a short duration (tack penalty in seconds). | A `data-table` case in `ui-kind` whose cells are `number(f64, quantity)`, `time(utc-ms)`, `position(lat-lon)` or `text`; a `data-chart` case with a quantity for the y axis; `quantity` cases `time-utc`, `duration-min`, `volume-l` and `flow-l-h` (fuel, §5.2). These are new cases in Task 21's enums, so they belong in Task 21. | **Before the freeze** |
| G20 | **A "field replaced" event.** The reserved `time-event` variant has `chart-time-changed`, `chart-time-now` and `field-dropped`; Task 21 adds `fields-changed` to `event-kind` but no event says a field was replaced by a newer run. | A `field-replaced(string)` case in `time-event` (and in the protocol), sent to plugins that read that field. | **Before the freeze** (a variant case; add it to Task 21) |
| G7 | **Route drafts with names and times per point.** `route-data` is a name and points; a weather route has an ETA at each point, and a trip's stops (§8.5) should be named route points ("Horta, stop 12 h, leave Wed 07:00"). | A new draft function in a new interface with a richer record (points with name, note, ETA). Until then the ETAs and stops stay in the plugin's result and the draft note. | In 1.0 (additive; wanted for trips with stops) |
| G11 | **One job on several instances** (departure-time optimisation, several routes at once), named in stage 4 §6.3 but not designed. | Host side; a `jobs.fan-out` call later. | After 1.0 |
| G12 | **A plugin sets the chart time** ("Show arrival"). | `chart-time.set(utc-ms)` in a new interface; the time bar still says "not now". | After 1.0 |
| G19 | **Long jobs while the app is in the background on Android.** A frozen host stops a run (§7.4). | The app holds a visible "Routing running · Cancel" notification while a job runs, which keeps the host out of the cached state. Engine and app only, no WIT change. | After 1.0, sooner if the spike shows runs over a minute are common |
| G21 | **A job chip when the panel is closed.** Stage 4 shows a job's progress in the plugin's panel only (§6.3); closing the panel hides it. | The host shows a small chip on the chart for each running job, from the progress the job already reports: name, progress text, Cancel, tap to reopen the panel, "ready" or "stopped" at the end. Below the safety strips, never over them. Host and app only, no WIT change. | In 1.0 (the routing panel must be minimisable) |

Not gaps (already there): user-picked files; job progress and cancel;
layers replaced during a job; new-route drafts; `routes-read` for marks and
routes; the boat's position; settings pages.

---

## 13. Main-repo work for routing

So the plan can split it (beside weather §8):
1. Engine: the `chart-query` service (G17) on the plugin worker pool with
   its CPU budget: segment checks against vector-chart land, depth areas,
   dangers and coverage, and the base map; the safety mask; the safety
   depth read.
2. Engine and app: time-based layers (G4), drawn at the chart time.
3. App: typed tables, chart y units and time values in panels (G18), in
   both sizes and every colour mode.
4. Testkit: fake `chart-query` with drawn islands and shoals, fake fields
   from a GRIB or a uniform wind (G13).

## 14. Failure cases

| Case | What happens |
|---|---|
| Power route needs more fuel than tank minus reserve | Warned in the result and the draft note, with the amounts; the route is still shown (planning advice, not an alarm) |
| No wind field covers the start | "Routing needs a wind forecast for this area." with a button that opens the weather panel |
| Forecast ends before the end | The route stops at the last step; the panel says how far short |
| No route found (land or limits block every heading) | "No route found: every heading is blocked at step 7 (land 60%, max wind 40%)", from the per-reason counts the classic engine keeps |
| A polar or boat file is bad | Named with the line; the old polar stays chosen |
| Out of the plugin's memory budget | The run stops: "Route too big for this device: use a larger time step or a smaller area." Never a crash |
| The user cancels | Stops within a step; isochrones so far stay on the chart, marked "cancelled" |
| Dhruva goes to the background on Android | The job may be frozen or killed by Android (stage 4 §6.2); on return: "Routing stopped: Dhruva was in the background. Run again." Never a strike |
| `chart-query` is busy (CPU budget) | The job waits and the progress row says "Checking charts…"; never skips the check |
| No vector charts at all | Every leg is "unknown depth"; the panel says so before the run starts |
| Routing plugin stopped or crashed | Its layers stay, marked "(stopped)" (stage 4 §6.4); a draft already made stays in the queue |
| A core alarm sounds | No effect: alarms never wait on plugins |

## 15. Questions for the user

Asked one at a time.

1. **Legs with unknown depth** (§6.2). **Decided 2026-12-23:** keep them
   and warn: dashed in amber, listed in the result and the draft note; a
   setting avoids them instead.
2. **Finer land where only raster charts exist** (§6.3). **Decided
   2026-12-23:** no new land data in 1.0; the world map with a 2 nm berth
   and a warning. A finer-land download is a later decision.

3. **Power-boat routing** (§5.2). **Decided 2026-12-23:** a basic power
   mode in 1.0 (cruise speed and burn, wave and wind tables, wave and
   wind limits, headings all round, fuel estimate with a reserve
   warning); minimum-fuel routing and motion-comfort models later.

4. **Multi-leg trips** (§8.5). **Decided 2026-12-23:** stops (with a
   stay or a departure time) and via points (pass through, leave to port
   or starboard with a clearance, pass between two points) in 1.0, legs
   routed in turn,
   night arrivals warned; choosing stops automatically later.

Raised by the user on 2026-12-23 and designed in: the time step follows
the water (§3.3), and the land check uses the finest chart on the device
with exact shapes (§6.3).

Settled without asking (my calls, can change at review): the reference is
the classic code at tag `v1.15.45.7`, not the vendor copy (§3.1); no GRIB
reader in routing, files go through the weather plugin (§4.2); no polars
bundled (§5); the route check uses the chart's safety depth (§6.1); the
reference tablet and targets (§7); 256 MiB memory (§7.3); one result kept
(§8.6).

## 16. Left to the plan

- The exact WIT for G4, G17 and G18.
- The spike (§7.2): the merge port's speed and memory on the reference
  tablet, and the safety mask's cost near a coast with ENCs loaded; the
  chart's frame rate during a run, with and without the router yielding.
- Scenario list and golden files (§9).
