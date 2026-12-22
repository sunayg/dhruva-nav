<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Weather and routing plugins (stage 5): design

Date: 2026-12-22. Status: **draft, for review.** No code until approved
(CLAUDE.md, "Design docs and notes").

Builds on:
- the main design, `2026-12-19-dhruva-nav-design.md` §8 stage 5;
- the plugin system design, `2026-12-21-plugin-system-design.md` (branch
  `claude/plugins-design-1a133b`), called **"stage 4 §n"** below, and its
  WIT package `crates/dhruva-plugin-api/wit/` on that branch;
- research done for this design, with sources:
  `2026-12-22-weather-and-routing-research-notes.md` (W-numbers below point
  into it).

Marks: **(decided)** comes from the user, CLAUDE.md, the main design or the
stage 4 design. **(my call)** was chosen by the designer and can change at
review. **(pending)** waits for the user's answer through the coordinator.

## Decided before this design

- Weather and routing are **plugins**, each in **its own GitHub repo**
  (for example `dhruva-weather` and `dhruva-routing`), built against the
  published SDK like any outside author. The SDK, WIT and samples stay in
  `dhruva-nav`. (decided)
- Routing **ports OpenCPN's `weather_routing_pi` 1.x** to Rust and stays
  GPL. (decided)
- Both ship **after** the plugin system ships as app 1.0. (decided)
- **Safety features never depend on a plugin or the internet.** Nothing
  here touches the anchor watch, MOB, route following or alarms. (decided)
- The engine's GRIB-shaped pieces (field store, field renderers, chart
  time, time bar, chart queries) were designed in stage 4 §7.5, §9.3, §9.4
  and are **built in stage 5, in the main repo**. This design adds to them
  only where the plugins showed a need. (decided)

---

## 1. What stage 5 delivers

A sailor can:
1. pick an area, a forecast length and a model, see the download size,
   and download a GRIB forecast over HTTPS, or open a GRIB file they got
   some other way (email, USB stick, Saildocs);
2. see wind, gusts, pressure, waves, rain, current and more on the chart,
   in Day, Dusk and Night, and step through time with the time bar;
3. use those files with no internet at sea;
4. give a start, an end, a departure time and a boat polar, and get a
   weather route computed by isochrones, checked against land and chart
   depths;
5. see the isochrones and the route on the chart, and save the route by
   approving a draft. Activating it stays a separate, normal step.

Not in stage 5 (later, by the main design): climatology, departure-time
optimisation, ensemble forecasts, routing on the watch.

## 2. Where the work lives

| Piece | Repo | Licence |
|---|---|---|
| Field store, field renderers, tap-to-read values, chart time, time bar, `chart-query`, WIT and SDK changes, test host | `dhruva-nav` (engine, app, `crates/dhruva-plugin-*`) | GPL-3.0-or-later; WIT, SDK, host and protocol "Apache-2.0 OR MIT" (stage 4 §11) |
| GRIB reader, download planner, source catalogue, weather panel | `dhruva-weather` | GPL-3.0-or-later (my call, §8.2) |
| Isochrone router, polars, safety check, routing panel, reference runner | `dhruva-routing` | GPL-3.0-or-later (decided: ports GPL code) |

The weather plugin never draws pixels: it decodes GRIB into **fields** and
publishes them. The engine draws them (stage 4 §5.3 (c), §9.3). The routing
plugin never reads GRIB: it reads **fields** from the engine (§6.2).

---

## 3. Weather plugin: sources

### 3.1 What is out there (W1)

| Source | Reached by | Crops area on the server | Format | Terms | Fits the broker? |
|---|---|---|---|---|---|
| **NOAA NOMADS GRIB filter**: GFS 0.25° (wind, gust, pressure, rain, air temperature, CAPE, cloud) and GFS-Wave 0.25° (wave height, direction, period) | `https://nomads.ncep.noaa.gov/cgi-bin/filter_*.pl`, no account. One request is one forecast step, with the area and variables in the query (tested) | **Yes** | GRIB2, repacked as simple packing (W3) | US government work, no licence statement found (W1 §1). Rate limit: 120 requests a minute per address across NWS sites; addresses that go over may be blocked (NWS notice 2021) | **Yes.** A 10° × 10° box is about 2.6 KB per field per step; 5 days at 3 h of wind, pressure, gust and rain is about 0.5 MB in 41 requests |
| **ECMWF open data**: IFS 0.25° (wind, gust, pressure, rain, air temperature; waves) | `https://data.ecmwf.int/forecasts/...`, no account. A `.index` file per step gives each field's byte range (tested) | **No**: whole-globe fields, 300–750 KB each | GRIB2, CCSDS packing (W3) | CC BY 4.0 plus ECMWF terms: attribution required | **Yes, per field by `Range`**, but large: 5 days at 3 h of 4 fields is about 100 MB |
| DWD ICON open data | `https://opendata.dwd.de/...` | No; global files 3.9 MB per field and step; icosahedral grid | GRIB2 | CC BY 4.0 for some data; ICON terms not confirmed | No: too big, needs regridding from icosahedral |
| Open-Meteo | JSON API | Yes | **No GRIB** | CC BY 4.0, non-commercial only, call limits | No (not GRIB; terms bar commercial users) |
| Saildocs, zyGrib (what OpenCPN's grib_pi "Request" uses) | E-mail | Yes | GRIB | Saildocs free; zyGrib needs an account | No (e-mail); users can open the files they mail back (§5.4) |
| XyGrib / OpenGribs server | HTTPS | — | GRIB | CC BY-NC-SA 4.0 | No: non-commercial terms clash with a GPL app anyone may sell |
| Copernicus Marine (currents, waves) | Account | Yes | NetCDF, Zarr | Free with account | No (not GRIB, needs login) |

Surface **currents**: no keyless GRIB source over HTTPS was confirmed
(NOMADS lists RTOFS, but its filter was not found, W1 §1). Currents come
from GRIB files the user opens in the first release. Finding a current
source is a task for the plan (§12).

### 3.2 Sources in the first release

- **NOAA NOMADS, GFS 0.25° and GFS-Wave 0.25°: the default** (my call).
  It crops on the server, each reply is tiny, it needs no account, and its
  terms are the plainest. Hosts in the manifest:
  `nomads.ncep.noaa.gov` only.
- **ECMWF open data, IFS 0.25°: offered, not default** (my call). A second
  model is worth having in port on Wi-Fi. The panel shows its size before
  download (it cannot crop), and the field's Overlays row and the panel
  show "ECMWF, CC BY 4.0" as the licence asks. Host:
  `data.ecmwf.int`.
- Later: DWD ICON (needs regridding), a current source, and any source a
  user asks for, as a plugin update (new hosts are shown again at
  install, stage 4 §8.3).

### 3.3 Being a good client

- **Pacing:** at most one request a second to NOMADS (60 a minute, half
  the stated limit), whatever the number of users on one boat (my call).
  On HTTP 429 or 403 the job stops and says which source refused; it never
  retries in a loop.
- **Checking:** the NOMADS filter answers a bad request with HTTP 200 and
  an HTML page (W1 §1), so every reply must start with `GRIB`, or it is
  refused and the error shown.
- **Latest run:** the plugin picks the newest cycle (00, 06, 12, 18 UTC)
  whose files exist, by asking for the last step it needs first; if that
  is not there yet it falls back one cycle.
- **User-Agent:** the broker's own (no user data in it).
- The source list (hosts, URL shapes, steps, parameters, licences) is a
  data file inside the plugin, so fixing a URL is a plugin update, not an
  app update.

---

## 4. Weather plugin: GRIB reader

Dhruva's own reader (main design §8), written in Rust in the weather repo
(`crates/grib`), with no plugin dependency so it tests on the build
machine. It must never panic on bad input (CLAUDE.md): every length and
offset is checked, and a bad message is skipped and named, as a bad chart
is.

| | First release | Later |
|---|---|---|
| Editions | **GRIB2** and **GRIB1** (user files: Saildocs, older tools, the upstream routing test file is GRIB1, W2 §7) | — |
| Compression around the file | `.gz`, `.bz2` | — |
| GRIB2 grids (section 3) | **3.0** regular lat/lon (both sources, W3) | 3.40 Gaussian, 3.10 Mercator, 3.30 Lambert, regridded to lat/lon (grib_pi reads these, W2 §10) |
| GRIB2 products (section 4) | 4.0 (instant), 4.8 (accumulated or max over a time: rain, gust), 4.1 and 4.11 (ensemble members read as the control or skipped) | other templates |
| GRIB2 packing (section 5) | **5.0** simple (NOMADS, W3), **5.42** CCSDS (ECMWF, W3), 5.2 and 5.3 complex, 5.4 IEEE float | **5.40** JPEG2000 (grib_pi reads it with JasPer, W2 §10); 5.41 PNG (grib_pi does not read it either) |
| Bitmaps | 0 (present), 254, 255 | — |
| GRIB1 | grid type 0 (lat/lon), simple packing, parameter table 2 | other grids |

Parameters mapped to field quantities (others are listed in the panel as
"not shown"): 10 m wind u/v; gust; mean-sea-level pressure; significant
wave height, mean or peak wave direction and period (total sea, wind sea,
swell); total precipitation (turned into a rate between steps) and rain
rate; 2 m air temperature; sea surface temperature; CAPE; total cloud;
surface current u/v. Parameter codes follow WMO tables plus the NCEP and
ECMWF local codes grib_pi knows.

Decoders that need C in other projects: CCSDS (libaec, BSD-2) and
JPEG2000. The plan checks for **pure-Rust** decoders that build for
`wasm32-wasip2` first; if none is good enough, CCSDS is ported from
libaec (small, BSD-2, notice kept) and JPEG2000 waits (my call). No C
library is built into the component unless the plan shows it builds
reproducibly with `wasi-sdk`.

Tests: the upstream synthetic GRIB1 (W2 §7), small cut-outs of real
NOMADS and ECMWF files (US government work and CC BY, attributed in
`testdata/README`), and fuzzing of the decoder (no panics, bounded
memory) in CI.

---


## 5. Weather plugin: display, time and offline use

### 5.1 From GRIB file to fields

- The plugin decodes a GRIB file in a **job** (stage 4 §6.3), never in a
  quick call: decoding a 20 MB file can take seconds on a budget tablet.
- Each GRIB parameter becomes one **field** (stage 4 §9.3): a regular
  lat/lon grid, one grid per time step, `f32`, NaN for "no data", vectors
  as u (east) and v (north) in m/s. Units are converted by the plugin to
  the field quantity's fixed unit (§7, gap G5): m/s, Pa, m, s, kg m⁻²
  s⁻¹ (rain rate), K, J kg⁻¹, %, degrees true for wave direction (the
  direction waves come **from**, as GRIB gives it).
- Grids that are not regular lat/lon (Gaussian 3.40, Lambert 3.30,
  rotated) are **regridded by the plugin** to a regular lat/lon grid at the
  source's resolution before publishing (my call). The engine then needs
  only one grid shape.
- Longitudes: the plugin publishes west-to-east grids in −180…180 and
  splits a grid that crosses the antimeridian into two parts
  (§7, gap G5).
- One GRIB file (one download) is a **dataset**: its fields share a model
  name, a run time and an id. Opening a newer dataset for the same area
  and model replaces the older one's fields (my call).

### 5.2 What shows on the chart

Drawn by the **engine's built-in field renderers** (stage 4 §9.3), never by
the plugin. Stage 5 builds these renderers in the main repo:

| Quantity | Default look | Other looks the user can switch on |
|---|---|---|
| Wind (10 m u/v) | Barbs (knots, WMO style: 5 kn half, 10 kn full, 50 kn pennant), thinned so barbs keep a fixed spacing in mm | Speed shading; arrows; numbers |
| Gust | Speed shading | Numbers |
| Pressure (MSL) | Isobars every 4 hPa, labelled, highs and lows marked H and L | Shading; isobars every 2 hPa |
| Significant wave height | Shading | Isolines every 1 m; numbers |
| Wave direction and period | Arrows (from direction), length by period | Numbers |
| Rain rate | Shading, nothing drawn below 0.1 mm/h | — |
| Current (surface u/v) | Arrows, coloured by speed | Speed shading; numbers |
| Air temperature, sea temperature, CAPE, cloud | Shading | Isolines; numbers |

- **Colours come from engine tables per colour mode**, as stage 4 §9.3
  says. Day ramps are colour-blind safe (my call; e.g. viridis-like for
  speeds, a blue ramp for rain). **Dusk** uses the same ramps darkened.
  **Night has no white and no hue**: every ramp becomes dark-red steps on
  black, barbs, arrows and isobars are dim red lines, and shading is drawn
  as at most 6 bands so the steps can still be told apart (my call).
  Night mode keeps the 35% area-fill cap (stage 4 §9.2) for shading.
- A **legend** for the shading in use (colour steps with values in the
  user's units) shows in the field's Overlays row, drawn by the app.
- **Tap to read:** a tap on the chart while a field layer is on adds a
  "Weather here" block to the existing object sheet: each field's value at
  that point and chart time, in the user's units (kn, hPa, m, °C), with the
  model and run time ("GFS 0.25°, run 06Z, +27 h"). The engine samples the
  field store; the plugin is not called.
- Fields draw **in the plugin layer band** (stage 4 §9.2): above charts,
  below track, route, marks, anchor ring and boat. Shading never hides a
  sounding: the opacity caps hold.
- Every field row shows its **age** ("run 06Z, 9 h ago") and turns
  `caution` when the forecast step shown is more than 3 h from any step in
  the file (interpolated far) or the run is more than 24 h old (my call).

### 5.3 Chart time and the time bar

As designed in stage 4 §9.4, built in stage 5 in the main repo:
- One **chart time** in the engine. Fields are shown at the chart time,
  interpolated linearly in time between the two nearest steps (vectors are
  interpolated as u and v, then shown). Outside the dataset's time range a
  field shows nothing, and its Overlays row says "No forecast for Tue
  14:00".
- The **time bar** appears while any time-based layer is on: Previous and
  Next step, Now, Play (loops), and a slider with day ticks. It says
  "Showing Tue 14:00, not now" in `caution` whenever chart time is not now.
  It never covers a safety strip, the SIMULATOR banner or the alarm screen.
  Sizes from new `DhruvaSizes` fields, Compact and Comfortable.
- **Step source:** the union of valid times of the fields and time-based
  layers that are on. Play steps 1 h of forecast per 0.5 s (my call).
- The weather plugin does not drive chart time; it is told about it
  (gap G3) so its panel can say which step is showing.

### 5.4 Downloads, storage and offline use

- **A download is a job** that calls `net.fetch` with `to-file`, so the
  body goes straight to the plugin's folder and counts against its quota
  (stage 4 §10.2). The ~1.9 MB in-memory reply limit only matters for
  small requests (catalogues, index files), which fit easily.
- **Small requests, not one big one.** Each request asks for one forecast
  step (NOMADS) or one byte range of one step (ECMWF index files, §3), so
  each reply is tens to hundreds of KB. This keeps each request far inside
  the broker's 10-minute download deadline even on a slow link, lets the
  job report progress per step ("12 of 41 steps, 1.8 MB"), and lets a
  broken download resume: steps already on disk are not fetched again
  (my call). The `Range` header is not on the broker's forbidden list, so
  byte ranges work today.
- **Cancel works** between requests (the job checks `is-cancelled`).
- **HTTPS only, port 443, only manifest hosts** (stage 4 §10.2). The
  manifest lists exactly the hosts of the sources in §3. A source that
  needs another host is a plugin update, shown again at install.
- **Storage:** the manifest asks for **256 MiB** of folder space (my call;
  stage 4 allows up to 1 GiB). The plugin keeps a size limit of its own
  (setting, default 200 MiB) and deletes the oldest datasets first, never
  the one shown. The panel lists datasets with size, area, model, run and
  age, with Delete.
- **Offline:** downloaded datasets stay in the folder and are published
  again as fields at every start (in `init`'s first job; the field store is
  not kept across restarts, my call). Nothing about display needs the
  network after the download.
- **Opening a file** from elsewhere (Saildocs mail attachment, USB stick,
  another app): "Open GRIB file…" uses `files.pick-file`; the plugin copies
  it into its folder in 1 MB reads, then decodes it as any other dataset.
  `.grb`, `.grb2`, `.grib`, `.grib2`, and the same with `.gz` or `.bz2`.
- **Size before download:** the panel shows the estimated download size
  (grid points × parameters × steps × bytes per point for the source's
  packing, with a 25% margin) before the user taps Download, and refuses
  above a hard ceiling the user sets (default 25 MB; my call), so nobody
  runs up a satellite bill by mistake. ECMWF cannot crop, so its default
  request is 2 days at 6 h of wind and pressure (about 18 MB); a longer
  one shows its size and asks the user to raise the ceiling or take fewer
  steps or fields.

### 5.5 Choosing a download

The weather panel has (all from the stage 4 widget set, except the area
picker, gap G8):
- **Area**: "Around the active route" (the route's box plus 2° on each
  side; the default when a route is active) or "Pick an area" on the chart
  (the default otherwise; needs the area widget, G8). "Chart view" comes
  when a plugin can read the visible area (G8, `view` part).
- **Model**: from the source list (§3), with resolution and licence shown.
- **Forecast length**: 1 to 10 days (by model), and **step** 1, 3 or 6 h
  where the model offers it.
- **What to get**: wind (always), gust, pressure, waves, rain, current,
  air temperature, CAPE, cloud. Defaults: wind, gust, pressure, waves,
  rain.
- **Estimated size** and **Download**. A progress row with Cancel while it
  runs.
- **Auto-refresh** (later, gap G10): fetch the same request again when a
  new model run is out.

### 5.6 Manifest

| | Weather (`org.dhruva.weather`) |
|---|---|
| Permissions | `network` (download forecasts), `files` (open a GRIB file), `routes-read` (area around the active route), `notices` (download finished or failed while the panel is closed) |
| Not asked | `position`: the plugin never learns where the boat is |
| Hosts | `nomads.ncep.noaa.gov`, `data.ecmwf.int` |
| Memory | 256 MiB (decoding a large file) |
| Storage | 256 MiB |

Privacy: every NOMADS request sends the chosen area to NOAA, and an area
around the active route says roughly where the boat is going. The panel
says so under Download ("NOAA will see the area you ask for"). ECMWF
downloads send no area (whole-globe fields). No user data goes in any
header.

---

## 6. Routing plugin

### 6.1 What is ported, and from which version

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
so it can produce reference results in CI (§6.7), and it is the "1.x" most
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
| Land check | `RoutePoint::CrossesLand` (GSHHS) | Replaced by `chart-query` (§6.4) |
| Depth check | none in the classic plugin (W2 §4) | **New** (§6.4) |
| Weather input by plugin messages and pointers | `WeatherDataProvider.cpp` | Replaced by fields (§6.2) |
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

### 6.2 How routing gets weather: through the field store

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

### 6.3 Inputs, outputs and what the user sees

The routing panel (stage 4 widgets):
- **Start**: boat position, a mark, or a point on the chart; **End**: a
  mark or a point; or **"Along route"**: the start and end of a saved route
  (the route itself is not followed, as in the classic plugin).
- **Departure time** (date/time widget), default now.
- **Boat**: polar or boat file (opened once, kept in the folder), and
  settings: the constraints and penalties above, as a settings page
  (stage 4 §9.7), with the classic defaults.
- **Safety**: draft of the boat (m) plus a margin (m), and what to do with
  "unknown depth" (§6.4).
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

### 6.4 The safety check against chart depths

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

### 6.5 Run time and memory on a budget Android tablet

**Reference device** (my call): Android 10 or newer, 3–4 GB RAM, eight
Cortex-A53 or A55 cores near 2 GHz (the class of a low-cost 10-inch
tablet). The plugin runs at low priority in the plugin host (stage 4
§6.3), one job on one worker.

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

### 6.6 Polar and boat files

- Read: the classic text format (W2 §5) and boat XML
  (`<OpenCPNWeatherRoutingBoat>` with one or more `<Polar>` entries and
  cross-over contours). Errors name the line ("polar.pol line 7: wind
  speeds must increase").
- Missing cells are estimated as the classic plugin does, and the panel
  says which cells were estimated.
- No network: polars come from files the user picks.

### 6.7 Checking results against the reference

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

### 6.8 Manifest

| | Routing (`org.dhruva.routing`) |
|---|---|
| Permissions | `fields-read` (wind, current, waves), `chart-query` (land and depth), `routes-read` (start and end from marks and routes), `position` (start at the boat), `propose` (save as route, as a draft), `files` (open a polar or boat file) |
| Not asked | `network`: routing never goes online, so its install screen has no "can send your boat's position" line |
| Memory | 384 MiB |
| Storage | 64 MiB (polars, last results) |

---

## 7. Plugin-interface gaps

What the two plugins need that stage 4 does not provide yet. The question
for each: **must it land in stage 4 before the API freezes, or can it wait**
(added later without breaking)?

The rule (stage 4 §7.1, R3.1): after the freeze, an existing record, enum
or variant never changes. Adding a **case** to an enum or variant, or a
**field** to a record, is breaking. New interfaces, functions and types can
be added at any time with `@since`. So "before 1.0" below means: it changes
a type that 1.0 already has.

Whether the freeze is at app 1.0 or at the end of stage 5 is **pending**
(asked; recommended: freeze at app 1.0, with the "before 1.0" rows done).

| # | Gap | Who needs it | What to add | When |
|---|---|---|---|---|
| G1 | **Big data across the host boundary.** Every host message is capped at about 1.9 MiB (`MAX_HOST_MSG_BODY`), but `fields.publish(meta, list<grid>)` and `read-grid` are single calls. A 30° × 30° box at 0.25° with u/v over 40 steps is about 4.7 MB. | both | Split into parts by the host, as layers already are (`LayerPart`): the guest call stays one call. Same for any future big reply. Also a per-call limit stated in the WIT docs. | Stage 5 (host and protocol; `fields` is a new interface) |
| G2 | **Permissions** `fields-read` and `chart-query` are not in the `permission` enum. | routing | Two enum cases. | **Before 1.0** (changes an enum) |
| G3 | **Chart time events.** `time-events` is reserved, but the plugin cannot say it wants them (`event-kind` is closed) and `on-event` takes the closed `event` variant. | both | `chart-time` and `fields-changed` cases in `event-kind`; a new guest export `on-time-event` in a new interface (new exports are additive). | **Before 1.0** (the `event-kind` cases); the rest stage 5 |
| G4 | **Time-based layers.** Stage 4 §9.2 says features may carry a time range; `feature` has none. | routing (isochrones, boat on route) | A new `set-timed-layer` function taking a new record (feature plus `from-ms`, `to-ms`). | Can wait (additive) |
| G5 | **The `fields` interface itself**, before it is made stable: a fixed quantity list with units (today a string); height or level (10 m wind, 2 m air); dataset id grouping fields of one file; the publisher stamped by the engine, not sent by the plugin; longitudes −180…180 and antimeridian handling; replacing and removing a field; limits (fields per plugin, cells per grid, bytes per plugin in the store). | both | Change the reserved `fields` interface (it is `@unstable`, so it may change). | Stage 5, before `fields` leaves `@unstable` |
| G6 | **Panel units.** The panel `quantity` enum has no wind angle relative to the boat (TWA must not be shown as a true bearing, and must never be converted to magnetic), no height in m (waves), no rain rate, no percent, no m/s. | both | Cases `angle-rel-deg`, `height-m`, `rain-mm-h`, `percent`, `speed-ms`. | **Before 1.0** (changes an enum) |
| G7 | **Route drafts with names and times per point.** `route-data` is a name and points only; the engine's `Waypoint` has a name and a note. A weather route has an ETA per point. | routing | A new draft function with a richer record (points with name, note, ETA). | Can wait (additive); until then ETAs go in the draft's note |
| G8 | **Picking an area on the chart.** The panel can pick a point (`ui-position`) but not a box, and a plugin cannot read the visible chart area. | weather | A `ui-area` widget case and a `set-area` action, or a `view` interface with the visible box. | **Before 1.0** for the widget (changes `ui-kind` and `ui-action`); a `view` interface can wait |
| G9 | **Reserved ids from a file.** The engine refuses every `org.dhruva.*` package from a file (`package.rs`). If the project's plugins install from files (pending choice), the engine must accept a reserved id when it is signed by a project key the app ships. | both | Engine install rule plus shipped public keys. | Can wait for the app release before weather ships; not a WIT change |
| G10 | **Jobs a plugin starts itself, and timers.** Jobs start only from a person's command. Auto-refresh of forecasts and "re-route when a new forecast arrives" need a timer and a self-started job. | weather (later), routing (later) | A `timers` interface and `jobs.start`, bounded (one timer per plugin, at least 15 min apart). | Can wait (additive; not needed for the first release) |
| G11 | **One job on several instances** (parallel routing), named in stage 4 §6.3 but not designed. | routing | Host-side; a `jobs.fan-out` call later. | Can wait (first release is single-threaded) |
| G12 | **Plugin sets chart time** ("show arrival"). | routing | `chart-time.set(utc-ms)` in a new interface; the time bar still shows "not now". | Can wait (additive) |
| G13 | **A test host for outside authors.** Plugin repos need to run their plugin in CI without the app: fake fields, fake `chart-query`, recorded network replies, and checks on layer and panel output. | both | A `dhruva-plugin-testkit` crate (Apache-2.0 OR MIT) beside the SDK. | Needed when stage 5 starts; not a WIT change, can come after 1.0 |
| G14 | **Download size and time.** The broker allows 10 minutes per download, fine for small parts (§5.4). | weather | No change now. Revisit if a source cannot be split. | No gap today |
| G15 | **Field store budget.** Stage 4 §6.6 leaves the store's budget to stage 5. | both | 256 MiB on disk in app cache, 64 MiB in RAM on Linux; 128 MiB on disk, 32 MiB in RAM on Android; per plugin at most half (my call). | Stage 5 (engine) |

Not gaps (already there): user-picked files (read in parts); downloads to
the plugin folder; HTTP `Range`; job progress and cancel; layers updated
during a job; notices; drafts for a new route; panels with tables, charts
and progress.

---

## 8. Two-repo setup

### 8.1 Layout

Each repo is a Cargo workspace building one component for
`wasm32-wasip2`, plus host-side crates for tests:

```
dhruva-weather/                       dhruva-routing/
  Cargo.toml (workspace)                Cargo.toml (workspace)
  plugin.toml (manifest template)       plugin.toml
  crates/grib/      GRIB1/2 reader      crates/polar/     polars, boat XML
  crates/sources/   source catalogue,   crates/isochrone/ the port (no I/O)
                    request planner     crates/safety/    land mask, checks
  crates/plugin/    the component       crates/plugin/    the component
  tests/            testkit tests       reference/        C++ runner (GPL)
  testdata/         small GRIBs         testdata/         scenarios, golden
  LICENSE (GPL-3.0)  COPYING notices    LICENSE (GPL-3.0)
```

The algorithm crates have no plugin dependency and test on the build
machine with plain `cargo test`; only `crates/plugin` imports the SDK.

### 8.2 Licences

- **dhruva-routing**: GPL-3.0-or-later (decided). Upstream notices kept.
- **dhruva-weather**: GPL-3.0-or-later (my call). Its GRIB reader is
  written fresh. It may port pieces of grib_pi's decoders (GPLv2+/v3+)
  if that saves time. JPEG2000 and CCSDS decoding use permissively
  licensed crates where they exist (§4).
- Both run in the first plugin host, beside other GPL-compatible plugins
  (stage 4 §6.1).
- Every source file starts with an SPDX header, as in the main repo.

### 8.3 Pinning the SDK and WIT

- Each repo depends on the SDK at an **exact version** (`=1.1.0`), and
  its `plugin.toml` names the API version (`api = "1.1"`, stage 4 §8.1).
- **Until 1.0**, the dependency is a git tag of `dhruva-nav` with its
  commit hash in `Cargo.lock`. **From 1.0**, `dhruva-plugin-api`,
  `dhruva-plugin-sdk` and `dhruva-plugin-testkit` are published to
  crates.io from the main repo's release workflow (my call).
- CI checks the built component with `wasm-tools component wit` and fails
  if it imports anything newer than the API version in `plugin.toml`.

### 8.4 How interface changes reach the plugin repos

- A WIT change in `dhruva-nav` that is not additive is a new major, and
  the old major stays supported (stage 4 §7.1). So a plugin never breaks
  because the main repo moved; it only misses new things.
- The main repo's CI gets a **downstream job**: on a PR that touches
  `crates/dhruva-plugin-*`, it checks out both plugin repos' `main`, points
  their SDK dependency at the PR's tree, and builds and tests them. A
  failure blocks the merge unless the PR says it is a new major (my call).
- After an SDK release, Dependabot (or Renovate) in each plugin repo opens
  a PR to bump the pin; normal review and CI decide.

### 8.5 CI in each plugin repo

On every PR: `cargo fmt --check`, `cargo clippy -- -D warnings`,
`cargo test` (host target), the component build for `wasm32-wasip2`, the
`wasm-tools` API check, and testkit tests that load the component in the
test host (G13). The routing repo adds the reference comparison (§6.7)
against committed golden files; the golden files are regenerated only by
a manual job.

### 8.6 Release and signing

- A tag `v1.2.3` runs the release workflow: a pinned Rust toolchain and
  `--locked` build (reproducible: `SOURCE_DATE_EPOCH`, no paths in the
  binary), then packs `org.dhruva.weather-1.2.3.dhruvaplugin`
  (`plugin.toml` with every file's sha256, `plugin.wasm`), signs
  `plugin.toml` with **minisign** (stage 4 §8.3), adds `plugin.toml.pub`,
  and attaches the package and its sha256 to a GitHub Release.
- **Keys** (my call): one signing key per plugin repo, held by the user.
  The secret key lives in a GitHub Actions **environment** that needs the
  user's approval for each release run, never in a plain repo secret. A
  leaked key affects one plugin only. Trust on first use (stage 4 §8.3)
  means a key change later shows the "different author" warning, so keys
  are kept for the long run, with an offline backup.
- If the app is to accept the reserved `org.dhruva.*` ids from a file
  (G9), the app ships these two public keys.
- How users get the packages (installed from a file, or bundled with the
  app) is **pending** with the user (recommended: from the repos' GitHub
  Releases until the stage 8 catalogue; not bundled, so F-Droid builds the
  app alone and the plugins update on their own schedule).

---

## 9. Main-repo work in stage 5

So the plan can split it: the engine and app side, in `dhruva-nav`,
before or beside the plugin repos:
1. WIT: make `fields`, `chart-query` and `time-events` real (G2, G3, G5),
   parts for big data (G1), timed layers (G4) if taken.
2. Engine: field store with its budget (G15), field renderers (barbs,
   isolines, shading, arrows, numbers) with Day, Dusk and Night tables,
   tap-to-read, chart time.
3. Engine: `chart-query` (`check-segments`, `land-mask`) from the base map
   and vector charts, on the plugin worker pool with its CPU budget.
4. App: time bar, field rows in Overlays with legend and age, "Weather
   here" in the object sheet; both sizes, Night without white.
5. SDK: the testkit (G13).

## 10. Failure cases

| Case | What happens |
|---|---|
| Download fails part-way (no signal) | Parts on disk are kept; "Download stopped at step 12 of 41: no connection. Resume?" |
| Source answers 403/429 (rate limit or block) | The job stops, waits no longer than the source's stated limit, and says which source refused; never retries in a loop |
| GRIB file is damaged or uses an unsupported packing | Named and skipped ("gfs.grb2: message 7 uses PNG packing, not supported"); other messages in the file still load |
| Storage quota full | The oldest dataset is offered for deletion; nothing is deleted without a tap |
| Weather plugin stopped or crashed | Its fields stay, marked "(stopped)" and with their age (stage 4 §6.4, §9.3) |
| Forecast ends before the route does | The route stops there, and the panel says how far short |
| No wind field | "Routing needs a wind forecast" |
| Polar file bad | Named with its line |
| Route impossible (land everywhere, limits too tight) | "No route found", with the counts of rejections by reason (as the classic plugin keeps) |
| Depth unknown on legs | Listed; never shown as checked |
| Run too big for the device | Stopped with advice to use a larger time step |
| App goes to background on Android | Routing job may stop; no strike; panel says so |
| A core alarm sounds | No effect: alarms never wait on plugins (stage 4) |

## 11. Questions sent to the user (pending)

1. **Bundled or installed:** are weather and routing bundled with the app
   (reserved ids, built into each app release) or installed from the
   repos' releases? Recommended: installed from releases, with the app
   accepting the reserved ids when signed by a shipped project key (G9).
2. **When the WIT freezes:** at app 1.0 (with the "before 1.0" gaps
   G2, G3, G6, G8 done in stage 4) or at the end of stage 5? Recommended:
   at app 1.0.

## 12. Left to the plan

- Exact WIT for G1–G8 and the field quantity list.
- Land-mask cell size and refinement near the coast.
- Renderer details: barb thinning, isoline smoothing, label placement.
- The spike: the merge port's speed on the reference tablet, and the
  `check-segments` cost near a coast with ENCs loaded.
