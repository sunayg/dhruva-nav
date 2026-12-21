<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Plugin system (stage 4): design

Date: 2026-12-21. Status: approach and open questions answered by the user
(2026-12-21, passed on by the coordinator session). Independent review done
(see §14). No plan and no code yet.

Builds on: `2026-12-19-dhruva-nav-design.md` §8 stage 4, and the approved
"what shows on the chart" design (`2026-12-21-what-shows-on-the-chart-design.md`,
branch `claude/auto-chart-groups-63ca0a`), whose Overlays part is where plugin
layers show. Research, with sources: `2026-12-21-plugin-system-research-notes.md`
(R-numbers below point into it) and the earlier
`2026-12-20-opencpn-plugin-interface-notes.md`.

Decisions marked **(my call)** were made by the designer, not the user, and
can be changed at review. Everything else comes from CLAUDE.md, the main
design, the code as it stands, or the user's answers below.

## Decided by the user (2026-12-21)

1. **Isolation: plugins run in a separate plugin-host process** (approach B,
   §5). The engine process never runs plugin code. Android goes first as a
   spike (§12). If the spike fails, Android falls back to running the host
   inside the engine process (approach C) and the app says so plainly in
   Settings → Plugins; Linux stays on B.
2. **Runtime: Wasmtime, on a long-term-support release**, with the Cranelift
   compiler. Never Winch. wasmi stays the named fallback if Wasmtime proves
   unworkable on Android.
3. **Licence.** Dhruva stays GPL-3.0-or-later. The plugin API files (WIT) and
   the plugin SDK are **"Apache-2.0 OR MIT"**, so any plugin author can copy
   them. This is the one exception to CLAUDE.md's "every file GPL" rule
   (§11).
4. **Commercial plugins are welcome**, including closed ones where the law
   allows. The design must say what Dhruva promises plugin authors, which
   plugin shapes a closed plugin may take, and the open legal risk (§11).
5. **Plugin alerts are notices only.** They carry the plugin's name, use a
   quieter sound, can be muted per plugin, never use the alarm screen, and
   can never silence a core alarm (§9.6).
6. **Unsigned plugins install after a clear warning.** Signed plugins install
   normally; an update must be signed with the same key (§8.3).

---

## 1. Why

OpenCPN's plugins are why many sailors stay with it: weather (GRIB), weather
routing, dashboards, alarms, extra chart types. Dhruva needs the same kind of
openness, but OpenCPN's way has three faults we must not copy:

- **A plugin can crash the whole plotter.** OpenCPN plugins are native
  libraries in the same process, given raw window and config pointers
  (`2026-12-20-opencpn-plugin-interface-notes.md`). One bad plugin takes the chart and the anchor alarm down with it.
- **A plugin build per platform.** The catalogue carries 11 builds per
  plugin version (R1.7). Many plugins never reach Android.
- **No rules.** Any plugin can write any config key, fake any other plugin's
  messages, and activate a route with no confirmation since API 1.21
  (R1.6, R1.2, R1.9). The GRIB plugin hands weather routing a raw memory address
  inside a string (R1.2). The catalogue's checksum is never checked and
  nothing is signed (R1.7).

Stage 5 (GRIB display and isochrone weather routing, rewritten in Rust) is
built as plugins, and stage 6 (AI through MCP) must be able to use what
plugins provide. So the API has to carry real, heavy work from the start.

## 2. Goals, non-goals, anti-goals

Goals:
- One plugin file runs on Linux (x86_64, arm64) and Android (arm64).
- Plugins reach the same places OpenCPN's do: **chart layers, settings
  pages, panels, and data in and out** (position, routes, weather, files,
  network).
- A plugin that crashes, hangs or eats memory is stopped and named; the app,
  the chart and every alarm carry on.
- Plugins can **propose** changes to routes, marks, alarms and settings. A
  person says yes or no. They never change them directly.
- Every plugin can be turned off, and all plugins can be turned off at once.
- Stage 5's weather and routing plugins, and stage 6's MCP server, fit
  without a new plugin system.
- A typed, versioned API that old plugins keep working with.
- Room for commercial plugins (§11).

Non-goals (this stage):
- Running OpenCPN plugins (main design §3).
- A shared plugin catalogue, online install or payment. That is stage 8; this
  design leaves room for it (§8.5).
- Plugins that add chart formats. The main design hopes for this later
  (§5.1); the API leaves room (a new interface, §7.4), but it is not built
  now, and built-in chart formats never depend on a plugin.
- Plugins that read NMEA, Signal K or AIS. Boat data is on hold; the event
  list leaves room for it.
- Plugins drawing their own pixels, windows, toolbars or web views.
- Translations of plugin text (stage 8).

Anti-goals (failure even if it works):
- An alarm, the chart, route following or MOB depends on a plugin, on the
  network, or on AI.
- A plugin changes the active route, an alarm or a setting without a
  person's yes.
- A plugin makes Dhruva look like OpenCPN: toolbars of small icons, floating
  windows, a menu bar.
- A plugin can make the app or the engine crash, freeze or run out of
  memory.

## 3. Hard rules this design keeps

| Rule | Where it is kept |
|---|---|
| Alarms, chart display and route following never depend on a plugin, the network or AI | The engine process never runs plugin code (§6.1). No safety path calls a plugin or waits on one. Built-in charts never come from a plugin. |
| A crashing, hanging or memory-hungry plugin is stopped and named; the app carries on | Separate process, per-call time limits, per-plugin memory caps, a supervisor that restarts the host and names the plugin (§6.3, §6.4) |
| Plugin changes to routes, alarms or settings are drafts | The drafts queue (§9.5); there is no API that changes them directly |
| Plugins can be turned off | Per plugin, all at once, and a start without plugins (§8.4) |
| Caches and memory stay bounded | Every store has a byte or entry cap (§6.6) |
| Rust holds the logic; Dart only shows | Plugin manager, drafts, layers, panels and settings live in the engine; Dart renders what the engine gives it (§9) |
| Both UI sizes, Day, Dusk and Night | Plugins send no sizes and no raw colours; the app draws every plugin widget from `DhruvaSizes` and `DhruvaColors` (§9.1, §9.8) |
| No network at runtime unless a design allows it | This design allows it only for plugins, only through the engine, only to hosts the user approved (§10.2) |
| Licence | §11 |

## 4. What OpenCPN does (short)

From `ocpn_plugin.h` (API 1.22) and four widely used plugins:
weather_routing_pi, grib_pi, dashboard_pi and watchdog_pi. Details and
file:line references are in R1.

- **Hooks plugins use:** chart overlay drawing (`RenderOverlay`,
  `RenderGLOverlay`), cursor position, position fixes (`SetPositionFixEx`),
  NMEA sentences and (API 1.18+) listeners, plugin messages, toolbar tools,
  context-menu items, preferences dialogs, the shared config file, timers,
  file downloads, and route, track and waypoint add, read and update
  (R1.1).
- **What the four plugins need from the host:**
  - weather routing reads a user route, adds new routes, tracks and GPX
    files, draws isochrones, and reads GRIB data. It **never activates a
    route** (R1.1, R1.9).
  - grib downloads files, draws colour fields, barbs, isobars, numbers and
    particles, and drives a timeline (R1.1, R1.5).
  - dashboard reads data and shows instruments in its own windows (R1.4).
  - watchdog raises its own alarms: a sound, a modal dialog, or any shell
    command it is given. It has its own anchor alarm with no link to the core
    one. OpenCPN hard-codes a blacklist entry for one Watchdog version (R1.3).
- **Talking between plugins:** a broadcast string bus with no sender
  identity. JSON is only a convention. The GRIB timeline reply carries a C++
  pointer printed with `%p`, which is freed at the next request from any
  plugin (R1.2).
- **Settings:** never declarative. Each plugin builds its own wx dialog and
  writes to the shared config file (R1.6).
- **Crashes:** the plugin manager refuses a plugin that crashed during load
  at the next start. Safe mode times out to a normal start after 15 s, and
  still loads the built-in grib and dashboard (R1.7).
- **Licence:** the developer manual says plugins must be GPL V2 or later,
  yet the catalogue carries 28 closed builds (o-charts, S63) (R1.8).

What Dhruva copies: declared capabilities, subscribing by data type, version
negotiation, a host-side list of plugins with on/off. What it does not copy:
in-process native code, free-form messages, plugin-drawn windows, direct
route activation, plugin-owned alarms, the unchecked catalogue.

## 5. Approaches considered

### 5.1 Isolation (the user picked B)

| Approach | For | Against | |
|---|---|---|---|
| A. Wasmtime inside the engine process, on worker threads with epoch deadlines and memory caps | Simplest and fastest; no copying between processes | Wasmtime's own advisories in December 2026 include guest-triggered host panics and aborts (R2.5, verified at the source), and `ResourceLimiter` does not cap the runtime's own memory (R2.5). An abort cannot be caught. One bad plugin could kill the engine, and the anchor and MOB alarms with it. | Rejected |
| **B. A separate plugin-host process** (the same Rust code base, its own entry point), talking to the engine by messages | A plugin crash, abort or memory blow-up kills only the host process. The engine names the plugin, restarts the host without it, and alarms are untouched. The OS caps the process's memory. The message boundary also suits licences (§11). | Data is copied between processes; a second process to supervise; on Android a separate-process service, which must be proven | **Chosen** |
| C. A now, with every boundary shaped as messages so B can be swapped in later | Less work in stage 4 | Leaves the crash risk until later | Fallback for Android only, if the spike fails (§12) |

Also ruled out early: native plugins (the stage 4 decision is WebAssembly),
and scripting languages (Lua, JavaScript), which give neither one portable
binary for Rust-heavy work like routing nor a typed API.

### 5.2 API style (my call)

| Approach | | |
|---|---|---|
| **Component model with WIT** (`dhruva:plugin` package, versioned) | Typed records, resources and errors; bindings for Rust, C, C++, Go, C#, Python, JS; Wasmtime supports it at Tier 1 (R3.1, R3.2). Zed runs a GPL editor's extension system this way (R3.3). | **Chosen** |
| Core wasm modules with a bytes-in, bytes-out JSON ABI (Extism, Typst style) | Runs on wasmi and other runtimes; simple | Hand-written versioning and schemas, the weakness OpenCPN shows (R1.2). Kept as the shape of the wasmi fallback only. | Fallback only |

### 5.3 Plugin chart layers (my call)

| Approach | | |
|---|---|---|
| (a) Plugin gives vector features in lat/lon with colour **roles**; the engine tiles them into draw lists | Night-safe (roles map to a palette per mode), sized by `px_per_mm`, drawn by the existing painters, included in headless images | **Chosen for vector layers** |
| (b) Plugin renders RGBA raster tiles | Any picture | Bakes colours, so it breaks Night ("no white") unless the engine recolours it, which spoils colour scales; a rasteriser in every plugin; a plugin call per tile | **Not in stage 4.** Room left (§7.4). |
| (c) Plugin gives **gridded data**; the engine draws it with built-in renderers (colour ramps, isolines, barbs, arrows, numbers) | Cheapest to animate through time; Night ramps owned by the host; headless and MCP can use the same numbers ("wind at this point") | **Chosen for weather fields** |

### 5.4 Plugin UI (my call)

| Approach | | |
|---|---|---|
| **Plain data: settings described in a JSON Schema subset, panels as a tree of a fixed widget set**, rendered by Dhruva's own widgets | Host owns the look, both sizes and Night; no plugin code in Dart; the engine holds the tree, so MCP can read it as text. Same pattern as Signal K, VS Code and Home Assistant settings, and Adaptive Cards panels (R4.2). | **Chosen** |
| Flutter `rfw` (Remote Flutter Widgets) | A real declarative renderer | Flutter-only, so MCP and headless cannot read it; a second layout language; theming not documented (R4.2) | Rejected |
| A web view per plugin (Figma style) | Any UI | Plugin code in the UI, its own look, breaks Night and both sizes | Rejected |

---

## 6. Architecture

### 6.1 Overview

```
 Flutter app ──EngineApi── Engine (Rust, engine process) ──messages── Plugin host (Rust, own process)
 (shows)                    │ plugin manager & supervisor              │ Wasmtime (Cranelift)
                            │ permissions, settings, storage quotas    │ one Store per plugin
                            │ drafts queue (shared with AI, stage 6)   │ epoch deadlines,
                            │ layer store → draw lists, raster tiles   │ memory caps
                            │ field store (weather grids)              │
                            │ panels, notices, time bar, network broker│
                            │ anchor, MOB, route following (no plugin  │
                            │   code anywhere near them)               │
```

- **Engine process:** the app's process (Flutter plus the Rust engine), or
  `dhruvad` when headless (stage 6). It keeps everything a plugin has given
  it (layers, fields, panels, drafts) and serves it. It never loads
  Wasmtime.
- **Plugin-host process:** runs all enabled plugins. It holds no Dhruva
  state that matters: it can be killed and restarted at any time.
- **One host process for all plugins** (my call). One process per plugin
  would blame crashes perfectly, but costs memory per plugin, and on Android
  each separate-process service must be declared in the app's manifest
  ahead of time. Blame with one process is handled in §6.4.
  **Left to the builder:** an "own process" option per plugin on Linux, if
  the spike shows it is cheap.

### 6.2 Where the host process comes from

- **Linux:** a small executable, `dhruva-plugin-host`, shipped in the app
  bundle beside the app, and with `dhruvad`. The engine starts it.
- **Android:** an Android `Service` declared with its own process
  (`android:process=":plugins"`). Its start-up loads the Rust library and
  runs the host's main loop. The app binds to it. **This is the spike
  (§12).** If it fails, Android runs the same host code on threads inside
  the engine process (approach C), and Settings → Plugins says "Plugins run
  inside the app on this device: a faulty plugin can stop the app".
- **Messages:** one local socket per host (a Unix domain socket on both
  platforms), carrying length-prefixed messages encoded with `postcard`
  (already a dependency). Each message has a protocol version. A host that
  speaks the wrong version is stopped and reported, never half-used. (My
  calls; the exact transport is left to the builder if the spike finds a
  better one, such as Android Binder.)
- **Big data** (grids, feature sets) goes over the same socket. A 4 MB grid
  is a few milliseconds of copying (R3.4); this is measured in the spike.
  Shared memory is a later option, not needed now.

### 6.3 Running plugin code

- **Compiling.** Plugins install as `.wasm` components only, never as
  prebuilt native code (`.cwasm`). Google Play forbids downloading `.so`
  files but exempts "code that runs in a virtual machine or an interpreter"
  (R2.1, verified at the source); compiling on the device keeps Dhruva on
  the right side of that. The host compiles each plugin once with
  Cranelift, keeps the result in app-private storage keyed by the plugin's
  sha256, the Wasmtime version and the CPU, and loads it from bytes (not by
  mapping the file executable, R2.1). A bad cache entry is thrown away and
  compiled again.
- **One Wasmtime `Store` per plugin**, each with:
  - a memory cap (`StoreLimits`): the manifest asks for an amount (default
    128 MiB, at most 1 GiB on Linux and 512 MiB on Android; my calls); the
    user sees it at install;
  - `max_wasm_stack` set, and the calling thread's stack set larger than
    it (R2.5);
  - **epoch interruption**: a timer thread in the host ticks the epoch every
    10 ms (my call), and every call has a deadline.
- **Two kinds of call** (my call):
  - **Quick calls** (events, UI events, settings changes, layer and panel
    requests): a 2-second deadline. Overrunning is a fault (§6.4).
  - **Jobs** (a routing run, a GRIB decode): no deadline, but they report
    progress, the user can cancel them, and cancel works: the host first
    sets a cancel flag the plugin can read, and after 5 s bumps the epoch so
    the plugin traps. A job's time and progress show in the plugin's panel.
- **One call at a time per plugin**, so a plugin needs no locks. Different
  plugins run in parallel on a small pool of worker threads (size left to
  the builder). A plugin that wants parallel work (routing) may ask for a
  job to run on several instances; left to stage 5.
- **Synchronous calls on worker threads**, no async fibers. The Android
  pointer-authentication crash was in async fibers (R2.1), and it keeps
  the host simple. WASI 0.3 async is not used in stage 4.
- **Events to plugins are bounded.** Each plugin has a queue of at most 64
  messages. Position fixes are coalesced: a plugin gets at most one per
  second, always the latest. If the queue fills, the oldest coalescable
  events are dropped and counted.

### 6.4 Faults, blame and restart

What happens, by fault:

| Fault | Seen by | What happens |
|---|---|---|
| A plugin traps (bug, out of memory under its cap, stack overflow) | Host | The plugin's `Store` is dropped. The engine marks it **Stopped: crashed** with the trap text, and gives it a strike. Other plugins carry on. |
| A quick call overruns 2 s | Host (epoch) | It traps; same as above, reason "did not answer in time". |
| A plugin asks for more memory than its cap | Host | `memory.grow` fails inside the plugin (most plugins then trap). |
| **The host process dies** (abort, panic, OS kill, segfault) | Engine (socket closed or process exit) | Every plugin that had a call running at that moment gets a strike, and the engine names them: "Plugins stopped while Weather routing was running." The engine restarts the host after a short back-off, with the other plugins. |
| The host stops answering (stuck runtime) | Engine heartbeat: a ping every 2 s, no answer in 10 s | The engine kills the host process; then as above. |
| The host's memory goes over the whole-host budget | Engine (Linux: reads the host's memory use; Android: the system kills the separate process first under pressure) | Killed and restarted as above. The plugin with the biggest share gets the strike. |

- **Three strikes in 10 minutes and a plugin is turned off** until the user
  turns it on again. The user sees "Weather routing was turned off: it
  crashed 3 times. Turn on again?" (my call).
- **Back-off** for host restarts: 1 s, 5 s, 30 s, then every 5 minutes; a
  quiet hour resets it (my call).
- **Start check:** if the host dies three times in a row while loading
  plugins at start, the engine starts with all plugins off and says so
  (better than OpenCPN, whose safe-mode question times out to a normal
  start, R1.7).
- A plugin's layers, fields and panels **stay in the engine** after a crash,
  marked "(stopped)" in the Overlays list and the panel header, until the
  plugin restarts or is turned off. A weather picture stays useful after its
  plugin dies. Turning a plugin off removes them (my call).
- Faults are written to the engine log with the plugin id and version.

### 6.5 Plugin state the engine keeps

The engine store (SQLite) gets plugin tables (schema left to the builder):

- installed plugins: id, version, sha256, signing key, install source,
  on/off, granted permissions, memory cap, strikes;
- each plugin's settings values (validated against its schema);
- trusted author keys per plugin id (§8.3).

Each plugin also gets a **private data folder** in app storage, with a quota
(default 64 MiB, the manifest may ask up to 1 GiB, shown at install; my
calls). The plugin sees only that folder (WASI preopen). GRIB downloads are
kept there.

### 6.6 Bounds (all my calls; the builder may tune the numbers)

| What | Bound |
|---|---|
| Plugin memory (Wasmtime store) | 128 MiB default, ≤ 1 GiB Linux, ≤ 512 MiB Android |
| Whole host process | sum of caps + 256 MiB, and never more than half the device's RAM |
| Plugin data folder | 64 MiB default, ≤ 1 GiB |
| Layer features per plugin (engine) | 32 MiB encoded, 200,000 features |
| Field store (all plugins, engine) | 512 MiB Linux, 256 MiB Android, least recently used field dropped first; a plugin is told when its field is dropped |
| Layer draw lists | the existing byte-bounded draw-list cache, with the layer in the key |
| Plugin raster ramp tiles | an LRU of their own, like the pack layer's in the chart sheet design |
| Panel tree | 2,000 nodes and 256 KiB per panel |
| Event queue | 64 messages per plugin |
| Drafts waiting | 20 per source, gone after 24 h |
| Notices | 1 per minute per plugin shown, more are folded into a count |
| Network | per plugin: 4 requests at once, 256 MiB per download, counted against the data folder |

---

## 7. The plugin API

### 7.1 Versioning

- One WIT package, `dhruva:plugin`. **During stages 4 and 5 it is
  `0.x`**: the weather and routing plugins are its first real users and
  will find what is missing. It becomes **`1.0.0` at the end of stage 5**
  and is then frozen (my call).
- After 1.0: never change a published type. Adding a record field or a
  variant case is a breaking change in the component model (R3.1). Grow by
  adding functions, records and interfaces marked `@since`, and by using
  `resource` types with getter methods where data is likely to grow. Try new
  work behind `@unstable`.
- A breaking change makes a new major version (`dhruva:plugin@2.0.0`). The
  host keeps every supported major side by side, one set of bindings each,
  as Zed does (R3.1). Calls a plugin's version lacks return "not available
  in this API version".
- Each plugin's manifest names the API version it was built for. The host
  refuses a plugin built for a newer API than it has, with "Needs a newer
  Dhruva", and runs older ones.

### 7.2 What a plugin is

A WebAssembly **component** built against the `dhruva:plugin` world, plus a
manifest. Plugins are built with the normal Rust target `wasm32-wasip2`
and `wit-bindgen` (`cargo-component` was archived on 15 Dec 2026, R3.2), or
any language with WIT bindings. The SDK crate (`dhruva-plugin-sdk`,
Apache-2.0 OR MIT) wraps the bindings for Rust.

### 7.3 The world (sketch, not final WIT)

What the **plugin exports** (the host calls these):

- `init(ctx)`: called once after load, with the API version, the plugin's
  settings and granted permissions. Returns what the plugin offers:
  layers, panels, commands, settings schema, events it wants.
- `on-event(event)`: position fix, active route changed, follow status,
  colour mode, chart time changed, settings changed, network response,
  field dropped. Room for boat data later (new event cases in a new
  `@since` interface, never by changing this variant).
- `on-ui(panel, node-id, action, value)`: a button, toggle, field or slider
  in one of its panels.
- `run-command(name, args) -> result`: a named command. Commands are how
  panels, the chart's long-press menu and (stage 6) MCP ask a plugin to do
  something. A command declares typed arguments and whether it is a job.
- `run-job(job-id, name, args)`: a long job (see §6.3).

What the **host provides** (the plugin calls these), each behind a
permission where marked:

| Interface | What it gives | Permission |
|---|---|---|
| `log` | log lines, tagged with the plugin id | none |
| `settings` | read its own settings | none |
| `storage` | its private folder (WASI filesystem preopen) | none (quota) |
| `nav` | latest fix, COG, SOG; magnetic variation at a point | `position` |
| `routes` | read saved routes, marks and tracks; the active route id and follow status | `routes-read` |
| `files` | ask the user to pick a file (for example a GRIB file); the plugin gets a read handle to that file only | `files` |
| `net` | HTTP GET/POST through the engine, only to the hosts in its manifest (§10.2) | `network` |
| `layers` | publish and update vector layers (§9.2) | none |
| `fields` | publish gridded fields; read fields (its own, or shared ones) (§9.3) | `fields-read` to read other plugins' fields |
| `ui` | set panel trees, update one node, show progress | none |
| `notices` | raise a notice (§9.6) | `notices` |
| `drafts` | propose a change for a person to approve (§9.5) | `propose` |
| `jobs` | report progress, check the cancel flag | none |
| `chart-query` | land and depth checks along segments, in batches (§7.5) | `chart-query` |

**Never available, whatever a plugin asks:** changing settings, alarms or
the active route directly; silencing an alarm; other plugins' settings or
folders; raw sockets; running programs; any file outside its folder and
the files the user picked; Android or Linux APIs. The plugin's only door
out is this list.

Messages between plugins (for example GRIB to routing) go **only through
the engine's typed stores** (fields, layers), never as free messages. The
engine stamps who published what. No plugin can pose as another (R1.2).

### 7.4 Room for later (not built in stage 4)

New interfaces, each added with `@since`, without changing the ones above:
- `boat-data` events (NMEA, Signal K, AIS) when boat data resumes;
- `raster-layer` (plugin-drawn tiles with a forced Night transform), if a
  need appears;
- `chart-source` (a plugin that reads a chart format), if the project
  decides to allow it; built-in charts never depend on it;
- a `catalogue` field in the manifest (stage 8).

### 7.5 Designed here, built in stage 5

So stage 5 is not blocked, the API reserves (as `@unstable` in `0.x`):

- **`chart-query.check-segments(list<segment>, min-depth-m)`**: for each
  segment, crosses land? crosses water shallower than the given depth?
  Computed by the engine from the base map and vector charts. Batched,
  because routing checks thousands of segments per step. Weather routing's
  "route safety check against chart depths" (main design §8 stage 5) uses it.
- **`chart-query.land-mask(bbox, cell-size)`**: a coarse land grid the
  plugin can keep in its own memory for fast first checks.
- **`fields.sample(field-ids, points, time)`** in batches, and
  **`fields.read-grid(field-id, bbox, time-range)`**, which copies a grid
  into the plugin once so a routing run samples it in its own memory.

## 8. Packages, install, update, off

### 8.1 The package

One file, `<id>-<version>.dhruvaplugin` (a zip, my call), holding:

- `plugin.toml`, the manifest:
  - `id` (reverse-DNS, e.g. `org.dhruva.weather`), `name`, `version`
    (semver), `api` (the `dhruva:plugin` version), `author`, `licence`
    (an SPDX expression, or `LicenseRef-Proprietary`), `source` (URL,
    required unless the licence is proprietary), `description`;
  - `permissions`, with a one-line reason for each, shown to the user;
  - `network.hosts` (exact host names; wildcards only one level deep,
    e.g. `*.noaa.gov`);
  - `memory` and `storage` asks;
  - `sha256` of every other file in the package;
- `plugin.wasm`, the component;
- `plugin.toml.minisig`, if signed.

No icons, images or fonts in stage 4: plugin entries show by name (my call).

### 8.2 Install

- **From a file** the user picks: the Linux file dialog, or Android's
  Storage Access Framework (no storage permission needed). The package is
  copied into app-private storage (R3.8).
- The engine checks, in order: the zip is sound and has no paths that
  escape it; the manifest parses; every sha256 matches; the API version is
  supported; the signature (§8.3); the component compiles.
- Then the install screen: name, version, author, licence, signed or not
  (and the key's short fingerprint), memory and storage asks, and each
  permission in plain words with the plugin's reason. Network hosts are
  listed. **Install** or **Cancel**.
- A new plugin starts **off** until the user turns it on from that screen's
  switch, which defaults to on (my call: one tap, but a visible choice).

### 8.3 Signing and updates

- Signature: **Ed25519 in minisign format** over `plugin.toml` (which holds
  every file's sha256). The format names the algorithm, so a second one
  (minisign's newer default, SLH-DSA) can be added later (R3.7).
- **Trust on first use:** the key that signed the first install is stored
  for that plugin id.
- **Updates** must be signed by the same key and have a higher version.
  If the new version asks for more permissions, hosts, memory or storage,
  the install screen asks again, showing only what is new.
- **Unsigned** packages (decided by the user): installable, after a warning
  that says plainly that nobody vouches for this file and lists what it
  could do. An unsigned plugin can be updated only by another unsigned file,
  with the same warning.
- **A different key on update** is treated like unsigned: the same warning,
  plus "This is signed by a different author than the version you have."
- Built-in plugins are signed by the project's key and update with the app.
- No online checks: everything works on a boat with no internet.

### 8.4 Turning off, removing, safe start

- Settings → **Plugins** lists every plugin with a switch, its state
  (Running, Off, Stopped: reason), version, author, permissions (each can be
  turned off; a call then gets "not allowed"), memory use, Remove, and its
  settings page.
- A single **"Plugins" master switch** at the top turns them all off.
- **Start without plugins:** Linux `--no-plugins`; on both platforms the
  automatic start check in §6.4.
- Removing a plugin deletes its folder, settings, layers, fields and waiting
  drafts, after a confirm.
- Built-in plugins can be turned off but not removed.

### 8.5 Room for the stage 8 catalogue

The catalogue will be a signed index (id, version, sha256, URL, author key)
built by CI from a reviewed repository, as Zed does (R3.3). The package
format and signatures above stay as they are. Downloads from it will be
opt-in, as F-Droid requires (R3.8). Nothing in stage 4 talks to a catalogue.

---

## 9. What the user sees

### 9.1 Where plugins appear (no toolbars)

| Place | What a plugin can put there |
|---|---|
| Menu (chart screen) | One row per plugin that has a panel, below the built-in rows, by name, e.g. "Weather", "Weather routing" |
| Panel | Opens beside the chart on wide screens and as a bottom sheet on narrow ones, as the tide panel does |
| Chart sheet → Overlays | One row per plugin layer, a switch (the approved chart sheet design adds overlays this way) |
| Chart long-press / tap sheet | Plugin commands that take a position ("Route from here") |
| Settings → Plugins | The list (§8.4) and each plugin's settings page |
| Time bar | Shown at the bottom while a time-based layer is on (§9.4) |
| Drafts strip | "Weather routing proposes a route" (§9.5) |
| Notice banner | §9.6 |

### 9.2 Vector layers

- A plugin publishes a layer as a set of **features in lat/lon**: points
  (with a symbol from a fixed set, rotation, label), polylines, polygons,
  text. Each feature has a **colour role**, not a colour (my call), from a
  small set the engine maps to Day, Dusk and Night: `primary`, `secondary`,
  `muted`, `good`, `caution`, `danger`, and a numbered ramp (`ramp-0` to
  `ramp-9`) for data. Night maps every role to red-on-black shades; no
  white.
- Lines: width in mm and solid, dash or dot, as the draw list has. Symbols:
  the chart's symbol set plus a small plugin set (arrow, barb, dot, cross,
  flag, boat outline), expanded by the engine into draw-list lines and
  triangles, as HPGL styles already are (R4.1).
- The engine stores the features (bounded, §6.6), tiles them itself into
  the existing **draw-list format**, and caches the lists in the existing
  byte-bounded cache with the layer, its data version and the chart time in
  the key. No plugin call per tile. The colour table for plugin roles is a
  separate table the painter also gets (my call; the exact way the draw
  list refers to it is left to the builder).
- The app draws plugin layers in their own vector layer **above the charts
  and packs and below the track, route, marks, anchor ring and boat**
  (`chart_screen.dart` order, R4.1), matching the chart sheet design's rule
  that overlays never cover those.
- A layer may be **time-based**: features carry a time range, and the
  engine shows those at the chart time.
- A feature may carry an id and short details; tapping it shows them in the
  chart's existing object sheet (my call).

### 9.3 Weather fields

- A plugin publishes a **field**: a regular lat/lon grid (origin, step,
  size), a quantity (from a fixed list with units: wind, gust, current,
  pressure, wave height and period, rain, cloud, air and sea temperature,
  CAPE), scalar or vector (u/v), and one grid per time step, as
  little-endian `f32` bytes (R3.4).
- The engine keeps fields in the **field store** (bounded, §6.6), named by
  the plugin that published them.
- The engine draws them with **built-in renderers** (my call): colour
  shading from a per-quantity ramp with Day, Dusk and Night versions;
  isolines (isobars) with labels; wind barbs; arrows; numbers. Shading goes
  through the raster tile path with a transparent background; lines,
  barbs and labels go through draw lists. Interpolation between time steps
  is the engine's. Contour code can be ported from grib_pi or XyGrib, both
  GPL (R4.3).
- In the chart sheet's Overlays, a field layer shows as one row with a
  switch, and when on, one choice of shading plus switches for barbs,
  isolines, arrows and numbers, as grib_pi and XyGrib do (R4.4).
- Other plugins with `fields-read` (routing) read fields by quantity and
  area; the engine answers from the store, so the GRIB plugin does not have
  to be running to answer.
- The same store answers MCP in stage 6 ("wind along this route").

### 9.4 Chart time and the time bar

- The engine gets one **chart time** (my call): the time time-based layers
  show. Normally "now"; the user can move it.
- While any time-based layer is on, a **time bar** shows along the bottom
  of the chart: Previous and Next step, Now, Play (loops), and a slider with
  day ticks. It shows local time and "+N h from now". The steps come from
  the plugins' fields and layers.
- It never covers a safety strip, the SIMULATOR banner or the alarm screen.
  In Compact it is a slim bar; in Comfortable its buttons are full touch
  size. Sizes come from new `DhruvaSizes` fields with both values.
- Tides could follow the chart time later; stage 4 does not change tides.

### 9.5 Drafts: plugin changes wait for a yes

This is the engine's **drafts queue**. Stage 4 builds it; stage 6's AI uses
the same queue (main design §7.1), so there is one approval path, not two
(my call).

- A draft has: a source (a plugin id, later an AI client), a kind, a plain
  one-line summary, the data, and a created time.
- **Kinds in stage 4:**
  - new route, new marks, new track (saved, not activated);
  - activate a saved route;
  - arm the anchor watch at a position and radius;
  - change a core setting, only from a published list of settings plugins
    may propose (the list is empty in stage 4 and grows by design review).
- **Never a draft kind:** disarming or silencing an alarm, clearing a MOB,
  turning the anchor watch off, deleting anything (my call).
- The user sees a **drafts strip** below the safety strips: "Weather routing
  proposes a route · Show". Show opens the draft: the route drawn on the
  chart dashed in the `caution` role, its summary, **Approve** and
  **Dismiss**. Nothing happens until Approve.
- Approving runs **the same engine call a person's tap would**, with all its
  checks. Arming the anchor through a draft still needs the Boat GPS
  device; if the check fails the user sees why.
- Plugins cannot pre-approve anything (the stage 6 config file that may
  pre-approve kinds of AI change does not apply to plugins).
- Drafts live in engine memory, are bounded (§6.6), and are not kept over
  a restart (my call). The plugin is told when its draft is approved or
  dismissed.
- Weather routing's "Save as route" is the main case: OpenCPN's routing
  plugin only ever *adds* routes (R1.9), and here adding is a draft too.

### 9.6 Notices (decided by the user)

- A plugin with `notices` can raise a notice: a title, a line of text, a
  level (info or warning), and whether it wants a sound.
- It shows as a banner labelled with the plugin's name, e.g.
  "Weather watch: wind over 25 kn expected at 14:00". In Night mode it is
  red on black like every screen.
- The sound is a **quieter notice sound**, never the alarm sound, and it is
  silent while a core alarm sounds. Each plugin's notices can be muted in
  Settings → Plugins.
- Notices **never** use the alarm screen, never take over the screen, can
  never silence or acknowledge a core alarm, and cannot run anything.
- Rate limit: one shown per minute per plugin; more are folded into
  "and 3 more".

### 9.7 Panels and settings pages

- **Settings** are described by the plugin as a **JSON Schema subset**
  (types: boolean, integer, number, string, enum, array of those; with
  title, description, default, min, max, step) plus a **unit** on numbers
  from Dhruva's units (nm, kn, degrees true, m, hPa, °C, hours). The app
  shows a page with Dhruva's own rows; the engine validates and saves the
  values and passes them to the plugin. (Signal K, VS Code and Home
  Assistant do the same, R4.2.)
- **Panels** are a tree of a **fixed widget set** (R4.2), sent as data:
  - layout: column, row (wraps when narrow), section with title, divider;
  - show: text (body, caption, heading, warning), value (label + number +
    quantity; the app formats it in the user's units, including magnetic
    bearings when chosen), facts (label/value pairs), table (scrolls,
    bounded), chart (line or bar series against time or distance, drawn
    like the tide graph), progress (with Cancel for jobs), status line;
  - input: toggle, choice, number (with unit, slider or box), text field,
    date/time, position (pick on the chart), file (through the host picker);
  - act: button (normal, primary, danger). A button that would change a
    route, alarm or setting can only make a draft.
- Plugins send **no pixel sizes, no colours, no fonts, no images** and no
  code. Each widget reads `DhruvaSizes` and `DhruvaColors`, so both sizes
  and every colour mode come for free. Tap targets keep the floors in
  CLAUDE.md (40 px, 48 px in Comfortable).
- The engine keeps the current tree of each panel. The app asks for it
  through `EngineApi` and gets a change event when the plugin updates it.

### 9.8 Both sizes and every colour mode

Nothing a plugin sends has a size or a colour of its own, so every rule
above is the app's, not the plugin's. New sizes (time bar height, drafts
strip, panel width) go into `DhruvaSizes` with Comfortable and Compact
values. Plugin layers and fields take Day, Dusk and Night colours from
engine tables, and Night has no white. Widget tests cover each plugin
widget in both sizes, on Linux and Android density, in Night.

---

## 10. Data in and out

### 10.1 Position and routes

- With `position`, a plugin gets fixes as events (at most one per second)
  and can ask for the latest. Simulator fixes are marked as such.
- With `routes-read`, it reads saved routes, marks and tracks, and gets an
  event when the active route or follow status changes.
- Writes go only through drafts (§9.5).

### 10.2 Network

CLAUDE.md allows runtime network only where a design allows it. This design
allows it for plugins, under these rules:

- Only through the engine's **network broker**: HTTP(S) GET and POST, TLS
  verified, no raw sockets. (Unlike OpenCPN's downloader, which turns TLS
  peer checks off, R1.7.)
- Only to the hosts listed in the manifest and shown at install.
- A **"Plugins may use the internet"** switch in Settings → Plugins, on by
  default, turns all plugin network off (my call). Each plugin's network
  permission can also be turned off on its own.
- Bounded (§6.6). Responses are written to the plugin's folder or returned
  in memory up to 4 MiB.
- No safety path, chart or alarm ever uses the network broker.
- On Android, plugin downloads happen in the plugin host's process, which
  needs the app's existing network permission; no new Android permission.

### 10.3 Files

- A plugin's own folder: always.
- Other files: only those the user picks through the host's file picker
  for that plugin. On Android this is the Storage Access Framework, so no
  storage permission is needed.

### 10.4 Out of Dhruva

- GPX export of a plugin's result goes through the drafts queue (save as a
  route), then Dhruva's own GPX export (stage 3). Plugins write no files
  outside their folder.

---

## 11. Licence and commercial plugins

**Not legal advice. Get a lawyer before selling a closed plugin.**

### 11.1 What the sources say

- Dhruva is GPL-3.0-or-later and includes ported OpenCPN code (GPLv2+). So
  Dhruva cannot add a licence exception for plugins. The FSF says only the
  copyright holders can grant one, and you "cannot authorize the exception"
  for other authors' GPL code (#LinkingOverControlledInterface). GPLv3 §7
  also lets anyone remove an added permission (R3.5, R5.3).
- The GPL FAQ (R5.3) says:
  - dynamically linked plugins that "make function calls to each other and
    share data structures" with the main program form one program, which
    must then be GPL-compatible (#GPLPlugins);
  - pipes, sockets and command-line arguments are "normally used between two
    separate programs", but "exchanging complex internal data structures"
    can make them one; where the line falls "is a legal question, which
    ultimately judges will decide" (#MereAggregation);
  - to an interpreter, a program "is just data", but with bindings it "is
    effectively linked to the facilities it uses" (#IfInterpreterIsGPL).

  *These quotes come from a 2024-10-15 copy of the FAQ kept in a public
  licence mirror. gnu.org could not be reached on 2026-12-21: to re-check.*
  The FAQ says nothing about WebAssembly or sandboxes. A Linux Foundation
  report on wasm for lawyers says "no blanket statement can be given" (R5.3).
- **GIMP** runs plugins as separate programs over its own protocol, and its
  LICENSE states the developers' position that such a plugin is a "mere
  aggregation" and does not take on the GPL (R5.4). This is the closest
  precedent to Dhruva's design.
- **WordPress** (with an SFLC opinion): theme PHP that runs in the same
  memory as WordPress must be GPL; art and CSS need not be (R5.4).
- **Zed** (GPL-3.0-or-later) publishes its extension API under Apache-2.0.
  Its registry accepts only open licences (MIT, BSD, Apache, GPL and
  others) because Zed itself redistributes the built extensions; it says
  nothing on closed extensions, and the rule does not cover separate tools
  an extension talks to, such as language servers (R5.2).
- **OpenCPN** asks plugins to be GPL V2 or later, yet carries closed chart
  plugins; see §11.4 (R1.8, R5.1).

### 11.2 What Dhruva promises plugin authors

- The **plugin API (WIT files) and the plugin SDK are "Apache-2.0 OR
  MIT"** (decided by the user). Using them puts no GPL duty on a plugin by
  itself. They are written fresh, with no OpenCPN code in them.
- The API is **message-shaped**: a plugin runs in another process from the
  engine, shares no memory with it, sees none of its internal data
  structures, and exchanges only documented, versioned messages (§7).
- Once `dhruva:plugin@1.0.0` is out, it stays supported side by side with
  later majors (§7.1).
- Dhruva installs any plugin the user chooses, whatever its licence, and
  shows the licence the manifest declares. (The GPL is about distributing
  copies, not about what a user installs.)
- Plugins can be **sold**, open or closed. The GPL allows charging for GPL
  plugins too.
- Dhruva gives no payment, licence-key or copy-protection service. A paid
  plugin can check a key against its own network host, or a key file in its
  folder. Its `.wasm` is readable by anyone who has it.
- Dhruva never bundles a closed plugin with its own builds (my call, from
  R5.5).
- What the stage 8 catalogue accepts is decided in stage 8.

### 11.3 Plugin shapes for a closed plugin

From safest to least certain (our reading, not legal advice):

| Shape | Example | Our reading |
|---|---|---|
| **Data, not code**, under any licence | Boat polars, colour ramps, chart data, a GRIB subscription | Very low risk: data is not a program (R5.5). Data that is really a script with bindings falls into the third row. |
| **A closed program or service at arm's length**, reached over the network by a plugin that is itself open and GPL-compatible | A paid routing or weather service; the open plugin sends a request through the network broker and shows the reply | Low risk: two separate programs talking at arm's length with simple messages. This is the shape OpenCPN's closed chart plugins use (§11.4). A remote service is not even distributed to the user (R5.5). |
| **A closed WebAssembly plugin** that uses only the Apache/MIT API, in the plugin-host process | A closed routing engine shipped as a `.dhruvaplugin` | **Grey area, medium risk** (R5.5). The FSF's interpreter entry points toward "linked". The separate process, no shared memory and a permissive, generic, documented API point the other way, as GIMP argues. No court has ruled. §11.6 lowers the risk further if the user agrees. |
| A closed plugin that needs Dhruva internals or GPL code | — | Not possible: the API exposes no internals, and copying GPL code into a plugin makes it GPL. |

On Android in fallback C (§12), the plugin host runs inside the GPL engine
process, so the third row gets weaker there. The app and the docs say so.

### 11.4 How OpenCPN's closed chart plugins are built

(R5.1, from their source.) o-charts, oeSENC and S-63 each ship:
- a **GPL-2.0-or-later plugin** that OpenCPN loads as a shared library;
- a **closed helper program** (`oexserverd`, `oeserverd`, `OCPNsenc`),
  "closed source" with redistribution allowed, which the plugin starts as a
  separate process (`wxExecute`) and talks to over a local socket or FIFO
  with small, plain messages: a command byte, a file name and a key. The
  helper holds the decryption and licence checks.

No written legal reasoning by the authors was found. Mageia ships the
oeSENC plugin in its "nonfree" repository (unverified). It works for them
partly because one author holds the copyright in both parts and wrote the
protocol for the purpose.

For Dhruva the same shape is: an open plugin plus a closed service
(second row above). A closed **local** helper program is not possible on
Android and is not offered: plugins cannot start programs (§7.3).

### 11.5 The open risk

A closed WebAssembly plugin is a legal grey area. Dhruva does not promise
it is allowed, and the docs will say so in these words. A seller of a
closed plugin should take legal advice; the arm's-length service is the
shape with precedent behind it.

### 11.6 Proposal, needs the user's yes: no GPL code in the plugin host

The research suggests one more step that makes the third row much
stronger (R5.5, inference there and here):

- Build the **plugin-host program and the engine–host message protocol
  only from permissively licensed code**: Wasmtime (Apache-2.0 with LLVM
  exception), the Apache/MIT plugin API, and host glue written fresh and
  published as "Apache-2.0 OR MIT". No GPL code and no OpenCPN code in the
  host. On Android the host process loads its own small native library,
  not the engine's.
- Then a closed plugin runs only beside permissive code, and talks to the
  GPL engine only by documented messages across a process boundary, which
  is the GIMP position.
- Optionally, publish a short **GIMP-style statement** of the project's
  reading for its own code. It cannot bind OpenCPN's authors, so it is a
  statement, not an exception.

Cost: the host and protocol crates join the API and SDK as a second
exception to "every file GPL", and the host may not reuse engine code. The
design works either way; this only changes licences and where code lives.
If the user says no, the host is GPL like the engine and §11.3's third row
stays as written.

## 12. Spikes and measurements before the plan

1. **Android plugin host (blocking).** On a real arm64 phone and the
   emulator, API 26 and the newest: a `:plugins` separate-process service
   loading the Rust library; Wasmtime LTS with Cranelift; a socket to the
   engine; compile and run a test component; epoch interrupt; memory cap;
   a trap; a deliberate abort in the host; kill and restart; 16 KB page
   builds (R2.1). Measure: APK growth, compile time for a 5–10 MB module,
   memory of an idle host. **Pass:** all of these work and the app's anchor
   watch keeps running while the host is killed. **Fail:** fall back to C on
   Android (decision 1).
2. **Copy cost:** a 4 MB and a 16 MB grid over the socket, both ways.
3. **Pulley versus Cranelift** speed for a routing-like loop, in case
   Cranelift misbehaves on some Android devices.

Wasmtime on Android is Tier 3 (no upstream CI, R2.1, verified), so Android
CI of our own runs the host's tests on an emulator from stage 4 on.

## 13. Failure cases

| Case | What happens |
|---|---|
| Package damaged, hash mismatch, bad zip path | Refused before anything is installed; the file is named |
| API version newer than this Dhruva | Refused: "Needs a newer Dhruva" |
| Signature wrong for its key | Refused (a bad signature is not the same as unsigned) |
| Unsigned, or a new key on update | Warning screen (§8.3) |
| Component fails to compile | Not installed (or, at start, Stopped: "could not load"), named |
| Plugin traps, overruns, or exceeds its memory | Stopped and named; strike (§6.4) |
| Host process dies or hangs | Restarted; running plugins named and given strikes |
| Three strikes | Plugin turned off; the user is told |
| Host keeps dying at start | All plugins start off; the user is told |
| A core alarm sounds while plugins are busy or broken | No effect: alarms are in the engine process and never wait on plugins |
| Plugin floods notices, drafts, events or layers | Bounded (§6.6); extra are folded, dropped or refused with an error to the plugin |
| Network off, host not listed, or permission off | The call fails with a clear error the plugin can show |
| Plugin's folder full | Writes fail inside the plugin; Settings shows the folder full |
| A field dropped from the store | The owner is told and can publish again |
| Draft approved but the engine check fails (no Boat GPS) | Not done; the user sees why; the plugin is told |
| Protocol version mismatch between engine and host | Host stopped and reported; plugins off until fixed |
| `dhruva-plugin-host` missing from a Linux install | Plugins show "Plugin host not found"; everything else works |
| App killed during a job | The job is lost; the plugin starts fresh next time |

## 14. Review

(Filled in after the independent review.)

## 15. Tests

- **Engine, failure paths first** (CLAUDE.md asks this near the anchor
  alarm): with a fake plugin host that aborts, hangs, floods or sends bad
  messages, the anchor watch, MOB and route following keep working and
  their events keep coming; the engine restarts the host and names the
  plugin. A test arms the anchor watch, kills the host repeatedly, and
  checks the alarm still fires on drag.
- **Host:** a set of deliberately bad test plugins (infinite loop in a
  quick call, in a job, memory hog, stack overflow, trap, huge layer,
  notice flood) each ends as designed in §13.
- **API:** a plugin built for an older `0.x` still loads; calls it lacks
  get "not available".
- **Packages:** hash, signature, trust-on-first-use, key change, permission
  growth on update, zip path escape.
- **Drafts:** a plugin cannot change a route, alarm or setting except by an
  approved draft; approval runs the normal engine checks; never-kinds are
  refused.
- **Layers and fields:** draw lists from plugin layers match between the
  app painter and the headless painter; Night uses only the night table;
  caches stay within bounds.
- **Widgets:** every plugin widget and the time bar, drafts strip and
  notice banner in Compact and Comfortable, Linux and Android density, Day
  and Night; tap floors hold; safety strips stay visible.
- **Android CI:** the host tests on an emulator.
- **Sample plugins** in the repo, used by the tests and as examples: a
  small layer plugin (range rings around a mark, with settings) and the bad
  plugins above.

## 16. Left to the builder

- Crate layout. Suggested: `dhruva-plugin-api` (WIT + SDK, Apache-2.0 OR
  MIT), `dhruva-plugin-protocol` (engine ↔ host messages), `dhruva-plugin-host`
  (Wasmtime, the host binary and Android entry), plugin manager and drafts
  in `dhruva-engine`.
- Exact WIT, message and store schemas; bridge (`api.rs`) and `EngineApi`
  additions, with `FakeEngineApi` updated for widget tests.
- Worker pool size, epoch tick, and the exact numbers in §6.6.
- How the draw list refers to the plugin colour table.
- The socket transport details, or Binder on Android if the spike shows it
  is better.

## 17. How stage 5 and stage 6 fit

**Stage 5, GRIB:** a built-in plugin `org.dhruva.weather` with `files`,
`network` (to the GRIB sources the user picks), and `notices`. It
downloads or opens a GRIB file into its folder, decodes it (Dhruva's own
reader, in the plugin), and publishes fields. The engine draws them, the
time bar steps through them, and its panel shows the file, model run and
time range.

**Stage 5, weather routing:** a built-in plugin `org.dhruva.routing` with
`fields-read`, `routes-read`, `position`, `chart-query` and `propose`. Its
panel takes start, end, departure time and boat polar (a file in its
folder); a job reads the wind and current grids once (`read-grid`), runs
the isochrone search with batched `check-segments` safety checks, shows
isochrones as a time-based vector layer, and proposes the best route as a
draft. The user approves it as a saved route; activating it is a second,
normal step.

**Stage 6, MCP:** plugin commands, with their typed arguments and
descriptions, can be offered as MCP compute tools; plugin panels can be
read as text; the field store answers "weather along a route"; chart
images include plugin layers because the engine draws them; and any change
an AI makes goes into the same drafts queue as plugin changes. A plugin
never calls the AI, and the AI cannot change a plugin's permissions.
