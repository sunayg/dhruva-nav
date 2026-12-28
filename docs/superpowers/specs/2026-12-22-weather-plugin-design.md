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
- **Version 1.0 ships the plugin system together with the weather and
  routing plugins**, so there is something to install on day one
  (decided by the user, 2026-12-22; this replaces "weather and routing
  ship after 1.0"). Stage 5 is therefore part of 1.0.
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

### 3.1 What is out there (W1, W4)

**Correction (2026-12-22, from the user):** a first draft said ECMWF could
only be had as whole-world files (about 100 MB for 5 days). That is true
of ECMWF's own server, but OpenCPN's GRIB plugin gets ECMWF and other
models **already cut to the area** from a volunteer server,
`grib.bosun.io` (W4). Checked: ECMWF IFS 0.25°, 5 days, a 10° × 10° box
came back as one 580 KB GRIB2 file.

| Source | Reached by | Crops area | Models | Terms | Fits the broker? |
|---|---|---|---|---|---|
| **grib.bosun.io** ("OpenCPN world forecast", run by a volunteer) | `https://grib.bosun.io/grib?model=…&latmin=…&latmax=…&lonmin=…&lonmax=…&length=…&encoding=ccsds`, no account; `/models` lists models and the latest run (tested) | **Yes**, and cuts the forecast length | ECMWF IFS 0.25° and 0.1°, ECMWF AIFS, DWD ICON 0.25° and 0.125° (regridded to lat/lon), NOAA GFS 0.25°, ECCC GDPS, Météo-France ARPEGE, **currents**: NOAA RTOFS 0.25° and 0.1°, Copernicus SMOC (with tides) | Each model's own licence, listed on the server (CC BY 4.0 for ECMWF and DWD; public domain for NOAA; ECCC end-use licence; Etalab 2.0 for ARPEGE; Copernicus Marine licence). Best effort, no guarantees. **The operator asks to be told before other software points at it**, as the API may change. Fair use: ask only for what you need, don't poll. Limits: 20,000 square degrees for 72 h or more | **Yes.** One request, one file, written to the folder |
| **NOAA NOMADS GRIB filter**: GFS 0.25° and GFS-Wave 0.25° | `https://nomads.ncep.noaa.gov/cgi-bin/filter_*.pl`, no account; one request per forecast step (tested) | **Yes** | GFS, GFS-Wave (waves) | US government data. 120 requests a minute per address across NWS sites; over that, addresses may be blocked (NWS notice 2021) | **Yes.** About 2.6 KB per field per step for a 10° box |
| Regional fixed files listed in OpenCPN's `sources.json` (W4) | HTTPS, fixed areas | Fixed areas | MET.NO (Norway: weather, current, waves), HARMONIE (Netherlands), BSH (German currents), Copernicus Baltic currents | Per provider | Yes; later |
| ECMWF's own open-data server | `data.ecmwf.int`, byte ranges | **No**: whole-world fields | ECMWF | CC BY 4.0 | Too big (about 100 MB for 5 days); not needed while grib.bosun.io cuts it |
| DWD's own server | `opendata.dwd.de` | No; icosahedral grid | ICON | CC BY 4.0 | No: too big; grib.bosun.io regrids it |
| Open-Meteo | JSON API | Yes | many | Non-commercial only | No: not GRIB |
| Saildocs, zyGrib | E-mail | Yes | GFS and others | Free; zyGrib needs an account | No (e-mail); the files they mail back can be opened (§5.4) |
| XyGrib / OpenGribs server | **HTTP** only in OpenCPN's code | Yes | several | CC BY-NC-SA 4.0 | No: plain HTTP, and non-commercial terms |
| Copernicus Marine directly | Account | Yes | currents, waves | Free with account | No: NetCDF, needs a login (grib.bosun.io serves SMOC as GRIB) |

### 3.2 Sources in the first release

Decided by the user (2026-12-22): **NOAA, plus every model grib.bosun.io
serves.** The user does not want a sailor mid-passage to depend on one
volunteer's server, so NOAA stays the default and the fallback:

- **NOAA NOMADS is the default and the dependable path** (my call on the
  default, from the user's concern): GFS 0.25° (wind, gust, pressure, rain,
  air temperature) and GFS-Wave 0.25° (waves), from NOAA's own servers.
  Host: `nomads.ncep.noaa.gov`.
- **All grib.bosun.io models, labelled as a community server**
  ("via grib.bosun.io, community server, best effort"): ECMWF IFS 0.25°
  and 0.1°, ECMWF AIFS 0.25°, DWD ICON 0.25° and 0.125°, ECCC GDPS 0.15°,
  Météo-France ARPEGE 0.25°, and **currents**: NOAA RTOFS 0.25° and
  0.1°, Copernicus SMOC 1/12° (with tides). GFS is taken from NOAA
  directly, not through grib.bosun.io. Host: `grib.bosun.io`.
- **The model list is data in the plugin**, one entry per model: its
  name on the server, title, resolution, longest forecast, area limits,
  which GRIB parameters map to which fields, and the licence text to
  show. `/models` says which are up to date; a model the plugin has no
  entry for is not offered until a plugin update adds it (my call: its
  parameters and licence must be checked first).
- **Model picker:** wind models first (ECMWF IFS 0.25° at the top, then
  GFS from NOAA, ICON, AIFS, ARPEGE, GDPS, ECMWF 0.1°), then a "Currents"
  group (SMOC, RTOFS). Each shows resolution, longest forecast and
  licence. A current model downloads alongside a wind model as a second
  file. **The operator was told on 2026-12-22**, as the
  server asks ("please first let me know"), so they can warn the project
  of API changes. If they ask us not to use it, 1.0 ships NOAA only.
- **When grib.bosun.io fails** (no answer, an error, or the model marked
  "outdated"), the panel says so plainly and offers GFS from NOAA in one
  tap. The forecast already on the device stays on the chart, with its
  age shown (§5.4). A failed download never deletes a forecast.
- **Open any GRIB file** (decided by the user, 2026-12-22): "Open GRIB
  file…" sits beside Download as an equal, not a hidden extra. A sailor
  can get a file from anywhere (Saildocs, a club, another app, a USB
  stick, a provider Dhruva does not know) and load it. It works offline
  and is the answer when every server is out of reach.

Later, each its own decision (not in the first release):
- **User-added servers**: servers described by a small source file
  (URL pattern with the area, model and length, the models, the licence)
  that a user imports or types in, each approved by the user on a screen
  like the install screen. Needs a stage 4 addition: a plugin asking the
  user to allow one more host (gap G16). Publishing the "cut on request"
  format would let clubs or the project run more servers.
- **Saildocs by e-mail**: the plugin writes the request for the user to
  send from their own mail (works over Iridium and Sailmail); the reply's
  GRIB file is opened as any other. Which models Saildocs offers today is
  to be checked.
- Regional fixed files (MET.NO, HARMONIE, BSH, Baltic), and ECMWF direct
  from `data.ecmwf.int` for fast links.

Every field shows its source and licence in its Overlays row and in the
panel, with the wording each provider asks for (W4): "ECMWF IFS, CC BY
4.0"; "DWD ICON, CC BY 4.0"; "Contains information licensed under the
Data Server End-use Licence of Environment and Climate Change Canada"
(GDPS); "Météo-France, Licence Ouverte 2.0" (ARPEGE); "Generated using
E.U. Copernicus Marine Service Information" (SMOC); "NOAA" (GFS,
GFS-Wave, RTOFS). Each grib.bosun.io model adds "via grib.bosun.io".
Currents from a community server have no official fallback in 1.0; the
panel says so, and the last current forecast stays on the chart.

### 3.3 Being a good client

- **grib.bosun.io:** check `/models` before a download; download again
  only when `lastrun` changes; never poll on a timer (auto-refresh, if it
  comes, checks `/models` at most once an hour). A 400 answer's plain text
  is shown to the user, as the API asks ("requested area is too large").
  Allow up to a minute for the server to prepare a large file.
- **NOMADS:** at most one request a second (half the stated limit). The
  filter answers a bad request with HTTP 200 and an HTML page (W1 §1).
- **Every reply must start with `GRIB`**, or it is refused and the error
  shown.
- On HTTP 429 or 403 the job stops and names the source; it never retries
  in a loop.
- **User-Agent:** the broker's own, naming Dhruva and its version (so an
  operator can see who is calling), and no user data.
- The source list (hosts, URL shapes, models, limits, licences) is a data
  file inside the plugin, so fixing a URL is a plugin update, not an app
  update.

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
| GRIB2 grids (section 3) | **3.0** regular lat/lon (both sources, W3); **3.40** Gaussian, regridded to lat/lon (common in files from elsewhere) | 3.10 Mercator, 3.30 Lambert, regridded (grib_pi reads these, W2 §10) |
| GRIB2 products (section 4) | 4.0 (instant), 4.8 (accumulated or max over a time: rain, gust), 4.1 and 4.11 (ensemble members read as the control or skipped) | other templates |
| GRIB2 packing (section 5) | **5.0** simple (NOMADS, W3), **5.42** CCSDS (grib.bosun.io with `encoding=ccsds`, ECMWF, W3), 5.2 and 5.3 complex, 5.4 IEEE float, **5.40** JPEG2000 (grib.bosun.io's default packing and common in files from elsewhere; grib_pi reads it, W2 §10) | 5.41 PNG (grib_pi does not read it either) |
| Bitmaps | 0 (present), 254, 255 | — |
| GRIB1 | grid type 0 (lat/lon), simple packing, parameter table 2 | other grids |

Parameters mapped to field quantities (others are listed in the panel as
"not shown"): 10 m wind u/v; gust; mean-sea-level pressure; significant
wave height, mean or peak wave direction and period (total sea, wind sea,
swell); total precipitation (turned into a rate between steps) and rain
rate; 2 m air temperature; sea surface temperature; CAPE; total cloud;
surface current u/v. Parameter codes follow WMO tables plus the NCEP and
ECMWF local codes grib_pi knows.

Since the user may open a file from anywhere, the reader aims to open
what OpenCPN's grib_pi opens (W2 §10), and names what it cannot ("message
7 uses PNG packing, not supported") rather than failing the whole file.

Decoders that need C in other projects: CCSDS (libaec, BSD-2) and
JPEG2000. The plan checks for **pure-Rust** decoders that build for
`wasm32-wasip2` first; if none is good enough, CCSDS is ported from
libaec (small, BSD-2, notice kept). JPEG2000 is needed in the first
release because users open files from anywhere; if no pure-Rust decoder
is good enough, the plan weighs porting OpenJPEG's decoder against
building it with `wasi-sdk`. No C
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

**The sailing set** (decided by the user, 2026-12-22): wind, gusts,
pressure, waves, rain, and currents (RTOFS and SMOC downloads, or opened
files). Air and sea
temperature, CAPE and cloud are not drawn in the first release; if a file
holds them, the panel lists them as "in the file, not shown yet".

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
- **Request sizes.** A grib.bosun.io download is one file, cut to the
  area and length (580 KB for 5 days of ECMWF over a 10° box). A NOMADS
  download is one small request per forecast step, so each reply is a few
  KB to tens of KB, progress shows per step ("12 of 41 steps") and a
  broken download resumes: steps already on disk are not fetched again
  (my call).
- **Slow links.** The broker ends a download after 10 minutes (stage 4
  §10.2). A 580 KB file takes about 30 minutes on a 2.4 kbit/s satellite
  phone link. So the plugin splits a grib.bosun.io request that would take
  longer than 5 minutes at the speed it last measured into area tiles,
  one file each (my call), and the broker's rule is relaxed for downloads
  to files: the 10-minute limit applies only while no bytes arrive for
  30 s, up to 60 minutes in all (gap G14). Users on the slowest links
  will often use Saildocs by e-mail instead; those files open as any
  other (below).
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
  packing, with a 25% margin) before the user taps Download. Above a
  limit the user sets (default **10 MB**; decided by the user,
  2026-12-22) Download asks once more: "This download is about 34 MB.
  Download anyway?" Nothing is blocked, so a boat on Starlink or marina
  Wi-Fi is not held back, and nobody runs up a satellite bill by
  mistake. The estimate is rough for grib.bosun.io, which sends the
  model's whole set; the panel says "about".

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
- **What to get** (NOAA only): wind (always), gust, pressure, waves,
  rain; all on by default. grib.bosun.io takes no list of parameters: it
  sends the model's set, and the plugin shows the sailing set from it.
- **Estimated size** and **Download**. A progress row with Cancel while it
  runs.
- **Auto-refresh** (later, gap G10): fetch the same request again when a
  new model run is out.

### 5.6 Manifest

| | Weather (`org.dhruva.weather`) |
|---|---|
| Permissions | `network` (download forecasts), `files` (open a GRIB file), `routes-read` (area around the active route) (no `notices`: the app's job chip shows a finished or failed download, decided 2026-12-28) |
| Not asked | `position`: the plugin never learns where the boat is |
| Hosts | `grib.bosun.io`, `nomads.ncep.noaa.gov` |
| Memory | 256 MiB (decoding a large file) |
| Storage | 256 MiB |

Privacy: every download sends the chosen area to the server
(grib.bosun.io or NOAA), and an area around the active route says roughly
where the boat is going. The panel says so under Download ("grib.bosun.io
will see the area you ask for"). No user data goes in any header.

---

## 6. Plugin-interface gaps

What the weather plugin needs that stage 4 does not provide yet. The question
for each: **must it land in stage 4 before the API freezes, or can it wait**
(added later without breaking)?

The rule (stage 4 §7.1, R3.1): after the freeze, an existing record, enum
or variant never changes. Adding a **case** to an enum or variant, or a
**field** to a record, is breaking. New interfaces, functions and types can
be added at any time with `@since`.

**The API freezes at 1.0, and 1.0 ships with weather and routing**
(decided by the user, 2026-12-22). So the freeze comes after stage 5, and
both plugins prove the API before it is fixed. In the table:
- **Before the freeze**: changes a type, so it must be in 1.0 or never;
- **In 1.0**: additive, but the first weather or routing release needs it;
- **After 1.0**: additive and not needed by the first release.

| # | Gap | Who needs it | What to add | When |
|---|---|---|---|---|
| G1 | **Big data across the host boundary.** Every host message is capped at about 1.9 MiB (`MAX_HOST_MSG_BODY`), but `fields.publish(meta, list<grid>)` and `read-grid` are single calls. A 30° × 30° box at 0.25° with u/v over 40 steps is about 4.7 MB. | both | Split into parts by the host, as layers already are (`LayerPart`): the guest call stays one call. Same for any future big reply. Also a per-call limit stated in the WIT docs. | In 1.0 (host and protocol; `fields` is a new interface) |
| G3 | **Chart time events.** `time-events` is reserved, but the plugin cannot say it wants them (`event-kind` is closed) and `on-event` takes the closed `event` variant. | both | `chart-time` and `fields-changed` cases in `event-kind`; a new guest export `on-time-event` in a new interface (new exports are additive). | **Before the freeze** (the `event-kind` cases); the rest in 1.0 |
| G5 | **The `fields` interface itself**, before it is made stable: a fixed quantity list with units (today a string); height or level (10 m wind, 2 m air); dataset id grouping fields of one file; the publisher stamped by the engine, not sent by the plugin; longitudes −180…180 and antimeridian handling; replacing and removing a field; limits (fields per plugin, cells per grid, bytes per plugin in the store). | both | Change the reserved `fields` interface (it is `@unstable`, so it may change). | **Before the freeze** (`fields` leaves `@unstable` in 1.0) |
| G6 | **Panel units.** The panel `quantity` enum has no wind angle relative to the boat (TWA must not be shown as a true bearing, and must never be converted to magnetic), no height in m (waves), no rain rate, no percent, no m/s. | both | Cases `angle-rel-deg`, `height-m`, `rain-mm-h`, `percent`, `speed-mps`. | **Before the freeze** (changes an enum) |
| G8 | **Picking an area on the chart.** The panel can pick a point (`ui-position`) but not a box, and a plugin cannot read the visible chart area. | weather | A `ui-area` widget case and a `set-area` action, or a `view` interface with the visible box. | **Before the freeze** for the widget (changes `ui-kind` and `ui-action`); a `view` interface after 1.0 |
| G9 | **Reserved ids from a file.** The engine refuses every `org.dhruva.*` package from a file (`package.rs`). The project's plugins install from files (decided 2026-12-22), so the engine must accept a reserved id when it is signed by a project key the app ships. | both | Engine install rule plus shipped public keys. | In 1.0 (engine install rule; not a WIT change) |
| G10 | **Jobs a plugin starts itself, and timers.** Jobs start only from a person's command. Auto-refresh of forecasts and "re-route when a new forecast arrives" need a timer and a self-started job. | weather (later), routing (later) | A `timers` interface and `jobs.start`, bounded (one timer per plugin, at least 15 min apart). | After 1.0 |
| G13 | **A test host for outside authors.** Plugin repos need to run their plugin in CI without the app: fake fields, fake `chart-query`, recorded network replies, and checks on layer and panel output. | both | A `dhruva-plugin-testkit` crate (Apache-2.0 OR MIT) beside the SDK. | In 1.0 (needed when stage 5 starts; not a WIT change) |
| G14 | **Downloads on slow links.** The broker ends any download after 10 minutes; one grib.bosun.io file can take 30 minutes on a satellite phone (§5.4). | weather | Broker rule for downloads to a file: end only after 30 s with no bytes, or 60 minutes in all. Engine policy, no WIT change. | In 1.0 (engine only) |
| G15 | **Field store budget.** Stage 4 §6.6 leaves the store's budget to stage 5. | both | 256 MiB on disk in app cache, 64 MiB in RAM on Linux; 128 MiB on disk, 32 MiB in RAM on Android; per plugin at most half (my call). | In 1.0 (engine) |
| G16 | **Servers the user adds.** A plugin may reach only the hosts in its manifest. User-added weather servers need the user to allow one more host at run time. | weather (later) | A `net.request-host(host, reason)` call: the engine shows a screen like the install screen, stores the yes per plugin, and the user can take it back in Settings → Plugins. HTTPS and address rules unchanged. | After 1.0 |

Routing's gaps (G2 permissions, G4 time-based layers, G7 timed route
drafts, G11 parallel jobs, G12 setting chart time, and `chart-query`)
are in the routing design,
`2026-12-22-routing-plugin-design.md` §12 (it replaced the parked
draft). G2 changes an enum, so it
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
- **Users install the plugin from the repo's GitHub Releases** (decided by
  the user, 2026-12-22): download the `.dhruvaplugin` file and open it in
  Settings → Plugins. It is not bundled with the app, so F-Droid builds
  the app alone and weather fixes ship on their own schedule. The stage 8
  catalogue may list it later.
- So the app accepts the reserved `org.dhruva.*` ids from a file only
  when the package is signed by a project key the app ships (G9). The
  app ships the public key of each project plugin repo.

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
| Download fails part-way (no signal) | Parts on disk (NOMADS steps, grib.bosun.io tiles) are kept; "Download stopped: no connection. Resume?" |
| grib.bosun.io down, or a model "outdated" | Says so; offers GFS from NOMADS instead |
| Source answers 403/429 (rate limit or block) | The job stops, waits no longer than the source's stated limit, and says which source refused; never retries in a loop |
| GRIB file is damaged or uses an unsupported packing | Named and skipped ("gfs.grb2: message 7 uses PNG packing, not supported"); other messages in the file still load |
| Storage quota full | The oldest dataset is offered for deletion; nothing is deleted without a tap |
| Weather plugin stopped or crashed | Its fields stay, marked "(stopped)" and with their age (stage 4 §6.4, §9.3) |
| A core alarm sounds | No effect: alarms never wait on plugins (stage 4) |
## 10. Questions for the user

Asked one at a time; all answered on 2026-12-22.

1. **Which sources** to offer (§3.2). **Decided 2026-12-22:** NOAA
   (default and fallback) and every model grib.bosun.io serves (ECMWF,
   ICON, AIFS, ARPEGE, GDPS, RTOFS and SMOC currents), labelled as a
   community server, with NOAA offered when it fails. User-added servers and
   Saildocs e-mail requests come later.
2. **What shows on the chart** in the first version (§5.2). **Decided
   2026-12-22:** the sailing set (wind, gusts, pressure, waves, rain,
   currents); temperatures, CAPE and cloud later.
3. **How big a download may be** (§5.4). **Decided 2026-12-22:** always
   show the size; ask once more above 10 MB (the user can change the
   limit); never block.
4. **Bundled or installed** (§7.6). **Decided 2026-12-22:** installed
   from the repo's GitHub Releases, not bundled; the app accepts the
   reserved id when signed by a shipped project key (G9).
5. **When the plugin API freezes** (§6). **Decided 2026-12-22:** at 1.0,
   and 1.0 ships the plugin system with the weather and routing plugins,
   so the freeze comes after both have used the API.

Settled without asking (my calls, can change): weather works fully
offline from downloaded files and from GRIB files the user opens (§5.4);
the plugin never asks for the boat's position (§5.6).

## 11. Left to the plan

- Exact WIT for G1–G8 and the field quantity list.
- Renderer details: barb thinning, isoline smoothing, label placement.
- A keyless source for surface currents.
