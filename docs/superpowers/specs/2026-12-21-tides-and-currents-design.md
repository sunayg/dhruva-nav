# Tides and currents — design

Date: 2026-12-21. Status: Approved 2026-12-21; built (see plan). A stage 2 piece in
`2026-12-19-dhruva-nav-design.md` (§8), which fixed the outline in §5.5.
Research with sources: `2026-12-21-opencpn-tides-and-data-notes.md` (called
"the notes" below).

Decisions marked **(my call)** were made while drafting, with the user away.
Each can be changed.

## Decided by the user (2026-12-21)

1. **`HARMONICS_NO_US` is not built in.** It is one of OpenCPN's three
   default files, but its licence is unclear and probably not free: it holds
   old Canadian, Japanese, Australian, Dutch and English stations; Debian's
   copyright file has no entry for it; the old grants for that data were
   non-commercial; Canada's terms forbid passing data on and forbid use for
   navigation (notes §5). Users may add it themselves. Main design §5.5 is
   changed to match.
2. **World tides: ship OpenCPN's `ticon-europe-global.tcd`** (1690 records,
   0.9 MB, CC BY-SA 4.0 per Debian). Outside the US, the only free station
   data is built from TICON. Not chosen: building our own file from TICON-4
   (more stations, more work) or openwatersio's tide-database (more sources
   to credit and check). The licence caveat is under "Data" below.

3. **Datums: as OpenCPN does.** Each height is the harmonic sum plus the
   station's datum offset, nothing more. No datum label, no quality notes,
   no warnings, no times-only mode. OpenCPN reads the offset at
   `gui/src/tcds_binary_harmonic.cpp:491` (TCD) and
   `gui/src/tcds_ascii_harmonic.cpp:489` (IDX), adds it at
   `gui/src/tcmgr.cpp:82`, and reads the datum name only in libtcd's debug
   dump (`gui/src/tcmgr.cpp:2391`); OpenCPN master `6994b847`. The shipped
   files are already on chart datums: OpenCPN's TICON file has 1605 stations
   on LAT and 77 on MLLW; XTide's US tide stations (2021 file) are on MLLW
   (notes §2.1).
   A file a user adds may be on mean sea level; that is the user's choice
   of data, as in OpenCPN.

## Intent

A sailor sees tide and current stations on the chart, taps one, and sees
when high and low water are and how strong the current runs, for any day,
with no internet. It works anywhere free data exists, and says which data
each prediction comes from.

## Goals

- Read XTide's TCD files and the older `HARMONIC` / `HARMONIC.IDX` pair, the
  formats OpenCPN reads (§5.5).
- Predict tide heights, high and low water, and current speed and direction
  in the Rust engine, matching published reference predictions.
- Ship free data inside the app, so a new install has tides with no download.
- Let the user add their own files.
- Show stations on the chart and a tide or current graph, in both UI sizes
  and in Day, Dusk and Night.
- An engine API the MCP read tool can use in stage 6.

## Non-goals

- New data. Dhruva does not make harmonic constants (§5.5).
- Gridded ocean tide models (EOT20, FES, TPXO). They are open-ocean only and
  large. Could come later as a plugin.
- Tides at any point between stations, or tidal current fields.
- Tide-aware routing, depth under keel, or a tide alarm. Later stages.
- The MCP tool itself (stage 6) and the watch (stage 7).
- Live data from the internet (NOAA API, water level gauges).
- Writing or editing TCD files in the app.

## Anti-goals (failure even if it works)

- A wrong height that looks right: the datum offset left out, or feet read
  as metres.
- One bad tide file stops other tide files or the charts from loading.
- Predictions need the internet.
- Night mode shows white or bright blue on the graph or the stations.
- XTide-derived predictions labelled "NOAA predictions". NOAA's terms forbid
  showing changed data as official (notes §5).

## Constraints

- All maths in Rust. The app shows and asks (CLAUDE.md).
- Offline at runtime.
- GPL-3.0-or-later. OpenCPN's tide code (GPL v2+), the XTide time code
  (GPL v2+) and libtcd (public domain) may be ported, keeping notices.
- Readers never panic on bad input; a bad file is reported by name and
  skipped.
- Caches are bounded.
- Compact and Comfortable, Day, Dusk and Night.

## Data: what ships and what the user adds

| Set | Stations | Licence | Built in? |
|---|---|---|---|
| XTide `harmonics-dwf-20251228-free.tcd` | US and associated areas, tides and currents | Public domain (NOAA); attribution requested | **Yes** |
| OpenCPN's `ticon-europe-global.tcd` | World tides (Europe and elsewhere), no currents | CC BY-SA 4.0 (DGFI-TUM) | **Yes** |
| OpenCPN's `HARMONICS_NO_US` | Old non-US data | Unclear | No; user may add it |
| Any TCD or IDX file | — | The user's business | User adds |

- **Newer XTide release than OpenCPN's** (2025-12-28 against 2021-01-10).
  The station counts and datums in this doc and the notes were measured on
  OpenCPN's 2021 file; the 2025 file must be checked the same way before
  it ships. Checked 2026-12-21 (notes §2.2): fit to ship. Unlike the 2021
  file, it has no station with a non-zero meridian.
  **(my call)** Later releases are picked up the same way, by replacing the
  file.
- **Shipped like the Natural Earth base map:** embedded in the engine and
  written to `<data dir>/builtin-tides/` on start; a missing or damaged file
  is written again (as `builtin_basemap.rs` does). A few MB in all (OpenCPN's
  2021 XTide file is 3.4 MB, its TICON file 0.9 MB). **(my call)**
- **Each built-in set can be switched off** in settings, for a sailor whose
  own file covers the same water. **(my call)**
- **User files:** Settings → Tide data → Add file. A list like the chart
  folders list, with each file's station count or its error. **(my call:**
  a separate list, not the chart folders, because tide files are few and
  their order matters; see duplicates below.)
- **Duplicates:** the same station name within 0.01 nm in two files → the
  file higher in the list wins, user files above built-in ones. OpenCPN
  loads both and only hides icons within 0.005° of each other when drawing
  (notes §3). **(my call)**
- **Credits:** a "Tide data" credits page lists each set, its licence and
  the attribution NOAA and DGFI-TUM ask for. The XTide liability notice
  ships with the data, as Debian does.
- **Licence caveat:** TICON is built from GESLA sea-level records, some of
  them non-commercial, and nobody says whether that carries over to the
  constants; the TICON file also holds UK stations, and the UK Hydrographic
  Office objected to UK data in XTide in 2001 (notes §5).
- **Disclaimer:** each graph shows the data source and "Predictions, not for
  primary navigation".

## Approaches considered

| Approach | Trade-off | Decision |
|---|---|---|
| A. Wrap OpenCPN's C/C++ tide code (libtcd + tcmgr) | Least new code. But libtcd has 81 `exit()` calls and one global open file, so a bad file kills the app, and two TCD files may mix up reference stations (unverified, notes §1). Needs a C++ build on Android. | Rejected |
| B. **Rust readers for TCD and IDX; XTide's maths in Rust, using the node factor and equilibrium tables in the file** | Same results as XTide and OpenCPN; no astronomy needed (the files carry tables for 1700–2100); readers can return errors instead of exiting. Only reads data already in XTide's formats. | **Chosen (my call)** |
| C. B, plus node factors and equilibrium arguments computed in Rust from astronomy | Can load raw constants (TICON-4 CSV, NOAA harcon) and build our own world set. More maths to get right and test. | Not now: the user chose OpenCPN's ready-made TICON file. B leaves room for it: the predictor takes tables, wherever they come from. |

## Engine

A new crate `crates/dhruva-tides` **(my call)**: readers, station index,
predictor. `dhruva-engine` holds the loaded sets and exposes them through
`Engine`.

### Reading

- **TCD reader** in Rust, written from libtcd's format (public domain). It
  reads the header, the constituent table, the yearly tables, and the
  station records, including each station's datum offset and source. Every
  length and offset is
  checked; a short or bad file
  gives an error naming the file and the record. No `unwrap` on file data.
- **IDX/HARMONIC reader.** A bad line is reported (file and line number) and
  that station dropped; the rest load. This fixes an OpenCPN fault (notes
  §1). OpenCPN's "^" current-direction lines are read too.
- **Format by content, not extension:** a TCD starts with `[VERSION] =`.
  **(my call)** Extension is a fallback hint only.
- **Memory:** station records (name, position, type, time zone,
  reference) in memory for all stations; constants loaded on first use and
  kept in a cache bounded by entries (say 256 stations). **(my call)**
- **Station index:** a simple grid by latitude and longitude for "stations
  in this view". Tens of thousands of stations at most.

### Predicting

- **Height** (notes §2), as XTide does it:
  h(t) = Z₀ + Σ Aₙ fₙ(y) cos(ωₙ ((t − t_y) + m) + (V₀+u)ₙ(y) − κₙ),
  t_y = 1 January 00:00 UTC of year y. Blend across New Year like XTide
  (one hour each side) so the curve has no step.
- **Meridian m:** the time zone the station's phases κₙ refer to, in
  seconds, with the sign XTide uses (`tcmgr.cpp:172, 397`). It comes from
  the TCD record's `zone_offset`, which libtcd defines as "time zone offset
  from GMT0 (meridian, integer +/-HHMM)" (`tcmgr.cpp:2203`), or from the
  IDX meridian line. It has nothing to do with the time zone used for
  display. It matters: in OpenCPN's 2021 XTide file every tide station has
  meridian 0, but all 2626 current stations have −0400 to −1000; most
  `HARMONICS_NO_US` stations are non-zero too (independent review,
  decoding the files). OpenCPN takes the meridian from the zone name's
  standard offset instead (`tcds_binary_harmonic.cpp:455-457`); whether
  that gives the same result where the two differ is not checked. Getting
  it wrong shifts predictions by hours, so a test covers it (below).
- **Units:** metres internally (`_m`), currents in knots (`_kn`), directions
  in degrees true (`_deg`). Feet converted on read. Knots² (hydraulic)
  stations as XTide: ±√|v|.
- **Currents:** signed speed; flood direction when positive, ebb when
  negative. Slack is where the sign changes. A station with no directions
  shows speed only, with "direction unknown".
- **Subordinate stations:** port XTide's offset method (Lapointe / Flater,
  via OpenCPN `time2asecondary`), keeping the notice.
- **High and low water, slack and maximum current:** find where the slope
  changes by stepping, then refine by bisection on the derivative (the
  derivative is a closed-form sum) to under 30 s. **(my call;** OpenCPN gets
  1 minute by stepping back.)
- **Years outside the tables** (before 1700 or after 2100 for the shipped
  files): an error, not a guess.
- **Time zones:** each station's zone name (TCD stores IANA names such as
  `:America/New_York`) is resolved with an IANA zone database built into
  the app, so it works offline. The crate is the builder's choice, but it
  must include the tz database's old-name links (`backward`): some files
  use old names such as `:America/Montreal` (133 times in
  `HARMONICS_NO_US`). An unknown zone falls back to UTC, and the graph
  says the times are UTC.
  OpenCPN's "LMT" fault (depends on the computer's summer time) is not
  copied.

### Engine API (shape, names left to the builder)

- `tide_sources()` → each source: name, built in or user, on/off, station
  count, or its error.
- `stations_in(bounds, at_time)` → stations in view, each with type, position,
  and its state now: height and rising/falling, or current speed and
  direction.
- `tide_station(id, from, to)` → curve points (every 10 minutes), events
  (high, low, slack, max flood, max ebb) with times, units, time
  zone, source, reference station.
- Stage 6 MCP read tool calls the same functions.

## App

- **Stations on the chart.** Engine gives positions and state; the app draws
  them as an overlay. Tide station: a small bar with the level between low
  and high and an up or down mark. Current station: an arrow along the
  current direction, longer for stronger current, with the speed when zoomed
  in; a dot at slack. Hidden when zoomed far out, and thinned so markers do
  not overlap (same rule as other overlays). **(my call)** Tap target of
  each marker at least 40 px (Compact) and 48 px (Comfortable), from
  `DhruvaSizes`.
- **Tides layer switch:** a "Tides" toggle in the chart layers control, on
  by default so a new user sees the feature. **(my call)**
- **Tap a station → graph.** Comfortable: a bottom sheet that stops
  at the same height as the app's other sheets (60%), so it never covers
  the safety strips. Compact: a side panel next to the chart.
  Contents:
  - name, type, distance and bearing from the boat;
  - the curve for the chosen day, a line for now, high and low marks
    (tides) or flood, ebb and slack (currents) with times and values;
  - a list of the day's events, big enough to read at a glance;
  - previous / next day, and "today";
  - units and time zone shown (device time by default; station time
    or UTC as choices) **(my call;** OpenCPN defaults to station time,
    but a sailor plans in the time on their own clock);
  - source file, and the reference station for subordinate stations.
- **Units:** metres or feet for heights, from settings. Knots for currents.
- **Colours:** all from `DhruvaColors` and the colour mode. Day, Dusk and
  Night. Night is red on black: curve, text, now line and markers in reds,
  no white, no blue. No hard-coded colours (an OpenCPN fault).
- **Both sizes:** every new size (marker size, graph height, event text)
  is a field in `DhruvaSizes` with a Compact and a Comfortable value. Widget
  tests for both sizes, also as Linux.
- **Settings → Tide data:** the source list, add and remove files, built-in
  sets on or off, height units, time zone choice. Each source shows its
  station count or its error by name.

## Offline

Everything here works with no network: the data is in the app or in files
the user added, the time zone data is built in, and predictions are
computed on the device. Nothing is downloaded. Getting newer data means a
new app release or the user adding a file.

## Failure

- A bad or unreadable tide file is listed by name with its error (and line
  or record where known) in Settings → Tide data. Other tide files and all
  charts still load.
- A built-in file that cannot be written to the data folder is listed the
  same way; the other set still loads.
- A station whose constants fail to load shows "No prediction: <reason>"
  in its graph, not a blank curve.
- A date outside the file's years shows "No prediction for <year> in this
  data", not a guess.
- No tide data at all (every set off and no user files): the layer shows
  nothing and Settings says so. It is not an alarm: tides are information,
  not a safety alarm.
- Readers never panic: tests feed truncated, zero-length, random and
  edited files to both readers. A fuzz target for the TCD reader **(my
  call)**.

## Tests

Written first, as CLAUDE.md asks.

- **Reference predictions.** A dev-only script (not run by CI or the app)
  fetches NOAA CO-OPS predictions once and commits them as fixtures with a
  README giving the URL and date. Tests run offline against them:
  - San Francisco 9414290 and The Battery 8518750: hourly heights (MLLW,
    UTC) over two weeks spanning New Year, and high/low for a month;
  - one subordinate tide station (high/low only);
  - one reference (harmonic) current station with a non-zero meridian:
    max flood, max ebb and slack times and speeds. This catches a wrong
    meridian, which the two tide stations above (meridian 0) would not.
    The 2025 file has no non-zero meridian (notes §2.2), so the meridian
    is tested on the same station taken from the 2021 file (meridian
    −0800), committed as a small HARMONIC/IDX fixture.
- **Tolerances (my call, to tighten once measured):** heights within
  0.05 m, high/low and slack times within 3 minutes, current speeds within
  0.1 kn. XTide's constants and NOAA's differ slightly, so exact agreement
  is not expected. These hold for reference stations, whose constants in
  XTide's file are NOAA's own (source "CO-OPS Metadata API"). The
  subordinate station test uses wider limits (say 10 minutes and 0.15 m),
  because XTide's offset method is not NOAA's.
  Measured while building (2026-12-21): heights agree within 0.013 m and
  slack times within 3 minutes, but a few flat high and low waters and
  current maxima differ by up to 3.7 minutes. Near a flat top that shift
  changes the height by under 1 mm, below NOAA's printed resolution. So
  the times of highs, lows and maxima are tested to 4 minutes, together
  with the height or speed at NOAA's time (0.05 m, 0.1 kn).
- **New Year:** no jump in the curve across 1 January.
- **A TICON station:** predictions for one station checked against XTide's
  `tide` program output, committed as a fixture. **(my call)**
- **Units and datums:** a feet station gives metres; datum offset applied;
  a knots² station gives the square root. The knots² fixture is made up
  for the test: the 2021 XTide file has no knots² stations.
- **Failure paths:** truncated TCD, TCD with a bad record count, IDX with a
  bad line, an unknown file, a missing reference station. Each reported by
  name; the other files load.
- **App:** widget tests for markers, graph and settings in both sizes and
  all three colour modes, with a night test that no white pixel or colour
  is used.

## OpenCPN faults not copied

From the notes, §1: bad IDX lines silently kept; an unreadable IDX treated
as "no error"; `exit()` inside the TCD reader; reference stations looked up
in the wrong file; the first station possibly never drawn (unverified);
"LMT" tied to the computer's summer time and hard-coded US zone labels;
hard-coded graph colours.

## Stage fit

Stage 2. S-57 part 2 and CM93 are other stage 2 pieces with their own plans. No stage 3 features (GPX, MOB, magnetic variation).
The engine API is ready for the stage 6 MCP tool but no MCP work is done
here.
