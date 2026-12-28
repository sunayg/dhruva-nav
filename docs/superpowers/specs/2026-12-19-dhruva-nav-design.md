# Dhruva — design

Date: 2026-12-19
Status: draft for approval (builder check done)
Repo: `dhruva-nav` (public, GitHub). Store name: "Dhruva: Marine Navigator". Code name: `dhruva`.

## 1. Intent

Dhruva is a new open-source marine chart plotter for sailors in general: a public project
meant to do what OpenCPN does, not a tool fitted to its author's own charts or waters. Dhruva is Sanskrit for the pole star, the oldest
reference sailors steered by.

Why rewrite rather than improve OpenCPN:

- OpenCPN's interface is desktop-era (wxWidgets) and feels dated on touch screens.
- It is not designed for phone, tablet and watch as first-class devices.
- It has no built-in way for AI assistants to use it.

Success looks like: a sailor plans and follows passages with Dhruva on a tablet and phone,
gets alarms on their Amazfit watch, and can ask any AI assistant to plan or explain a passage
using Dhruva's data, without OpenCPN.

## 2. Goals

1. A modern, touch-first chart plotter for Linux desktop and Android phone/tablet, with one
   codebase for the screens (Flutter, so other platforms stay possible later).
2. A companion app for Amazfit watches (Zepp OS).
3. Reads the chart formats OpenCPN users commonly use (see 5.1), and tides/currents the way
   OpenCPN does (see 5.5).
4. Weather (GRIB) display and weather routing, reusing the author's existing routing work.
5. "AI-ready": a Model Context Protocol (MCP) server so any AI assistant can use Dhruva,
   and a built-in assistant that works with any model. (Since 2026-12-28 no built-in
   assistant: see `2026-12-28-ai-stage-design.md`.)
6. The engine runs headless (no screen), so it can serve MCP and alarms from a server,
   laptop or, later, a Raspberry Pi aboard.

## 3. Non-goals (for now)

- **Boat data is on hold** until the author has a boat with NMEA: NMEA 0183 / 2000,
  Signal K, instrument panel, AIS targets and collision (CPA) alarms. The engine must leave
  room for them (a "data source" interface; position today comes from device GPS), but none
  are built now.
- Encrypted commercial charts (o-charts oeSENC). They are licensed to OpenCPN's own plugin
  and cannot be read by another app.
- Certification as type-approved ECDIS. Dhruva is an aid to navigation, not a primary one.
- Compatibility with OpenCPN plugins.
- Windows, macOS and iOS (decided 2026-12-19: focus on Linux, Android, Zepp OS). Note for
  later: Apple's App Store terms conflict with GPL code written by others, so an iOS store
  release would need borrowed GPL code (CM93 reader, routing core) kept out of that build.

## 4. Anti-goals (failure even if it "works")

- An alarm or the chart depends on AI or on internet access. Safety features (anchor alarm,
  route following, charts) must work offline and with AI switched off.
- An AI assistant changes the active route, alarms or settings without a person saying yes.
- It ends up looking and feeling like OpenCPN with new paint.
- It is tied to one AI vendor.

## 5. Constraints

### 5.1 Chart formats

Support the formats OpenCPN users commonly rely on, not just any one person's chart folder
(decided 2026-12-19):

| Format | What it is | Stage |
|---|---|---|
| BSB/KAP | Raster charts (NOAA RNC, many national offices, OSM-generated sets) | 1 |
| MBTiles | Raster tile packs (satellite, OSM, converted charts) | 1 |
| GSHHG / shapefile basemap | World coastlines and land, shown when no chart covers an area | 1 |
| S-57 ENC | Official vector charts (e.g. NOAA, free), drawn with S-52 symbology | 2 |
| CM93 | Older worldwide vector set; no public spec, OpenCPN has a GPL reader | 2 |

The author's `~/Documents/Charts` folder (KAP, CM93, MBTiles, GSHHG, OSM shapefiles) is a
handy test set, nothing more. Further formats can follow later, ideally via the plugin system.

### 5.2 Licence

GPLv3. This allows reusing OpenCPN code (GPLv2+) and the author's `weather_routing_pi`
(GPLv3, which already contains Apache-2.0 SuperCPN routing code with its notice kept).

### 5.3 Platforms

- Computer: Linux.
- Phone/tablet: Android 10 (API 29) or later (raised from 26 on 2026-12-22,
  user's decision: plugins need it, see the plugin design). First usable target is an Android tablet.
- Watch: Amazfit (Zepp OS, apps in JavaScript). The author's existing Zepp app
  (Kinetic Skipper, T-Rex 3) gives prior experience: 480 px round screen, four buttons,
  big-number UI. Direct Bluetooth to the watch crashed it there; the supported path is the
  Zepp phone app's "side service". **Open risk:** whether that path works with no internet
  at sea. A spike must answer this before the watch stage is planned.

### 5.4 Testing on land

No boat data is available. Everything is tested with device GPS, simulated positions
(a GPS replay/simulator inside the engine), and the author's charts.

### 5.5 Tides and currents

Done the way OpenCPN does it (decided 2026-12-19): predictions computed offline from
harmonic-constant files in the formats OpenCPN reads — XTide's TCD files and the older
`HARMONIC` / `HARMONIC.IDX` pair. Ship the freely redistributable default data OpenCPN
ships, and let users add their own files. Changed 2026-12-21: of OpenCPN's three default
files, Dhruva ships XTide's free US file and the TICON world file, but not
`HARMONICS_NO_US`, whose licence is unclear; users may add it themselves. See
`2026-12-21-tides-and-currents-design.md`. Show tide and current stations on the chart with
a tide-height or current graph; expose predictions as an MCP read tool. Accuracy depends on
the data available for an area; Dhruva does not source new data.

## 6. Approaches considered

| Approach | Trade-off | Decision |
|---|---|---|
| **Rust engine + Flutter screens** | One engine everywhere, memory-safe (matters for alarms), modern touch UI; two languages | **Chosen** |
| C++ engine + Flutter | Direct reuse of OpenCPN and routing C++; crash-prone, harder mobile builds | Rejected; routing is ported to Rust, C++ wrapped only for CM93 if a port isn't worth it |
| Kotlin Multiplatform | One language; weaker iOS/desktop, rewrite of all chart code | Rejected |
| Web app (TypeScript) | Fast UI; weak offline with big charts, phones kill background GPS/alarms | Rejected |
| C++ + Qt (OpenCPN-like) | Max reuse; same feel as OpenCPN | Rejected (anti-goal) |

AI: tying the assistant to Claude was considered and rejected in favour of MCP + any model.

## 7. Architecture (decided parts)

```
            ┌───────────────────────── dhruva engine (Rust library) ─────────────────────────┐
            │ charts · position sources · routes/tracks · alarms · GRIB · weather routing ·  │
            │ chart image rendering · approvals · MCP tools                                  │
            └──────────────┬───────────────────────────┬──────────────────────────┬──────────┘
                           │ in-process (FFI)          │                          │
                 ┌─────────▼─────────┐      ┌──────────▼──────────┐               │
                 │ Flutter app        │◄────►│ dhruvad (headless)  │◄── MCP ── any AI assistant
                 │ phone/tablet/desk  │ net  │ server/laptop/Pi    │
                 └─────────┬─────────┘      └──────────┬──────────┘
                           │ Zepp side service          │ alerts
                    ┌──────▼──────┐                     ▼
                    │ Zepp watch  │              connected apps/watch
                    └─────────────┘
```

- **Engine library (Rust)** holds all logic. Nothing safety-related lives in the UI.
- **Flutter app** embeds the engine in-process (so a phone works alone) and can instead
  connect to a remote engine on the network, so several devices aboard share routes and alarms.
- **One device is in charge: the "Boat GPS" device** (decided 2026-12-19; narrowed
  2026-12-23, #86). The user marks one always-on device with a fixed GPS as the Boat GPS (a
  laptop or computer at the nav station with gpsd or a USB receiver; later a Pi with its own
  GPS). A phone's or tablet's own GPS is never the Boat GPS.
  That device's engine owns routes, tracks and alarms. Other devices are clients that show and
  edit through it; there is no two-way sync of separate copies.
- **`dhruvad`**, a headless command-line program wrapping the same engine. Serves MCP
  (stdio for local assistants, HTTP on the network with a pairing code) and the app's network
  API. Draws chart images as a tool so vision-capable assistants can "see" the chart.
- **Data sources** are pluggable: device GPS and a simulator now; NMEA/Signal K later.

### 7.1 AI

> **Replaced 2026-12-28 by `2026-12-28-ai-stage-design.md`:** no built-in assistant; AI apps connect
> to Dhruva's MCP server through a gate; a yes counts only in Dhruva; no alarms or
> settings for an AI. The text below is kept for history.

- **MCP server** (part of the engine, available in app and headless). Tools in three tiers:
  - *Read*: position, charts/depths around a point, weather along a route, saved
    routes and tracks, tide/current predictions, chart image of an area.
  - *Compute*: plan a route, run weather routing, write a passage briefing. No side effects.
  - *Change*: create/alter routes, activate a route, set/clear alarms, settings. These are
    created as **drafts that need human approval**.
- **Approvals**: a change waits for a yes from (a) the assistant's own user via MCP
  elicitation, or (b) any connected app or watch. A config file may pre-approve listed kinds of
  change. Default: ask every time.
- **Built-in assistant** in the app speaks the OpenAI-compatible chat API, so it works with
  LiteLLM, OpenRouter, major providers, or a local model (e.g. Ollama) for offline use. It uses
  the same MCP tools as external assistants: one set of AI features, not two.

### 7.2 Alarms

Engine-side, so they work headless. Anchor alarm first.

- **The anchor alarm only uses the Boat GPS.** Phones people carry move around the deck and
  go ashore, so their GPS would cause false alarms; they never feed the anchor alarm. The
  Boat GPS device runs the alarm and pushes it to connected phones and the watch.
- **A phone or tablet never runs the anchor watch** (decided 2026-12-23, #86). Its own GPS
  moves with it, and Android may close the app, so it gives false alarms or false comfort.
  The engine refuses Boat GPS and arming there (`EngineConfig::own_gps_portable`, true on
  Android); the app says in one line why. A watch armed on a phone with 0.1.0 comes back
  as an alarm ("NOT WATCHING THE ANCHOR") until the crew stops it, never silently off.
  Even with NMEA or Signal K, the phone does not run it: an always-on device aboard runs it
  and raises the alarms, and phones, tablets and the watch connect to it and receive them
  ("connected to the boat's watch", a later design).
- **Lost-contact warning.** If a carried phone (or the watch, via the phone) loses contact
  with the Boat GPS device for longer than a set time, it sounds "Lost contact with boat".
- If the Boat GPS device is headless, it must warn when no device that can sound an alarm is
  connected.
- On land during development, a Linux laptop (device GPS or the simulator) acts as the Boat
  GPS. (Until 2026-12-23 this was an Android tablet on a table; see #86.)

## 8. Stages

Each stage ends in something usable on land.

0. **Set-up.** Public `dhruva-nav` repo, GPLv3, Rust workspace + Flutter app skeleton,
   CI builds for Linux and Android, plus the Zepp OS watch project.
1. **Chart plotter (first usable version, tablet).** KAP/BSB, MBTiles, GSHHG/shapefile
   basemap; GPS position; waypoints, routes, tracks; anchor alarm; day/dusk/night; offline.
   (Since #86 the anchor alarm runs only on a fixed device, not on the tablet.)
2. **Vector charts and tides.** S-57 with S-52 symbology; CM93 via OpenCPN's GPL reader;
   tide and current stations from harmonic files (5.5).
3. **Navigation basics** (added 2026-12-20, from a comparison with OpenCPN's core). The
   everyday tools a sailor coming from OpenCPN misses first:
   - **Man overboard:** a 1 s hold (Ctrl+Space on desktop) marks the spot, starts an
     alarm and routes back to it. Engine-side, like the anchor alarm, and works offline.
     (Changed from "one tap" 2026-12-21; see `2026-12-21-navigation-basics-design.md`.)
   - **GPX import and export** of marks, routes and tracks, so they can be shared with other
     apps and boats.
   - **Magnetic variation:** a world magnetic model (WMM) in the engine; bearings and courses
     can be shown magnetic as well as true.
4. **Plugin system** (moved ahead of weather, decided 2026-12-20). Plugins run as
   **WebAssembly**, so one plugin build works on Linux, Android and any later platform; the
   sandbox also keeps a faulty plugin from crashing the app. Same extensibility goals as
   OpenCPN's plugins: chart layers, settings pages, data in and out. Plugins cannot change
   alarms, the active route or settings without a person saying yes.
   Designed 2026-12-21: see `2026-12-21-plugin-system-design.md`.
5. **Weather and routing, as plugins** (decided 2026-12-20). GRIB download and display
   (Dhruva's own GRIB reader). Weather routing **rewritten in Rust** (decided 2026-12-19) and
   built as a WebAssembly plugin, using `weather_routing_pi` 1.x as the reference: same
   algorithms (isochrones, boat polars, route safety check against chart depths). Its
   `testdata` and headless route runner give reference results; the Rust port must match them
   within tolerance before it replaces anything. The port is a derived work and stays GPLv3;
   the Apache-2.0 SuperCPN parts keep their notice. First scope: isochrone routing with polars
   and safety check. Later: climatology, departure-time optimisation.
6. **AI.** MCP server (read → compute → change with approvals), `dhruvad` headless,
   built-in any-model assistant. (Replaced 2026-12-28 by `2026-12-28-ai-stage-design.md`.)
7. **Phone, Linux desktop and watch.** Adaptive layouts; Zepp watch app showing SOG, COG,
   next waypoint, anchor-drag buzz. Preceded by the offline watch-link spike. (Since #86
   the anchor-drag buzz comes from the boat's fixed device, through the connection to it,
   not from a watch run on the phone.)
8. **Community.** Translations, user guide, store releases, a place to share plugins.

On hold: boat data (NMEA, Signal K, instruments, AIS) — resumes when a boat with NMEA is
available; `dhruvad` on a Raspberry Pi is the expected place to connect it.

Releases (decided 2026-12-22): stages 0–3 are release 0 and ship as 0.x versions; bug
fixes and improvements are 0.x updates. The plugin system (stage 4) ships as version 1.0.
The Android minimum stays API 26 through 0.x and becomes API 29 with plugins in 1.0.

## 9. Open items

- **Vector chart drawing: decided 2026-12-20.** The engine applies S-52 and produces draw lists;
  the app paints them on the GPU, and the engine paints the same lists for headless images. See
  `2026-12-20-vector-chart-drawing-design.md`.

- **Shared or independent route points.** OpenCPN lets one waypoint belong to several routes;
  the stage 0–1 plan copies points into each route. Left open. (Added 2026-12-19.)

## 10. Left to the builder

- Crate layout, Flutter↔Rust bridge choice, map rendering approach in Flutter.
- Chart storage/caching format and indexing.
- Exact MCP tool names and schemas, network API shape, pairing mechanism.
- Which OpenCPN code to reuse vs rewrite (beyond routing, which is ported). CM93: port or wrap.
- CI provider and release tooling.
- UI visual design (subject to the anti-goal and touch-first goal).