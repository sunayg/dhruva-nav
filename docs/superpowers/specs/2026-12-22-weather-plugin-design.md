<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Weather plugin (stage 5, part 1): design

Date: 2026-12-22. Status: **draft, being worked through with the user.**
No code until approved (CLAUDE.md, "Design docs and notes").

Stage 5 is split in two (decided by the user, 2026-12-22): **this design
covers the weather plugin only.** Weather routing comes after it, in its
own design; the first draft of that is parked in
`2026-12-22-routing-plugin-design-draft.md` and is not part of this
review.

Builds on:
- the main design, `2026-12-19-dhruva-nav-design.md` §8 stage 5;
- the plugin system design, `2026-12-21-plugin-system-design.md` (branch
  `claude/plugins-design-1a133b`), called **"stage 4 §n"** below, and its
  WIT package `crates/dhruva-plugin-api/wit/` on that branch;
- research with sources: `2026-12-22-weather-and-routing-research-notes.md`
  (W-numbers below point into it).

Marks: **(decided)** comes from the user, CLAUDE.md, the main design or the
stage 4 design. **(my call)** was chosen by the designer and can change at
review. **(pending)** waits for the user's answer.

## Decided before this design

- Weather is a **plugin** in **its own GitHub repo** (for example
  `dhruva-weather`), built against the published SDK like any outside
  author. The SDK, WIT and samples stay in `dhruva-nav`. (decided)
- It ships **after** the plugin system ships as app 1.0. (decided)
- **Safety features never depend on a plugin or the internet.** Nothing
  here touches the anchor watch, MOB, route following or alarms. (decided)
- The engine's weather pieces (field store, field renderers, chart time,
  time bar) were designed in stage 4 §7.5, §9.3, §9.4 and are **built in
  stage 5, in the main repo**. This design adds to them only where the
  plugin showed a need. (decided)
- Stage 5 is split: weather first, routing after, each with its own
  design. (decided, 2026-12-22)

---

## 1. What the weather plugin delivers

A sailor can:
1. pick an area, a forecast length and a model, see the download size,
   and download a GRIB forecast over HTTPS, or open a GRIB file they got
   some other way (email, USB stick, Saildocs);
2. see wind, gusts, pressure, waves, rain, current and more on the chart,
   in Day, Dusk and Night, and step through time with the time bar;
3. use those files with no internet at sea.

What it publishes (fields in the engine's store) is also what weather
routing will read later (stage 4 §7.5); nothing here is shaped only for
routing.

Not in this part: weather routing; climatology; ensemble forecasts;
weather alerts along a route.

## 2. Where the work lives

| Piece | Repo | Licence |
|---|---|---|
| Field store, field renderers, tap-to-read values, chart time, time bar, WIT and SDK changes, test host | `dhruva-nav` (engine, app, `crates/dhruva-plugin-*`) | GPL-3.0-or-later; WIT, SDK, host and protocol "Apache-2.0 OR MIT" (stage 4 §11) |
| GRIB reader, download planner, source catalogue, weather panel | `dhruva-weather` | GPL-3.0-or-later (my call, §7.2) |

The weather plugin never draws pixels: it decodes GRIB into **fields** and
publishes them. The engine draws them (stage 4 §5.3 (c), §9.3).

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
source is a task for the plan (§11).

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
  the field quantity's fixed unit (§6, gap G5): m/s, Pa, m, s, kg m⁻²
  s⁻¹ (rain rate), K, J kg⁻¹, %, degrees true for wave direction (the
  direction waves come **from**, as GRIB gives it).
- Grids that are not regular lat/lon (Gaussian 3.40, Lambert 3.30,
  rotated) are **regridded by the plugin** to a regular lat/lon grid at the
  source's resolution before publishing (my call). The engine then needs
  only one grid shape.
- Longitudes: the plugin publishes west-to-east grids in −180…180 and
  splits a grid that crosses the antimeridian into two parts
  (§6, gap G5).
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

## 6. Plugin-interface gaps

What the weather plugin needs that stage 4 does not provide yet. The question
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
| G3 | **Chart time events.** `time-events` is reserved, but the plugin cannot say it wants them (`event-kind` is closed) and `on-event` takes the closed `event` variant. | both | `chart-time` and `fields-changed` cases in `event-kind`; a new guest export `on-time-event` in a new interface (new exports are additive). | **Before 1.0** (the `event-kind` cases); the rest stage 5 |
| G5 | **The `fields` interface itself**, before it is made stable: a fixed quantity list with units (today a string); height or level (10 m wind, 2 m air); dataset id grouping fields of one file; the publisher stamped by the engine, not sent by the plugin; longitudes −180…180 and antimeridian handling; replacing and removing a field; limits (fields per plugin, cells per grid, bytes per plugin in the store). | both | Change the reserved `fields` interface (it is `@unstable`, so it may change). | Stage 5, before `fields` leaves `@unstable` |
| G6 | **Panel units.** The panel `quantity` enum has no wind angle relative to the boat (TWA must not be shown as a true bearing, and must never be converted to magnetic), no height in m (waves), no rain rate, no percent, no m/s. | both | Cases `angle-rel-deg`, `height-m`, `rain-mm-h`, `percent`, `speed-ms`. | **Before 1.0** (changes an enum) |
| G8 | **Picking an area on the chart.** The panel can pick a point (`ui-position`) but not a box, and a plugin cannot read the visible chart area. | weather | A `ui-area` widget case and a `set-area` action, or a `view` interface with the visible box. | **Before 1.0** for the widget (changes `ui-kind` and `ui-action`); a `view` interface can wait |
| G9 | **Reserved ids from a file.** The engine refuses every `org.dhruva.*` package from a file (`package.rs`). If the project's plugins install from files (pending choice), the engine must accept a reserved id when it is signed by a project key the app ships. | both | Engine install rule plus shipped public keys. | Can wait for the app release before weather ships; not a WIT change |
| G10 | **Jobs a plugin starts itself, and timers.** Jobs start only from a person's command. Auto-refresh of forecasts and "re-route when a new forecast arrives" need a timer and a self-started job. | weather (later), routing (later) | A `timers` interface and `jobs.start`, bounded (one timer per plugin, at least 15 min apart). | Can wait (additive; not needed for the first release) |
| G13 | **A test host for outside authors.** Plugin repos need to run their plugin in CI without the app: fake fields, fake `chart-query`, recorded network replies, and checks on layer and panel output. | both | A `dhruva-plugin-testkit` crate (Apache-2.0 OR MIT) beside the SDK. | Needed when stage 5 starts; not a WIT change, can come after 1.0 |
| G14 | **Download size and time.** The broker allows 10 minutes per download, fine for small parts (§5.4). | weather | No change now. Revisit if a source cannot be split. | No gap today |
| G15 | **Field store budget.** Stage 4 §6.6 leaves the store's budget to stage 5. | both | 256 MiB on disk in app cache, 64 MiB in RAM on Linux; 128 MiB on disk, 32 MiB in RAM on Android; per plugin at most half (my call). | Stage 5 (engine) |

Routing's gaps (G2 permissions, G4 time-based layers, G7 timed route
drafts, G11 parallel jobs, G12 setting chart time, and `chart-query`)
are kept in the parked routing draft,
`2026-12-22-routing-plugin-design-draft.md`. G2 changes an enum, so it
still has to be settled before the freeze even though routing comes
later.

Not gaps (already there): user-picked files (read in parts); downloads to
the plugin folder; HTTP `Range`; job progress and cancel; layers updated
during a job; notices; drafts for a new route; panels with tables, charts
and progress.

---

---

## 7. Repo setup

### 7.1 Layout

The repo is a Cargo workspace building one component for
`wasm32-wasip2`, plus host-side crates for tests. The routing repo will
follow the same pattern.

```
dhruva-weather/
  Cargo.toml (workspace)
  plugin.toml          manifest template
  crates/grib/         GRIB1/2 reader
  crates/sources/      source catalogue, request planner
  crates/plugin/       the component
  tests/               testkit tests
  testdata/            small GRIBs, with their sources and licences
  LICENSE (GPL-3.0)
```

The algorithm crates have no plugin dependency and test on the build
machine with plain `cargo test`; only `crates/plugin` imports the SDK.

### 7.2 Licences

- **dhruva-weather**: GPL-3.0-or-later (my call). Its GRIB reader is
  written fresh. It may port pieces of grib_pi's decoders (GPLv2+/v3+)
  if that saves time. JPEG2000 and CCSDS decoding use permissively
  licensed crates where they exist (§4).
- It runs in the first plugin host, beside other GPL-compatible plugins
  (stage 4 §6.1).
- Every source file starts with an SPDX header, as in the main repo.

### 7.3 Pinning the SDK and WIT

- Each repo depends on the SDK at an **exact version** (`=1.1.0`), and
  its `plugin.toml` names the API version (`api = "1.1"`, stage 4 §8.1).
- **Until 1.0**, the dependency is a git tag of `dhruva-nav` with its
  commit hash in `Cargo.lock`. **From 1.0**, `dhruva-plugin-api`,
  `dhruva-plugin-sdk` and `dhruva-plugin-testkit` are published to
  crates.io from the main repo's release workflow (my call).
- CI checks the built component with `wasm-tools component wit` and fails
  if it imports anything newer than the API version in `plugin.toml`.

### 7.4 How interface changes reach the plugin repos

- A WIT change in `dhruva-nav` that is not additive is a new major, and
  the old major stays supported (stage 4 §7.1). So a plugin never breaks
  because the main repo moved; it only misses new things.
- The main repo's CI gets a **downstream job**: on a PR that touches
  `crates/dhruva-plugin-*`, it checks out both plugin repos' `main`, points
  their SDK dependency at the PR's tree, and builds and tests them. A
  failure blocks the merge unless the PR says it is a new major (my call).
- After an SDK release, Dependabot (or Renovate) in each plugin repo opens
  a PR to bump the pin; normal review and CI decide.

### 7.5 CI in each plugin repo

On every PR: `cargo fmt --check`, `cargo clippy -- -D warnings`,
`cargo test` (host target), the component build for `wasm32-wasip2`, the
`wasm-tools` API check, and testkit tests that load the component in the
test host (G13). A fuzz run of the GRIB reader (§4).

### 7.6 Release and signing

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
## 8. Main-repo work in stage 5

So the plan can split it: the engine and app side, in `dhruva-nav`,
before or beside the plugin repos:
1. WIT: make `fields` and `time-events` real (G3, G5), parts for big
   data (G1).
2. Engine: field store with its budget (G15), field renderers (barbs,
   isolines, shading, arrows, numbers) with Day, Dusk and Night tables,
   tap-to-read, chart time.
3. App: time bar, field rows in Overlays with legend and age, "Weather
   here" in the object sheet; both sizes, Night without white.
4. SDK: the testkit (G13).
## 9. Failure cases

| Case | What happens |
|---|---|
| Download fails part-way (no signal) | Parts on disk are kept; "Download stopped at step 12 of 41: no connection. Resume?" |
| Source answers 403/429 (rate limit or block) | The job stops, waits no longer than the source's stated limit, and says which source refused; never retries in a loop |
| GRIB file is damaged or uses an unsupported packing | Named and skipped ("gfs.grb2: message 7 uses PNG packing, not supported"); other messages in the file still load |
| Storage quota full | The oldest dataset is offered for deletion; nothing is deleted without a tap |
| Weather plugin stopped or crashed | Its fields stay, marked "(stopped)" and with their age (stage 4 §6.4, §9.3) |
| A core alarm sounds | No effect: alarms never wait on plugins (stage 4) |
## 10. Questions for the user

Asked one at a time through the coordinator; answers are written in here
as they come.

1. **Which sources** to offer, and which is the default (§3.2).
   (pending; recommended: NOAA GFS default, ECMWF offered with its size
   shown)
2. **What shows on the chart** in the first version (§5.2). (to ask)
3. **How big a download may be** by default (§5.4). (to ask)
4. **Bundled or installed:** is the weather plugin bundled with the app
   or installed from its repo's releases? (pending; recommended:
   installed, with the app accepting the reserved id when signed by a
   shipped project key, G9)
5. **When the plugin API freezes:** at app 1.0 (with G3, G6, G8 and
   routing's G2 done in stage 4 first) or at the end of stage 5?
   (pending; recommended: at app 1.0)

Settled without asking (my calls, can change): weather works fully
offline from downloaded files and from GRIB files the user opens (§5.4);
the plugin never asks for the boat's position (§5.6).

## 11. Left to the plan

- Exact WIT for G1–G8 and the field quantity list.
- Renderer details: barb thinning, isoline smoothing, label placement.
- A keyless source for surface currents.
