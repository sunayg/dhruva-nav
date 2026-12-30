<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Plugin system (stage 4): design

Date: 2026-12-21. Status: **approved by the user (2026-12-21)**, after the
independent review (§15). Plan:
`docs/superpowers/plans/2026-12-21-plugin-system.md`.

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
   spike (§13). If the spike fails, Android falls back to running the host
   inside the engine process (approach C) and the app says so plainly in
   Settings → Plugins; Linux stays on B.
2. **Runtime: Wasmtime, on a long-term-support release**, with the Cranelift
   compiler. Never Winch. wasmi stays the named fallback if Wasmtime proves
   unworkable on Android.
3. **Licence.** Dhruva stays GPL-3.0-or-later. The plugin API files (WIT) and
   the plugin SDK are **"Apache-2.0 OR MIT"**, so any plugin author can copy
   them. This is an exception to CLAUDE.md's "every file GPL" rule (§11);
   decision 7 adds a second.
4. **Commercial plugins are welcome**, including closed ones where the law
   allows. The design must say what Dhruva promises plugin authors, which
   plugin shapes a closed plugin may take, and the open legal risk (§11).
5. **Plugin alerts are notices only.** They carry the plugin's name, use a
   quieter sound, can be muted per plugin, never use the alarm screen, and
   can never silence a core alarm (§9.6).
6. **Unsigned plugins install after a clear warning.** Signed plugins install
   normally; an update must be signed with the same key (§8.3).
7. **The plugin host and its message protocol are "Apache-2.0 OR MIT"**
   too (§11.6, chosen 2026-12-21): no GPL code runs in the plugin host.
   This is the second exception to "every file GPL"; the plan adds the
   CLAUDE.md line naming these crates.
8. **Calls made after the first answers, approved with the design:** the
   Android host is an isolated process with no permissions (§6.2); a
   second host for plugins that are not GPL-compatible (§6.1); plugin area
   fills capped at 50% opacity, 35% at Night (§9.2); drafts never change
   once shown and the engine writes their summary (§9.5); the stage 4, 5
   and 6 split (§12).
9. **The engine does all plugin file work, on every platform (2026-12-23).**
   The host gets no file handles at all: not the plugin's data folder, not
   a file the user picked. It asks the engine over the socket, and the
   engine reads and writes in parts. One code path, so Linux tests what
   Android runs. Why: on Android, SELinux stops an isolated process from
   receiving a handle to any of the app's own files (spike report, check
   8), so passing the folder could never work there. §6.2, §6.5, §7.3 and
   §10.3 say how.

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
| Engine never waits on plugins | Host messages are untrusted and never block the engine (§6.7) |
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
| **B. A separate plugin-host process** (the same Rust code base, its own entry point), talking to the engine by messages | A plugin crash, abort or memory blow-up kills only the host process. The engine names the plugin, restarts the host without it, and alarms are untouched. Its memory is watched and capped as a whole. On Android it can run with none of the app's permissions. The message boundary also suits licences (§11). | Data is copied between processes; a second process to supervise; on Android a separate-process service, which must be proven | **Chosen** |
| C. A now, with every boundary shaped as messages so B can be swapped in later | Less work in stage 4 | Leaves the crash risk until later | Fallback for Android only, if the spike fails (§13) |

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
 Flutter app ──EngineApi── Engine (Rust, engine process) ──messages── Plugin host (own process)
 (shows)                    │ plugin manager & supervisor              │ Wasmtime (Cranelift)
                            │ permissions, quotas (enforced here)      │ one Store per plugin
                            │ drafts queue (shared with AI, stage 6)   │ epoch deadlines,
                            │ plugin layer store → draw lists          │ memory caps
                            │ panels, notices, plugin settings         │ no network, no files
                            │ network broker, file access              │ of its own
                            │ anchor, MOB, route following: never wait │
                            │   on any of the above                    │
```

- **Engine process:** the app's process (Flutter plus the Rust engine), or
  `dhruvad` when headless (stage 6). It keeps everything a plugin has given
  it (layers, panels, drafts; fields in stage 5) and serves it. It never
  loads Wasmtime.
- **Plugin-host process:** runs the enabled plugins. It holds no Dhruva
  state that matters: it can be killed and restarted at any time. It has no
  network and no file access: the engine does all network and file work,
  and the host asks for it over the socket. The host never holds a file
  handle (§6.2, §10.3).
- **One host process for plugins under GPL-compatible licences, and a
  second one for any others** (my call; §11.6 needs it). One process per
  plugin would blame crashes perfectly, but costs memory per plugin, and on
  Android each separate-process service must be declared in the app's
  manifest ahead of time. Blame within one process is handled in §6.4.
  **Left to the builder:** an "own process" option per plugin on Linux, if
  the spike shows it is cheap.

### 6.2 Where the host process comes from

- **Linux:** a small executable, `dhruva-plugin-host`, shipped inside the
  one release tarball next to the app's executable (the release workflow
  expects exactly one tarball), and with `dhruvad` later. The engine starts
  it at low CPU priority (`setpriority`). The host is handed only its
  socket to the engine: it opens no file and no network connection of its
  own. Once it holds the socket, it drops network and filesystem access
  where the kernel allows it
  (landlock, seccomp; left to the builder, best effort: Linux desktop users
  run what they install, and the threat model here is a buggy plugin or a
  Wasmtime escape, not a hostile user).
- **Android:** an Android `Service` with its own process and
  **`android:isolatedProcess="true"`**. An isolated process has none of the
  app's permissions: no location, no network, no storage, and it cannot
  open the engine's database. That matters because the app holds
  `MANAGE_EXTERNAL_STORAGE`, background location and network
  (`app/android/app/src/main/AndroidManifest.xml`); a normal `:plugins`
  process would inherit them all. The host process loads only its own
  small native library, not the engine's.
  - The app (Kotlin) binds the service with flags that keep it unimportant
    (`BIND_WAIVE_PRIORITY`, not `BIND_IMPORTANT`), so under memory pressure
    Android drops the host rather than raise it to the app's importance.
    Even so, the host's memory counts against the device: the engine reads
    the host's memory use and kills it over its budget (§6.6). (Nothing in
    the research shows that Android always kills the separate process
    first; this design does not rely on it.) On Android the host's memory
    figure is reported by the host itself (its `/proc` entry is hidden from
    the app), so the ¼-RAM bound is a check on an honest host; a host that
    stays silent about it is restarted after three missed readings, and
    against a compromised host the system's low-memory killer is the
    backstop.
  - **Per-plugin memory holds on Android the same way as on Linux.** The
    cap is Wasmtime `StoreLimits` inside the host process (not an Android
    feature), set from the manifest's `memory` and never above 512 MiB
    there (1 GiB on Linux): `HostConfig::android()` is what the Android host
    library runs with, and a test runs that config on Linux
    (`per_plugin_memory_cap_holds_on_android_config`). What does not hold
    on Android is the *process-wide* figure, which is the host's own report
    (above): the ¼-RAM bound is a check on an honest host, and the
    low-memory killer is the backstop. A manifest may still ask for up to
    1 GiB on every platform; on Android the host gives such a plugin 512 MiB,
    and it stops with "ran out of memory (limit 512 MiB)" when it needs
    more.
  - A small **Kotlin shim** does what needs an Android `Context` (bind,
    unbind, kill, pass the socket), called from the Rust supervisor through
    the existing Flutter–Rust bridge or a method channel. Shape left to the
    builder.
  - **Background policy:** when the app goes to the background, plugins
    get a "paused" event and quick calls stop; a running job may finish.
    The host may be frozen or killed by Android while the app is in the
    background. That is never a strike, and it never touches the anchor
    watch, which keeps running in the engine under the existing location
    foreground service.
  - **This is the spike (§13).** If it fails, Android runs the same host
    code on threads inside the engine process (approach C), and Settings →
    Plugins says "Plugins run inside the app on this device: a faulty
    plugin can stop the app".
- **Messages:** a connected socket pair made by the engine (Linux) or
  passed through the service binding (Android), so no named socket another
  app could reach; the engine checks the peer. Length-prefixed messages,
  encoded with `postcard` (already a dependency), each with a protocol
  version. A host that speaks the wrong version is stopped and reported,
  never half-used. **No file handles are passed over it** (user's
  decision 9): the host's end of the socket is the only handle it gets,
  at start. A frame that arrives with handles attached is a broken frame.
  (My calls; the exact transport is left to the builder if the spike finds
  a better one, such as Binder.)
- **Big data** (feature sets; grids in stage 5) goes over the same socket.
  A 4 MB grid is a few milliseconds of copying (R3.4); this is measured in
  the spike.

### 6.3 Running plugin code

- **Compiling.** Plugins install as `.wasm` components only, never as
  prebuilt native code (`.cwasm`). Google Play forbids downloading `.so`
  files but exempts "code that runs in a virtual machine or an interpreter"
  (R2.1, verified at the source); compiling on the device keeps Dhruva on
  the right side of that. The **host** compiles each plugin with
  Cranelift (the engine never does) and returns the compiled bytes. The
  engine keeps them in app-private storage, keyed by the plugin's sha256,
  the Wasmtime version and the CPU, with a check value only the engine can
  make, and hands them back on later starts. The host loads them from bytes
  (not by mapping a file executable, R2.1). An entry that fails its check,
  or a compile during which the host died, is thrown away. Settings →
  Plugins has "Clear compiled plugins".
- **One Wasmtime `Store` per plugin**, each with:
  - a memory cap (`StoreLimits`): the manifest asks for an amount (default
    128 MiB, at most 1 GiB on Linux and 512 MiB on Android; my calls); the
    user sees it at install;
  - `max_wasm_stack` set, and the calling thread's stack set larger than
    it (R2.5);
  - **epoch interruption**: a timer thread in the host ticks the epoch every
    10 ms (my call), and every call has a deadline.
- **Kinds of call** (my calls):
  - **`init`**: 10 s the first time after install or update, 5 s after.
  - **Quick calls** (events, UI events, settings changes, commands that
    are not jobs): 2 s, counted from when the call starts running, not
    from when it was queued. Overrunning is a fault (§6.4). **A wait for
    the person is not counted** (2026-12-28): while `files.pick-file` waits
    for the user's pick, the call's deadline, and the watchdog's grace after
    it, stand still and resume with the same time left when the answer
    comes. The wait is capped at 10 minutes, after which the call is held
    to its deadline again. Without this a pick from `on-ui` (a button) was
    cut off after 2 s of the user choosing. Any other wait (a download, a
    slow read) still counts.
  - **Jobs** (for example, in stage 5, a routing run or a GRIB decode): no deadline, but
    they report progress, the user can cancel them, and cancel works: the
    host first sets a cancel flag the plugin can read, and after 5 s bumps
    the epoch so the plugin traps. A job's time and progress show in the
    plugin's panel.
  - **With the panel closed**, the chart shows a small chip for the job,
    with its Cancel and its result (added in stage 5; [plugin panel gaps design](2026-12-28-plugin-panel-gaps-design.md), §4).
  - **Starting a job from the panel** (`jobs.start`, added in stage 5 by
    the routing work, 2026-12-28; the user chose it over a button that
    names a job). A plugin calls `jobs.start(name, args) -> result<u64,
    host-error>` from inside `on-ui`, so a press on its own panel button
    (routing's Compute, weather's Download) starts one of its jobs.
    Rules:
    - Only during `on-ui`, that is, only right after a person pressed
      something. From `init`, `on-event`, `run-command` or a job it is
      refused (`denied`), so a plugin cannot start work nobody asked for.
    - `name` must be a command the plugin offered with `is-job`; `args`
      are checked against that command's declared arguments
      (`invalid-input` otherwise).
    - At most one job per plugin, running or waiting. A second start
      while one is running or waiting is refused (`busy`); the plugin
      shows that and the user can cancel the first.
    - No extra permission: the job can only use what the plugin's
      permissions already give, and its effect class is the command's.
    - It returns the job id at once. The job runs after `on-ui` returns
      (one call at a time per plugin), with the usual progress, cancel
      and crash handling. The job itself updates the panel and layers
      as it goes and when it ends.
    Why: commands were meant to be how panels ask a plugin to do
    something, but nothing let a panel press reach a job, so Compute and
    Download could not run.
- **One call at a time per plugin**, so a plugin needs no locks. Different
  plugins run in parallel on a worker pool of at most (CPU cores − 1),
  with one worker kept for quick calls so a long job never makes another
  plugin's quick call miss its deadline. The whole host runs at low CPU
  priority, so plugins cannot starve the chart, the UI or the engine tick.
  Running one job on several instances (for routing) is stage 5; its
  memory then counts as instances × cap (§6.6).
- **Synchronous calls on worker threads**, no async fibers. The Android
  pointer-authentication crash was in async fibers (R2.1), and it keeps
  the host simple. WASI 0.3 async is not used in stage 4.
- **Events to plugins are bounded.** Each plugin has a queue of at most 64
  messages. Position fixes, the active route and colour mode are
  coalesced: a plugin gets only the latest, fixes at most once a second.
  Other events (UI actions, draft results) are never coalesced; if 64 of
  them are waiting, new ones are refused and the user's tap shows "plugin
  busy".
- **The heartbeat** is answered by its own host thread, not a worker, so a
  busy plugin never looks like a dead host.
- **Blocking host calls are bounded by a watchdog** (coordinator's ruling,
  2026-12-22). An epoch tick cannot stop a worker that sits inside host code
  (a hung file system, say). A worker stuck in host code more than 5 s past
  its call deadline (for a job: 5 s past its cancel grace) is given up on:
  its plugin is marked dead, the engine gets a `Deadline` fault and the
  answer for that call, and a new worker takes its place. The stuck thread
  is left behind; at most 4 are tolerated. A fifth ends `run()` with
  `HostExit::Stuck` and the host exits non-zero, so the engine restarts it.
  The host is always its own process, so a leaked thread costs nothing
  after that restart (the "host in the engine's process" fallback C is
  dropped).
- **Data-folder opens refuse anything that is not a regular file or a
  folder** (same ruling): a pipe, a socket or a device gets the normal
  "access" error, not a trap. The type is read before the open and again on
  what was opened.
- **The host process denies itself IPv4 and IPv6 sockets** (same ruling):
  at start-up, before any other thread exists, `main.rs` installs a seccomp
  filter that answers `socket()` for `AF_INET` and `AF_INET6` with `EACCES`.
  Unix sockets and everything else stay allowed. This is a second wall
  behind WASI having no network. (Linux and Android, x86_64 and aarch64.)
- **JIT probe** (user's decision, 2026-12-22): the engine can run
  `dhruva-plugin-host --probe-jit` in a throwaway process before it starts
  the real host. It prints `ok` and exits 0, or prints a one-line reason
  and exits 3; a crash or signal counts as "not ok". The same check is the
  library function `probe_jit()`.

### 6.4 Faults, blame and restart

| Fault | Seen by | What happens |
|---|---|---|
| A plugin traps (bug, out of memory under its cap, stack overflow) | Host | The plugin's `Store` is dropped. The engine marks it **Stopped: crashed** with the trap text, and gives it a strike. Other plugins carry on. |
| A call overruns its deadline | Host (epoch) | It traps; same as above, reason "did not answer in time". |
| A plugin asks for more memory than its cap | Host | `memory.grow` fails inside the plugin (most plugins then trap). |
| **The host process dies** (abort, panic, segfault) | Engine (socket closed or process exit) | If exactly one plugin had a call running, it gets a strike and is named. If several did, nobody gets a strike (the cause is unclear), and the engine names them all: "Plugins stopped while Weather routing and Range rings were running." The engine restarts the host after a back-off. |
| The host stops answering | Engine heartbeat: a ping every 2 s, no answer in 10 s while the app is in the foreground | The engine kills the host; then as above. |
| The host goes over its memory budget | Engine (reads the host's memory use) | Killed and restarted. The plugin using the most memory gets the strike. |
| Android or Linux kills the host (low memory, background freeze) | Engine | Restarted when the app is in the foreground. Never a strike, but a death of unknown cause, or one while the app is in front, counts toward the unclear-deaths rule below. |
| The host sends a bad message | Engine (§6.7) | The host is killed and restarted; the plugin named in the message, if any, gets a strike. |

- **Three strikes in 10 minutes and a plugin is turned off** until the user
  turns it on again. The user sees "Weather routing was turned off: it
  crashed 3 times. Turn on again?" (my call).
- **Unclear deaths:** five host deaths without a single culprit within 10
  minutes turn all plugins off, and the user is told (my call).
- **Back-off** for host restarts: 1 s, 5 s, 30 s, then every 5 minutes; a
  quiet hour resets it (my call).
- **Start check:** if the host dies three times in a row while loading
  plugins at start, the engine starts with all plugins off and says so
  (better than OpenCPN, whose safe-mode question times out to a normal
  start, R1.7).
- A plugin's layers and panels **stay in the engine** after a crash,
  marked "(stopped)" in the Overlays list and the panel header, until the
  plugin restarts or is turned off. Turning a plugin off removes them (my
  call).
- Faults are written to the engine log with the plugin id and version.

### 6.5 Plugin state the engine keeps

Plugin tables live in **their own SQLite file** (`plugins.sqlite`), opened
on its own connection, never under the engine's `core` lock, which the
anchor watch uses (my call). Schema left to the builder:

- installed plugins: id, version, sha256, signing key, install source,
  on/off, granted permissions, memory cap, strikes;
- each plugin's settings values (validated against its schema);
- trusted author keys per plugin id (§8.3), kept after a plugin is removed,
  so removing and reinstalling does not reset trust.

Each plugin also gets a **private data folder** in app storage, with a quota
(default 64 MiB, the manifest may ask up to 1 GiB, shown at install; my
calls). The engine keeps it; the plugin reads and writes it by name
through the `storage` interface, and the engine does the file work
(§10.3). The plugin has no WASI file system at all: no folder is opened
in the host.

### 6.6 Bounds (all my calls; the builder may tune the numbers)

| What | Bound |
|---|---|
| Plugin memory (Wasmtime store) | 128 MiB default, ≤ 1 GiB Linux, ≤ 512 MiB Android; a multi-instance job (stage 5) counts instances × cap |
| Whole host process | sum of caps + 256 MiB, never more than half the RAM on Linux or a quarter on Android (on Android the host reports its own figure, §6.2: a check on an honest host, with the low-memory killer as the backstop) |
| Engine-side plugin data (all plugins together) | 128 MiB on Linux, 64 MiB on Android in stage 4 (layers and panels); the field store's own budget is set in stage 5, and on Android it should be on disk |
| Plugin data folder | 64 MiB default, ≤ 1 GiB; files count their bytes plus 4 KiB each; at most 10,000 files and folders together (a write or download that would make one more is refused: storage says "no room", a download says too large) |
| Storage and picked-file parts | ≤ 1 MiB a read or a write; up to 4 picked files open per plugin |
| Layer data per plugin | 32 MiB encoded, 200,000 features, 10,000 points per feature; replaced at most once a second |
| Plugin draw lists | **a cache of their own**, byte-bounded (16 MiB, 8 MiB on Android), never the chart's |
| Panel tree | 2,000 nodes, 256 KiB and 16 levels deep per panel; sent to the app at most 10 times a second |
| Settings schema | 64 KiB, 200 fields |
| Event queue | 64 messages per plugin (§6.3) |
| Drafts waiting | 20 per source and 4 MiB of them (estimated) per source, gone after 24 h |
| Notices | 1 per minute per plugin shown, more are folded into a count |
| Network | per plugin: 4 requests at once, 30 s to connect, downloads counted against the data folder |
| Calls from the host to the engine | rate-limited per plugin (100 a second) and per host; storage and picked-file calls are exempt, the file pool bounds them (§10.3) |

### 6.7 The engine does not trust the host

The host runs untrusted code in a runtime that has had escapes (§5.1), so
everything it sends is untrusted input (my call, from the review):

- **Decoding:** a length prefix is checked against a cap (16 MiB) before
  anything is allocated; decoding is bounded; every number is checked
  (finite coordinates, grid sizes that do not overflow and match their byte
  count); trees are checked for depth before they are walked.
- **Who sent it:** with one host for several plugins, the host says which
  plugin a message is from. A broken host could lie. So every permission,
  quota, host list and rate limit is **enforced in the engine**, keyed by
  plugin id; the host's own checks are only a second line. Licence
  separation (§6.1) limits what a lying host can reach.
- **Never blocking:** the engine writes to the host from one thread with a
  bounded queue that coalesces like §6.3; it never waits for the host while
  holding a lock. Reads a plugin asks for (routes, its settings) are served
  from copies, never by taking `core` on the host's behalf.
- **Engine work on plugin data** (tiling layers; in stage 5 drawing fields
  and `check-segments`) runs on a small engine worker pool of its own, with
  a time budget per request, and never under the `core` lock. Layer
  features are kept in a spatial index so a tile touches only what it
  needs. Plugin draw lists use their own cache and generation: a plugin
  update never empties or evicts the chart's draw lists.
- **A test** (§16): a host that stops reading, floods, or sends garbage
  never delays an anchor or MOB event.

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
  colour mode, settings changed, paused and resumed (app in the
  background), draft approved or dismissed, network response. Stage 5
  adds chart time changed, field dropped and fields changed (a forecast
  came or went; [plugin panel gaps design](2026-12-28-plugin-panel-gaps-design.md), §5). Room for boat data later
  (new event cases in a new `@since` interface, never by changing this
  variant).
- `on-ui(panel, node-id, action, value)`: a button, toggle, field or slider
  in one of its panels.
- `run-command(name, args) -> result`: a named command. Commands are how
  panels, the chart's long-press menu and (stage 6) MCP ask a plugin to do
  something. A command declares typed arguments, whether it is a job, and
  its **effect class**: `reads` (only reads data), `computes` (works on
  data, no outside effect), `network` (talks to its hosts) or `proposes`
  (may make drafts). Stage 6 offers only `reads` and `computes` commands
  to an AI without asking (my call).
- `run-job(job-id, name, args)`: a long job (see §6.3).

What the **host provides** (the plugin calls these), each behind a
permission where marked. The engine enforces every permission (§6.7). The
"Stage" column says when each is built; the rest is reserved in the WIT as
`@unstable` so stage 5 is not blocked, but not built early (CLAUDE.md):

| Interface | What it gives | Permission | Stage |
|---|---|---|---|
| `log` | log lines, tagged with the plugin id | none | 4 |
| `settings` | read its own settings | none | 4 |
| `storage` | its private folder, by name, read and written in parts through the engine (§10.3) | none (quota) | 4 |
| `nav` | latest fix, COG, SOG; magnetic variation at a point | `position` | 4 |
| `routes` | read saved routes, marks and finished tracks; the active route (id and points) | `routes-read` | 4 |
| `routes` (live) | the follow status (leg, cross-track error, distance and bearing to the waypoint) and the track being recorded | `routes-read` and `position` | 4 |
| `layers` | publish and update vector layers (§9.2) | none | 4 |
| `ui` | set panel trees, update one node | none | 4 |
| `notices` | raise a notice (§9.6) | `notices` | 4 |
| `drafts` | propose a change for a person to approve (§9.5) | `propose` | 4 (new route, marks, track); 6 (activate route, arm anchor) |
| `files` | ask the user to pick a file (for example a GRIB file); the plugin reads that file only, in parts, through the engine | `files` | 4 |
| `net` | HTTP GET/POST through the engine's broker, only to the hosts in its manifest (§10.2) | `network` | 4 |
| `fields` | publish gridded fields; read fields (§9.3) | `fields-read` to read other plugins' fields | 5 |
| `jobs` | long jobs: progress, the cancel flag; `start` from a panel press (§6.3) | none | 4 (`start`: 5) |
| `chart-query` | land and depth checks along segments, in batches (§7.5) | `chart-query` | 5 |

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

Changed before the API freeze (protocol v8, every plugin rebuilt once): a
picked place carries its name, any panel item can be greyed out with a
reason, items take display hints, and a plugin hears when forecasts
change. See the [plugin panel gaps design](2026-12-28-plugin-panel-gaps-design.md).

So stage 5 is not blocked, the API reserves (as `@unstable` in `0.x`).
A plugin that imports an `@unstable` interface is refused at load (stopped,
no strike) until that interface is released:

- **`chart-query.check-segments(list<segment>, check-options)`**
  (`check-options` = `min-depth-m` and `clearance-m`): exactly one result
  per segment, in order: one of **land**, **shallow** (crosses water
  shallower than the given depth, or within the clearance of a danger
  shallower than it), **unknown** (no vector chart with depths there, for
  example raster charts only) or **clear**, with `first-fail` (the first
  point, from the segment's start, where the reported class begins) and
  `base-map-only` (the reported class came from places only the base map
  covers). Unknown is never
  reported as clear; the plugin must show it to the user. The worst class
  wins: land, shallow, unknown, clear. Depths are chart datum, tide not
  added. Land and dangers are looked for wherever they lie within the
  clearance of the path, each place judged by the finest vector chart on
  the device that covers that place, with its exact shapes; a clearance
  that reaches a place no vector chart with depths covers makes the answer
  at best `unknown`. Each segment follows the shorter great-circle arc
  (exactly antipodal ends are `invalid-input`). Where only the base map covers, its coast
  gets a clearance of at least max(2 nm, `clearance-m`): within it the
  result is `land`, outside it `unknown`, never `clear`. **Each segment runs
  along the great circle between its two points**, as a route does (a
  straight lat/lon line can be about 2.5 nm off on a 200 nm leg at 60°N);
  the service checks the whole path, sampled finely enough that no land
  between samples is missed. Non-finite or out-of-range numbers are
  `invalid-input`. Computed by the engine on its plugin worker pool with a
  cap per call (10,000 segments) and a CPU budget per second. Batched,
  because routing checks thousands of segments per step. Weather routing's
  "route safety check against chart depths" (main design §8 stage 5) uses
  it.
- **`chart-query.safety-mask(area, cell-deg, check-options)`**: a coarse
  grid, 2 bits a cell (`check` 0, `land` 1, `open` 2, `open-uncharted` 3;
  `check` is 0 on purpose, so a byte left zeroed, a short buffer or the
  spare bits of the last byte read as the cautious value, never as `open`;
  at most 4 million cells a call; an area with west above east wraps across 180°),
  the plugin keeps in its own memory so open water needs no call. It only
  filters; it is never more optimistic than `check-segments`. The cell
  values are defined by it: `open` means every segment wholly in the
  cell would check `clear` (its clearance-grown area proven clear by
  vector charts with depths, each place judged by the finest chart
  covering it, and no base-map-only land within max(2 nm, `clearance-m`));
  `open-uncharted` means every such segment would check `unknown`, never
  `land` or `shallow`; if in doubt a cell is `check`. Its cells along a
  segment are found along the same great circle. The stage 5 service
  must pass a property test over random charts (ENC edges, base-map-only
  coasts, islets smaller than a cell, boxes across 180°, several depths
  and clearances) showing this. **`chart-query.safety-depth-m()`**
  gives the chart's S-52 safety depth, so a route check and the safety
  contour on screen agree.
- **`fields`**: a field has a fixed quantity (an enum with units, wave
  directions as the direction they come from, degrees true), a level
  (surface, `height-m`, `level-hpa`, or a swell `sequence`), a dataset id,
  a part (0 or 1, for data across 180°) and the run and valid times. The
  engine stamps the publisher and makes the field id; a plugin can
  `publish`, `replace` (same id, same identity), `remove` and
  `remove-dataset`. Grids are regular lat/lon point grids, -180 to 180,
  never wrapping; limits are stated in the WIT docs. A plugin passes a
  whole field in one call and the host splits it under `MAX_HOST_MSG_BODY`;
  a big `publish` or `read-grid` can need more than the default plugin
  memory, which the manifest asks for. Sampling by either antimeridian
  part's id gives the joined field.
  `sample(field-ids, points, time)` gives bilinear/linear values;
  `read-grid(field-id, area, from, to)` copies the grids with their valid
  times, including the step at or before `from` and one point beyond each
  edge of `area`.
- **Field metadata** (fixed now so GRIB and routing agree): model run time
  and valid time of each step, all UTC; vector fields as u (towards east)
  and v (towards north) in m/s (the quantities are named `wind-mps`,
  `gust-mps`, `current-mps`; `-ms` always means milliseconds); NaN means "no data"; the publishing plugin
  and the source (model name). When two plugins publish the same quantity
  for the same area and time, the user picks which one shows and which one
  routing reads; there is no silent winner.
- **Polars** are a file in the routing plugin's folder, picked by the user
  (`files`); they need nothing new from the host.

## 8. Packages, install, update, off

### 8.1 The package

One file, `<id>-<version>.dhruvaplugin` (a zip, my call), holding:

- `plugin.toml`, the manifest:
  - `id` (reverse-DNS, e.g. `org.dhruva.weather`), `name`, `version`
    (semver), `api` (the `dhruva:plugin` version), `author`, `licence`
    (an SPDX expression, or `LicenseRef-Proprietary`), `source` (URL,
    required unless the licence is proprietary), `description`;
  - `permissions`, with a one-line reason for each, shown to the user;
  - `network.hosts` (exact host names; a wildcard only as the leftmost
    label of a name that is not a public suffix, e.g. `*.noaa.gov`, never
    `*.com`);
  - `memory` and `storage` asks;
  - `sha256` of every other file in the package;
- `plugin.wasm`, the component;
- `plugin.toml.minisig`, if signed.
- `plugin.toml.pub`, the signer's minisign public key, if signed: both
  files or neither, and neither listed in `[files]`. The `.minisig` holds
  only a key id, so the key itself must ship for trust on first use
  (decided 2026-12-22 while building Task 8).

No icons, images or fonts in stage 4: plugin entries show by name (my call).

### 8.2 Install

- **From a file** the user picks: the Linux file dialog, or Android's
  Storage Access Framework (no storage permission needed). The package is
  copied into app-private storage (R3.8).
- The engine checks, in order:
  - the zip: at most 64 entries and 256 MiB unpacked (the `.wasm` at most
    12 MiB: the whole `Load` message must fit the 16 MiB frame of §6.7,
    with the compiled cache beside it; shown at inspect as "Plugin code is
    too big: N MiB, limit 12 MiB"), no paths that escape it, no links, no duplicate names, and no
    file that the manifest does not list;
  - the manifest parses, and its id is not reserved: `org.dhruva` and `org.dhruvanav` and every id under
    them, and the names of built-in plugins belong to the project. Such a
    package installs from a file only when its (valid) signature is by one
    of the project keys the app ships (public keys in
    `crates/dhruva-engine/assets/plugin-keys/`, compiled in; a key can be
    marked revoked). Any other signer, a revoked key, or no signature is
    refused with "This name is kept for Dhruva's own plugins." The check is
    made with the signature, in `verify`;
  - every sha256 matches; the API version is supported; the signature
    (§8.3);
  - then the **host** compiles the component (the engine never does, §6.3).
- Then the install screen: name, version, author, licence, signed or not
  (and the key's short fingerprint), memory and storage asks, and each
  permission in plain words with the plugin's reason. Network hosts are
  listed. A plugin with both `position` and `network` gets a plain line:
  "It can send your boat's position to: …". **Install** or **Cancel**.
- The install screen has a "Turn on now" switch, on by default; the plugin
  starts in whichever state it shows (my call: one tap, but a visible
  choice).

### 8.3 Signing and updates

- Signature: **Ed25519 in minisign format** over `plugin.toml` (which holds
  every file's sha256). The format names the algorithm, so a second one
  (minisign's newer default, SLH-DSA) can be added later (R3.7).
- **Trust on first use:** the key that signed the first install is stored
  for that plugin id.
- **Updates** must be signed by the same key and have a higher version.
  If the new version asks for more permissions, hosts, memory or storage,
  the install screen asks again, showing only what is new, each item in
  plain words ("Memory: 64 MiB → 256 MiB"). The engine works this out
  field by field from the manifest against what is installed, and checks
  it again at Install: if the installed plugin changed after the offer was
  made, the offer is refused and the file must be chosen again. Name,
  description, author, licence, source, API version and file hashes widen
  nothing. An update that asks for the same or less installs as before.
- A plugin built for another version of the `dhruva:plugin` interface (it
  does not link) is refused at load with "Rebuild this plugin for this
  Dhruva": stopped, never a crash and never a strike. A plugin that imports
  a reserved `@unstable` interface (`fields`, `chart-query`) keeps the plain
  text naming the import: it comes from a later Dhruva, not an earlier one.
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
- Removing a plugin deletes its folder, settings, layers, fields, compiled
  code and waiting drafts, after a confirm. Its trusted key is kept
  (§6.5).
- Built-in plugins can be turned off but not removed.

### 8.5 Room for the stage 8 catalogue

The catalogue will be a signed index (id, version, sha256, URL, author key)
built by CI from a reviewed repository, as Zed does (R3.3). The package
format and signatures above stay as they are. Downloads from it will be
opt-in, as F-Droid requires (R3.8). If the catalogue ever lists closed
plugins, F-Droid may mark the app with its "Non-Free Addons" anti-feature
(R3.8); that is a stage 8 choice. Nothing in stage 4 talks to a catalogue.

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
| Time bar (stage 5) | Shown at the bottom while a time-based layer is on (§9.4) |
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
  the chart's symbol set, named as S-52 names it (`BOYCAN01`, at most 8
  ASCII characters, looked up by the engine; a name it does not know draws
  as a plugin dot and is counted, never a strike, so a library update never
  breaks a layer), plus a small plugin set (arrow, barb, dot, cross,
  flag, boat outline), expanded by the engine into draw-list lines and
  triangles, as HPGL styles already are (R4.1).
- The engine stores the features (bounded, §6.6) in a spatial index,
  tiles them itself into the existing **draw-list format** on its plugin
  worker pool (§6.7), and caches the lists in **a cache of their own**,
  keyed by layer, data version, tile and `px_per_mm`. A plugin update
  never touches the chart's draw-list cache or its generation, so a busy
  plugin cannot make the chart redraw. No plugin call per tile. The colour
  table for plugin roles is a separate table the painter also gets (my
  call; the exact way the draw list refers to it is left to the builder).
- Each plugin layer's on/off and opacity are kept **by the engine**, in
  `plugins.sqlite`, not in a Dart prefs file as the tide switch is today
  (my call).
- **Plugins cannot hide the chart** (my call, from the review): the engine
  caps the opacity of area fills at 50% (35% at Night), and the user can
  lower each layer's opacity further in the Overlays row. Lines and
  symbols are drawn as given.
- The app draws plugin layers in their own vector layer **above the charts
  and packs and below the track, route, tide stations, marks, anchor ring
  and boat** (`chart_screen.dart` order, R4.1), matching the chart sheet
  design's rule that overlays never cover those.
- A layer may be **time-based**: features carry a time range, and the
  engine shows those at the chart time. The plugin call (`timed-layers`,
  `set-timed-layer`) is in 1.0 and shares the caps of plain layers; until
  stage 5 brings the chart time, the engine shows the features that hold
  now, and keeps the distinct `from` times (at most 500) for the time bar.
- A feature may carry an id and short details; tapping it shows them in the
  chart's existing object sheet (my call).

### 9.3 Weather fields (designed here, built in stage 5)

- A plugin publishes a **field**: a regular lat/lon grid of points (area,
  columns, rows), a quantity (from a fixed list with units: wind, gust,
  current, pressure, wave height and period, rain, cloud, air and sea
  temperature, CAPE), scalar or vector (u/v), and one grid per time step,
  as a `list<f32>` (the WIT shape; R3.4).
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
- Other plugins with `fields-read` (routing) list fields (quantity, level,
  dataset, area, times), then read them by field id and area; the engine
  answers from the store, so the GRIB plugin does not have
  to be running to answer.
- The same store answers MCP in stage 6 ("wind along this route").
- A field whose plugin has stopped shows its age ("from 14:00 yesterday")
  in its Overlays row.

### 9.4 Chart time and the time bar (designed here, built in stage 5)

- The engine gets one **chart time** (my call): the time time-based layers
  show. Normally "now"; the user can move it.
- While any time-based layer is on, a **time bar** shows along the bottom
  of the chart: Previous and Next step, Now, Play (loops), and a slider with
  day ticks. It shows local time and "+N h from now". The steps come from
  the plugins' fields and layers. Whenever chart time is not now, the bar
  says so in the `caution` role ("Showing Tue 14:00, not now"), so nobody
  mistakes a forecast for the present.
- It never covers a safety strip, the SIMULATOR banner or the alarm screen.
  In Compact it is a slim bar; in Comfortable its buttons are full touch
  size. Sizes come from new `DhruvaSizes` fields with both values.
- Tides could follow the chart time later; stage 4 does not change tides.

### 9.5 Drafts: plugin changes wait for a yes

This is the engine's **drafts queue**. Stage 4 builds it; stage 6's AI uses
the same queue (main design §7.1), so there is one approval path, not two
(my call).

- A draft has: a source (a plugin id, later an AI client), a kind, the
  data, a created time, and a hash of its contents.
- **A draft never changes once made.** A plugin that wants something else
  makes a new draft. Approve applies exactly the version the user saw
  (checked by hash) and checks it again first.
- **The summary is written by the engine from the data** ("New route
  'Passage to X', 4 legs, 38.2 nm"), not by the plugin. Any text the plugin
  adds is shown as a quote under its name, so a plugin cannot write
  "Dhruva says: approve this".
- **Kinds built in stage 4:** new route, new marks, new track (saved, not
  activated). That is what weather routing needs (R1.9).
- **Kinds designed here, built with stage 6** (when the AI needs them):
  activate a saved route; arm the anchor watch at a position and radius.
  Arming through a draft touches the anchor alarm, so it comes with its own
  failure-path tests then. Changing core settings through drafts is left to
  stage 6's design.
- **Never a draft kind:** disarming or silencing an alarm, clearing a MOB,
  turning the anchor watch off, deleting anything (my call).
- The user sees a **drafts strip** below the safety strips: "Weather routing
  proposes a route · Show". Show opens the draft: the route drawn on the
  chart dashed in the `caution` role, its summary, **Approve** and
  **Dismiss**. Nothing happens until Approve.
- Approving runs **the same engine call a person's tap would**, with all its
  checks (for example, arming the anchor will still need the Boat GPS
  device); if a check fails the user sees why.
- Plugins cannot pre-approve anything (the stage 6 config file that may
  pre-approve kinds of AI change does not apply to plugins).
- Drafts live in engine memory, are bounded (§6.6), and are not kept over
  a restart (my call). The plugin is told when its draft is approved or
  dismissed.
- Weather routing's "Save as route" is the main case: OpenCPN's routing
  plugin only ever *adds* routes (R1.9), and here adding is a draft too.

**Exception (2026-12-30, Sunay's yes).** When the person's press was on a
panel button that says it saves a route (hint `saves` = `route`, label
starting "Save"), the route the plugin proposes in that `on-ui` call is saved
at once, with Undo: that press was the yes. The engine decides, on the button
as it is at the press; the plugin cannot claim it. One route per press, never
marks or tracks, never from a job, an event or `jobs.wait`. Undo deletes the
route only while it is unchanged and not followed. Everything else a plugin
proposes still waits for Approve.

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
    date/time, position (one tap on the chart, a mark gives its name), file (through the host picker);
  - act: button (normal, primary, danger). A button that would change a
    route, alarm or setting can only make a draft.
  - Any item can be **off** (greyed out) with a short reason; the engine
    refuses a press on it. A job's Cancel is never off ([plugin panel gaps design](2026-12-28-plugin-panel-gaps-design.md), §3).
- Plugins send **no pixel sizes, no colours, no fonts, no images** and no
  code. Each widget reads `DhruvaSizes` and `DhruvaColors`, so both sizes
  and every colour mode come for free. Tap targets keep the floors in
  CLAUDE.md (40 px, 48 px in Comfortable).
- The engine keeps the current tree of each panel. The app asks for it
  through `EngineApi` and gets a change event when the plugin updates it,
  at most 10 times a second (later changes are folded into the next one).
- Panel text, labels and notices come from the plugin and are **untrusted
  text**: shown as plain text, never as markup or links that run anything.
  In stage 6, plugin text passed to an AI is marked as coming from the
  plugin, so it cannot pose as the user or as Dhruva.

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
- With `routes-read`, it reads saved routes, marks and finished tracks,
  and the active route's points, and gets an event when the active route
  changes.
- Anything that reveals where the boat is now also needs `position`: the
  follow status (read and event) and the track being recorded. With
  `routes-read` alone the plugin gets no follow events, no follow status,
  and no sign of the track being recorded (it is not listed, and reading
  it answers as if it did not exist). The coordinator decided this on
  2026-12-22 (open question D1); the user can override it.
- Writes go only through drafts (§9.5).

### 10.2 Network

CLAUDE.md allows runtime network only where a design allows it. This design
allows it for plugins, under these rules:

- Only through the engine's **network broker**, in the engine process (the
  host has no network of its own, §6.2): HTTPS GET and POST, TLS verified,
  no raw sockets. **HTTPS only, port 443 only**: there is no plain HTTP, not
  even for a host the manifest names (decided in fix round 1 of Task 13);
  a manifest that names an `http://` address, or any scheme, is refused at
  install with "Plugins may only use https:// addresses.", and a redirect
  to `http://` is always refused. (Unlike OpenCPN's downloader, which turns
  TLS peer checks off, R1.7.)
- Only to the hosts listed in the manifest and shown at install.
- **Never to the boat's own network or the device itself:** after DNS
  lookup, addresses that are loopback, link-local, private (RFC 1918),
  unique-local, carrier-grade NAT or multicast are refused, and the
  connection uses the address that was checked, so a DNS change cannot
  slip one in. This keeps plugins off the boat LAN, the router and, in
  stage 6, `dhruvad`'s own HTTP server.
- **Never to the device through its own global addresses either:** an
  answer that is one of the device's own interface addresses, or inside the
  prefix of one (for example the `/64` of its public IPv6), is refused.
  The list is read again for each request. A connect that fails says only
  "could not connect" to the plugin (the detail goes to the engine's log),
  so a plugin cannot use the broker to scan. A known remaining risk: the
  router's own public IPv4 address (a plugin host name that points at it,
  with the router's web page on 443) is not stopped by any rule here.
- Each redirect is checked against the host list and the address rules
  again, at most 5 redirects. No cookies are kept, no proxy is taken from
  the environment, and every request has time-outs: 30 s with no bytes at
  all ends it, and one overall deadline (2 min for a reply kept in memory,
  60 min for a download to a file, so a slow link can finish; the
  30 s rule still ends one that stalls) covers the whole request, redirects included.
- A **"Plugins may use the internet"** switch in Settings → Plugins, on by
  default, turns all plugin network off (my call). Each plugin's network
  permission can also be turned off on its own.
- Bounded (§6.6). Responses are written to the plugin's folder or returned
  in memory. The in-memory limit is not the 4 MiB first planned: a reply
  travels to the host as one message, and every message to or from a host
  is held to `MAX_HOST_MSG_BODY`, so the cap is that size less the reply
  headers and the envelope (about 1.9 MiB, `MEMORY_BODY_MAX`). More than
  that goes to a file, which counts against the plugin's quota.
- No safety path, chart or alarm ever uses the network broker.
- No new Android permission: the engine process already has network
  access.

### 10.3 Files

The engine does all file work; the host asks for it over the socket and
never holds a file handle (user's decision 9). Every file call waits for
the engine's answer within the plugin's call deadline, and cancel and
unload stop the wait.

- **A plugin's own folder** (`storage`): read, write, set size, size,
  list, remove and rename, by name. A name is 1 to 255 bytes: parts
  joined by `/`, at most 8 deep, each part ASCII letters, digits, `.`, `_`
  or `-`, not starting with `.`. Folders are made and removed by
  themselves. A read or a write is at most 1 MiB; bigger files go in parts
  (the SDK has a `Read` + `Seek` + `Write` file over this). The engine
  works below the folder only: it refuses any other name, never follows a
  link (each part opened with `O_NOFOLLOW` from the folder down), and
  refuses anything that is not a plain file or folder. The engine counts
  the quota (bytes plus 4 KiB a file) and refuses a write before it goes
  over; quota 0 means no storage. The folder may also hold at most
  **10,000 files and folders together**. The engine keeps a count of them
  next to the byte count (set when the folder is measured, kept up to date on
  every create, remove and rename) and refuses a write, a rename or a
  download that would make an entry past it: storage says `unavailable("no
  room")`, a download says "too large", as it does for bytes. `list` never
  cuts, as the cap and the list are one number. Every measuring of the
  folder (the 5-second scan, the count when it opens, a download's first
  count) looks at up to 20,000 entries, twice the cap, so a folder that got
  past it another way (a restored copy) is measured whole and is not stopped
  for it; it can make no new entries until it is under the cap again. Only a
  folder past 20,000 counts as over its storage. When the disk is low (under 512 MiB
  free) every write fails, and plugins with storage stop until there is
  768 MiB free again (§14). Downloads to a file (`net`) land in the same
  folder and count the same.
- **Other files:** only those the user picks through the host's file
  picker for that plugin, read-only. The engine opens the file and keeps
  it; the plugin reads it in parts by its pick. At most 4 picked files are
  open per plugin; one is closed when the plugin drops it, is unloaded or
  stopped, or its host dies. On Android the picker is the Storage Access
  Framework.
- File work runs on the engine's bounded file pool, never on the
  supervisor thread or the engine tick, so a slow disk never delays an
  alarm.
- **Why a `storage` interface and not WASI files served by the engine**
  (my call, 2026-12-23): serving `wasi:filesystem` means answering its
  whole surface (descriptors, streams, directory reads, metadata) over the
  socket, and its quota and link rules would live in that adapter. A small
  interface of our own has exact part sizes and quota rules, and the WIT
  is not frozen yet (0.1.0 is pinned at the 1.0 freeze). The cost: a
  plugin's `std::fs` finds no folder (it fails, it does not trap), and a
  library that opens files by path needs the SDK's file type instead.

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
| **A closed program or service at arm's length**, reached over the network by a plugin that is itself open and GPL-compatible | A paid routing or weather service; the open plugin sends a request through the network broker and shows the reply | Low risk: two separate programs talking at arm's length with simple messages. OpenCPN's closed chart plugins use a *local* closed helper program in this way (§11.4); a remote service is further apart still, and is not even distributed to the user (R5.5). |
| **A closed WebAssembly plugin** that uses only the Apache/MIT API, in the second plugin-host process (§6.1), never beside GPL plugins | A closed routing engine shipped as a `.dhruvaplugin` | **Grey area, medium risk** (R5.5). The FSF's interpreter entry points toward "linked". The separate process, no shared memory, a host with no GPL code (§11.6) and a permissive, generic, documented API point the other way, as GIMP argues. No court has ruled. |
| A closed plugin that needs Dhruva internals or GPL code | — | Not possible: the API exposes no internals, and copying GPL code into a plugin makes it GPL. |

On Android in fallback C (§13), the plugin host runs inside the GPL engine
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

### 11.6 No GPL code in the plugin host (chosen by the user, 2026-12-21)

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

What it needs to hold:
- **Closed plugins never share a host with GPL plugins.** The built-in
  weather routing plugin is a derived work of `weather_routing_pi` (GPL,
  main design §8), so it runs in the first host; plugins whose manifest
  licence is not on a GPL-compatible list run in the second (§6.1).
- **On Android, the host process must not run the app's GPL code.** An
  Android app's `Application` class starts in every process of the app,
  the host's included. The builder makes sure that, in the host process,
  only permissive code runs (for example a tiny permissively licensed
  `Application` that does nothing in that process). This is checked in the
  spike.
- Contributions to the API, SDK, host and protocol are accepted under
  "Apache-2.0 OR MIT" only; a line in CONTRIBUTING says so.

Cost: the host and protocol crates join the API and SDK as a second
exception to "every file GPL", and the host may not reuse engine code.
The test kit, the sample plugins, the author guide and the two scripts that
plugin authors copy (`scripts/build-plugins.sh`, `scripts/pack-plugin.sh`)
are in the exception too; CLAUDE.md lists every path.
CLAUDE.md's SPDX rule needs a line naming these crates. The design works
either way; this only changes licences and where code lives.

## 12. What stage 4 builds, and what waits

So stage 4 does not build stage 5 or 6 early (CLAUDE.md), it builds:
- the plugin host (Linux process, Android isolated service, or the C
  fallback), the supervisor, faults and strikes, and the untrusted-message
  rules (§6);
- packages, install, signing, update, turning off, removing (§8);
- the WIT package `dhruva:plugin@0.x` with the stage 4 interfaces (§7.3),
  and the stage 5 and 6 ones reserved as `@unstable`;
- vector layers (§9.2), panels and settings pages (§9.7), notices (§9.6);
- data in and out (main design §8): position and routes (§10.1), the
  network broker (§10.2), user-picked files (§10.3), and jobs with
  progress and cancel (§6.3);
- the drafts queue with the kinds new route, new marks and new track
  (§9.5);
- the Settings → Plugins screen, the Menu rows and the Overlays rows;
- the sample plugins and the bad test plugins (§16).

Designed here and built with stage 5: the field store and its renderers,
chart time and the time bar, chart queries, time-based layers. With stage 6: the activate-route and arm-anchor draft
kinds, MCP access to plugin commands, panels and fields.

## 13. Spikes and measurements before the plan

1. **Android plugin host (blocking).** On a real arm64 phone and the
   emulator, API 29 and the newest: an **isolated-process** service
   (`android:isolatedProcess="true"`) loading the host's own small native
   library; Wasmtime LTS with Cranelift JIT working inside an isolated
   process; a socket and file handles passed in from the engine; compile
   and run a test component; epoch interrupt; memory cap; a trap; a
   deliberate abort in the host; kill and restart; bind flags that keep the
   host unimportant; the app's `Application` class not running GPL code in
   that process (§11.6); 16 KB page builds (R2.1). Three things to check,
   not assume:
   - **Can the isolated host create and write files in a folder the engine
     opened for it?** Reading passed file handles is expected to work;
     writing through a passed folder may be refused by SELinux. If it is,
     plugin storage goes over the socket as a filesystem the engine
     serves.
     **Answer (2026-12-23):** refused, and worse: an isolated process may
     not even receive a handle to the app's files. Storage goes over the
     socket, on every platform (user's decision 9, §10.3).
   - **Can the engine read the isolated host's memory use, fresh?** Since
     Android 10 the system's figures may be minutes old, and another
     user id's `/proc` may be unreadable. If so, the host caps its own
     allocator before loading any plugin, and the system's low-memory
     killer is the last line.
   - **Can the engine tell a system kill from a crash?** Before Android 11
     there is no exit reason. Deaths of unknown cause then count toward
     the "unclear deaths" rule (§6.4), so a plugin that keeps causing
     memory pressure still ends up turned off. Measure: APK growth,
   compile time for a 5–10 MB module, memory of an idle host. **Pass:** all
   of these work and the app's anchor watch keeps running and alarming
   while the host is killed, frozen or flooding. **Fail:** fall back to C on
   Android (decision 1).
2. **Copy cost:** a 4 MB and a 16 MB grid over the socket, both ways.
3. **Pulley versus Cranelift** speed for a routing-like loop, in case
   Cranelift misbehaves on some Android devices. **Dropped (2026-12-22):**
   there is no Pulley fallback; see the decision below.

**Decision, 2026-12-22 (user's): the minimum Android is 10 (API 29), raised
from 26 for the whole app.** Wasmtime's Cranelift compiler, which runs
plugins, cannot run on Android 8–9. Android 9's app seccomp filter blocks
the `membarrier` system call it needs; Android 8 devices have kernels too
old to have it. Measured in Firebase Test Lab: a physical Android 9 phone
killed the host with SIGSYS; an Android 8 image (kernel 3.18) had no
membarrier; every API 29+ image passed, and so did physical phones at API
31, 34, 35 and 36. There is no Pulley fallback. The JIT probe (§6.3) runs
in a throwaway process; if it fails on some phone, plugins are turned off
there with the notice "Plugins need a newer phone system" (a later task).

Wasmtime on Android is Tier 3 (no upstream CI, R2.1, verified), so Android
CI of our own runs the host's tests on an emulator from stage 4 on.

## 14. Failure cases

| Case | What happens |
|---|---|
| Package damaged, hash mismatch, bad zip path | Refused before anything is installed; the file is named |
| API version newer than this Dhruva | Refused: "Needs a newer Dhruva" |
| Signature wrong for its key | Refused (a bad signature is not the same as unsigned) |
| Unsigned, or a new key on update | Warning screen (§8.3) |
| Component fails to compile | Not installed (or, at start, Stopped: "could not load"), named |
| Plugin traps, overruns, or exceeds its memory | Stopped and named; strike (§6.4) |
| Host process dies or hangs | Restarted; running plugins named; a strike only when one plugin was running (§6.4) |
| Android or Linux kills or freezes the host (low memory, background) | Restarted when the app is in front; never a strike |
| Host sends a bad or oversized message | Host killed and restarted; the plugin named in it, if any, gets a strike (§6.7) |
| Host stops reading what the engine sends | The engine's bounded queue fills and coalesces; nothing in the engine waits (§6.7) |
| Three strikes | Plugin turned off; the user is told |
| Host keeps dying at start | All plugins start off; the user is told |
| A core alarm sounds while plugins are busy or broken | No effect: alarms are in the engine process and never wait on plugins |
| Plugin floods notices, drafts, events or layers | Bounded (§6.6); extra are folded, dropped or refused with an error to the plugin |
| Network off, host not listed, or permission off | The call fails with a clear error the plugin can show |
| Plugin's folder full (bytes, or 10,000 files and folders) | Writes fail inside the plugin ("no room"; a download says too large); Settings shows the folder full |
| Plugin names a file outside its folder (`..`, a link, a bad name) | Refused with an error to the plugin; nothing outside is touched |
| Disk full or nearly full | Writes fail with "no room"; plugins with storage stop until there is room (§10.3) |
| Host dies during a file read or write | The engine closes that host's picked files; the quota is counted again from the disk; a half-written part stays as written |
| A field dropped from the store | The owner is told and can publish again |
| Draft approved but the engine check fails | Not done; the user sees why; the plugin is told |
| Plugin layer would hide the chart (opaque area) | Area opacity capped by the engine (§9.2) |
| Plugin tries a reserved id or a built-in plugin's name | Refused at install |
| Protocol version mismatch between engine and host | Host stopped and reported; plugins off until fixed |
| `dhruva-plugin-host` missing from a Linux install | Plugins show "Plugin host not found"; everything else works |
| App killed during a job | The job is lost; the plugin starts fresh next time |

## 15. Review

An independent reviewer (a fresh session on the most capable model) read
this design, CLAUDE.md, the main design, the chart sheet design and the
code on 2026-12-21. What it found and what changed:

| Finding | Change |
|---|---|
| Plugin layers shared the chart's draw-list cache and generation, so a busy plugin could flush the chart; engine work on plugin data had no thread or budget | Own cache and generation, own engine worker pool with time budgets, spatial index, caps on points and update rate (§6.6, §6.7, §9.2) |
| The engine trusted the host and could block on it; plugin reads could take the `core` lock the anchor watch uses | §6.7 "The engine does not trust the host"; plugin tables in their own SQLite file (§6.5); a test (§16) |
| On Android a `:plugins` process would inherit all the app's permissions (storage, location, network); §10.2 contradicted itself on where network runs | Isolated process with no permissions; the engine does all network and file work and the host asks for it over the socket, with no handles (§6.2, §10.2, §10.3) |
| Android lifecycle and memory claims were unsupported | Bind flags, engine-side memory budget, OS kills never a strike, Kotlin shim, background policy (§6.2, §6.4, §6.6) |
| No CPU isolation | Low priority host, at most cores − 1 workers, one kept for quick calls, deadlines from start (§6.3) |
| Strikes punished plugins that were only running beside the culprit | A strike only when exactly one plugin was running (§6.4) |
| Network broker open to the boat LAN, DNS changes and redirects; position privacy | Address rules, redirect checks, HTTPS by default, install-screen line for position plus network (§8.2, §10.2) |
| Plugin layers could hide soundings and hazards | Engine caps area opacity; user opacity per layer (§9.2) |
| Drafts could change after being shown, and their text could pose as Dhruva | Drafts never change; the engine writes the summary; reserved ids and names (§8.2, §9.5) |
| Install said the engine compiles; zip checks thin; compiled-code cache trusted; TOFU reset by reinstall; "starts off" contradicted itself | Host compiles; full zip checks; engine-checked cache; keys kept; one clear switch (§6.3, §6.5, §8.2) |
| Stage 4 built stage 5 and 6 features early | §12 lists what stage 4 builds; fields, time bar, chart time, chart queries and two draft kinds moved to stages 5 and 6. Network, files and jobs stay in stage 4: they are the "data in and out" main design §8 gives stage 4 |
| Stage 5 gaps: "unknown" depth, field metadata, multi-instance memory, download size | Four-way `check-segments` answer, field metadata fixed, memory accounting, download counted against the folder (§6.6, §7.5) |
| §11.6 did not hold: GPL built-in plugins beside closed ones, Android `Application` class in every process; wrong precedent wording | Second host for non-GPL plugins; `Application` class rule and spike check; inbound licence line; wording fixed (§6.1, §11.3, §11.6) |
| Several devices and stage 6 not covered: command side effects, prompt injection, AI managing plugins | Effect classes, plugin text marked untrusted, AI cannot manage plugins, several-device note (§7.3, §9.7, §18) |
| Minor: panel update rate, heartbeat thread, `init` deadline, non-coalescable queue, "not now" on the time bar, field age, schema size, Linux tarball | All taken (§6.2, §6.3, §6.6, §9.3, §9.4, §9.7) |

Not taken: restarting suspects one per host to find a culprit (one or two
host processes cannot do that cheaply; ambiguous deaths give no strike and
five of them turn plugins off instead).

## 16. Tests

- **Engine, failure paths first** (CLAUDE.md asks this near the anchor
  alarm): with a fake plugin host that aborts, hangs, floods or sends bad
  messages, the anchor watch, MOB and route following keep working and
  their events keep coming; the engine restarts the host and names the
  plugin. A test arms the anchor watch, kills the host repeatedly, and
  checks the alarm still fires on drag.
- **Host:** a set of deliberately bad test plugins (infinite loop in a
  quick call, in a job, memory hog, stack overflow, trap, huge layer,
  notice flood) each ends as designed in §14.
- **API:** below 1.0 a plugin built for an older `0.x` interface must be
  rebuilt (the host says so in plain words, no strike; the message is Task
  27). From 1.0 old plugins keep loading, and calls they lack get "not
  available".
- **Untrusted host:** a host that stops reading, floods, sends oversized
  lengths, bad grids, deep trees or another plugin's id never delays an
  anchor or MOB event, and the engine's permission checks hold even when
  the host lies.
- **Packages:** hash, signature, trust-on-first-use (kept after remove),
  key change, permission growth on update, zip path escape, links,
  duplicates, unlisted files, size caps, reserved ids.
- **Drafts:** a plugin cannot change a route, alarm or setting except by an
  approved draft; a draft cannot change after it was shown; the summary
  comes from the engine; approval runs the normal engine checks;
  never-kinds are refused.
- **Layers:** draw lists from plugin layers match between the app painter
  and the headless painter; Night uses only the night table; area opacity
  is capped; a plugin updating its layer every second never empties the
  chart's draw-list cache; caches stay within bounds.
- **Widgets:** every plugin widget, the drafts strip and the notice banner
  in Compact and Comfortable, Linux and Android density, Day and Night;
  tap floors hold; safety strips stay visible.
- **Network broker:** address rules (loopback, private, LAN, DNS change,
  redirects), host list, HTTPS only, the master switch.
- **Stage 5 adds:** `check-segments` never says clear where there is no
  depth data; the time bar; the field store's bounds.
- **Android CI:** the host tests on an emulator.
- **Sample plugins** in the repo, used by the tests and as examples: a
  small layer plugin (range rings around a mark, with settings) and the bad
  plugins above.

## 17. Left to the builder

- Crate layout. Suggested: `dhruva-plugin-api` (WIT + SDK, Apache-2.0 OR
  MIT), `dhruva-plugin-protocol` (engine ↔ host messages), `dhruva-plugin-host`
  (Wasmtime, the host binary and Android entry), plugin manager and drafts
  in `dhruva-engine`.
- Exact WIT, message and store schemas; bridge (`api.rs`) and `EngineApi`
  additions, with `FakeEngineApi` updated for widget tests.
- Worker pool size, epoch tick, and the exact numbers in §6.6.
- How the draw list refers to the plugin colour table.
- The socket transport details, or Binder on Android if the spike shows it
  is better; the Kotlin shim's shape.
- Linux sandboxing of the host (landlock, seccomp), best effort.

## 18. How stage 5 and stage 6 fit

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

**Stage 6, MCP:** plugin commands, with their typed arguments,
descriptions and effect class (§7.3), can be offered as MCP tools: `reads`
and `computes` commands as read and compute tools; `network` and
`proposes` ones only with the user's yes. Plugin panels can be read as
text, marked as plugin text (§9.7). The field store answers "weather along
a route"; chart images include plugin layers because the engine draws
them; and any change an AI makes goes into the same drafts queue as plugin
changes. A plugin never calls the AI. **The AI cannot install, remove, turn
on or off, or change the permissions of any plugin.**

**Several devices aboard** (main design §7): today each device runs its
own engine, so each runs its own plugins. Once clients connect to the Boat
GPS device's engine, plugins run there, drafts go to that engine's queue
(approvable from any connected app, as AI drafts are), and clients see
plugin layers and panels through the network API. How that API carries
them is part of that stage's design.
