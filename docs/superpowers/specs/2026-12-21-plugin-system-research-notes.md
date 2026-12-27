<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Plugin system: research notes

Date: 2026-12-21. Research for `2026-12-21-plugin-system-design.md`, which
cites it as R1 to R5. It extends `2026-12-20-opencpn-plugin-interface-notes.md`
and does not repeat it. Gathered by research helpers that read the sources;
spot checks by the designer are noted below. **Nothing here is legal advice.**

Where a recommendation here differs from the design (for example R3's
"closed plugins not allowed" or "unsigned only in developer mode"), the
user's decisions recorded in the design win.

Spot checks (2026-12-21):
- Google Play Device and Network Abuse wording: confirmed at
  https://support.google.com/googleplay/android-developer/answer/16273414 .
- Wasmtime tiers: `aarch64-linux-android` Tier 3, Pulley Tier 2, component
  model Tier 1, x86_64 Linux Tier 1; **aarch64 Linux is Tier 2, not Tier 1**;
  confirmed at https://docs.wasmtime.dev/stability-tiers.html .
- Wasmtime December 2026 advisories with guest-triggered host aborts or
  panics (GHSA-gcf4-4grr-pjg8, GHSA-2fwf-9c8x-wc25, GHSA-68w3-gjjh-vrrc,
  GHSA-gwgc-gc57-mv5f) and the High Winch advisory (GHSA-pjcp-54pf-p75p):
  confirmed at https://github.com/bytecodealliance/wasmtime/security/advisories .
- Epoch interruption from another thread (`Engine::increment_epoch`):
  confirmed in the Wasmtime `Config` docs.
- gnu.org (GPL FAQ, licence list) could not be reached: **to re-check.**

Parts:

- **R1** OpenCPN plugins in practice. R1.n is section n below (1 to 8); R1.9 is "Design points for Dhruva" at the end.
- **R2** WebAssembly runtimes. R2.n is question n under "Notes by question".
- **R3** Component model, licence, install and signing. R3.1 to R3.8 are A1-A4, B5-B6 and C7-C8.
- **R4** Plugin UI and plugin chart layers. R4.n is section n below.
- **R5** Commercial and closed plugins. R5.n is section n below.

---

# R1. OpenCPN plugins in practice


Date: 2026-12-21. Research note for Dhruva's WebAssembly plugin design. It extends
`docs/superpowers/specs/2026-12-20-opencpn-plugin-interface-notes.md` (the interface
overview). It does not repeat that note.

### Sources and commits

Every `file:line` below names one of these copies. Line numbers differ between copies.

| Tag | What | Commit |
|---|---|---|
| **OCPN** | `github.com/OpenCPN/OpenCPN`, shallow clone (core, `plugins/grib_pi`, `plugins/dashboard_pi`) | `bf400eb` (2026-12-20) |
| **CAT** | `github.com/OpenCPN/plugins` (catalogue) | `ccca696` (2026-12-21) |
| **WD** | `github.com/rgleason/watchdog_pi`. This is the fork the catalogue names as Watchdog's `<source>` (CAT `ocpn-plugins.xml:24791`). `seandepagnier/watchdog_pi` is not archived but was last pushed 2024-04-23. | `e4e02b4` (2026-12-20) |
| **WR-up** | `github.com/rgleason/weather_routing_pi` (the catalogue's `<source>`, CAT `ocpn-plugins.xml:25363`). Two files fetched with `gh api`: `src/weather_routing_pi.cpp` and `src/WeatherRouting.cpp`. | `4f05004` (2026-12-19) |
| **WR-fork** | A working fork of WR (`src/`) (branch `feature/via-mark-rules`) | `b94f14e` |
| **H22** | `opencpn-libs/api-22/ocpn_plugin.h`, as vendored in weather_routing_pi | (vendored) |

grib_pi and dashboard_pi are built into OpenCPN. They are not in the catalogue.

---

### 1. What each plugin uses

#### weather_routing_pi (WR-up unless noted)

Base class `opencpn_plugin_121` (WR-up `weather_routing_pi.cpp:68`, `:148`).

| Kind | Used | Evidence |
|---|---|---|
| Init flags | `WANTS_OVERLAY_CALLBACK`, `WANTS_OPENGL_OVERLAY_CALLBACK`, `WANTS_TOOLBAR_CALLBACK`, `WANTS_CONFIG`, `WANTS_CURSOR_LATLON`, `WANTS_NMEA_EVENTS`, `WANTS_PLUGIN_MESSAGING`, `USES_AUI_MANAGER`, `WANTS_MOUSE_EVENTS` | `weather_routing_pi.cpp:322-326` |
| Overrides | `SetCursorLatLon` `:455`, `SetPluginMessage` `:464`, `SetPositionFixEx` `:723`, `ShowPreferencesDialog` (empty) `:728`, `OnToolbarToolCallback` `:921`, `OnContextMenuItemCallback` `:941`, `RenderOverlay` `:1019`, `RenderGLOverlay` `:1048`, `MouseEventHook` `:1081`, `SetColorScheme` `:1672` | same file |
| Toolbar | `InsertPlugInToolSVG` | `:255` |
| Context menu | `AddCanvasContextMenuItem` | `:282` |
| Config | `GetOCPNConfigObject` (shared `wxFileConfig`) | `:237`; 37 call sites in WR-fork (e.g. `BoatDialog.cpp:209`) |
| Timers | its own `wxTimer`s (cursor 50 ms one-shot) | `:458` |
| Routes in | `GetRoute_Plugin(guid)` reads the user's route as the routing input | `WeatherRouting.cpp:11271-11275` |
| Routes out | Creates a **new** route through `HostApi121::AddRoute` with departure time and leg speeds | `WeatherRouting.cpp:13441-13479` |
| Tracks out | `AddPlugInTrack` ("save as track") | `WeatherRouting.cpp:13642`, `:13705` |
| GPX out | writes a GPX file | `WeatherRouting.cpp:13776-13805` |
| Active route | **Never activates a route.** No `ActivateRoutePI` anywhere in the fetched files; `GetHostApi` is used only for `AddRoute` (`WeatherRouting.cpp:13444`). | grep |
| Plugin messages | to grib: `GRIB_TIMELINE_REQUEST` (`:915`), `GRIB_TIMELINE_RECORD_REQUEST` (WR-fork `RouteMapOverlay.cpp:2398`); to climatology: `CLIMATOLOGY_REQUEST` (`:916`); to OCPN Draw: `OCPN_DRAW_PI` (`:123`, `:718`, `:739`) | |
| Windows | its own wx dialogs and AUI panes (`GetFrameAuiManager`, WR-fork `RoutingTablePanel.cpp:535`) | |
| Drawing | `GetCanvasPixLL`, `GetDoubleCanvasPixLL` (WR-fork `RouteMapOverlay.cpp:52`) | |
| Network | `OCPN_downloadFile` for shoreline data (WR-fork `ShorelineManager.cpp:280`) | |
| Sound / alarms | none | grep finds no `PlugInPlaySound` |

#### grib_pi (OCPN `plugins/grib_pi/src/`)

Class `GribPi : public opencpn_plugin_116` (`grib_pi.h:85`).

| Kind | Used | Evidence |
|---|---|---|
| Init flags | `WANTS_OVERLAY_CALLBACK`, `WANTS_OPENGL_OVERLAY_CALLBACK`, `WANTS_CURSOR_LATLON`, `WANTS_TOOLBAR_CALLBACK`, `INSTALLS_TOOLBAR_TOOL`, `WANTS_CONFIG`, `WANTS_PREFERENCES`, `WANTS_PLUGIN_MESSAGING`, `WANTS_ONPAINT_VIEWPORT`, `WANTS_MOUSE_EVENTS`, `WANTS_NMEA_EVENTS` | `grib_pi.cpp:176-179` |
| Overrides | `MouseEventHook` `:235`, `ShowPreferencesDialog` `:241`, `OnToolbarToolCallback` `:431`, `RenderOverlay`/`RenderGLOverlay` return false `:561`, `:584`; the real work is in `RenderOverlayMultiCanvas` `:621` / `RenderGLOverlayMultiCanvas` `:616`; `SetCursorLatLon` `:626`, `OnContextMenuItemCallback` `:631`, `SetPluginMessage` `:656`, `SetColorScheme` `:830`, `SetPositionFixEx` `:862` (stores boat position only) | `grib_pi.cpp` |
| Toolbar | `InsertPlugInToolSVG` | `:165-167` |
| Context menu | `AddCanvasContextMenuItem` | `:465` |
| Config | `GetOCPNConfigObject`, path `/PlugIns/GRIB` | `:117`, `:767-828` |
| Data files | copies `sources.json`, `models.json` into its private data dir | `:131-151` |
| Network | `OCPN_downloadFileBackground` for GRIB downloads and catalogues; also an email request client | `grib_request_dlg.cpp:641`, `:811`, `:898`; `email.cpp:49` |
| Windows | its own control bar dialog and cursor-data window | `grib_pi.cpp:431-535` |
| Plugin messages sent | `GRIB_VALUES` `:664`, `:718`; `GRIB_VERSION` `:726`; `GRIB_TIMELINE_RECORD` `:748`; `GRIB_TIMELINE` `:859` | |
| Sound / alarms | none | |

#### dashboard_pi (OCPN `plugins/dashboard_pi/src/`)

Class `dashboard_pi : public wxTimer, opencpn_plugin_18` (`dashboard_pi.h:198`). That is the
**API 1.8** base class, yet it calls the API 1.18 free function `GetListener`. It can do
that because it is built in-tree.

| Kind | Used | Evidence |
|---|---|---|
| Init flags | `WANTS_CURSOR_LATLON`, `WANTS_TOOLBAR_CALLBACK`, `INSTALLS_TOOLBAR_TOOL`, `WANTS_PREFERENCES`, `WANTS_CONFIG`, `WANTS_NMEA_SENTENCES`, `WANTS_NMEA_EVENTS`, `USES_AUI_MANAGER`, `WANTS_PLUGIN_MESSAGING` | `dashboard_pi.cpp:703-705` |
| Overrides | `Notify` (1 s timer) `:741`, `SetNMEASentence` `:1006`, `SetPositionFixEx` `:3107`, `SetCursorLatLon` `:3194`, `SetPluginMessage` `:3199`, `ShowPreferencesDialog` `:3219`, `SetColorScheme` `:3290`, `OnToolbarToolCallback` `:3335` | |
| Listeners | 13 NMEA 2000 PGNs through `GetListener(NMEA2000Id(pgn), …)` and `Bind` | `:636-699` |
| Plugin messages in | `WMM_VARIATION_BOAT` (JSON `Decl`), `OCPN_CORE_SIGNALK` (Signal K) | `:3199-3216` |
| Toolbar | `InsertPlugInToolSVG` | `:616` |
| Config | `GetOCPNConfigObject`, path `/PlugIns/Dashboard` | `:588`, `:3464`, `:3787` |
| Windows | AUI panes docked to OpenCPN's frame: `GetFrameAuiManager`, `AddPane`, `DetachPane` | `:582`, `:4005`, `:717` |
| Priorities | reads the core's source priorities with `GetActivePriorityIdentifiers()` | `:810` |
| Sound / alarms | none | |

#### watchdog_pi (WD `src/`)

Class `watchdog_pi : public wxEvtHandler, public opencpn_plugin_118` (`include/watchdog_pi.h:94`).

| Kind | Used | Evidence |
|---|---|---|
| Init flags | `WANTS_OVERLAY_CALLBACK`, `WANTS_OPENGL_OVERLAY_CALLBACK`, `WANTS_TOOLBAR_CALLBACK`, `WANTS_CURSOR_LATLON`, `WANTS_NMEA_SENTENCES`, `WANTS_NMEA_EVENTS`, `WANTS_AIS_SENTENCES`, `WANTS_PLUGIN_MESSAGING`, `WANTS_PREFERENCES`, `WANTS_CONFIG` | `watchdog_pi.cpp:184-193` |
| Overrides | `ShowPreferencesDialog` `:292` (an "about" box: `WatchdogPropertiesDialog.cpp:37-47`), `SetColorScheme` `:305`, `OnToolbarToolCallback` `:323`, `RenderOverlay` `:357`, `RenderGLOverlay` `:364`, `SetCursorLatLon` `:437`, `SetNMEASentence` `:446`, `SetPositionFixEx` `:451`, `SetPluginMessage` `:456` | |
| Toolbar | `InsertPlugInToolSVG` / `InsertPlugInTool` | `:160-167` |
| Timers | one 3 s plugin timer plus one `wxTimer` per alarm | `:171-173`; `Alarm.cpp:3475-3476` |
| Config | its alarms in its own XML file (`WatchdogConfiguration.xml`); the global mode in `wxFileConfig` `/Settings/Watchdog` | `Alarm.cpp:3385-3420`; `ConfigurationDialog.cpp:40-43` |
| Plugin messages | sends `PYPILOT_HOST_REQUEST` (`:182`) and many `OCPN_DRAW_PI` JSON requests (`Alarm.cpp:1551`, `:1664`, …); receives `WATCHDOG_PI` (OD replies), `AIS`, `WMM_VARIATION_BOAT`, `PYPILOT_HOST` (`:456-638`) | |
| NMEA | parses raw 0183 sentences itself for wind, depth, XTE, rudder and more | `Alarm.cpp:316`, `:709`, `:1184`, `:3262` |
| Sound / alarms | `PlugInPlaySound`, modal `wxMessageDialog`, runs a shell command | `Alarm.cpp:3495-3518` (see section 3) |

---

### 2. grib_pi ↔ weather_routing_pi: what really passes

**Transport.** `SendPluginMessage` builds one message and calls `SetPluginMessage` on every
enabled plugin that set `WANTS_PLUGIN_MESSAGING`, in a plain loop, synchronously
(OCPN `model/src/plugin_comm.cpp:92-142`). There is no addressing and no sender identity.
Every plugin, the sender included, sees every message. A reply is delivered *inside* the
requester's own `SendPluginMessage` call. That is why WR can keep replies in globals.

**Message ids** (grib side: OCPN `grib_pi.cpp:656-765`):

| Request → reply | Body |
|---|---|
| `GRIB_VERSION_REQUEST` → `GRIB_VERSION` | JSON `GribVersionMajor/Minor`, filled from **`GetAPIVersionMajor/Minor`** (`:722-726`) |
| `GRIB_TIMELINE_REQUEST` → `GRIB_TIMELINE` | JSON `Day/Month/Year/Hour/Minute/Second`; all `-1` if no time (`:840-860`). Also sent unprompted when the user moves the timeline (`grib_ui_dlg.cpp:1084`, `:1342`, `:1924`). |
| `GRIB_VALUES_REQUEST` → `GRIB_VALUES` | JSON in: lat, lon, time, and the keys wanted (`WIND SPEED`, `CURRENT SPEED`, `GUST`, `SWELL`). The same object comes back with values filled in or keys erased (`:657-719`). Plain numbers: copyable. |
| `GRIB_TIMELINE_RECORD_REQUEST` → `GRIB_TIMELINE_RECORD` | **A raw pointer in a string.** See below. |
| `GRIB_APPLY_JSON_CONFIG` (no reply) | JSON that opens a file and rewrites grib's overlay settings, then saves them (`:754-764`) |

**The pointer.** On `GRIB_TIMELINE_RECORD_REQUEST`, grib_pi:

1. parses the request JSON and keeps that object `v` (`:731`);
2. calls `GetTimeLineRecordSet(time)` (`:739`), which allocates a **new** interpolated
   `GribTimelineRecordSet` (`grib_ui_dlg.cpp:1428-1435`);
3. prints its address with `snprintf(ptr, sizeof ptr, "%p", set)` (`:742`);
4. adds `GribVersionMajor/Minor` (here the **plugin** version, `PLUGIN_VERSION_*`, unlike
   `GRIB_VERSION` above) and `TimelineSetPtr` to `v`, and sends `v` back (`:744-749`);
5. deletes the *previous* set and keeps this one (`:750-751`).

Because grib echoes the request object, any extra field the requester adds comes back. WR
uses that to match replies with a `WeatherRoutingRequestToken` (WR-fork
`RouteMapOverlay.cpp:2394-2398`; WR-up `weather_routing_pi.cpp:597-600`).

WR reads it with `sscanf(ptr, "%p", &gptr)` into a `GribRecordSet*` (WR-up
`weather_routing_pi.cpp:589-594`) and then dereferences grib's C++ objects directly
(`frame->m_GribRecordPtrArray[Idx_WIND_VX]`, WR-up `WeatherRouting.cpp:2049-2050`). WR's
own comment calls it "the pointer is borrowed" (`WeatherRouting.cpp:2052-2053`). It lives
only until the next `GRIB_TIMELINE_RECORD_REQUEST` from **any** plugin, which deletes it
(step 5). To read it, WR compiles its own copy of grib's record classes (WR-up `src/GribRecord.cpp`)
and relies on identical class layout and the same compiler and C++ ABI.

**Version check.** WR checks the grib version once and only warns, with a modal dialog
(WR-up `weather_routing_pi.cpp:565-587`).

**Other pointer and ABI channels in the same ecosystem:**

- `WR_READ_ONLY_GRIB_REPLY`: WR-up checks `SetSize == sizeof(GribRecordSet)`,
  `GridSize == sizeof(GribRecord)`, `Fields == Idx_COUNT`, then `sscanf`s `Lease` and
  `Records` pointers and calls `retain`/`release` function pointers from the lease
  (WR-up `weather_routing_pi.cpp:498-556`). The `sizeof` checks show that the layout coupling
  is real. **No provider for this message exists in OpenCPN's in-tree grib_pi** (grep finds
  no `WR_READ_ONLY` in OCPN `plugins/grib_pi`). These notes do not say who sends it.
- Climatology passes **function pointers** as `%p` strings: `ClimatologyDataPtr`,
  `ClimatologyWindAtlasDataPtr`, `ClimatologyCycloneTrackCrossingsPtr`, read with `strtoull`
  and `reinterpret_cast` (WR-fork `ClimatologyCompatibility.cpp:20-66`).
- OCPN Draw passes a function address `OD_FindClosestBoundaryLineCrossing` the same way
  (WR-up `weather_routing_pi.cpp:686`; WR-fork `weather_routing_pi.cpp:589-592`).

**For Dhruva.** In WebAssembly each plugin has its own memory, so none of the pointer
channels can exist. The cheap parts (`GRIB_VALUES`, a point query; `GRIB_TIMELINE`, a time)
map straight to typed messages. The heavy part (a whole interpolated wind and current field
for routing) must become either a copyable typed grid (bounded by bytes) or a
host-owned "weather field" service that plugins query by value. Both need an explicit version,
a request id, and the sender named by the host.

---

### 3. How watchdog_pi raises alarms

- **Raising.** `Alarm::Run()` does up to three things, each a per-alarm user option
  (WD `Alarm.cpp:3495-3518`):
  - `PlugInPlaySound(m_sSound)`, default sound `sounds/2bells.wav` from OpenCPN's shared data (`:3471`, `:3498`);
  - `wxProcess::Open(m_sCommand)`, any shell command the user typed (`:3500-3508`);
  - a **modal** `wxMessageDialog` "<Type> ALARM!" on the chart window (`:3510-3516`).
- **Timing.** Each alarm has its own `wxTimer` (`:3475-3476`). `OnTimer` runs `Test()`, then
  applies a delay, a repeat interval and auto-reset (`:3550-3594`). Auto-reset defaults to
  true (`:3470`).
- **Silencing by mode.** A global "Enabled" setting has values never, always, once shown and
  visible (`include/watchdog_pi.h:88-91`). In modes 2 and 3 **all alarms are skipped**
  unless the watchdog window has been shown or is visible (`Alarm.cpp:3555-3561`).
- **Lost data.** The anchor alarm returns `m_bNoData` when speed is unknown (`Alarm.cpp:79-82`).
  That defaults to **true**, so lost data raises the alarm (`:3470`). It is a user option
  saved in the config (`:3527`), so it can be turned off.
- **Deadman** alarm: fires when the mouse has not moved for N minutes (`Alarm.cpp:954-965`,
  with the cursor time from `watchdog_pi.cpp:437-444`).
- **Two anchor alarms, no coordination.** OpenCPN core has its own anchor watch
  (`AnchorWatch1GUID`, `AnchorAlarmSoundFile`: OCPN `gui/src/navutil.cpp:439-440`, `:573-574`,
  `:768`). Watchdog's anchor alarm is separate, with its own position, radius and
  sound. Nothing in the API connects them.
- **Hard block.** OpenCPN keeps a hard-coded blacklist that includes `{"Watchdog", 1, 0, true}`
  (OCPN `model/src/plugin_blacklist.cpp:78-81`). That is evidence that a broken alarm plugin
  was a real problem.

**Answer.** Yes, OpenCPN plugins raise their own alarms, using the host's sound call plus their
own wx dialogs. There is no host alarm service, no priority, no acknowledgement path, and
no rule that a plugin alarm cannot shadow or confuse a core alarm. For Dhruva: plugin
alarms should go through an engine alarm service that marks them as plugin alarms, cannot
change or silence core alarms, and cannot run commands.

---

### 4. How dashboard_pi gets data and draws

- **Data, four paths at once:**
  1. raw NMEA 0183 strings via `SetNMEASentence`, parsed by its own bundled parser (`dashboard_pi.cpp:1006-1030`);
  2. `SetPositionFixEx` for lat, lon, COG, SOG (`:3107-3125`);
  3. NMEA 2000 PGN listeners via `GetListener`, payload read with `GetN2000Payload` (`:636-699`, `:2042-2044`);
  4. Signal K as the plugin message `OCPN_CORE_SIGNALK` (`:3212-3213`, parser `:2579`).
- **Source choice.** It keeps its own per-value priority (`m_pri_*`) to choose between sources,
  plus "watchdog" counters that blank a value after a timeout (`:760-790`). It also reads the
  core's priority list (`:810`). So the source-choice logic is duplicated in the plugin.
- **Drawing.** Each instrument is a `wxControl` that paints itself in `OnPaint` (`instrument.h:200`,
  `instrument.cpp:146`, `:296`). The instruments sit in `DashboardWindow`s added as **AUI panes
  docked to OpenCPN's main frame** (`:3977-4005`). A 1 s timer refreshes them (`:701`, `:741-747`).
  It does not draw on the chart.

---

### 5. Drawing on the chart

- **Calls.** `RenderOverlay(wxDC&, PlugIn_ViewPort*)` for non-GL and `RenderGLOverlay(wxGLContext*, …)`
  for GL (H22 `:1794`, `:1871`); multi-canvas versions add `canvasIndex` (since API 1.16) and
  `priority` (since API 1.18) (H22 `:2186-2196`, `:2256-2263`). Priorities: `OVERLAY_LEGACY 0`,
  `OVERLAY_OVER_SHIPS 64`, `OVERLAY_OVER_EMBOSS 96`, `OVERLAY_OVER_UI 128`, `OVERLAY_CHARTS 256`
  (H22 `:190-226`; doc at `:2156-2161`).
- **Viewport.** `PlugIn_ViewPort` has `clat`, `clon`, `view_scale_ppm`, `skew`, `rotation`,
  `chart_scale`, `pix_width`, `pix_height`, `rv_rect`, `b_quilt`, `m_projection_type`, and
  `lat_min/max`, `lon_min/max` (H22 `:254-274`).
- **Conversion.** `GetCanvasPixLL(vp, &pt, lat, lon)` and `GetCanvasLLPix(vp, pt, &lat, &lon)`
  (H22 `:2639`, `:2652`), plus a double-precision version (H22 `:4525`).
- **Shared drawing.** watchdog writes one `Render(piDC&, vp)` used by both paths: a `piDC`
  wraps either the `wxDC` or GL (WD `watchdog_pi.cpp:357-383`). The anchor circle is
  `GetCanvasPixLL` twice and `DrawCircle` (`Alarm.cpp:107-124`).
- **grib_pi drawing** (OCPN `grib_overlay_factory.cpp`), in two passes, colour maps first and
  then lines and symbols (`:538-600`):
  - **colour overlays as images.** In GL, an RGBA texture from the grid with `glTexImage2D`
    (`CreateGribGLTexture` `:685`, `:880-885`; drawn by `DrawGLTexture` `:2814`). In DC mode, a
    `wxImage` → masked `wxBitmap` blitted at a pixel origin (`CreateGribImage` `:899`,
    `:1826-1840`). DC mode cannot rotate it: "overlays suppressed if not north-up in DC mode"
    (`:1822-1824`).
  - **wind barbs and arrows**, drawn per grid point after `GetCanvasPixLL` (`RenderGribBarbedArrows`
    `:1258`, `DrawWindArrowWithBarbs` `:2570`; `RenderGribDirectionArrows` `:1542`);
  - **isobars and isolines.** `IsoLine` objects computed once per record set and cached in
    the set's `m_IsobarArray`, then drawn with labels (`:1409-1495`; cache field
    `grib_ui_dlg.h:174`);
  - **numbers.** Cached label images per value (`GetLabel` `:1208`, `RenderGribNumbers` `:1858`);
  - **particles.** Animated wind particles: a `ParticleMap` and a timer that forces a canvas
    refresh (`RenderGribParticles` `:2069`, `OnParticleTimer` `:2433-2441`).

**For Dhruva.** These come down to a short list of primitives a host could draw for a wasm
plugin: polyline with style, filled polygon, circle, text label, symbol at a point (barb, arrow),
and a **georeferenced raster** (a colour grid with lat/lon bounds that the host reprojects).
Particles are the one animated case. They could be a host-side renderer fed a vector field,
rather than per-frame plugin drawing.

---

### 6. Preferences and settings

- `ShowPreferencesDialog(wxWindow* parent)` is a callback. The plugin builds and shows any wx
  dialog it likes (grib `grib_pi.cpp:241`, dashboard `dashboard_pi.cpp:3219-3285`). WR leaves
  it empty (WR-up `:728`). Watchdog shows only an "about" box (WD `watchdog_pi.cpp:292-303`).
- Plugins can also add a page to OpenCPN's Options with `AddOptionsPage(parent, title)`, which
  returns a `wxScrolledWindow*` to fill (H22 `:3026-3065`).
- **Config** is the host's single `wxFileConfig` (`GetOCPNConfigObject`, H22 `:2600`). Each
  plugin picks its own path by convention: `/PlugIns/GRIB`, `/PlugIns/Dashboard`, but watchdog uses
  `/Settings/Watchdog`. Nothing stops a plugin reading or writing another plugin's or the
  core's keys. Plugins also keep their own files in the private data dir (watchdog XML, grib
  JSON catalogues).
- **Nothing is declarative.** No settings schema exists in the API or the catalogue. The only
  host-level setting per plugin is `/PlugIns/<file>/bEnabled` (OCPN `plugin_loader.cpp:621-622`).

**For Dhruva.** A declared settings schema (typed fields, units, ranges), rendered by Flutter
in both UI sizes and stored per plugin by the engine, replaces all of this.

---

### 7. Lifecycle, crashes, versions, catalogue

#### Enable and disable at runtime

- Toggling a plugin in the manager runs `UpdatePlugIns()`. Enable: load the library if needed,
  `Init()`, `SetDefaults()`, `LateInit`. Disable: `DeInit()`, `destroy_pi`, **unload the shared
  library** (OCPN `model/src/plugin_loader.cpp:812-874`, `DeactivatePlugIn` `:876-888`).
  No restart is needed.

#### Crashes

- In-process: a crash takes down OpenCPN (see the earlier note).
- **Load stamps.** Before loading a non-system plugin, the loader writes a stamp file. If a
  stamp is still there at the next start, it refuses to load that plugin ("failed at last
  attempt") (`plugin_loader.cpp:510-518`). The stamp is cleared after load and `Init()`
  (`:723`). So this catches crashes during load or `Init`, not later ones.
- **Safe mode.** At start, OpenCPN writes `startcheck.dat` and removes it once startup is
  OK (OCPN `model/src/safe_mode.cpp:47-62`). If the file is still there, a dialog offers
  "Safe restart" (no plugins, no OpenGL) or "Normal start" (`gui/src/safe_mode_gui.cpp:145-156`,
  `model/src/safe_mode.cpp:53-56`). The dialog **times out after 15 s to Normal start**
  (`safe_mode_gui.cpp:115`), so an unattended crash loop never enters safe mode. Safe mode skips
  and disables only **non-system** plugins (`plugin_loader.cpp:591-595`, `:641-645`), so grib
  and dashboard still load.
- **Blacklist.** Hard-coded name and version blocks compiled into OpenCPN
  (`model/src/plugin_blacklist.cpp:78-88`).

#### Versions

- The plugin reports its API version and its own version (`GetPlugInVersionMajor/Minor/Patch/Post`,
  e.g. WD `watchdog_pi.cpp:224-252`).
- The catalogue `<api-version>` is "the lowest required OpenCPN plugin API version"
  (https://opencpn-manuals.github.io/main/plugin-installer/Catalog.html). The installer
  accepts **1.16 to 1.22** only (OCPN `model/src/plugin_handler.cpp:370-380`). Master is
  still API 1.22 (OCPN `include/ocpn_plugin.h:72-73`).
- Compatibility also checks the ABI string (target, OS version, arch). `msvc*` and `android-*`
  must match exactly. Debian builds may run on Ubuntu hosts (`plugin_handler.cpp:382-415`).

#### Catalogue

- **Where.** `https://raw.githubusercontent.com/OpenCPN/plugins/@branch@/ocpn-plugins.xml` with
  channel `master` by default (OCPN `model/src/catalog_handler.cpp:52-55`,
  `model/include/model/catalog_handler.h:147`). A custom URL is allowed (`catalog_handler.cpp:117-121`).
- **How it is updated.** Authors send a PR that adds one XML file per build to `metadata/`, to
  branch master, Beta or Alpha (CAT `README.md`). CI checks the PR (`.github/workflows/CI_Pull.yml`).
  On merge, CI regenerates `ocpn-plugins.xml` with `tools/ocpn-metadata generate` and commits
  it (`ci/ga_merge.sh:20-36`). A nightly job checks every URL and checksum
  (`.github/workflows/cronjob.yml`, `tools/check-metadata-urls:143-176`). Many plugins upload
  builds and metadata to Cloudsmith, and a script pulls them into a PR (CAT `README.md`,
  "frontend2 workflow").
- **Size.** 1,326 `<plugin>` entries (one per plugin, version and platform) in the current
  catalogue. Targets in use: `debian-x86_64` 213, `flatpak-x86_64` 200, `flatpak-aarch64` 196,
  `debian-arm64` 189, `debian-armhf` 124, `darwin-wx32` 80, `msvc-wx32` 73, `android-arm64` 53,
  `android-armhf` 42, and others (counted from CAT `ocpn-plugins.xml`).
- **Fields** (CAT `ocpn-plugin.xsd:4-30`): `name`, `version`, `release`, `summary`,
  `api-version`, `open-source`, `author`, `source`, `info-url`?, `description`, `target`,
  `target-version`, `target-arch`, `tarball-url`, **`tarball-checksum`? (optional)**.
  The manual says `source` and `author` are "reserved for future use"
  (https://opencpn-manuals.github.io/main/plugin-installer/Catalog.html).
- **Tarball.** It is the output of `make install`, with a mandatory top-level `metadata.xml`
  and the library under `lib/opencpn/` (Linux and Flatpak), `plugins/` (Windows) or
  `OpenCPN.app/Contents/PlugIns/` (macOS). Data goes under `share/opencpn/plugins/<name>/`.
  Name pattern `<name>-<version>[-release]_<os>-<osversion>[-arch].tar.gz`
  (https://opencpn-manuals.github.io/main/plugin-installer/Tarballs.html). The installer maps
  top-level `bin`, `lib`, `lib64` and `share` to user dirs (OCPN `plugin_handler.cpp:443-453`, `:613-680`)
  and rejects a missing `metadata.xml` (`:844`).

#### Integrity and signing: what the code does (as read at OCPN `bf400eb`)

- **Checksum.** 673 of 1,326 catalogue entries carry a `tarball-checksum` (SHA-256 hex).
  The download manager has a SHA-256 check (`gui/src/download_mgr.cpp:68-99`, called at `:153`),
  but:
  - it **passes when the checksum is empty** (`:71-74`);
  - the catalogue parser reads the tag **`target-checksum`** (`model/src/catalog_parser.cpp:100`),
    while the schema, the catalogue, the metadata files and the parser's own writer all use
    `tarball-checksum` (`catalog_parser.cpp:64`; `grep -c target-checksum` is 0 in
    `ocpn-plugins.xml` and in all of `metadata/*.xml`). The installer gets its metadata from
    this parsed catalogue (`ParseCatalog` → `ParsePlugin`, `catalog_parser.cpp:117-148`;
    `GuiDownloader` built from it, `gui/src/pluginmanager.cpp:549`, `:727`).

  So, as far as this code shows, the checksum is never filled in and the check is always
  skipped. A cached tarball skips the check anyway (`download_mgr.cpp:126-160`).
- **TLS.** The downloader turns peer verification off: `CURLOPT_SSL_VERIFYPEER 0L`
  (OCPN `model/src/downloader.cpp:78`, `:124`).
- **Signing.** None. Nothing in the catalogue schema, installer or loader signs or verifies
  signatures. The dev manual's guidelines, catalogue and tarball pages do not mention signing
  or checksums (pages cited above and in section 8).

**For Dhruva.** Treat these as known gaps to do better on: a mandatory SHA-256 in the catalogue,
checked before install; TLS verification on; a signed catalogue (or signed packages). A WebAssembly
build is one file for every platform, so the 11-builds-per-version matrix goes away.

---

### 8. Licence

- OpenCPN's own files are GPLv2+ (OCPN `LICENSING:1-3`), and so is the plugin header
  (H22 and OCPN `include/ocpn_plugin.h:5-7`, "version 2 of the License, or (at your option)
  any later version").
- The developer manual's plugin guidelines say: "Plugins must be distributed under the license
  terms of GPL V2 or later." The author must publish the source separately, because OpenCPN.org
  does not host plugin source
  (https://opencpn-manuals.github.io/main/ocpn-dev-manual/0.1/pm-plugin-guidelines.html).
- In practice the catalogue has `<open-source> yes` for 1,297 entries and **empty** for 28,
  all of them `o-charts` (16) and `S63` (12), the encrypted-chart plugins (CAT `ocpn-plugins.xml`,
  e.g. `:17300-17305`). So the master catalogue carries closed or partly closed plugins.
- **Open question (not a legal conclusion).** Whether a sandboxed WebAssembly plugin that talks
  to Dhruva only through a narrow message interface is a derivative work of GPL-3.0-or-later
  Dhruva is a legal question. These notes do not answer it. Dhruva should decide its own policy
  (e.g. require a GPL-compatible licence for the official catalogue) and say it plainly.

---

### Design points for Dhruva

1. **No pointers between plugins.** OpenCPN's GRIB-to-routing link is a raw `%p` address plus
   duplicated C++ classes. Climatology and OCPN Draw pass function pointers. A wasm design needs a typed,
   versioned, copyable weather-field message or a host weather service.
2. **Messages need routing and identity.** OpenCPN broadcasts every message to every plugin,
   synchronously, with no sender id. Any plugin can answer as "grib" or send `GRIB_APPLY_JSON_CONFIG`
   to change grib's settings. Dhruva's host should stamp the sender and deliver only to subscribers.
3. **Plugin alarms go through the engine.** Watchdog plays sounds, opens modal dialogs, runs shell
   commands, and can be silenced by a global mode. It also duplicates the core anchor watch with
   no link. A plugin alarm in Dhruva should be raised through an engine service, be labelled as
   a plugin alarm, never replace or mute a core alarm, and fail safe.
4. **Route activation needs a yes.** `HostApi121::ActivateRoutePI` (since API 1.21) deactivates the
   current route and activates another with no confirmation (OCPN `gui/src/api_121.cpp:388-405`;
   declared H22 `:7312`). None of the four plugins studied calls it. WR only **adds** routes and
   tracks. Dhruva's "draft route, person approves" rule fits what WR actually needs.
5. **One source of truth for instruments.** Dashboard parses 0183, N2K, Signal K and fixes itself
   and keeps its own priorities. In Dhruva the engine should pick the source and plugins should get
   clean, typed values.
6. **Drawing primitives.** Lines, polygons, circles, labels, symbols, a georeferenced raster, and
   maybe a host particle layer cover grib, WR and watchdog.
7. **Settings by schema**, rendered by the app. No plugin-built dialogs.
8. **Crash handling.** OpenCPN has load stamps plus a safe-mode prompt that defaults to a normal
   start after 15 s. A wasm host can trap a plugin fault, disable that plugin, and keep running.
9. **Catalogue integrity.** Make the checksum mandatory and checked, verify TLS, and sign. OpenCPN's
   check is effectively off today.

---

# R2. WebAssembly runtimes



Research date: 2026-12-21. Target: a Rust engine in a Flutter app, on Linux
(x86_64, aarch64) and Android (API 26+, mainly arm64-v8a). Plugins (GRIB
display, isochrone routing) run in a sandbox in the engine process. A bad
plugin must not crash or freeze the app.

Every claim has a link. "Unverified" means I could not find a source.

### Short answer

Use **Wasmtime**, on an **LTS release** (48.x now; 60 next), with
**Cranelift** on Linux and Android arm64, and **Pulley** (Wasmtime's own
interpreter) where Cranelift is not available (armv7) or as a fallback.
Same `.wasm`, same Rust API, same WIT interfaces in all cases. Stop runaway
plugins with **epoch interruption** from a timer thread; cap memory with
`StoreLimits`. Run each plugin call on its own worker thread, **sync, not
async**, on Android.

The fallback is **wasmi** (pure-Rust interpreter). It is small, audited and
easy to embed, but it has no component model / WIT and no cross-thread
interrupt, and it is about an order of magnitude slower than a JIT on
compute-heavy code.

### Comparison table

| | Wasmtime (Cranelift / Winch / Pulley) | wasmi | Wasmer | WAMR | wasm3 | WasmEdge |
|---|---|---|---|---|---|---|
| Latest (crates.io) | 52.0.0, 2026-12-21; LTS 48.0.12, 36.0.25 [1] | 2.0.6, 2026-12-11 [1] | 7.6.0, 2026-12-04 [1] | C lib 2.4.6, 2026-11-17 [2]; Rust SDK git only, not on crates.io [3][1] | C lib v0.9.1-beta.1, 2026-09 [4]; Rust crate `wasm3` 0.3.1, **2021** [1] | C++ lib 0.19.0, 2026-12-18 [5]; `wasmedge-sdk` 0.17.1 [1] |
| Licence | Apache-2.0 WITH LLVM-exception [1] | MIT OR Apache-2.0 [1] | MIT [1] | Apache-2.0 WITH LLVM-exception [6] | MIT [7] | Apache-2.0 [1] |
| Linux x86_64 | Tier 1 [8] | yes (pure Rust) [9] | yes [10] | yes [6] | yes [7] | yes |
| Linux aarch64 | Tier 2 (missing continuous fuzzing) [8] | yes [9] | yes [10] | yes [6] | yes | yes |
| Android aarch64 | **Tier 3**, no maintainer [8][11] | yes, pure Rust (no OS-specific code needed; `no_std` capable) [9] | Cranelift/LLVM/Singlepass/V8 listed for Android [10] | listed [6] | builds (Android APK in release assets) [4] | prebuilt Android binaries [12] |
| Android armv7 / x86_64 | armv7: Tier 3; Android x86_64: Tier 3 [8] | yes (pure Rust) | unverified | ARMv7 listed [6] | yes | unverified |
| Execution | JIT/AOT (Cranelift: optimising; Winch: baseline), interpreter (Pulley) [13][14] | interpreter (register IR, lazy translation) [15][16] | JIT (Cranelift, LLVM, Singlepass), V8, others [10][17] | interpreter, AOT, Fast JIT, LLVM JIT [6] | interpreter [7] | interpreter, LLVM AOT |
| Speed vs native | Cranelift: JIT, near native (unverified figure); Pulley ~10x slower than native/Cranelift [14] | ~9x slower than Wasmtime on one workload (2024, v0.38) [18]; v2.0 is ~2.2x faster than v1 [16] | LLVM within ~5% of native on CoreMark [19] | "near native" with AOT/JIT, no number [6] | 5–20x slower than Wasmtime (maintainer of wasmi) [18] | unverified |
| Runaway stop | fuel; epoch (cross-thread, ~10% cost) [20] | fuel only; resumable calls after out-of-fuel [21][22] | metering middleware (Singlepass/Cranelift/LLVM) [10] | unverified | gas metering (v0.9.1) [4] | unverified |
| Memory cap | `ResourceLimiter` / `StoreLimits` [23] | `ResourceLimiter` / `StoreLimits` [21] | unverified | unverified | `d_m3MaxLinearMemoryPages` (compile-time) [4] | unverified |
| Component model / WIT | **yes, Tier 1** [8] | **no**; no plans until it settles [24] | **no**, "doesn't plan to support" [25] | no; only "on the roadmap" (second-hand) [26] | partial "module linking" only [4] | unverified |
| WASI | 0.2 and 0.3 (0.3 default from Wasmtime 46) [27] | preview 1 only [9][24] | WASI p1 + WASIX; no p2 [25] | libc-wasi (p1) [6] | p1 subset [4] | p1 (p2 unverified) |
| SIMD | Tier 1 [8] | yes (`simd`, `relaxed-simd`) [9] | Cranelift/LLVM yes, Singlepass no [10] | 128-bit SIMD [6] | unverified | unverified |
| Guest threads | Tier 2; not on Pulley [8] | no (planned) [9] | yes [10] | yes (wasi-threads) [6] | no | unverified |
| Size added | runtime only, no compiler: 2.1 MB → 1.2 MB with LTO (2024-12) [28]; with Cranelift + component model: **unverified** | ~200–300 kB saved by turning off `validate` [16]; whole size unverified | unverified | interpreter core ~57–59 KB text on Cortex-M4F [6] | unverified | large C++ lib (unverified) |
| Security record | OSS-Fuzz, private disclosure, fixes backported to all supported releases [29][30] | two external audits (2023, 2024) [9] | unverified | Bytecode Alliance project | OSS-Fuzz findings fixed in v0.9.0 [4] | unverified |

### Notes by question

#### 1. Platforms, Android and Google Play

**Wasmtime on Android.** `aarch64-linux-android` and `x86_64-linux-android`
are Tier 3: not tested in CI, no maintainer [8][11]. A maintainer wrote in
2025: "I'm not aware of any users using Wasmtime on Android" and "we don't
test Android" [31]. People do run it there: one user ran it in interpreter
mode on 32- and 64-bit Android, another through JNI on arm64 [31].

Known Android bug, now fixed: async fibers crashed with SIGILL at `autiasp`
(ARM pointer authentication) because Android's "A" key differs between
threads [32]. PR #13118 "Remove pointer authentication from fibers" merged
2026-04-16 [33]; by the GitHub compare API it is in v45.0.0 and later, not
in v44.0.0 (so it is in LTS 48). An older report of the same crash,
##11295, is still open [11]; whether #13118 also closes it is unverified.

Android 15+ devices may use 16 KB pages. Play requires apps targeting API
35+ to support them; the fix for native code is linking with
`-z max-page-size=16384` [34]. For Wasmtime, maintainers say to pass this
via `RUSTFLAGS` in your own build [35]. Our own `.so` must be built that
way anyway.

**Is JIT allowed in an Android app?** Yes at the OS level. Current AOSP
SELinux policy (`private/app.te`, main branch) has:
`allow appdomain self:process execmem;` with the comment "WebView and other
application-specific JIT compilers" [36]. Android 10's W^X change stops
apps targeting API 29+ from `execve()` of files in the app home directory
and from mapping writable files `PROT_EXEC` [37]. It is about executing
files, not anonymous JIT memory. Check (not verified): when caching
compiled code, load it with `Module::deserialize` from bytes rather than
mmapping a file in app data, because `app_data_file execute` is only
`auditallow`'d in the current policy [38] and may be tightened.

**Google Play policy (Device and Network Abuse)** [39], exact words:

- "an app may not download executable code (such as dex, JAR, .so files)
  from a source other than Google Play."
- "This restriction does not apply to code that runs in a virtual machine
  or an interpreter where either provides indirect access to Android APIs
  (such as JavaScript in a webview or browser)."
- "Apps or third-party code, like SDKs, with interpreted languages
  (JavaScript, Python, Lua, etc.) loaded at run time (for example, not
  packaged with the app) must not allow potential violations of Google
  Play policies."

My reading (interpretation, not Google's words): a Wasm plugin is code
that runs in a virtual machine with only indirect access to Android APIs
(through our host functions), so downloaded `.wasm` plugins are allowed.
The policy does not distinguish JIT from interpreter. A JIT that compiles
`.wasm` on the device is like V8 in a WebView. But **downloading
precompiled `.cwasm`** (Wasmtime native machine code) is close to
downloading a `.so`, which is banned. Rule for Dhruva: plugins are shipped
and installed as `.wasm` only; compile on the device. The policy binds Play
builds only (F-Droid / sideload builds are not bound by it). Plugins must
also not do anything that breaks Play policy (third sentence) — the host
API decides this.

**wasmi** is pure Rust and `no_std` capable [9], so it runs anywhere Rust
does, with no JIT and no executable memory. **Wasmer** lists Android for
Cranelift, LLVM, Singlepass and V8 [10]. **WAMR** lists Android and ARMv7
/ AArch64 [6]. **WasmEdge** ships prebuilt Android binaries [12].

#### 2. Execution and speed

- **Cranelift** (Wasmtime): optimising compiler; produces faster code than
  Winch but compiles slower [13]. No current "x% of native" figure found
  (unverified).
- **Winch** (Wasmtime): baseline compiler, "a single, quick pass", no
  optimisations, slower code [13]. aarch64 support since Wasmtime 35 [40].
  A **High** severity advisory (Dec 2026) let Winch-compiled `table.*`
  instructions corrupt the native stack pointer [30]. Don't use Winch for
  untrusted plugins.
- **Pulley** (Wasmtime's interpreter): "~10x order-of-magnitude slowdown
  relative to native code or Cranelift"; "not optimized for fast module
  loading"; same Wasm feature set as Cranelift; can be precompiled with
  `--target pulley64` [14]. Maintainers say it is "by no means outstripping
  other wasm interpreters" and needs two dispatches per load/store [41].
- **wasmi 2.0** (2026-09-01): new IR with accumulator registers, "geomean
  roughly 2.2x faster than Wasmi v1.0", "on par and sometimes even exceeds"
  wasm3 [16]. A third-party run (2026-04, wasmi 2.0.0-beta.2): fib(30)
  38.4 ms vs wasm3 39.7 ms vs WAMR interpreter 49.6 ms; esbuild 918 ms vs
  wasm3 2215 ms [42]. Against Wasmtime: wasmi v0.38 took 243 s vs Wasmtime
  26 s on one workload in 2024 (~9x) [18]. No wasmi 2.0 vs Wasmtime number
  found.
- **Wasmer 6** LLVM backend: CoreMark 95% of native [19].
- **wasm3**: "Usually Wasm3 is 5-20x slower than Wasmtime" (wasmi
  maintainer, 2023) [18].

For a routing run that takes a minute with a JIT, an interpreter means
roughly 10 minutes. That matters.

**Start-up.** Wasmtime instantiation of SpiderMonkey.wasm went from ~2 ms
to ~5 µs with pooling and copy-on-write memory (2022) [43]. `InstancePre`
does import checks ahead of time [44].

**Compile time for a 5–10 MB module.** No direct figure found
(unverified). Wasmtime compiles in parallel across cores by default and
has an on-disk cache (`Cache`) [45]; precompiling removes compile from the
critical path [45]. wasmi translates lazily per function by default
(`CompilationMode::LazyTranslation`) [22], so start-up is fast but each
function is translated on first call.

**Caching.** Wasmtime: `Engine::precompile_module` / `Module::serialize`
then `Module::deserialize`; module target must match host [46]. Cache per
device after first compile, keyed by Wasmtime version.

#### 3. Binary size

Wasmtime minimal build (no compiler, `--no-default-features`), Linux
x86_64, measured 2024-12-12: 2.1 MB, 1.2 MB with LTO + panic=abort, 698 KB
with nightly build-std tricks [28]. This build can only run precompiled
modules. A build **with Cranelift and the component model** is larger:
size unverified — measure in our own CI rather than guess. Release build
with default features: 19 MB [28].

wasmi: turning off `validate` saves ~200–300 kB [16]. A FOSDEM 2026 talk
measured flash on an nRF53 board: wasmi 592 KiB vs Wasmtime 308 KiB
(Wasmtime there runs precompiled modules, no compiler) [47]. WAMR
interpreter core ~57–59 KB text on Cortex-M4F [6].

#### 4. Stopping runaway code

**Wasmtime** [20][48]:
- *Epoch interruption*: another thread calls `Engine::increment_epoch()`;
  the guest traps at the next check. Cost "around a 10% slowdown"; not
  deterministic. Fuel-based is slower: epochs ran SpiderMonkey "roughly
  twice as fast" as fuel [43]; Config docs say epochs are "up to 2-3x"
  faster than fuel in some measurements [46].
- *Fuel*: deterministic, more overhead. `Store::set_fuel`.
- Both can yield instead of trap in async mode
  (`fuel_async_yield_interval`, `epoch_deadline_async_yield_and_update`)
  [20][48].
- Trap codes: `Trap::Interrupt`, `Trap::OutOfFuel` [49].
- Caveat: epochs do not interrupt `memory.atomic.wait` (guest threads)
  [50].
- Pulley and Winch support for fuel/epoch: unverified.

**wasmi**: fuel only, now tied to Wasm bytecode (stable across versions),
custom costs via `Config::operator_cost` [16][22]. No epoch / cross-thread
interrupt found (unverified that none exists). Workable pattern: call with
a fuel slice, on `ResumableCallOutOfFuel` check a cancel flag, add fuel and
resume [21]. Fuel overhead in wasmi: unverified.

**Wasmer**: metering middleware on Singlepass, Cranelift, LLVM [10].
**wasm3**: gas metering (new in v0.9.1) [4]. **WAMR**: unverified.

#### 5. Memory and stack limits

**Wasmtime** `ResourceLimiter` [23]: `memory_growing` / `table_growing`
called before growth; returning `Ok(false)` makes `memory.grow` return -1;
`Err` traps. Default limits of 10,000 instances / tables / memories.
`StoreLimits` implements it. It does **not** cap Wasmtime's own
allocations or host allocations [23].

Guest stack: Wasmtime checks guest stack overflow explicitly
(`max_wasm_stack`, default 512 KiB) and traps with `Trap::StackOverflow`
[46][49][29]. Native guard pages "are never intended to be hit and will
abort the program if they're hit" [29]. Linear memory has guard regions
(4 GiB reservation, 32 MiB guard by default on 64-bit) [46].

**wasmi**: `ResourceLimiter`, `StoreLimits` [21];
`set_max_recursion_depth`, `set_max_stack_height` ("An execution traps if
it exceeds this limits") [22].

**"Never crash" is not fully achievable in-process.** Wasmtime's own
advisory list for Dec 2026 has several guest-triggered host panics or
aborts, e.g. "Nested Wasm entry on an async fiber gets a fresh stack
limit, guest can abort host" (Moderate) and a GC bug causing host panic
[30]. Host OOM in Rust aborts the process. Mitigations: stay on a
supported (LTS) release so security fixes arrive [51]; catch panics at the
plugin-call boundary; avoid async fibers; set memory limits well below
device RAM. A separate plugin process would be stronger isolation but is
outside this note.

#### 6. Component model, WIT, WASI

- Wasmtime: `component-model` and `component-model-async` Tier 1 [8]. WASI
  0.3.0 released 2026-06-11; Wasmtime 46+ runs 0.3 components by default;
  0.2 still supported [27][52].
- wasmi: no component model, no wasip2/wasip3; "no plans to implement it
  well before the dust of its development has even settled" (2025-09) [24];
  open tracking issue [53].
- Wasmer: issue "WASI Preview 2 Support" closed not planned; "Wasmer
  doesn't plan to support the component model" [25].
- WAMR: only a second-hand mention that it is "in WAMR's roadmap" [26];
  recent release notes mention nothing [2].
- wasm3: "Module Linking - partial support" only [4].

#### 7. Threads, SIMD, off-UI-thread

- SIMD: Wasmtime Tier 1 [8]; wasmi `simd` + `relaxed-simd` behind a
  feature [9][15]; Wasmer Cranelift/LLVM only [10]; WAMR yes [6].
- Guest threads: Wasmtime Tier 2, not on Pulley ("no known safe way...
  with Rust's memory model") [8]; wasmi no [9]. For routing, it is simpler
  to have the host run several plugin calls in parallel, each with its own
  `Store`, than to rely on guest threads.
- Off the UI thread: the Wasmtime `Store` is `Send` when its data is
  [48] (exact bound not stated on the page), and epochs are bumped from any
  thread [20]. Give the worker thread an explicit stack size larger than
  `max_wasm_stack` (`async_stack_size` must also be ≥ `max_wasm_stack`)
  [46].

#### 8. Licences and security

- Apache-2.0 is compatible with GPLv3, not GPLv2, per the FSF as quoted by
  Apache [54]. The LLVM exception adds GPLv2 cover too [55]. MIT is
  GPL-compatible (GNU licence list was unreachable today; unverified from
  primary source). All candidates (Apache-2.0 ± LLVM exception, MIT) are
  fine for a GPL-3.0-or-later host.
- Wasmtime: fuzzed continuously on OSS-Fuzz; private disclosure via
  bytecodealliance.org/security [29b]; security fixes backported to all
  supported releases [51]. About 12 pages of advisories on GitHub; one
  High in Dec 2026 (Winch) [30].
- wasmi: audited by SRLabs (v0.31, 2023-12) and Runtime Verification
  (v0.36–0.38, 2024-11) [9]. v2.0 has a new executor since those audits.
- wasm3: README says "minimal maintenance phase" [7], yet v0.9.0 (2026-08)
  and v0.9.1-beta.1 (2026-09) shipped with many fixes [4]. The Rust crate
  `wasm3` was last released 2021 [1]: not a fit for a Rust host.

#### 9. Rust API and releases

- Wasmtime: crate `wasmtime` 52.0.0. New major on the 20th of each month;
  every 12th (36, 48, 60…) is LTS, supported 24 months; others 2 months;
  security fixes backported to all supported [51]. Wasmtime 48 is the LTS
  that has the Android fiber fix.
- wasmi: crate `wasmi` 2.0.6; API mirrors Wasmtime's (`Store`, `Linker`,
  `Ref`, `ResourceLimiter`) [16][21]. 2.0.0 released 2026-09-01 [16].
- Wasmer: `wasmer` 7.6.0, MIT [1].
- WAMR: Rust SDK `wamr-rust-sdk` is git-only, uses bindgen and a C build
  [3].
- WasmEdge: `wasmedge-sdk` 0.17.1 wraps a C++ library [1].

### Recommendation for Dhruva

1. **Wasmtime LTS (48 now, 60 when out)**, `cranelift` + `component-model`
   features. WIT gives typed plugin interfaces (GRIB grids, routing
   requests) and is the only mature component-model runtime.
2. **Cranelift** on Linux x86_64/aarch64 and Android arm64; **Pulley** on
   armv7 and as a switch if Cranelift misbehaves on some Android device.
   Same `.wasm` and API either way [14].
3. **Epoch interruption** with a timer thread, plus a user "Stop" that
   bumps the epoch at once. Each plugin call runs **sync** on a worker
   thread with `epoch_deadline_trap` — no async fibers on Android.
4. **`StoreLimits`** for memory / tables / instances per plugin, and
   `max_wasm_stack`.
5. Ship and install plugins as **`.wasm` only**; compile on device; cache
   compiled code with `Module::serialize`/`deserialize`.
6. Because Android is Tier 3, **run our own Android CI tests** (emulator +
   one real arm64 device) for load, interrupt, memory cap and trap paths.
7. Fallback if Wasmtime on Android proves unworkable: **wasmi** on Android
   only, with plugins built as core modules plus a thin hand-written ABI.
   Cost: no WIT, ~10x slower routing, cancel by fuel slices.

Measure in our CI before committing: Android APK size growth with
Cranelift + component model; compile time for a 5–10 MB routing plugin on
a mid-range phone; Pulley vs Cranelift routing time.

### Sources

1. crates.io API, queried 2026-12-21: https://crates.io/api/v1/crates/wasmtime , /wasmi , /wasmer , /wasm3 , /wamr-rust-sdk (not found) , /wasmedge-sdk
2. WAMR releases: https://github.com/bytecodealliance/wasm-micro-runtime/releases
3. wamr-rust-sdk: https://github.com/bytecodealliance/wamr-rust-sdk
4. wasm3 releases v0.9.0, v0.9.1-beta.1: https://github.com/wasm3/wasm3/releases
5. WasmEdge releases (GitHub API): https://github.com/WasmEdge/WasmEdge/releases
6. WAMR README: https://github.com/bytecodealliance/wasm-micro-runtime
7. wasm3 README: https://github.com/wasm3/wasm3
8. Wasmtime stability tiers: https://docs.wasmtime.dev/stability-tiers.html
9. wasmi README: https://github.com/wasmi-labs/wasmi (raw: https://raw.githubusercontent.com/wasmi-labs/wasmi/main/README.md)
10. Wasmer runtime features: https://docs.wasmer.io/runtime/features
11. Wasmtime issue #11295 (Android PAC crash, open): https://github.com/bytecodealliance/wasmtime/issues/11295
12. WasmEdge on Android: https://wasmedge.org/docs/category/build-and-run-wasmedge-on-android/
13. Wasmtime fast compilation: https://docs.wasmtime.dev/examples-fast-compilation.html
14. Using Pulley: https://docs.wasmtime.dev/examples-pulley.html
15. wasmi 2.0.6 docs: https://docs.rs/wasmi/2.0.6/wasmi/
16. wasmi CHANGELOG (2.0.0): https://github.com/wasmi-labs/wasmi/blob/main/CHANGELOG.md
17. Wasmer 5 backends (V8, wasmi, WAMR): https://phoronix.com/news/Wasmer-5.0-Released (seen in search results only, not opened)
18. wasmi issue #759 (speed vs Wasmtime/wasm3): https://github.com/wasmi-labs/wasmi/issues/759
19. Wasmer 6 announcement: https://wasmer.io/posts/announcing-wasmer-6-closer-to-native-speeds
20. Interrupting Wasm (Wasmtime): https://docs.wasmtime.dev/examples-interrupting-wasm.html
21. wasmi crate docs (ResourceLimiter, StoreLimits, ResumableCallOutOfFuel): https://docs.rs/wasmi/2.0.6/wasmi/
22. wasmi Config: https://docs.rs/wasmi/2.0.6/wasmi/struct.Config.html
23. Wasmtime ResourceLimiter: https://docs.rs/wasmtime/latest/wasmtime/trait.ResourceLimiter.html
24. wasmi issue #1665 (component model): https://github.com/wasmi-labs/wasmi/issues/1665
25. Wasmer issue #4439 (WASI p2, not planned): https://github.com/wasmerio/wasmer/issues/4439
26. WAMR Zulip, component model and p2: https://bytecodealliance.github.io/zulip-archive/stream/290350-wamr/topic/warm.20.2F.20warm-rust-sdk.20.3A.20component.20model.20and.20p2.20suuport.html
27. WASI 0.3 release: https://wasi.dev/releases/wasi-p3 (date and "Wasmtime 46 default" from search summary; page not opened)
28. Minimal Wasmtime embedding: https://docs.wasmtime.dev/examples-minimal.html
29. Wasmtime security: https://docs.wasmtime.dev/security.html ; [29b] fuzzing/disclosure: https://docs.wasmtime.dev/contributing-fuzzing.html
30. Wasmtime security advisories: https://github.com/bytecodealliance/wasmtime/security/advisories
31. Wasmtime issue #10757 (Wasmtime on Android): https://github.com/bytecodealliance/wasmtime/issues/10757
32. Wasmtime issue #12778 (SIGILL on Android arm64): https://github.com/bytecodealliance/wasmtime/issues/12778
33. Wasmtime PR #13118: https://github.com/bytecodealliance/wasmtime/pull/13118
34. Android 16 KB page sizes: https://developer.android.com/guide/practices/page-sizes
35. Wasmtime issue #12220 (16 KB pages): https://github.com/bytecodealliance/wasmtime/issues/12220
36. AOSP sepolicy private/app.te (main): https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/app.te
37. Android 10 behaviour changes (W^X): https://developer.android.com/about/versions/10/behavior-changes-10
38. AOSP sepolicy private/untrusted_app_all.te (main): https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/untrusted_app_all.te
39. Google Play Device and Network Abuse policy: https://support.google.com/googleplay/android-developer/answer/9888379
40. Winch AArch64 in Wasmtime 35: https://bytecodealliance.org/articles/winch-aarch64-support
41. Pulley performance tracking, issue #10102: https://github.com/bytecodealliance/wasmtime/issues/10102
42. wasmz benchmark report (2026-04-16): https://ray-d-song.github.io/wasmz/bench.html
43. Wasmtime 1.0 performance: https://bytecodealliance.org/articles/wasmtime-10-performance
44. Wasmtime fast instantiation: https://docs.wasmtime.dev/examples-fast-instantiation.html
45. Wasmtime fast compilation (cache, parallel, precompile): https://docs.wasmtime.dev/examples-fast-compilation.html
46. Wasmtime Config (52.0.0): https://docs.rs/wasmtime/latest/wasmtime/struct.Config.html
47. FOSDEM 2026, Rust Wasm embedded slides: https://fosdem.org/2026/events/attachments/8TDKRT-rust-wasm-embedded/slides/267211/slides_fo_tp2d3iw.pdf (figures via search summary; not opened)
48. Wasmtime Store: https://docs.rs/wasmtime/latest/wasmtime/struct.Store.html
49. Wasmtime Trap: https://docs.rs/wasmtime/latest/wasmtime/enum.Trap.html
50. Wasmtime issue #12809 (epoch and atomic wait): https://bytecodealliance.github.io/zulip-archive/stream/225357-git-wasmtime/topic/wasmtime.20.2F.20issue.20.2312809.20Epoch.20interruption.20of.20memory.2Eatom.2E.2E.2E.html
51. Wasmtime release process / LTS: https://docs.wasmtime.dev/stability-release.html
52. Migrating to WASI 0.3: https://component-model.bytecodealliance.org/design/migrating-to-p3.html (via search summary; not opened)
53. wasmi issue #897 (component model, open): https://github.com/wasmi-labs/wasmi/issues/897
54. Apache GPL compatibility: https://www.apache.org/licenses/GPL-compatibility.html
55. LLVM exception text in Wasmtime LICENSE: https://github.com/bytecodealliance/wasmtime/blob/main/LICENSE

---

# R3. Component model, licence, install and signing


Date: 2026-12-21. Web research for the Dhruva plugin design (stage 4).
Every claim has a link. Pages were read through a fetch tool that summarises,
so quotes are short and only used where the exact words matter. Items marked
**(unverified)** were not confirmed from a primary source. Items marked
**(inference)** are my reasoning, not a source's statement.

Not legal advice. The licence part sums up FSF and project statements.

---

### Part A: Component model and WIT

#### A1. WIT terms and versioning

- **Package**: a set of WIT interfaces and worlds in one directory. Names look
  like `foo:bar@1.0.0`; the version is optional and is full semver.
  [WIT.md, "Package Names"](https://github.com/WebAssembly/component-model/blob/main/design/mvp/WIT.md)
- **Interface**: a named set of functions and types (an instance at runtime).
  **World**: the full list of a component's imports and exports.
  **Resource**: an abstract type with a handle and methods.
  [WIT.md](https://github.com/WebAssembly/component-model/blob/main/design/mvp/WIT.md)
- **Feature gates**: `@since(version = x.y.z)` marks when an item was added;
  `@unstable(feature = name)` marks work that "may change type or be removed
  at any time"; `@deprecated(version = …)` marks items to stop using. Use
  `@since` or `@unstable`, not both. A package with gates must have a version.
  Gates are not part of runtime semantics.
  [WIT.md, "Feature Gates"](https://github.com/WebAssembly/component-model/blob/main/design/mvp/WIT.md)
- Once an item has `@since`, it "is not modified incompatibly going forward".
  [WIT.md](https://github.com/WebAssembly/component-model/blob/main/design/mvp/WIT.md)

##### What counts as a compatible change

- **Allowed in a point release**: adding new functions, types and
  interfaces. Alex Crichton (Wasmtime): once published, "nothing about its
  types/functions can change". Pat Hickey: old guests still link after the
  host adds functions; new guests work on an old host if they do not use the
  new parts.
  [wasmtime issue #11536 (Zulip mirror)](https://bytecodealliance.github.io/zulip-archive/stream/225357-git-wasmtime/topic/wasmtime.20.2F.20issue.20.2311536.20.5BQuestion.5D.20how.20to.20evolve.20wit.20file.3F.html)
- **Breaking**: any change to an existing type's structure. The
  `wit-component` semver check requires types to keep "the exact same
  structure" and names record fields as an example. It allows the new world to
  have more imports and fewer exports.
  [wit-component semver_check.rs](https://docs.rs/crate/wit-component/latest/source/src/semver_check.rs)
- **Adding a record field or a variant case is breaking today.** Crichton:
  adding a variant is never backward compatible now, and for fields/variants
  "no such story exists". Luke Wagner: subtyping was disabled "so we could
  sort it out more carefully later".
  [Zulip: @since gates on variant and enum members](https://bytecodealliance.github.io/zulip-archive/stream/219900-wasi/topic/.60.40since.60.20gates.20on.20variant.20and.20enum.20members.3F.html)
  The WIT spec also says adding a variant case "would be a breaking change".
  [WIT.md, "Scenario: Stabilization of a new feature"](https://github.com/WebAssembly/component-model/blob/main/design/mvp/WIT.md)

**Design rule (inference):** never change a published record, enum or
variant. To grow data, add a new function or a new record type (e.g.
`get-forecast-v2`), or expose growing data as a `resource` with getter
methods, so new fields are new methods. Use `option<…>` fields from day one
where a value may be missing.

##### How a host serves several API versions

- **Semver matching in the Linker**: a host that defines `a:b/c@0.2.1`
  satisfies a guest importing `a:b/c@0.2.0`, and the reverse also resolves.
  This relies on "interfaces once defined are never changed".
  [wasmtime Linker docs](https://docs.wasmtime.dev/api/wasmtime/component/struct.Linker.html)
  The page only shows 0.x patch examples; matching across `1.0` → `1.2` is
  **(unverified)** from this page, though semver rules suggest it.
- `allow_shadowing` only lets a name be redefined in the Linker; it is not
  a versioning tool.
  [Linker docs](https://docs.wasmtime.dev/api/wasmtime/component/struct.Linker.html)
- **Major versions side by side**: generate one `bindgen!` per major version
  and add each to one `Linker` with its `add_to_linker` (Pat Hickey).
  [issue #11536](https://bytecodealliance.github.io/zulip-archive/stream/225357-git-wasmtime/topic/wasmtime.20.2F.20issue.20.2311536.20.5BQuestion.5D.20how.20to.20evolve.20wit.20file.3F.html)
  `bindgen!`'s `with` option accepts versioned keys (e.g.
  `wasi:http/types@0.2.0`); a key without a version applies to all versions.
  [bindgen! docs](https://docs.wasmtime.dev/api/wasmtime/component/macro.bindgen.html)
- **Zed's real-world pattern**: one WIT folder per API version
  (`since_v0.0.1` … `since_v0.8.0`), one enum variant per version, version
  chosen at instantiation by comparing against each version's `MIN_VERSION`.
  Calls missing in old versions return errors such as "not available prior
  to v0.6.0". Stable builds cap the max version; unreleased versions only in
  dev builds.
  [zed wit.rs](https://raw.githubusercontent.com/zed-industries/zed/main/crates/extension_host/src/wasm_host/wit.rs),
  [wit folders](https://github.com/zed-industries/zed/tree/main/crates/extension_api/wit)

#### A2. Status, late 2026

- **WASI 0.3 is final.** v0.3.0 (11 Jun 2026) notes say "WASI 0.3 is official,
  and async is now native". Latest v0.3.3 (8 Dec 2026). Last 0.2 is v0.2.12
  (2 Jun 2026). Point releases planned every two months through 2027.
  [WASI releases](https://github.com/WebAssembly/WASI/releases)
- 0.3 adds native async with component-model `future` and `stream` types.
  [WASI README](https://github.com/WebAssembly/WASI/blob/main/README.md)
- **Wasmtime 52.0.0**, 20 Dec 2026.
  [releases](https://github.com/bytecodealliance/wasmtime/releases)
  Component model and component-model-async are Tier 1 features.
  [stability tiers](https://docs.wasmtime.dev/stability-tiers.html)
  `wasm_component_model_async` is on by default (crate feature).
  [Config docs](https://docs.wasmtime.dev/api/wasmtime/struct.Config.html)
- **Platforms (important for Android)**: `aarch64-linux-android` is **Tier 3**
  (no CI, no full-time maintainer); `aarch64-unknown-linux-gnu` Tier 2; the
  **Pulley interpreter** is a Tier 2 backend.
  [stability tiers](https://docs.wasmtime.dev/stability-tiers.html)
- **Rust**: `wasm32-wasip2` is Tier 2.
  [rustc book](https://doc.rust-lang.org/rustc/platform-support/wasm32-wasip2.html)
  `wasm32-wasip3` is Tier 2, stable since Rust 1.100.0, not tested in CI,
  no threads yet.
  [rustc book](https://doc.rust-lang.org/rustc/platform-support/wasm32-wasip3.html)
- **cargo-component is archived (15 Dec 2026)** and unmaintained. Its README
  says use `cargo build --target wasm32-wasip2` (or `wasip3`), `wit-bindgen`
  for bindings, `wkg` for WIT deps, `wac` for composition.
  [cargo-component](https://github.com/bytecodealliance/cargo-component)
- **wit-bindgen** guest languages in-repo: Rust, C, C++, C#, Go, D, Zig (plus
  MoonBit). JavaScript via componentize-js, Python via componentize-py, .NET
  via componentize-dotnet. The old TinyGo generator is no longer maintained.
  Licence: Apache-2.0 / Apache-2.0 with LLVM exception / MIT.
  [wit-bindgen README](https://github.com/bytecodealliance/wit-bindgen)

#### A3. Real plugin systems (most relevant)

1. **Zed editor** (closest match). Host is GPL-3.0-or-later; extensions are
   Rust compiled to `wasm32-wasip2` against the `zed_extension_api` crate
   (Apache-2.0). Versioned WIT worlds, host supports all old versions (see
   A1). Capabilities: `process:exec`, `download_file`, `npm:install`, each
   restrictable by the user in `granted_extension_capabilities`; a call
   without the grant gets an error. Distribution: PR to
   `zed-industries/extensions` adding a git submodule and an `extensions.toml`
   entry; then "packaged and published to the Zed extension registry".
   Accepted extension licences include Apache-2.0, BSD, MIT, GPLv3, LGPLv3,
   zlib, Unlicense.
   [README licence](https://raw.githubusercontent.com/zed-industries/zed/main/README.md),
   [Cargo.toml](https://raw.githubusercontent.com/zed-industries/zed/main/crates/extension_api/Cargo.toml),
   [developing](https://zed.dev/docs/extensions/developing-extensions),
   [capabilities](https://zed.dev/docs/extensions/capabilities),
   [publishing guide](https://zed.dev/docs/extensions/publishing/publishing-guide),
   [licence requirements](https://zed.dev/docs/extensions/publishing/license-requirements).
   Who builds the wasm and whether downloads are signed: **(unverified)**.
2. **Extism**: core-wasm (not component model) bytes-in/bytes-out plugins,
   many host SDKs. Manifest holds wasm source (file, bytes, URL), optional
   SHA-256 ("optional, but recommended"), `allowed_hosts`, `allowed_paths`,
   memory page limits, free-form `config`.
   [manifest](https://extism.org/docs/concepts/manifest),
   [host functions](https://extism.org/docs/concepts/host-functions)
3. **Typst**: plugins are wasm modules; functions take byte buffers and
   return one buffer; must be pure (Typst may cache or run in parallel);
   WASI is not provided (stub it). Shipped inside Typst packages with
   wrapper code. A good model for "pure compute" plugins.
   [Typst plugin docs](https://typst.app/docs/reference/foundations/plugin/)
4. **proxy-wasm** (Envoy, NGINX, ATS, MOSN, OpenResty): a shared ABI spec,
   one folder per ABI version; v0.2.1 is the widely implemented one. Shows a
   multi-host ABI living for years on one version.
   [proxy-wasm spec](https://github.com/proxy-wasm/spec)
5. **Shopify Functions**: pure functions with lazy input reads through
   imported host calls, output through write calls; versioned import module
   names (`shopify_function_v1` → `_v2`).
   [Shopify docs](https://shopify.dev/docs/apps/build/functions/programming-languages/webassembly-for-functions)
6. **Signal K server** (marine): has JavaScript plugins and WASM plugins
   ("sandbox isolation, memory safety"; Rust, AssemblyScript, Go), installed
   from npm via the admin "AppStore" (keyword `signalk-node-server-plugin`).
   No signing mentioned. ABI details **(unverified)**; WASM page 404'd.
   [Signal K plugins](https://demo.signalk.org/documentation/Developing/Plugins.html)

Also seen: **MS Flight Simulator** moved add-ons from DLLs to wasm modules
for security and portability; no Windows API, threads or C++ exceptions.
[MSFS WASM docs (search result)](https://docs.flightsimulator.com/html/Programming_Tools/WASM/WebAssembly.htm)
**(unverified detail)**. Not researched: Lapce, Helix, Spin, wasmCloud,
Arroyo, Redpanda, SingleStore, Figma.

#### A4. Cost of passing big arrays

- Components share no memory. Calls "copy any parameters and results
  directly between the caller's and callee's memories" with no intermediate
  buffer. [Explainer](https://github.com/WebAssembly/component-model/blob/main/design/mvp/Explainer.md)
- Lowering a list calls the callee's `realloc` and copies; streams copy into
  a buffer the reader supplies.
  [CanonicalABI.md](https://raw.githubusercontent.com/WebAssembly/component-model/main/design/mvp/CanonicalABI.md)
- Maintainers: "a list of bytes will incur a copy"; cross-component calls are
  "not zero cost"; resources are "pretty cheap to share"; return a handle
  instead of a list to avoid copies (Dan Gohman).
  [Zulip: Shared memory and components](https://bytecodealliance.github.io/zulip-archive/stream/217126-wasmtime/topic/Shared.20memory.20and.20components.html)
- Host side: `WasmList<T>::as_le_slice` gives a direct view into guest
  memory, but only for integer types (`u8`…`u64`), not `f32`.
  [WasmList docs](https://docs.wasmtime.dev/api/wasmtime/component/struct.WasmList.html)
- The Wasmtime C API had per-element 32-byte overhead for lists (issue
  #11617); irrelevant for a Rust host.
  [Zulip mirror](https://bytecodealliance.github.io/zulip-archive/stream/225357-git-wasmtime/topic/wasmtime.20.2F.20issue.20.2311617.20c-api.3A.20Component.20model.20byte.20array.html)
- No published benchmark found for `list<f32>` of 10^6 items.

**Estimate (inference, not measured):** 10^6 f32 = 4 MB; a memcpy-class
copy is in the low milliseconds or less. 100k vertices × 2 f32 = 800 KB per
frame. Fine for a GRIB load or a routing result; risky per frame at 60 fps.
**Design (inference):** plugins return draw data once per change, not per
frame, in chart coordinates; the host caches and renders. For grids pass
`list<u8>` (little-endian f32) so the host can use `as_le_slice` and cast, or
keep the grid in a host-side `resource` the plugin fills or queries.
Benchmark early.

---

### Part B: Licence (host is GPL-3.0-or-later)

#### B5. What the FSF says

- **Plug-ins: one program or separate?** [GPL FAQ #GPLPlugins](https://www.gnu.org/licenses/gpl-faq.en.html#GPLPlugins):
  fork/exec with simple communication keeps them separate. If plug-ins are
  dynamically linked and "make function calls to each other and share data
  structures, we believe they form a single combined program". Shared memory
  with complex data structures is "pretty much equivalent to dynamic linking".
- **Requirements on plug-in licences.** [#GPLAndPlugins](https://www.gnu.org/licenses/gpl-faq.en.html#GPLAndPlugins):
  if combined, "you must license the plug-in under the GPL or a
  GPL-compatible free software license"; if separate, the main program
  "makes no requirements for the plug-ins".
- **Interpreters (the closest fit for a wasm host).**
  [#IfInterpreterIsGPL](https://www.gnu.org/licenses/gpl-faq.en.html#IfInterpreterIsGPL):
  "When the interpreter just interprets a language, the answer is no"
  (the program is data). But when the interpreter provides bindings to GPL
  facilities, "the interpreted program that uses them must be released in a
  GPL-compatible way".
  **Inference:** wasmtime alone is "just an interpreter" (and Apache-2.0),
  but Dhruva's WIT host API is a binding to Dhruva's GPL engine. Under the
  FSF view this pulls plugins toward GPL-compatible. Shared-nothing copying
  does not obviously help: the plugin still calls host functions and
  exchanges structured records.
- **Aggregate / communication semantics.** [#MereAggregation](https://www.gnu.org/licenses/gpl-faq.en.html#MereAggregation):
  pipes, sockets and command-line args are normally between separate
  programs; the test includes "the semantics of the communication (what
  kinds of information are interchanged)". GPLv3 §5 says bundling "separate
  and independent works" in an aggregate does not extend the licence.
  [GPLv3 text (OSI copy)](https://opensource.org/license/gpl-3-0)
- **Non-free plug-in for a GPL program / proprietary systems.**
  [#GPLInProprietarySystem](https://www.gnu.org/licenses/gpl-faq.en.html#GPLInProprietarySystem):
  separate programs may sit side by side if they "communicate at arms length".
- **Exceptions.** [#GPLIncompatibleLibs](https://www.gnu.org/licenses/gpl-faq.en.html#GPLIncompatibleLibs):
  you must give permission, under GPLv3 via "an additional permission under
  section 7"; you need approval of the copyright holders.
  [#InterpreterIncompat](https://www.gnu.org/licenses/gpl-faq.en.html#InterpreterIncompat):
  "Only the copyright holders of that code can add the exception."
  The FAQ also has an entry on linking proprietary modules "under a controlled
  interface only" (#LinkingOverControlledInterface); its wording is
  **(unverified)** (gnu.org timed out), existence seen in
  [search result](https://www.gnu.org/licenses/old-licenses/gpl-2.0-faq).
- **GPLv3 §7**: recipients "may at your option remove any additional
  permissions"; a permission may apply "only to part of the Program".
  [GPLv3 (OSI copy)](https://opensource.org/license/gpl-3-0)

#### Precedents

| Project | Host licence | Plugin rule | Source |
|---|---|---|---|
| Zed | GPL-3.0-or-later | API crate Apache-2.0; accepts MIT, BSD, Apache, GPL, etc. | [README](https://raw.githubusercontent.com/zed-industries/zed/main/README.md), [licences](https://zed.dev/docs/extensions/publishing/license-requirements) |
| OpenCPN | GPLv2+ | catalog plugins "must be distributed under … GPL V2 or later"; source hosted by author | [plugin guidelines](https://opencpn-manuals.github.io/main/ocpn-dev-manual/0.1/pm-plugin-guidelines.html) |
| WordPress | GPLv2+ | directory plugins "must be compatible with the GNU General Public License" | [guidelines](https://developer.wordpress.org/plugins/wordpress-org/detailed-plugin-guidelines/) |
| Blender | GPL-3.0-or-later | Extensions Platform: add-ons GPL-3.0-or-later (changed 2024) | [extensions-website #236](https://projects.blender.org/infrastructure/extensions-website/issues/236), [manual PR #104898](https://projects.blender.org/blender/blender-manual/pulls/104898) |
| Linux | GPLv2 | non-GPL modules taint the kernel and cannot use `EXPORT_SYMBOL_GPL` symbols | [kernel licence rules](https://www.kernel.org/doc/html/latest/process/license-rules.html) |

Notes: Zed's legal basis for non-GPL extensions (exception? CLA? separate
works argument?) is **(unverified)**; treat it as practice, not clearance.
OpenCPN's oeSENC/o-charts plugins handle encrypted charts; whether they are
fully GPL is **(unverified)** ([oesenc_pi](https://github.com/bdbcat/oesenc_pi)).
GCC Runtime Library Exception, GIMP, Godot, Inkscape, Obsidian licence
stances: **not checked** (gnu.org timed out).

#### Options for Dhruva

- **(a) Require plugins under a GPL-compatible licence.** Matches the FSF
  reading of #IfInterpreterIsGPL and #GPLAndPlugins, and OpenCPN, WordPress
  and Blender practice. Simple and safe. Still allows MIT/Apache/BSD
  plugins (all GPL-compatible), so authors keep wide choice. Closed-source
  plugins are not allowed.
- **(b) Add a GPLv3 §7 plugin exception.** Needs agreement of every
  copyright holder of the covered code (#GPLIncompatibleLibs,
  #InterpreterIncompat). It **cannot cover ported OpenCPN code** (GPLv2+,
  not ours), and recipients may strip it (§7). It could only cover
  Dhruva-owned files, which weakens it for a host that mixes in OpenCPN
  ports. Would also need a contributor agreement going forward. Costly.
- **(c) Narrow data-only API and argue separation.** The FAQ test looks at
  "the semantics of the communication". A plugin that only gets plain data
  (a GRIB file, a route as numbers) and returns plain data (a grid, a list of
  points) is closer to a separate program. But the host calls into it, it
  calls host functions, and it runs in the same process; the FSF would
  likely call that one program. Not a reliable basis (inference).

**Recommendation:** (a) for the official catalog: GPL-compatible licences
only, with source link required (like OpenCPN). Do not promise closed-source
plugins. Keep the API data-shaped anyway (good design and safety), but do not
rely on it legally.

#### B6. Licence of the WIT files and bindings

- Zed puts `zed_extension_api` (which carries its WIT files) under
  **Apache-2.0** while the editor is GPL-3.0-or-later.
  [Cargo.toml](https://raw.githubusercontent.com/zed-industries/zed/main/crates/extension_api/Cargo.toml),
  [README](https://raw.githubusercontent.com/zed-industries/zed/main/README.md)
- wit-bindgen (generator and runtime) is Apache-2.0 / Apache-2.0-LLVM / MIT.
  [wit-bindgen](https://github.com/bytecodealliance/wit-bindgen)
- WASI's repo is under the W3C Community Contributor License Agreement, so
  it is not a clean precedent. [WASI LICENSE.md](https://raw.githubusercontent.com/WebAssembly/WASI/main/LICENSE.md)

**Recommendation:** put the WIT package and a thin guest SDK crate under
Apache-2.0 OR MIT, written
fresh (no OpenCPN code in them). Then the bindings never force a licence on
a plugin; the plugin licence rule (option a) is a catalog policy. Note that
a permissive SDK does not by itself make non-GPL plugins legal under the FSF
view; it only removes the bindings as a source of GPL obligation
(inference).

---

### Part C: Install, update, signing

#### C7. How others do it

- **VS Code**: the Marketplace "signs all extensions when they are
  published"; VS Code checks the signature on install; auto-updates (12 h
  delay); first install from a third-party publisher shows a "trust the
  publisher" dialog.
  [VS Code docs](https://code.visualstudio.com/docs/configure/extensions/extension-marketplace)
- **Zed**: registry fed from a reviewed git repo of submodules (see A3).
- **Obsidian**: directory reads `manifest.json`; each version is a GitHub
  release with `main.js`, `manifest.json`, `styles.css`; tag must match the
  version; automated review; no signing mentioned.
  [Obsidian docs](https://docs.obsidian.md/Plugins/Releasing/Submit+your+plugin)
- **HACS**: public GitHub repos only; version from latest release tag; no
  signing mentioned.
  [HACS docs](https://hacs.xyz/docs/publish/start/)
- **Signal K**: npm packages via an in-app AppStore; no signing mentioned.
  [Signal K](https://demo.signalk.org/documentation/Developing/Plugins.html)
- **Flatpak**: repos signed with a GPG key, shipped in `.flatpakref` as
  `GPGKey=`.
  [Flatpak docs](https://docs.flatpak.org/en/latest/repositories.html)
- **F-Droid reproducible builds**: F-Droid rebuilds, checks the build matches
  the developer's APK by copying the signature, and publishes the developer-
  signed APK only on a match; `AllowedAPKSigningKeys` pins the key.
  [F-Droid](https://f-droid.org/docs/Reproducible_Builds/)
- **minisign**: now defaults to **SLH-DSA** (post-quantum); Ed25519 with `-E`.
  32-byte public keys; signed "trusted comment" can carry name and version to
  stop downgrades; prehashed by default.
  [minisign](https://jedisct1.github.io/minisign/)
  Whether the Rust `minisign-verify` crate supports SLH-DSA: **(unverified)**.
- **Sigstore**: keyless signing via OIDC identity, short-lived Fulcio certs,
  Rekor log. [overview](https://docs.sigstore.dev/about/overview/)
  A bundle holds "everything required to verify", but fully offline
  verification (trust root refresh) is **(unverified)**.
  [bundle](https://docs.sigstore.dev/about/bundle/)
  Needs internet and an identity provider to sign; poor fit as the only
  scheme for an offline boat app (inference).
- **Extism**: optional SHA-256 in the manifest.
  [manifest](https://extism.org/docs/concepts/manifest)

#### Minimal offline scheme (proposal, inference from the above)

- **Package**: one file, e.g. `name-1.2.0.dhruva-plugin` (zip): `plugin.toml`
  manifest (id, name, version, author, licence SPDX id, source URL, API
  version range, permissions asked for), `plugin.wasm` (component, never
  precompiled native code), optional icon, and `plugin.toml.sig` /
  signature over the manifest which lists the sha256 of every file.
- **Signature**: Ed25519 (minisign format, `-E`) is small and has mature
  Rust crates; leave room for a second algorithm (SLH-DSA) in the format.
- **Install**: user picks a file (or catalog entry). Host checks hashes and
  signature, then shows name, author, key fingerprint, licence and each
  permission in plain words; user says yes. Unsigned packages: allowed only
  behind a "developer mode" switch with a clear warning.
- **Trust on first use**: remember the author key per plugin id. An update
  must be signed by the same key, have a higher version, and its permission
  list may not grow without asking again.
- **Catalog (optional, later)**: a signed index (JSON) listing id, version,
  sha256, download URL and author key, built by CI from a reviewed git repo
  (Zed-style). Works offline once downloaded; a boat can install from a USB
  stick.
- **Key loss/rotation**: allow a rotation statement signed by the old key;
  otherwise the user must reinstall by hand.

#### C8. Android

- **Loading a user-picked file**: the Storage Access Framework lets the user
  pick a file with `ACTION_OPEN_DOCUMENT` (no storage permission needed); read
  it with `ContentResolver.openInputStream`; `takePersistableUriPermission`
  keeps access across reboots. Best practice: copy the package into
  app-private storage on install.
  [Android docs](https://developer.android.com/training/data-storage/shared/documents-files)
- **Android 10 W^X**: apps targeting API 29+ cannot `execve()` files in the
  writable app home dir; apps "should load only the binary code that's
  embedded within an app's APK". It talks about `execve` and `dlopen`; it does
  not mention in-process JIT, so JIT is **(unverified)** here.
  [Android 10 changes](https://developer.android.com/about/versions/10/behavior-changes-10#execute-permission)
- **Google Play, Device and Network Abuse**:
  - "an app may not download executable code (such as dex, JAR, .so files)
    from a source other than Google Play."
  - "This restriction does not apply to code that runs in a virtual machine
    or an interpreter" with indirect access to Android APIs (e.g. JavaScript
    in a webview).
  - An app "may not modify, replace, or update itself" outside Play.
  - Interpreted code loaded at run time must not enable policy violations.
  [Play policy](https://support.google.com/googleplay/android-developer/answer/9888379)
  **Inference:** a wasm plugin that only reaches the outside through Dhruva's
  host API fits the VM/interpreter exception. Ship only `.wasm`, never
  precompiled `.cwasm` (native code), and compile on device. Pulley
  (interpreter, Tier 2) fits the exception most literally; Cranelift on
  `aarch64-linux-android` is Tier 3.
- **F-Droid**: apps "must not download additional executable binary files"
  without opt-in consent; declining must not be harder than accepting, and
  users must be told they bypass F-Droid's checks.
  [Inclusion Policy](https://f-droid.org/docs/Inclusion_Policy/)
  Anti-feature **Non-Free Addons** applies to apps that "promote other Non-Free
  applications or plugins".
  [Anti-Features](https://f-droid.org/docs/Anti-Features/)
  **Inference:** an opt-in catalog of GPL-compatible plugins is acceptable;
  user-picked local files are the safest path.

---

### Recommendations (summary)

1. Component model + WIT on wasmtime; guests built with `wasm32-wasip2`
   (and `wasip3` when async is needed) and `wit-bindgen`. Not cargo-component.
2. Package `dhruva:plugin@1.0.0`. Never change a published type. Grow by new
   functions, types and interfaces with `@since`; try new work behind
   `@unstable`. Breaking change = new major, kept side by side in the host
   (Zed pattern: one bindgen per major, enum dispatch).
3. Data shape: big grids as `list<u8>` (LE f32) or host resources; draw data
   once per change, not per frame. Benchmark 10^6 floats early.
4. Licence: plugins in the catalog must be GPL-compatible (MIT/Apache OK).
   No GPL exception (can't cover OpenCPN code). WIT + guest SDK under
   Apache-2.0 OR MIT.
5. Package: single zip, manifest with permissions and sha256s, Ed25519
   minisign-style signature, TOFU on author key, same key for updates,
   permission growth re-asks.
6. Android: install from SAF-picked file into private storage; `.wasm`
   only; consider Pulley; catalog opt-in for F-Droid.
7. Safety (project rule): no plugin can be part of alarms or route
   following; plugin crash or hang must not affect them.

---

# R4. Plugin UI and plugin chart layers


Date: 2026-12-21. Status: research note, not a design. Input to the plugin
stage (main design §8 item 4, `docs/superpowers/specs/2026-12-19-dhruva-nav-design.md:196-200`).

Repo paths are relative to the Dhruva repo root; line numbers are on branch
`claude/plugins-design-1a133b` at `887c10f`. Web sources were fetched on
2026-12-21. "Unverified" marks anything not confirmed from a fetched page.
Some web points were gathered by research helpers that fetched the pages;
they are cited to the page they read.

### 1. Today's drawing pipeline (repo)

- **Draw list format.** One binary list per vector tile, shared by both
  painters; the top comment is the full spec (`crates/dhruva-s52/src/drawlist.rs:3-5`).
  Tile units 0..4096, y down (`:7`). Six item kinds: Triangles, Line,
  Symbol, Text, ClipOut, ClipReset (`:22-29`). Decode rejects bad input and
  never allocates past real bytes (`:32-37`).
- **Colours are indexes, not RGBA.** Colours index `Library::colour_tokens`,
  symbol ids index the built-in symbol library (`drawlist.rs:8-9`). A colour
  id is resolved per mode (Day/Dusk/Night) at paint time (`drawlist.rs:83-85`),
  so a mode change needs no new list. The engine hands the table to the app
  through `Engine::s52_colours` (`crates/dhruva-engine/src/engine.rs:1030-1032`).
- **Sizes.** Line widths and text sizes are already pixels at the list's
  `px_per_mm`; symbols and dashes are sized at paint time from mm × px_per_mm
  (`drawlist.rs:76-82`). Line dash is only solid/dash/dot (`drawlist.rs:44-46`).
- **Labels.** Painter keeps one list of drawn text boxes across tiles; first
  wins, important texts first (`drawlist.rs:135-144`).
- **Barbs/arrows: no primitive.** A wind barb would be engine-expanded
  Line/Triangles items. There is a precedent: HPGL line styles and vector
  patterns are already expanded into plain lines and shapes by the engine
  (`docs/superpowers/specs/2026-12-20-vector-chart-drawing-design.md:159-163`).
- **Two painters, one list.** Engine decides, app paints on GPU, engine paints
  the same list with tiny-skia for headless images (vector design `:78-95`;
  approach C chosen, `:73`). Anti-goal: app and headless image disagree (`:47-48`).
- **Night.** Screens are red on black, no white (`app/lib/theme.dart:3-4`,
  `nightRed` `:14`). Vector charts use the S-52 night table with near-white
  dimmed, not forced red (vector design `:120-127`).
- **Raster tiles.** `Engine::render_tile` returns PNG bytes per (z,x,y,mode)
  (`engine.rs:871-877`) from `ChartRenderer::render_png`
  (`crates/dhruva-charts/src/render.rs:95`), cached in an LRU (`render.rs:37,46`).
  The app fetches them through `EngineTileProvider`, at most 4 renders at once,
  keyed by mode and chart generation (`app/lib/map/engine_tile_provider.dart:18-56, 159`).
- **Vector tiles.** `Engine::vector_tile(z,x,y,px_per_mm)` (`engine.rs:891`)
  caches encoded lists in a byte-bounded `DrawListCache`
  (`engine.rs:286, 785`; 64 MiB, `crates/dhruva-s52/src/cache.rs:14`), keyed by
  tile, S-52 settings, px_per_mm and generation (`engine.rs:901`). App cache is
  bounded too: at least 256 tiles or 2× visible (`app/lib/map/vector/vector_layer.dart:55-64`).
- **Headless.** `render_tile_with_vectors` = raster PNG + draw list painted
  with `Library::builtin()` (`engine.rs:1113-1135`). Nothing else is composed.
- **Tide layer is Dart-only.** `TideStationsLayer` is a flutter_map
  `MarkerLayer`, sized from `DhruvaSizes.tideMarker`, drawn by a
  `CustomPainter` with `DhruvaColors` (`app/lib/tides/tide_layer.dart:56-99, 114, 161-174`).
  So tide markers do not appear in headless images: a warning, not a pattern
  for plugins.
- **Layer order** (`app/lib/map/chart_screen.dart:895-945`): raster TileLayer →
  VectorChartLayer → track → active route → tide stations → marks → anchor →
  route edit → boat. A plugin layer would go above vector charts and below
  track/route/marks/anchor/boat.
- **Theme.** `DhruvaSizes` is a ThemeExtension with `comfortable`
  (`theme.dart:126`) and `compact` (`:163`) values, read with
  `DhruvaSizes.of(context)` (`:206`); e.g. tideMarker 48 / 40 (`:150, :187`),
  plus button, numeral, sheetRow, gap, pagePad fields (`:210-279`).
  `DhruvaColors` carries per-mode roles (`:19-51`), Night values at `:356-375`.
- **Plugin notes so far.** Plugins cannot draw their own windows; Dhruva needs
  a host interface: "draw these lines/shapes/labels", "show this panel",
  "add this menu entry" (`docs/superpowers/specs/2026-12-20-opencpn-plugin-interface-notes.md:40-48`).

### 2. Declarative UI a sandboxed plugin could send

#### Flutter rfw (Remote Flutter Widgets)
- Renders widgets from declarative descriptions fetched at runtime; v2.0.0,
  publisher flutter.dev, "relatively stable", backward compatibility
  "best-effort only". https://pub.dev/packages/rfw
- Not code: remote libraries "cannot represent executable closures";
  callbacks become named events. https://github.com/flutter/packages/tree/main/packages/rfw
  Some logic exists: `for` loops building lists, `switch`, event-driven state.
  https://pub.dev/packages/rfw
- Host decides the widget set: `createCoreWidgets`, `createMaterialWidgets`, or
  the app's own `LocalWidgetLibrary`; remote content cannot create new widgets.
  https://github.com/flutter/packages/tree/main/packages/rfw
- Data via `DynamicContent` (JSON-like); local builders get a `BuildContext`,
  so they can read inherited widgets. The README does not mention `Theme`
  by name (unverified that theming is documented). https://pub.dev/packages/rfw
- Text `.rfwtxt` for development, binary `.rfw` for transport. Warns against
  moving a whole app to this model. https://pub.dev/packages/rfw
- Fit: good as a *renderer* if Dhruva registers only its own themed widgets
  (no core/material library). But it is Flutter-only, so the same panel
  could not be produced for MCP/headless text, and it brings a second layout
  language. A plain JSON vocabulary is simpler.

#### JSON Schema + UI schema forms
- react-jsonschema-form: JSON Schema for data, `uiSchema` for presentation
  (`ui:widget`, `ui:help`, `ui:enumNames`, …); custom widgets are host-side
  components referenced by name. https://rjsf-team.github.io/react-jsonschema-form/docs/api-reference/uiSchema ,
  https://rjsf-team.github.io/react-jsonschema-form/docs/advanced-customization/custom-widgets-fields
- JSON Forms: layouts Vertical/Horizontal/Group/Categorization; rules
  HIDE/SHOW/ENABLE/DISABLE by a scoped JSON Schema condition.
  https://jsonforms.io/docs/uischema/layouts , https://jsonforms.io/docs/uischema/rules .
  No Flutter renderer listed. https://jsonforms.io/docs/renderer-sets
- **Signal K server plugins**: `schema` returns JSON Schema; the admin UI
  builds the settings form and saves values to
  `plugin-config-data/<plugin>.json`; optional `uiSchema` links to RJSF.
  https://demo.signalk.org/documentation/Developing/Plugins/Configuration.html
  Richer plugin UI (configurator panels, embeddable webapps) loads plugin
  React code into the admin UI via Module Federation — i.e. plugin code in
  the host UI, which Dhruva rules out.
  https://unpkg.com/signalk-server@2.30.0/docs/dist/Developing/Plugins/WebApps.html
  WASM plugins returning schema as a JSON string: seen in a search summary
  only (unverified). https://unpkg.com/signalk-server@2.30.0/docs/dist/Developing/Plugins.html
- **Home Assistant** config flows: each step `async_show_form(step_id,
  data_schema, errors)`; labels in `strings.json`; options flows exist. The
  current page shows schemas built with Probatio, not voluptuous.
  https://contributors.home-assistant.io/core/integrations/config-flow/
  Selectors: number (min, max, step, unit, mode slider|box), boolean, select
  (radio ≤5 else dropdown), text, duration, location (map picker), date,
  time, and ~42 in all. https://www.home-assistant.io/docs/blueprint/selectors/
  Lesson: semantic selectors (with a unit) let the host pick the control.
- **VS Code** `contributes.configuration`: JSON Schema subset, enum →
  dropdown, min/max, `order`, Markdown descriptions; complex values fall back
  to "edit in settings.json". https://code.visualstudio.com/api/references/contribution-points
  Views are TreeView data (declarative) or Webviews; webviews only "when
  absolutely necessary". https://code.visualstudio.com/api/ux-guidelines/webviews ,
  https://code.visualstudio.com/api/extension-guides/webview
- **Grafana** panel options: a declarative builder (addNumberInput,
  addSelect, addBooleanSwitch, addSliderInput, addRadio, …), from archived
  v8.4 docs. https://archive.grafana.com/docs/grafana/v8.4/packages_api/data/paneloptionseditorbuilder/
  Panels themselves are React components, and custom editors are code.
  https://grafana.com/developers/plugin-tools/tutorials/build-a-panel-plugin ,
  https://grafana.com/developers/plugin-tools/how-to-guides/panel-plugins/custom-panel-option-editors
- **Adaptive Cards**: JSON cards rendered natively, "Purely declarative - No
  code is needed or allowed"; "Card Authors own the content, Host App owns
  the look and feel". https://learn.microsoft.com/en-us/adaptive-cards/
  Elements: TextBlock, FactSet, ColumnSet, Input.Number/ChoiceSet/Toggle,
  Action.Submit (gathers inputs). https://learn.microsoft.com/en-us/adaptive-cards/authoring-cards/getting-started
  `HostConfig` sets fonts, sizes, colours, spacing on the host side.
  https://learn.microsoft.com/en-us/adaptive-cards/rendering-cards/host-config
  No official Flutter renderer; community `flutter_adaptive_cards_fs`
  (Linux support unverified). https://pub.dev/packages/flutter_adaptive_cards_fs
  This is the closest model to what Dhruva needs.
- **Zed**: extensions are Rust → `wasm32-wasip2`; they add languages,
  debuggers, themes, icon themes, snippets, MCP servers, slash commands.
  https://zed.dev/docs/extensions/developing-extensions ,
  https://docs.rs/zed_extension_api/latest/zed_extension_api/
  Extensions cannot draw UI yet: "In the future, we plan on increasing the
  extension surface to allow you to customize Zed's UI". https://zed.dev/extensions/wit
  Capabilities can be limited by the user. https://zed.dev/docs/extensions/capabilities
- **Figma**: plugin logic in a sandbox with no browser APIs; UI in an iframe
  via `figma.showUI`, talking by postMessage; `themeColors` gives CSS
  variables. https://developers.figma.com/docs/plugins/how-plugins-run/ ,
  https://developers.figma.com/docs/plugins/css-variables/
  Needs a web view: not available in Dhruva's Flutter app without one.
- **Obsidian**: `PluginSettingTab` + `Setting` rows built in `display()`;
  since 1.13 a declarative `getSettingDefinitions()` (toggle, dropdown,
  slider) that Obsidian saves itself. https://docs.obsidian.md/Plugins/User+interface/Settings
  Plugins are not sandboxed. https://obsidian.md/help/plugin-security
  Lesson: even an unsandboxed host moved settings to declarations.

#### What fits Dhruva
Two layers, both plain data from the engine, no plugin code in Dart:
1. **Settings:** JSON Schema subset + small UI hints (the Signal K / VS Code /
   HA pattern), stored by the engine. Unit-aware number fields (like the HA
   number selector) so the app shows nm/kn/° per Dhruva units.
2. **Panels:** an Adaptive-Cards-like tree of a fixed vocabulary, which the
   plugin updates as state (whole tree or by id). The app maps each node to
   a Dhruva widget that reads `DhruvaSizes` and `DhruvaColors`; plugins send
   no pixel sizes and no colours (only roles such as "warning"). The engine
   holds the panel tree, so MCP/headless can show it as text too.

**Proposed vocabulary (small):**
- Layout: `column`, `row` (wraps in Compact/Comfortable), `section` (title),
  `divider`.
- Show: `text` (style: body/caption/heading/warning), `value` (label +
  number + unit; the app formats units and uses instrument size only when
  asked), `facts` (label/value pairs), `table` (columns, rows, ≤ N rows,
  scrolls), `chart` (line/bar series over time or distance, host-drawn, like
  the tide graph), `progress` (fraction or indeterminate + text + Cancel),
  `status` (ok/warning/error line).
- Input: `toggle`, `choice` (radio ≤5 else dropdown, as HA does), `number`
  (min/max/step/unit, slider or box), `text_field`, `date_time`,
  `position` (pick on chart), `file` (pick a file through the host).
- Act: `button` (primary/secondary/danger; sends an event to the plugin),
  `time_slider` (see §4).
- Placement points the host owns: a plugin settings page, a side panel or
  bottom sheet (existing sheet pattern), entries in existing menus, chart
  long-press menu entries, a layer switch in the layers sheet.

**Leave out:** custom painting, images from the plugin (except a fixed
symbol set), free colours/fonts/pixel sizes, web views/HTML, animation
control, toolbars or floating buttons, modal dialogs that steal the screen,
popups or sounds (alarms stay engine-only), anything that applies a route,
alarm or setting change directly: such buttons create a *draft* the user
approves in Dhruva's own UI (CLAUDE.md "What must never happen").

### 3. Drawing a plugin's chart layer

#### How others do it
- **OpenCPN grib_pi** draws everything itself in the host's GL/DC context:
  colour overlay as an RGBA texture the size of the grid (downsampled above
  1024 cells), barbs, isobars, arrows, numbers, particles
  (`plugins/grib_pi/src/grib_overlay_factory.cpp:538-600, 660-700`,
  https://github.com/OpenCPN/OpenCPN/blob/master/plugins/grib_pi/src/grib_overlay_factory.cpp ).
  Cache per layer, cleared on time change (`grib_overlay_factory.cpp:402-414`;
  `grib_overlay_factory.h:53-75`). Colour maps are fixed hex tables
  (`grib_overlay_factory.cpp:959-1047`); isolines use host scheme colours
  (`iso_line.cpp:382`). On a colour-scheme change it only dims its dialog
  (`grib_pi.cpp:830-838`): no night colour maps found (grep only).
  Particles target 20 fps, ~33% of a core (`grib_overlay_factory.cpp:2417-2441`).
- **XyGrib**: colour field drawn into a screen-sized QImage, sampling every
  2 px through interpolated grid values (`src/GriddedPlotter.cpp:406-500`);
  colour maps are text files `value R G B` (`data/colors/colors_wind_kts.txt`,
  `src/DataColors.cpp:29-42`); smooth or stepped (`src/ColorScale.cpp:172-190`);
  isolines by step (`src/GriddedPlotter.cpp:600-665`). https://github.com/opengribs/XyGrib
- **leaflet-velocity / earth**: input is grib2json gridded JSON (header
  `lo1, la1, dx, dy, nx, ny` + data arrays); host-side canvas particles at
  15 fps, speed → index into `colorScale`.
  https://github.com/onaci/leaflet-velocity/blob/master/README.md ,
  `src/js/windy.js:117-179, 414-517`; https://github.com/cambecc/grib2json/blob/master/README.md
- **MapLibre**: `color-relief` colours a gridded DEM by an expression on
  value; `raster-dem` with `custom` encoding can pack any scalar into RGB;
  `heatmap` is point density, not a grid.
  https://github.com/maplibre/maplibre-style-spec/blob/main/src/reference/v8.json (`:643, :955, :8551, :9829`)
- **Freeboard-SK**: wind barbs/arrows from a weather provider on a coarse
  grid; current arrows blue→red; tidal-current time bar.
  https://github.com/SignalK/freeboard-sk (`features/weather-overlays.md:10-50`).
  Its extension API doc offers both `overlays.image` (extension draws
  pixels) and `overlays.data` (host draws from data + a MapLibre style, no
  extension code per frame), with night handled by host dimming or an event
  (`docs/api/plotter-extensions-api.md`, lines as cited by the helper:
  139-150, 1832-1850, 2486-2530; not re-checked by me).

#### Options compared

| | (a) Vector primitives → draw list | (b) Plugin RGBA tiles → PNG path | (c) Gridded data → built-in renderers |
|---|---|---|---|
| Who owns Night | Host, if plugins use colour *roles* mapped to a per-layer palette with Day/Dusk/Night entries. Draw lists only hold indexes (`drawlist.rs:8, 83-85`), so the engine needs a plugin palette range (or plugins limited to S-52 tokens). | Plugin. RGBA bakes colours; breaks "no white" unless the engine remaps (e.g. luminance → red ramp), which ruins colour scales. Main reason against. | Host. Colour ramps are host-defined per quantity with a Night variant (red/dim ramp). |
| Symbol scale / px_per_mm | Fine: list built per px_per_mm (`drawlist.rs:76-82`); barbs and arrows expanded into Lines/Triangles at build time like HPGL (vector design `:159-163`). | Plugin must know px_per_mm and draw text/barbs itself; blurs between zooms (why approach A was rejected, vector design `:71`). | Host draws barbs/arrows/labels at mm sizes per px_per_mm. |
| Cache | Reuse `DrawListCache` (byte-bounded); key adds layer id, data version, time step. | Reuse raster LRU; key adds layer id, time step, mode. PNG encode per tile per mode. | Grid held once per time step (bounded by bytes); derived draw lists / ramp tiles cached as (a)/(b). |
| Animation (time steps) | New lists per step; many items per step for dense fields; plugin call per tile per step. | New tiles per step; plugin renders each. | Cheapest: change the step (or interpolate two grids), host re-renders; particles possible later as an app-side effect fed by the grid. |
| Headless/MCP | Same painter (tiny-skia) already used (`engine.rs:1113-1135`); add the layer's lists. | Easy: composite PNG. | Host renders the same way headless; numbers can also be sampled for MCP text ("wind at point"). |
| Plugin effort | Medium: geometry, labels. | High: a rasteriser in wasm, per-tile calls. | Low: hand over grid + metadata. |
| Generality | Any vector layer: routes, isochrones, polars on chart, AIS-like targets later. | Any picture (radar, satellite). | Only gridded fields. |

**Recommendation:** (c) for weather fields and (a) for everything else, with
(b) held back.
- GRIB plugin: hands the engine typed grids (scalar or u/v vector, lat/lon
  grid, time steps, units). The engine owns renderers: colour ramp tiles,
  isolines (port XyGrib/grib_pi contour code, GPLv3+), barbs, arrows,
  numbers; Night ramps; interpolation between steps. Output goes into the
  raster path (ramps) and draw lists (lines, barbs, labels), so headless
  images match.
- Routing plugin (isochrones, route proposals): (a) — polylines, polygons,
  points with built-in symbols, labels, all with colour roles. A proposed
  route is a draft overlay until approved.
- Draw-list changes needed for (a): a palette for plugin layers (roles ×
  mode) instead of raw colours; arrow/barb as engine-expanded items; cap
  item counts per tile and per layer; ClipOut not available to plugins.
- (b) only later, for inherently raster data, with the engine forcing a
  dimmed/red transform at Night and an explicit "raster overlay" capability.

### 4. Timeline and layer choice in GRIB viewers

- **OpenCPN grib_pi**: control bar with Prev/Next around a forecast-time
  choice, Now, Play, and a slider (`grib_ui_dlg_base.cpp:46-105`); play loops
  on a timer (`grib_ui_dlg.cpp:1257-1294`); settings: loop mode, loop start,
  interpolate, time interval, updates per second (`grib_ui_dlg_base.cpp:1529-1594`).
  Layer checkboxes (wind, gust, pressure, waves, current, rain, cloud) and per-
  type barbs/isobars/arrows/overlay/numbers/particles (`grib_ui_dlg_base.cpp:646-760, 1184-1431`).
- **XyGrib**: toolbar date combo + prev/next (`src/MenuBar.cpp:457-464`); a
  ticked slider strip under the map with per-day colour bands
  (`src/DateChooser.cpp:59-78, 179-215`); animator with speed and loop
  (`src/GribAnimator.cpp:84-90, 279-300`); one exclusive "weather map" choice
  plus toggles for arrows/barbs (`src/MenuBar.cpp:109-155`).
- **PredictWind**: "Tap at different times on the timeline or press play";
  map type from the main menu (Wind, Rain, Wave, Current, …).
  https://help.predictwind.com/en/articles/9016340-predictcurrent-wind-map ,
  https://help.predictwind.com/en/articles/9954516-how-to-use-maps-in-the-predictwind-app
- **Windy**: timeline shows automatically; speed choice kept only for radar
  and satellite (forum staff). https://community.windy.com/topic/25149/how-to-display-the-timeline ,
  https://community.windy.com/topic/26005/bring-back-ability-to-change-forecast-bar-speed .
  Right-side layer picker and step sizes: unverified.
- **qtVlm** (third-party sheet, not vendor): set display time, now, step
  back/forward, step size, animate; shows model run time and display time.
  https://www.starpath.com/qtVlm/qtVlm_toolbar.pdf . Vendor docs not opened (unverified).
- **Freeboard-SK** tidal currents: 24 h bar, drag/click, ±1 h/±6 h, Play, Now
  (`features/weather-overlays.md:33-50`).

**Common pattern → native `time_slider` the plugin drives:** the plugin
declares the steps (list of UTC times, model run time) and optional
interpolation; the host draws one bar along the bottom edge (one per
screen, shared by all time-based layers, and by tides later), with: the
display time in local time (plus "+Nh from now"), Prev/Next step, Now, Play
(loop), and day ticks. Touch-size in Comfortable, slimmer in Compact, from
`DhruvaSizes`. Layer choice lives in the existing layers sheet: one
exclusive colour field plus independent toggles (barbs, isobars, arrows,
numbers), as XyGrib and grib_pi do. The bar never hides a safety strip.

---

# R5. Commercial and closed plugins



Date: 2026-12-21. **Not legal advice.** These are sourced facts plus marked
inferences, to inform the Dhruva plugin design. A lawyer should check the
final licensing text before Dhruva invites closed plugins.

Marks: **(inference)** = my reading, not stated by a source.
**(unverified)** = seen only in a search snippet or second-hand.

Source-code pins (shallow clones, 2026-12-21):

- `bdbcat/o-charts_pi` @ `835fd6129ce56fd6e52962a0d229edbb1e3c7c54`
- `bdbcat/oesenc_pi` @ `8eb5bd6239300de27fc2fa78a226d96eb0eb13d4`
- `bdbcat/s63_pi` @ `b0269a0854dd73e4510884e417fa4a28862472dd`
- `OpenCPN/OpenCPN` @ `bf400eb05242c8f67dd28d99ad17cd5a25032e47`
- `zed-industries/extensions` @ `4bb96184380da86d03147829ac274043c250b41c`
- `torvalds/linux` @ `64d0b2eb8742862beb59c400a33fafcf924f1165`
- `emacs-mirror/emacs` @ `52c7c513bc8d373b9d38b3c0c0a762f029a19d24`
- `gcc-mirror/gcc` @ `bce7e2f91f1dcc0fb569f381da5afdbb8b794996`
- `GNOME/gimp` @ `5c2d4be9bfd9baf563a7412a637ee4280e380fc0`

GPL FAQ: **gnu.org could not be loaded (connection reset), to re-check.**
Quotes below come from a copy of `https://www.gnu.org/licenses/gpl-faq.html`
stamped `$Date: 2024/10/15 21:55:06 $`, kept in Red Hat's `project-ncl/bacon`
offline licence mirror:
<https://github.com/project-ncl/bacon/blob/main/licenses-generator/src/main/resources/offline-license-mirror/www.gnu.org/licenses/gpl-faq.html>
(line numbers below refer to that file).

---

### 1. OpenCPN's paid chart plugins (o-charts, oeSENC, S-63)

#### What the code shows

All three use the same shape: **a GPL plugin that OpenCPN loads as a shared
library, plus a closed helper program that the plugin starts as a separate
process and talks to over a pipe or local socket.** The closed helper holds
the decryption and licence checks.

| Item | Licence | Source |
|---|---|---|
| o-charts_pi plugin | GPL-2.0-or-later | `o-charts_pi/README.md:19-21`, `COPYING` |
| `oexserverd` helper + `libsgl*` dongle libs | closed, "Re-distribution of these items is allowed." | `o-charts_pi/README.md:23-24` |
| oesenc_pi plugin | GPL-2.0-or-later | `oesenc_pi/README.md:59-61`, header of `src/oesenc_pi.cpp:1-24` |
| `oeserverd` helper + `libsgl*` | closed, redistribution allowed | `oesenc_pi/README.md:63-64` |
| s63_pi plugin | GPL-2.0-or-later | `s63_pi/COPYING`, header of `src/s63_pi.cpp` |
| `OCPNsenc` helper | closed, redistribution allowed | `s63_pi/README:30` |
| OpenCPN plugin API header `ocpn_plugin.h` | GPL-2.0-or-later | `OpenCPN/include/ocpn_plugin.h:5-7` |

Where the helper is started and how they talk:

- o-charts_pi starts `oexserverd` with `wxExecute(cmds, wxEXEC_ASYNC)` on
  Linux/macOS (`o-charts_pi/src/o-charts_pi.cpp:2944-2945`, log line
  "starting oexserverd utility"); on Windows it is launched in a Job Object
  with a named-pipe name `OCPN%04d` (`o-charts_pi.cpp:2924-2934`).
- The plugin connects to the helper over a local Unix socket named
  `com.opencpn.ocharts_pi` (`o-charts_pi/src/oernc_inStream.cpp:164-173`,
  `connect()` at `:209-213`), with FIFO fallback at `/tmp/OCPN_PIPEX`
  (`src/oernc_inStream.h:99`).
- The messages are small and plain: a command byte, a FIFO name, a chart
  file name and a key (`struct rnc_fifo_msg`, `src/oernc_inStream.h:92-97`);
  commands such as `CMD_OPEN_RNC`, `CMD_TEST_AVAIL`, `CMD_EXIT`
  (`:101-110`). The plugin then reads the chart payload back over the same stream
  (`readPayload`, `oernc_inStream.cpp:224-231`); that this payload is the
  decrypted chart is **(inference)** from the design (key sent, bytes back).
- oesenc_pi does the same with `oeserverd`: `wxExecute(cmds, flags)` at
  `oesenc_pi/src/oesenc_pi.cpp:3309-3310`; the prebuilt binaries are only
  installed, never built (`oesenc_pi/libs/oeserverd/CMakeLists.txt:1-3`
  "Install the pre-compiled oeserverd DRM module").
- s63_pi locates and runs `OCPNsenc` (`s63_pi/src/s63_pi.cpp:380-399`,
  `:502`).

The S-63 user manual describes the plugin as one that "connects to a 'black
box' helper application"
(<https://rasbats.github.io/opencpn-plugins-manual/s63_vector_charts/0.1/s63_vector_charts.html>).

#### Why it is seen as GPL-safe

- No written legal reasoning from the authors or o-charts.org was found.
  The READMEs only state the split (above).
- Cruisers Forum threads were **not loadable** (HTTP 403). A search snippet
  attributes to bdbcat (Dave Register), 2010, that all OpenCPN plugins are
  open source, that a closed `emon.exe` binary could also be hosted, and that
  plugins are "a gray area"; and a 2012 post that the API part must be GPL
  but the ABI need not be **(unverified)**:
  <https://www.cruisersforum.com/forums/f134/opencpn-plugin-development-43472-2.html>.
- Distros treat the result as mixed: Mageia ships the oesenc plugin in its
  "nonfree" repository because it contains a proprietary binary
  **(unverified, search snippet)**:
  <https://madb.mageia.org/package/show/application/0/release/8/name/opencpn-oesenc-plugin>.
- **(inference)** The pattern fits the GPL FAQ test in §3: the part that is
  dynamically linked into OpenCPN (the plugin `.so`) is GPL; the closed part
  is a separate program reached by exec + socket with simple messages
  (file name in, bytes out), which the FAQ says "normally" stays a separate
  program. It also only works because bdbcat holds the copyright in both
  parts and wrote the protocol for this purpose.

---

### 2. Zed editor

- Zed app: `license = "GPL-3.0-or-later"` (`zed-industries/zed`
  `crates/zed/Cargo.toml:7`, main @ `424843ec7fd8`).
- Extension API crate `zed_extension_api`: `license = "Apache-2.0"`
  (`crates/extension_api/Cargo.toml:11`). The crate holds a `wit/`
  directory (WebAssembly interface types) and the registry ships "the
  resulting binary produced from your extension code" (docs page below),
  i.e. extensions are wasm components **(inference from the `wit/` dir)**.
- Registry rule: "Your extension repository must include an accepted
  license" (`zed-industries/extensions/CONTRIBUTING.md:12`). CI checks the
  licence text (`src/lib/license.js`; test fixtures list Apache-2.0,
  BSD-2/3, CC-BY-4.0, GPL-3.0, LGPL-3.0, MIT, Unlicense, zlib in
  `src/lib/test-licenses/utilities.js:6-47`).
- Accepted list on the docs page: Apache 2.0, BSD 2-Clause, BSD 3-Clause,
  CC BY 4.0, GNU GPLv3, GNU LGPLv3, MIT, Unlicense, zlib
  (<https://zed.dev/docs/extensions/publishing/license-requirements>).
- Stated reason: "to distribute the resulting binary produced from your
  extension code to our users" (same page). So the rule is about Zed's own
  right to redistribute, not a GPL argument.
- Scope: it "does not apply to any tools your extension may download or
  interact with", e.g. language servers (same page). **(inference)** So a
  closed language server, run as a separate process and talked to over LSP,
  is fine in Zed's eyes; the wasm glue must be open.
- No Zed statement on closed or paid wasm extensions was found. The docs
  page gives no legal reasoning about its GPL host vs Apache API. Issue
  `zed-industries/extensions#1645` is a theme-copying dispute, not about
  closed extensions.
- **(inference)** Zed Industries can set any rule because it controls its
  own registry and (via its CLA, <https://zed.dev/cla>, not read) its
  copyright. Dhruva cannot rely on the second point (see §3,
  LinkingOverControlledInterface).

---

### 3. FSF positions (GPL FAQ)

| Entry | Short quote | Line |
|---|---|---|
| #MereAggregation | criterion depends on "the mechanism of communication" and "the semantics" | 2184 |
| #MereAggregation | pipes, sockets and command-line arguments are "normally used between two separate programs" | 2184 |
| #MereAggregation | "exchanging complex internal data structures" can make them one program | 2184 |
| #MereAggregation | where the line falls "is a legal question, which ultimately judges will decide" | 2184 |
| #AggregateContainers | containers do not change the analysis | 2217 |
| #GPLPlugins | "It depends on how the main program invokes its plug-ins." | 1988 |
| #GPLPlugins | dynamically linked plug-ins that "make function calls to each other and share data structures" form one program | 1988 |
| #GPLPlugins | "simple fork and exec" without intimate communication: "a separate program" | 1988 |
| #GPLPlugins | shared memory with complex data structures is "pretty much equivalent to dynamic linking" | 1988 |
| #GPLAndPlugins | a separate main program "makes no requirements for the plug-ins" | 2013 |
| #GPLPluginsInNF | fix for a GPL plug-in in a nonfree host: "adding an exception to your plug-in's license" | 2030 |
| #NFUseGPLPlugins | if separate works, "the license of the plug-in makes no requirements about the main program" | 2049 |
| #IfInterpreterIsGPL | "The interpreted program, to the interpreter, is just data" | 1900 |
| #IfInterpreterIsGPL | with "bindings", the program "is effectively linked to the facilities it uses" | 1900 |
| #LinkingOverControlledInterface | sample exception for "independent modules that communicate with ABC solely through the ABCDEF interface" | 2111 |
| #LinkingOverControlledInterface | "Only the copyright holders for the program can legally authorize this exception." | 2111 |
| #LinkingOverControlledInterface | for other authors' GPL code "you cannot authorize the exception for them" | 2111 |

Notes:

- The FAQ is the FSF's view, not law; it says so itself at #MereAggregation.
- **(inference)** For Dhruva, #LinkingOverControlledInterface confirms the
  task brief: an exception would need consent from every OpenCPN author
  whose code was ported, so it is not available.
- **(inference)** #IfInterpreterIsGPL is the closest FAQ entry to a wasm
  runtime. A wasm guest is "data" to the runtime, but the WIT imports are
  "bindings" to host facilities. If the code behind those bindings is GPL
  and runs in the same process, the FSF reading points toward "linked".
- Wasm or sandbox commentary: the GPL FAQ copy has no mention of
  WebAssembly, wasm or sandbox (grep, 0 hits). No FSF, SFLC or FSFE
  statement on wasm plugins was found **(unverified that none exists)**.
- The Linux Foundation report "WebAssembly (Wasm) for Legal Professionals"
  (Armijn Hemel, Dec 2022) says derivative-work status needs a look at how code
  interacts, "which methods are imported and exported", and that "no blanket statement can be given"
  (p. 11):
  <https://project.linuxfoundation.org/hubfs/LF%20Research/Web%20Assembly%20for%20Legal%20Professionals%20-%20Report.pdf>.

---

### 4. Other precedents (most relevant five)

#### 4.1 GIMP: separate-process plug-ins, written position (closest match)

- GIMP plug-ins run as separate programs talking to the core over the
  "procedural database (pdb) serial protocol". GIMP's `LICENSE` says that a
  program using libgimp or another implementation of that protocol is, in
  "the GIMP developers' position", a "mere aggregation", so plug-ins do
  "not automatically assume" the GPL (`GNOME/gimp/LICENSE:6-22`,
  GitHub mirror <https://github.com/GNOME/gimp/blob/master/LICENSE>).
- `libgimp` and the other client libraries are LGPL (`LICENSE:24-26`).
- **(inference)** This is a stated *interpretation* (that the GPL does not
  reach the plug-in), not an exception. Dhruva could publish a similar
  interpretation for its own code, but it cannot bind the OpenCPN authors.

#### 4.2 WordPress themes: code in-process must be GPL, art/CSS may not

- WordPress (2009, Matt Mullenweg, opinion by James Vasile of SFLC): PHP in themes "must be GPL"; artwork and CSS "are not
  required" to be. Reason given: the theme is "combined with the WordPress code in
  memory to be processed by PHP"
  (<https://wordpress.org/news/2009/07/themes-are-gpl-too/>).
- This is why "split licence" premium themes exist: GPL PHP, proprietary
  CSS/images.
- **(inference)** Supports shape (c): assets and data may carry any licence;
  code running in the host's memory and calling its functions is treated as
  combined.

#### 4.3 Linux kernel: technical gate plus a user-space carve-out

- `MODULE_LICENSE("Proprietary")` modules taint the kernel, and the loader "refuses to link such
  modules" against symbols exported with `EXPORT_SYMBOL_GPL()`
  (`Documentation/process/license-rules.rst:476-486`).
- The Linux-syscall-note: user programs that use "normal system calls" are
  "merely considered normal use of the kernel" and not derived works
  (`LICENSES/exceptions/Linux-syscall-note`).
- The FSF says a nonfree Linux driver is a violation (#NonfreeDriverKernelLinux,
  FAQ line 2097).
- **(inference)** Shows the line drawn at the process boundary: a stable,
  general message interface (syscalls) is safe; in-process linking is not.

#### 4.4 Emacs and GCC: the host refuses non-GPL-compatible in-process plugins

- Emacs modules must export `plugin_is_GPL_compatible`; "Emacs will signal
  an error" otherwise (`emacs/doc/lispref/internals.texi:1393-1400`).
- GCC plugins: without that symbol GCC stops with "plugin ... is not
  licensed under a GPL-compatible license" (`gcc/doc/plugins.texi:68-88`).
- **(inference)** The FSF's own hosts treat dynamically loaded, in-process
  plugins as part of the program. A closed in-process plugin is the case the
  FSF would most likely object to.

#### 4.5 Dual licensing (MySQL, Qt): not available to Dhruva

- These sell a commercial licence as an alternative to the GPL. That needs
  one owner of all the copyright. **(inference)** Dhruva ports
  GPL-2.0-or-later OpenCPN code from many authors, so like the exception
  route (§3, #LinkingOverControlledInterface), it is closed off. No source
  fetched for MySQL/Qt terms here.

---

### 5. Practical conclusion (not legal advice)

Risk is about whether a court (or a GPL copyright holder: Dhruva
contributors, or ported OpenCPN authors) would see Dhruva + plugin as one
combined work.

#### (a) Closed separate program or web service, reached over a network or IPC protocol — **Low risk**

- Sources: #MereAggregation (pipes, sockets "normally" separate programs),
  #GPLPlugins (fork/exec without intimate communication is "a separate
  program"), GIMP `LICENSE:16-22`, the o-charts helpers (§1), Zed's
  exemption for external tools (§2), Linux-syscall-note.
- Conditions: keep the protocol generic and documented (simple requests,
  plain results such as GRIB, routes, polars), not Dhruva's internal
  structures. A web service is not distributed to users at all, so GPL
  copyleft (which turns on distribution) is not triggered; Dhruva is
  GPL-3.0, not AGPL **(inference)**.
- The wasm glue plugin that calls the service can be open (any GPL-compatible
  licence), as in Zed and o-charts.

#### (b) Closed wasm component using only a generic, documented, message-based API — **Medium risk (grey area)**

- For: the guest has its own memory, the WIT/SDK are Apache-2.0 OR MIT,
  values are copied, and the plugin host is a separate process from the
  engine.
- Against: the guest still runs inside the plugin-host process and makes
  function calls through bindings. #GPLPlugins treats function calls plus
  shared data structures as one program; #IfInterpreterIsGPL treats bindings
  to GPL facilities as linking; the Emacs/GCC gates show the FSF's view of
  in-process plugins. No FSF/SFLC ruling on wasm exists that I found; the LF
  report says no blanket answer can be given.
- **(inference)** Ways to lower the risk, without an exception:
  1. Make the plugin-host process itself contain no GPL code (only the
     Apache/MIT runtime, e.g. Wasmtime, plus Apache-2.0 OR MIT host glue),
     and have it talk to the GPL engine only by simple, documented
     messages. Then the closed guest is in-process only with permissive
     code, and the GPL engine is a separate program (GIMP-style).
  2. Keep messages "arm's length": positions, routes, grids, drawing
     commands; never engine-internal structs.
  3. Publish a GIMP-style statement of the project's interpretation (for
     Dhruva's own code only).
  4. Let users install closed plugins themselves; don't bundle them with
     Dhruva builds (then they're at most an aggregate on distribution;
     #MereAggregation).

#### (c) Data-only add-ons (polars, chart data, colour tables, symbol sets) — **Very low risk**

- #IfInterpreterIsGPL: the GPL "cannot limit what data you use the
  interpreter on". WordPress/SFLC: artwork and CSS need not be GPL. GIMP:
  brushes, patterns and similar data sit under separate (CC) licences
  (`LICENSE:28-32`). The o-charts business itself sells chart data.
- Caveat **(inference)**: data that is really code (scripts, expressions run
  by the engine with bindings) falls back to (b).

#### Summary table

| Shape | Risk | Key sources |
|---|---|---|
| (a) closed service / separate program over generic protocol | Low | FAQ #MereAggregation, #GPLPlugins; GIMP LICENSE; o-charts_pi |
| (b) closed wasm guest, generic message API | Medium (grey) | FAQ #GPLPlugins, #IfInterpreterIsGPL; Emacs/GCC gates; LF Wasm report |
| (b) with permissive-only plugin-host process | Low–Medium (inference) | same, plus GIMP model |
| (c) data-only add-ons | Very low | FAQ #IfInterpreterIsGPL; WordPress/SFLC; GIMP LICENSE |
| Exception or dual licence | Not available | FAQ #LinkingOverControlledInterface |

### Still to check

- gnu.org GPL FAQ live copy (newer than 2024-10-15?).
- Cruisers Forum posts by bdbcat (403 here).
- o-charts.org FAQ: not found (guessed URL gave 404), to re-check.
- Whether Zed has said anything about closed/paid extensions.
- A lawyer's view on (b), especially the permissive plugin-host idea.
