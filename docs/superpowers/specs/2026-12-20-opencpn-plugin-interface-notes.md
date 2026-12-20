<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# OpenCPN's plugin interface: notes for Dhruva's plugin system

Date: 2026-12-20. Status: research note, not a design. Input to the plugin stage
(plugins are WebAssembly; weather and routing will be plugins).

Checked against the real header `opencpn-libs/api-22/ocpn_plugin.h` (API 1.22) and the
weather_routing_pi plugin (its `src/`, `.circleci/config.yml`, `ci/`, `cmake/`). Line
numbers below refer to those files.

## Corrections to what we assumed

| Claim | Verdict | Evidence |
|---|---|---|
| "Since 5.8, plugins subscribe to NMEA 2000 / Signal K through a listener API" | Partly. The API is real; the release number is not in the header. | `GetListener` is absent from api-16 and api-17. It first appears in api-18 (`api-18/ocpn_plugin.h:1677`) with NMEA2000, NMEA0183, Signal K and nav-data ids. `PluginMsgId` comes in api-19. No `@since` note or OpenCPN release number on it. Say "API 1.18". |
| "Plugin messages are a JSON message bus" | Partly wrong. The API passes two strings. JSON is a convention. | `SetPluginMessage(wxString &message_id, wxString &message_body)` (`:1807`). Weather routing parses and builds JSON itself (`weather_routing_pi.cpp:446-478`, `WeatherDataProvider.cpp:171-176`, `RouteMapOverlay.cpp:2398`). No schema; it checks `GribVersionMajor/Minor` by hand. Replies are separate messages kept in a global. |
| "The catalogue carries builds for Windows, macOS, Flatpak, Debian, Raspberry Pi, Android" | Roughly right. | CI builds Debian trixie and bookworm, Ubuntu jammy and noble, bookworm arm64, Flatpak x86_64 and aarch64, Windows x86 and x64, macOS universal, Android arm64 (`.circleci/config.yml:449-470, 476-480, 397`). 11 files per version in the catalogue. No "Raspberry Pi" or armhf job: Pi users get the arm64 build. |
| "Plugins run in-process with full access; one crash takes OpenCPN down" | Correct. | A plugin is a native shared library exporting `create_pi` / `destroy_pi` (`weather_routing_pi.cpp:111-115`). It gets raw `wxWindow*`, `wxFileConfig*`, `wxAuiManager*`. No sandbox or crash isolation in the header or the plugin. Flatpak confines the whole app, not the plugin. |

## How the interface works

1. A plugin is a native shared library loaded in-process. It returns a subclass of `opencpn_plugin`.
2. Version negotiation: the host defines `API_VERSION_MAJOR 1` / `MINOR 22` (`:74-75`). The plugin reports the version it was built for (`GetAPIVersionMajor/Minor`, `:1355-1369`). The host builds the matching versioned base class (up to `opencpn_plugin_122`). New hosts run old plugins.
3. `Init()` returns a bit mask of 24 `WANTS_*` / `USES_*` flags. The host calls only what the plugin asked for.
4. Callbacks: Init, DeInit, LateInit, RenderOverlay and RenderGLOverlay (multi-canvas versions too), SetPositionFix, SetCursorLatLon, SetNMEASentence, SetAISSentence, SetPluginMessage, tool and context-menu callbacks, preferences, colour scheme, mouse, keyboard, viewport.
5. Host functions: add tools and context-menu items, refresh, chart/pixel conversion, route and waypoint add, update, delete and query, active route GUID, send plugin message, push NMEA buffer, jump to position, AIS target array, colours, fonts, data and config paths.
6. Data in (API 1.18+): `GetListener(Id, wxEventType, wxEvtHandler*)` for NMEA 2000 (by PGN), NMEA 0183 (by sentence), Signal K, nav data and (1.19+) plugin messages.
7. Charts: plugins can add chart types (`PlugInChartBase`, GL and Extended variants) and query S-57 objects at a position (`WANTS_VECTOR_CHART_OBJECT_INFO`).
8. GUI is wxWidgets throughout (about 410 wx type uses in the header): dialogs, panels, `wxAuiManager`, the canvas window, a `wxFileConfig`. Drawing is `wxDC` or OpenGL.
9. Distribution is per-platform binaries, because each needs the right wxWidgets and C++ ABI.
10. There are no permissions and no isolation. Plugins are trusted.

## What Dhruva should copy

- **Capability flags.** A plugin declares what it needs and the host grants only that. It also fits the rule that an AI or plugin change is a draft that waits for approval.
- **Subscribe by data type.** The host pushes events (position, active route). No polling. This matches how the engine already gets position.
- **Version negotiation.** Each plugin says which API version it was built for. A newer host still runs it.
- **Typed, versioned messages** between plugins. OpenCPN's free-string messages with hand-made version checks are the weak spot.

## What Dhruva cannot copy

OpenCPN plugins draw their own windows and overlays because they share a process and a toolkit with the host. A WebAssembly plugin is walled off, and Dhruva's UI is Flutter. So Dhruva needs a small host interface that a plugin asks through, for example:

- draw these lines, shapes and labels on the chart;
- show this panel of text, numbers and buttons;
- add this entry to the menu.

The Rust engine and the Flutter app do the drawing. This is less powerful than OpenCPN but safe and the same on every platform. It also keeps the chart-fills-the-screen look, since plugins cannot add their own toolbars.

## Open questions for the design

- Which capabilities exist, and which need the user's yes at install time?
- Safety logic (anchor alarm, route following) stays in the engine and never in a plugin. How does a plugin offer a route without changing the active one? (Draft route, user approves.)
- Message format between plugins (for example GRIB data to routing): typed and versioned from the start.
- Plugin crash or hang: the engine must keep running and alarms must keep working.
