# What shows on the chart: groups, overlays and "Charts here" — design

Date: 2026-12-21. Status: approved by the user (2026-12-21); layer order
changed by the user the same day ("Layer order" below). Issue #20.
Replaces the draft `2026-12-21-auto-chart-groups-design.md`; everything
the user decided there is kept here. Builds on chart groups and quilting
(`2026-12-20-chart-groups-and-quilting-design.md`, PR #5) and on tides
(PR #26, `TidesLayerSwitch`).

Calls marked "(my call)" were made by the designer, not the user.

## Why

A sailor needs one place to choose what the chart shows, without menus or
small icons:

- **Which charts.** People keep charts in one folder per source or area
  (KAPs, ENCs, MBTiles packs, satellite tiles). Today each group is made by
  hand. Dhruva should make a group per chart folder on its own (issue #20).
- **Satellite or OSM imagery to check the charts.** In the user's words:
  for "reefs and shallows the chart doesn't show well. satellite imagery is
  usually newer. So i can also see if the charts make sense". The official
  charts stay on top (the user's later choice, "Layer order" below). To
  compare, switch the chart off for the session in "Charts here" and the
  imagery under it shows.
- **Switching one chart off for a quick check**, without hiding it for
  good in Settings.
- **Overlays** such as tides (now), and later AIS or a grid, switched on
  and off in the same place.

Goals:
- One sheet, opened from the group button, holds all of these choices.
- Groups appear with no setup and follow the chart folders.
- One fixed layer order, with the official charts always on top of tile
  packs.
- Group keys 0-9 never change meaning as you pan.

Non-goals:
- See-through packs, or a flick or swipe between pack and chart. The user
  chose "replicate how opencpn does it"; OpenCPN has no pack opacity
  setting, only the tile's own alpha (`gui/src/mbtiles/mbtiles.cpp:742-744`).
- A piano bar along the bottom of the chart. The user chose the group sheet.
- Picking a reference chart or a single-chart mode from the list (what a
  piano click does in OpenCPN, `gui/src/chcanv.cpp:14649`, `14682`).
- OpenCPN "layers": read-only GPX files of waypoints, routes and tracks
  (`gui/include/gui/layer.h:38-44`, loaded at `gui/src/ocpn_frame.cpp:4789-4792`).
  GPX import is planned for stage 3.
- Grouping by chart kind, scale or area; editing auto groups.

Anti-goals:
- A blank chart because of a group, or because a chart was switched off.
- Hundreds of groups from one ENC download.
- Group keys that shift as you pan.
- A switch that survives a restart without the user knowing (session
  choices are kept in memory only).
- Any effect on alarms, route following or the Boat GPS rule. These do
  not look at groups, packs or overlays, and this design does not touch
  them.

## What OpenCPN does (read from source)

OpenCPN commit `bf400eb` (2026-12-20). Paths are under the repo root.

Groups:
- A group is only ever made by hand: "New Chart Group"
  (`gui/src/options.cpp:9253-9269`), copied in options
  (`gui/src/options.cpp:8968-8973`), or loaded from config
  (`gui/src/navutil.cpp:1576-1616`). A search of the whole repository for
  `m_group_name =` and `GroupArray->Add` finds nothing else. So automatic
  groups are new ground, not a port.
- After a scan, `ScrubGroupArray` drops group elements that match no
  chart, but keeps the group, even if empty
  (`gui/src/ocpn_frame.cpp:4382-4425`).
- Switching to an empty group falls back to "All Active Charts" with a
  message (`gui/src/chcanv.cpp:1329-1332`, `1396-1402`).
- Keys 0-9 pick group 0-9 (`gui/src/chcanv.cpp:3030-3031`); a number past
  the last group means "All" (`gui/src/chcanv.cpp:1324`).
- The canvas menu lists every group, with no check of the view
  (`gui/src/canvas_menu.cpp:604-616`).

The piano (OpenCPN's chart bar):
- In quilt mode its keys are the quilt's "extended stack"
  (`gui/src/chcanv.cpp:14788-14789`). That is every chart under the view
  centre (`gui/src/quilt.cpp:1336-1342`), plus charts elsewhere on screen
  whose scale suits the zoom (`gui/src/quilt.cpp:1555-1603`). It follows the
  active group (`gui/src/chcanv.cpp:1459`).
- Keys are sorted by scale (`gui/src/piano.cpp:679`). Colours show the
  kind: raster, vector, MBTiles, CM93. A darker shade marks a chart in use
  (`gui/src/piano.cpp:136-163`, `540-566`).
- Right-click offers "Hide This Chart" or "Show This Chart"
  (`gui/src/chcanv.cpp:14919-14924`). Hide is offered only when more than
  one chart is under the view centre (`gui/src/chcanv.cpp:14922`). The
  list (`m_quilt_noshow_index_array`, `gui/src/chcanv.cpp:14998-15010`)
  is kept only in memory: never saved, and not cleared on a group change.
- A click on an MBTiles key turns that pack on or off
  (`gui/src/chcanv.cpp:14614-14631`).

MBTiles packs:
- Drawn after all other charts, on top of them: `RenderCharts`, then
  `RenderS57TextOverlay`, then `RenderMBTilesOverlay`
  (`gui/src/gl_chart_canvas.cpp:4300-4312`).
- Two passes: packs whose metadata says `type=overlay` go last
  (`gui/src/gl_chart_canvas.cpp:4670-4684`, type read at
  `gui/src/mbtiles/mbtiles.cpp:575-580`). Within a pass the most detailed
  pack is drawn last, so it is on top (`gui/src/gl_chart_canvas.cpp:4674-4683`).
- A pack starts off (in the no-show list) unless it sits in a folder whose
  path contains "basemap", or the active group holds only packs and the
  file is 5000 MB or less
  (`gui/src/gl_chart_canvas.cpp:4565-4587`, `gui/src/chartdb.cpp:1370`;
  "only packs" is `CheckExclusiveTileGroup`, `gui/src/chartdb.cpp:1801-1838`).
  Once the user has clicked a pack, that choice holds
  (`m_tile_yesshow_index_array`, `gui/src/chcanv.cpp:14631`).
- A "basemap" pack stops drawing when zoomed in more than 4 times past its
  own scale, so vector charts show through
  (`gui/src/gl_chart_canvas.cpp:4565-4574`; the factor is
  `g_tile_basemap_zoom_factor = 4.0`, `model/src/config_vars.cpp:141`).
- Packs dim to 0.8 at Dusk and 0.3 at Night
  (`gui/src/mbtiles/mbtiles.cpp:790-800`).

## What Dhruva does today

- Groups: `chart_groups` table, active id under `chart_group_active`;
  `quilt::in_group` matches by path parts. The group button
  (`app/lib/map/group_button.dart`, layers icon) opens `showGroupSheet`:
  All charts plus the groups. Keys 0-9 in `chart_screen.dart` `_onKey`.
- Hiding: Settings → "Show or hide charts" (`set_chart_hidden`) hides a
  chart for good. Hidden charts are filtered out in `Quilt::new`
  (`crates/dhruva-charts/src/quilt.rs:126-131`).
- Draw order: one raster `TileLayer` (base maps, KAPs and packs), then
  `VectorChartLayer` (ENCs) above it (`app/lib/map/chart_screen.dart:896-912`).
  `Quilt::select` sorts everything by scale, so a coarse pack draws under a
  detailed KAP, but a detailed pack draws over a coarse KAP
  (`crates/dhruva-charts/src/quilt.rs:230-290`). Ruling R22
  (`docs/superpowers/plans/2026-12-20-vector-charts-s57-decisions.md:42`)
  made packs an underlay below vector charts. This design keeps R22 and
  extends it to KAPs: packs are always under every official chart.
- Packs dim to a quarter at Night only (`crates/dhruva-charts/src/mbtiles.rs:301-315`).
- Tides: `TidesLayerSwitch` (`app/lib/tides/tides_layer_switch.dart`) is a
  `SwitchListTile` in the chart Menu (`_openMenu` in `chart_screen.dart`).
  It writes only `TidePrefs.layerOn`, which is saved in a file.

## Approaches considered

Where the choices live (the user picked A):
- **A. One sheet for everything you see**, opened by the group button:
  Groups, Overlays, Charts here. Tides moves there. **Chosen.** One place
  for "what's on the chart", and the button's layers icon already says so.
  Cost: a long sheet that scrolls.
- B. Overlays stay in the Menu; the group sheet holds groups and charts.
  Smallest change, but "what's on the chart" is split across two buttons.
- C. Two tabs, "Charts" and "Overlays". Each tab is short, but an overlay
  costs an extra tap and the second tab is easy to miss.

How auto groups are kept (my call):
- **Derive them from the folders and the scan, never store them.**
  **Chosen.** A folder that goes away takes its group with it.
- Store them as ordinary groups and sync on each scan. Rejected: the sync
  can go wrong, and an auto name could clash with a unique hand-made name.
- A one-off "Make groups from folders" button. Rejected: the groups would
  not follow later folder changes.

Where the session on/off list lives (my call):
- **In the Rust engine's memory.** **Chosen.** The quilt that picks the
  charts for each tile is in Rust, and chart logic stays out of Dart.
- In Dart, filtering tiles. Rejected: Dart cannot remove one chart from a
  tile the engine already drew.

## Design

### The sheet

The group button opens one bottom sheet with three parts, in this order
(the order is my call: "Charts here" can be long, so it goes last):

```
 Groups
   0  All charts                                    ✓
   1  Passage                      (hand-made)
   2  Bahamas                      (hand-made)
   ── From chart folders ──
   3  KAP
   4  Satellite                    No charts here   (greyed)
 Overlays
   Tides                                           [on ]
 Charts here
   US5FL4EC   vector   1:12,000                   [on ]
   Abaco sat  pack     1:8,000                    [off]
   11462      KAP      1:80,000      Hidden in Settings
```

- Picking a group closes the sheet, as today. Overlay and chart switches
  do not close it, so you can try a few things (my call).
- The sheet is at most about half the screen high, in both sizes and in
  landscape, so the chart stays in view while you switch things. It
  scrolls inside that height. Rows are built lazily (`ListView.builder`),
  since "Charts here" has no fixed length. (My calls.)
- Both sizes: rows use `DhruvaSizes.of(context).sheetRow` (56 in
  Comfortable, 44 in Compact), so every tap target is at least 44 px, and
  at least 48 px in Comfortable. Switches are whole-row targets
  (`SwitchListTile`). If a new size is needed (for example a section
  heading), it goes into `DhruvaSizes` with both values.
- **A chart or pack switched off shows on the chart screen**, not only in
  the sheet, because the sheet is closed most of the time. While any
  chart or pack is switched off this session, the group button carries a
  mark and its tooltip says "Some charts switched off". The sheet then
  has a "Switch all back on" row at the top of "Charts here". (My call,
  from review: otherwise a chart switched off where two overlapped could
  leave only the base map elsewhere, with nothing to say why.)
- Night: the sheet uses the theme, so it is red on black, with no white.
  Greyed rows use the theme's disabled colour, which is a dim red at Night.
  Kind and scale are shown as text, not as OpenCPN's blue, green and violet
  colours, so they read at Night (my call).
- On Linux, where keys 0-9 work, each group row shows its key, in both
  Compact and Comfortable (my call).

### Groups

#### Order, keys and greying
Decided by the user:
- The list is All charts, then the hand-made groups, then "From chart
  folders" with the auto groups.
- 0 is All charts; 1-9 go through the hand-made groups first, then the
  auto groups, in list order. Groups past the ninth are picked from the
  sheet only. A key past the last group does nothing, as today.
- Groups with no chart in view are shown **greyed, with "No charts
  here", and can still be picked**. The list order and keys 1-9 never
  change as you pan.

My calls:
- "In view" means the group has a chart **that is on** at the view centre:
  `group_covers(id, centre)`, changed so it skips charts and packs
  switched off this session. Today it checks only bounds and the Settings
  hidden set (`engine.rs:1326-1345`), so it would say "covered" over a
  chart that draws nothing. The same check drives the
  "No charts in X cover this area" message.
- Picking a greyed group switches to it. The message shows, and the base
  map still draws. The active group never changes on its own because of
  the view.
- Greying is worked out when the sheet opens and again after each switch
  in the sheet.

#### Automatic groups, one per chart folder
Decided by the user:
- Every folder in `chart_dirs()` gets a group, whether it was added in
  Settings or is a default from `EngineConfig`.
- Each folder directly inside a chart folder that holds charts (at any
  depth below it) gets a group too. Never deeper than one level.
- A chart folder with more than 10 such subfolders gets only its own
  group. This stops a NOAA ENC download
  (`<CELL>/ENC_ROOT/<CELL>/<CELL>.000`) or a `BSB_ROOT` of RNCs from making
  hundreds of groups.
- Auto groups cannot be renamed, edited or deleted one by one.
- One switch on Settings → Chart groups, "Make a group for each chart
  folder", on by default, turns them all on and off.
- Each auto group has "Copy to my groups", which makes an editable
  hand-made group with the same folder.

My calls:
- Only scanned charts count, hidden or not. Base maps do not count. A
  folder with no such chart gets no group.
- Groups are not merged when they show the same charts as another group
  or as All charts. With one chart folder you get one group equal to All
  charts; that is harmless. Only the same path given twice makes one group.
- Symlinks: the scan visits each real folder once (`walk` in
  `catalog.rs`, by `fs::canonicalize`). A chart keeps the path of the
  chart folder that reached it first, in `chart_dirs()` order. Membership
  is by path (`quilt::in_group`). So a later folder that reaches the same
  charts only through a link gets fewer charts, or none, and then no group.
- Each auto group is a group with one element: the folder path, no
  exclusions. So it uses the same membership rule as hand-made groups.
- Id: `auto:` plus the folder's normalised path. It is stable across
  restarts, so the active auto group is saved under `chart_group_active`
  like any other. A path that is not valid UTF-8 is carried lossily, as
  paths already are over the bridge.
- Name: the folder's last path part, e.g. `KAP`. A folder with no last
  part (`/`, a drive root) is named by its full path. If two auto groups
  would get the same name, the parent's name goes in front
  (`Bahamas/KAP`, `Maine/KAP`), adding parts until they differ.
- Order: the order of `chart_dirs()`. Under each chart folder its own
  group comes first, then its subfolders by name.
- The setting key for the switch is `chart_groups_auto`; no new table.
  Turning the switch off while an auto group is active switches to All
  charts and saves that. While it is off, a saved `auto:` id is ignored
  at start.
- "Copy to my groups" when the name is taken (hand-made names are unique
  ignoring case, `store.rs`) names the copy "KAP 2", "KAP 3" and so on.
  A hand-made group may share a name with an auto group; the section
  heading tells them apart.

#### How auto groups update (my calls)
- They are rebuilt every time a scan is installed. Today there are two
  install sites: `first_scan` and `set_chart_dirs` (`engine.rs:1166`,
  `1594`). The rebuild and the check of the active group happen in the
  same step, so no tile draws with a stale group.
- Before the first scan ends, the chart set is empty, so nothing draws
  either way. Meanwhile the engine keeps a saved `auto:` id as active,
  named by the folder's last part, so the group button shows a name from
  the start. Today `_readGroups` would show an unknown id as All charts.
  If the scan then finds a name clash, the name gains its parent part
  (`KAP` becomes `Bahamas/KAP`); that small change is accepted.
- After each scan the engine checks the active auto group:
  - **Gone for good**: the folder left `chart_dirs()`, or it scanned with
    no error and holds no chart, or it is a subfolder now cut by the
    more-than-10 rule. Switch to All charts, save that, send
    `ChartsChanged`. The app says "Group KAP is gone: showing all charts".
  - **Not readable just now**: the group would be gone (it has no chart
    in the scan) and a folder could not be read at, above or below the
    group's folder (a card not mounted, a folder with no read
    permission). Also, on Android, an empty result for a chart folder (or
    one under it) while all-files access is not granted. A group that
    still has charts stays active, whatever cannot be read below it (for
    example `lost+found`). Show All charts but keep the saved id. The app
    says "Group KAP can't be read: showing all charts". When a later scan
    reads it, the group comes back.
  - Either way the chart is never blank because of a group.
  - Telling these apart needs a typed list of folder read failures from
    `walk` (where it sets `complete = false`, `catalog.rs:250-269`). Today
    errors reach the engine only as `(PathBuf, String)` (`engine.rs:348`),
    and a bad shapefile base map is reported against the folder's own
    path too (`catalog.rs:288`, `298`); that must not count as
    "unreadable".
- Locks: install, the check of the active group and the save of the
  fallback run together under `core` then `charts`, in both install
  sites (`set_chart_dirs`, `engine.rs:1163-1168`; `first_scan`,
  `engine.rs:1586-1595`). This way a `set_active_chart_group` (which takes
  `core` then `charts`, `engine.rs:1249-1268`) cannot land between the
  fallback and its save and be wiped. If the save fails, the switch to
  All charts still happens in memory and the error goes into
  `chart_errors()`.
- The app learns of it from `ChartsChanged`, which has no payload: the
  chart screen compares the active id before and after. How the app
  learns "can't be read" versus "gone" (a new call or a field) is left to
  the builder.

### Overlays

Decided by the user: the `TidesLayerSwitch` row moves from the chart Menu
into the Overlays part of the sheet. It is removed from the Menu.

My calls:
- The widget moves as it is. It still reads and writes only
  `TidePrefs.layerOn`. In the sheet it sits under a `ListTileTheme` with
  `minTileHeight: sheetRow`, so it matches the other rows. On its own it
  takes the app's `tile` height (64 or 48, `theme.dart:131`, `168`, `519`).
- Overlay switches are lasting settings, unlike the session switches under "Charts here", because an overlay is a choice of
  what to see, not a quick check.
- Later overlays (AIS, grid and the like, each in its own stage) add one
  row each here, built the same way: one small widget that owns one
  setting. The Overlays heading shows only when at least one overlay
  exists.
- Overlays draw above the charts and packs, as today: tide markers sit in
  the overlay layers above `VectorChartLayer` ("Layer order").

### Charts here

Decided by the user:
- The part lists KAPs, vector charts and packs at the view, each with an
  on/off switch.
- Switching a chart off lasts **until the app closes**, as in OpenCPN.
  It is never saved.
- Settings → "Show or hide charts" stays the place to hide a chart for
  good. A chart hidden there shows in the list as "Hidden in Settings",
  with no switch (my call: one place to undo each kind of "off").

My calls:
- **What is listed** follows the idea of OpenCPN's piano: every chart under
  the view centre, plus charts elsewhere on screen whose scale suits the
  zoom (`gui/src/quilt.cpp:1336-1342`, `1555-1603`). Dhruva picks charts per
  tile at whole zooms (`catalog.rs:203-227`), with no one reference chart
  for the screen. So here the list is:
  - charts of the active group whose bounds hold the view centre, plus
  - every chart that `charts_for` picks for any visible tile at the
    current tile zoom, with charts switched off counted as if on.
  Only the active group's charts are listed, as OpenCPN does
  (`gui/src/chcanv.cpp:1459`). Base maps are never listed; they always
  draw. The cost is the visible tiles times the catalog entries, worked
  out with no lock held.
- Each row shows the chart's name, kind (KAP, vector, pack) and scale as
  1:N. Rows are sorted from most detailed to least detailed. A chart in
  the list that no visible tile picks says "Not drawn at this zoom". This
  takes the place of OpenCPN's darker "in use" shade.
- The last chart that is on under the view centre cannot be switched off.
  Its switch is disabled, with "Only chart here". This is stricter than
  OpenCPN, which offers "Hide This Chart" while the stack at the centre
  holds more than one chart of any kind, hidden ones included
  (`gui/src/chcanv.cpp:14922`). Base maps do not count. It is a best-effort
  check at one point: panning on can still bring you to where every chart
  is off. The mark on the group button and "Switch all back on" cover
  that.
- The list and the greying are worked out when the sheet opens, and
  again after each switch and on each `ChartsChanged` while it is open.
  Rows never go stale.
- A session choice is kept by chart path, across group changes, as
  OpenCPN does. A rescan keeps it for paths that still exist.

### Layer order

*Changed 2026-12-25 (issue #106): this order is now the default. The
user can drag chart folders into any order, which is saved. See
`2026-12-25-chart-folder-order-design.md`.*

Decided by the user (2026-12-21, after the first approval: "official
charts on top"). From the top down:

1. Overlays: tides now, later AIS, a grid and plugin layers. Always above
   everything, with the boat, routes, marks and the anchor ring.
2. Overlay packs: tile packs whose metadata says `type=overlay`. They are
   see-through, like OpenSeaMap seamarks. They start off (below).
3. Official charts: vector charts (ENC) and KAPs.
4. Tile packs (MBTiles: satellite, OSM and the like).
5. CM93, when Dhruva reads it (not built yet; it goes here).
6. The base map (GSHHG or a shapefile base map).

A normal pack shows only where no official chart has data. A finer pack
never draws over a coarser KAP.

**Dhruva differs from OpenCPN here, by the user's choice.** OpenCPN draws
packs after all other charts, on top of them: `RenderCharts`, then
`RenderS57TextOverlay`, then `RenderMBTilesOverlay`
(`gui/src/gl_chart_canvas.cpp:4300-4312`). That is why OpenCPN starts most
packs off and cuts "basemap" packs when zoomed in: a pack on top would
hide the charts. With packs underneath, those reasons go away (below).

### Packs

Decided by the user:
- No see-through setting. Packs dim at Dusk and Night.
- The on/off is a "Charts here" switch and lasts until the app closes.

My calls (2026-12-21, after the layer order changed; each can be undone):
- **Every pack starts on.** The user had chosen OpenCPN's rule: a pack
  starts off unless the group holds only packs, or it is in a "basemap"
  folder, or no chart lies under it. That rule exists in OpenCPN because
  packs draw on top and would cover the charts
  (`gui/src/gl_chart_canvas.cpp:4577-4584`). Under the charts a pack
  covers nothing official; starting it off would only leave gaps showing
  the base map, which breaks "never blank". This replaces decisions 5
  (start state part) and 10 below. So the "basemap" folder rule and the
  5000 MB rule are not built.
- **No "basemap" cut.** OpenCPN stops drawing a "basemap" pack when zoomed
  in more than 4 times past its scale, so vector charts show through
  (`gui/src/gl_chart_canvas.cpp:4565-4574`). The charts are already on
  top here, so the cut would only drop to the base map in a chart's gaps.
- **`type=overlay` packs go on top of the official charts** (decided by
  the user, 2026-12-21). They started off until issue #83 (2026-12-23):
  many export tools write `type=overlay` into full maps, so a folder of
  them showed nothing. Since #83 every pack counts as a chart; `type=overlay`
  only means "drawn on top", shown as an "on top" tag. They are see-through by design, so
  drawn on top they add marks without hiding the chart. Within the
  overlay packs the most detailed is drawn last, on top, as in OpenCPN
  (`gui/src/gl_chart_canvas.cpp:4674-4683`). Normal packs are drawn coarse
  to fine as well, under the charts.
- Since #83 (design agreed with the user on mocks, 2026-12-23):
  - "Charts here" has one row per chart folder: its name, how many
    charts, the finest scale and one switch. › opens the folder's charts,
    each with its own switch; file names show only there. A folder can
    be renamed; the name is also its automatic group's. A chart's
    folder is the automatic group's folder that holds it (so a set with
    a folder per cell is one row), else the folder its file is in.
  - Every chart starts on. Chart and folder switches and folder names
    are saved (`charts_off`, `chart_folder_names`) and kept for a path
    that leaves and comes back. "Switch all back on" is gone. The last
    charts on at the map centre cannot all go off (a folder holding all
    of them has its switch locked); packs drawn on top count as charts.
  - The group list says "No charts here" only when no chart of the
    group covers the point; switched-off charts count.
  - "Overlays" is now "Layers" (Tides).
  - An empty map says why, after a group switch or when the sheet
    closes: "Zoom in to see your charts" with the folder's area dashed
    and "Zoom to <folder>"; "Your charts here are switched off" with
    "Switch <folder> on"; "No charts in <group> cover this area" only
    when nothing covers the view.
- Overlay packs are picked on their own: they never limit or cut another
  chart's range, and normal charts never limit them. (My call: a
  see-through layer must not change which charts are drawn.)
- Dimming: Dusk 0.8 and Night 0.3, as in OpenCPN
  (`gui/src/mbtiles/mbtiles.cpp:790-800`). Before, Dhruva dimmed only at
  Night, to a quarter. At Night white becomes dark grey; nothing is drawn
  white.
- When the active group has no KAP or vector chart at a tile, the packs
  are the reference charts, picked by `Quilt::select` as today.

How it is drawn (left mostly to the builder):
- Normal packs stay in the raster chart tile (`render_png`). Its order
  is: sea, base maps, packs coarse to fine, then KAPs coarse to fine,
  each clipped out where a selected ENC of equal or finer scale covers,
  as today. `VectorChartLayer` stays above the raster tile, so ENCs cover
  the packs too.
- Overlay packs get a tile layer of their own, above `VectorChartLayer`
  and below the overlays (tides, boat, routes). The engine gives an
  overlay tile apart from the chart tile:
  - it starts transparent;
  - it is "no tile" where no overlay pack is picked;
  - it has its own bounded cache, and the layer is part of the cache key
    on both sides (Rust and the Dart `EngineTileImage`);
  - the app has the layer in its tree only while the engine says an
    overlay pack is on, so with none on the cost is as today.
  The headless `render_tile_with_vectors` paints it over the vectors.
- Packs never cut a KAP or the vector layer, and are never in a clip
  mask (`vector_cells_for` in `render.rs`, as today).
- The engine works out an effective hidden set when it builds the quilt:
  the Settings hidden charts, plus charts and packs switched off this
  session. This is passed to `Quilt::new`, as `failed_cells` is added in
  `Charts::rebuild` (`engine.rs:299-309`). Filtering only
  `Quilt::select`'s output is not enough, because ranges are made in
  `Quilt::new` from every chart. A switched-off pack would still cut a
  KAP's overzoom (`quilt.rs:156`, `171`), and a switched-off KAP would
  still limit a pack (`quilt.rs:158-168`).
- Turning a chart or pack on or off rebuilds the renderer with new
  settings, as `set_chart_hidden` does, and sends `ChartsChanged`. The
  tile generation changes, so no stale tile stays on screen. This drops
  the tile caches on each switch, as hiding in Settings does today; that
  is accepted for a manual switch.

### Engine calls (shape left to the builder)

- List groups for the sheet: hand-made, then auto, with the section each
  is in and whether it covers the view centre.
- Read and set the auto-group switch; "Copy to my groups".
- List "Charts here" for a view (centre, screen bounds, zoom): for each
  chart its path, name, kind, scale, and state: on, off this session,
  hidden in Settings, not drawn at this zoom, only chart here.
- Set a chart's session on/off by path, with the view centre. An unknown
  path is `InvalidInput`. Switching off the last chart that is on at that
  centre is refused with `InvalidInput`.
- Switch all back on, and "is any chart switched off this session" (for
  the mark on the group button). Neither touches overlay packs: "Switch
  all back on" leaves them as they are (my call).
- Read the overlay tile, and "is any overlay pack on" (for the app's
  overlay pack layer).
- `set_active_chart_group`, `group_covers` and the restore in `open`
  accept `auto:` ids. `save_chart_group` and `delete_chart_group` refuse
  them with `InvalidInput`.
- All of these go through `EngineApi`, with `FakeEngineApi` updated for
  widget tests.

No change to the store schema. The session list is never written to the
store.

### Failure cases

| Case | What happens |
|---|---|
| Chart folder missing or unreadable | Its scan error shows as today; it makes no group; others still do. |
| Active auto group's folder removed, or empty | Switch to All charts, saved, with a message. |
| Active auto group's folder unreadable just now (counts only when the group would otherwise be gone) | Show All charts, keep the saved choice, with a message; it comes back when readable. |
| A card not yet mounted below a readable chart folder | Its folder is simply absent: Gone, with the notice. (A chart folder that is itself missing is Unreadable.) |
| A folder that can never be read below a folder with charts | The group stays active. |
| Saving the fallback fails | All charts still shows; the error shows with the chart errors. |
| Folder renamed | New group, new id; the old one is gone (as above). |
| More than 10 subfolders with charts | Only the chart folder's own group. |
| Folder with only base maps, or the same folder twice | No group; one group. |
| Folder reached again through a symlink | Its charts belong to the first folder. |
| All charts of a group hidden in Settings | The group stays; "No charts in X cover this area" shows. |
| Unknown `auto:` id, or save/delete with an `auto:` id | `InvalidInput`. |
| User tries to switch off the last chart under the centre | Switch disabled, "Only chart here"; engine refuses too. |
| Every pack off and no KAP or vector chart here | The base map draws, as today with no charts. |
| A pack fails to draw | Skipped for that tile, as today (`render_png`); the base map shows under it and the charts above it still draw. |
| App killed with charts switched off | They are all back on at the next start. |
| A chart switched off where two overlapped; you pan to where it was the only chart | The base map shows there; the group button's mark and "Switch all back on" say why and undo it. |
| A pack under a KAP or vector chart | Hidden where the chart has data; shows in the chart's gaps. Switch the chart off this session to see the pack. |
| A folder below the active auto group's folder can't be read | "Can't be read": All charts shows, the saved id is kept. |
| `set_active_chart_group` while a scan is installed | Waits for the install, check and save to finish, so the user's choice is not wiped. |
| A switched-off chart's file goes away in a rescan | Its entry is dropped. |

## Tests

Write each test first. Rust must pass `cargo fmt --check`,
`cargo clippy --workspace -- -D warnings` and `cargo test --workspace`;
Flutter must pass `flutter analyze`, `dart format` and `flutter test -j 1`.

Rust, `dhruva-charts`:
- Auto groups (a pure function from the chart folders, the scanned
  charts and the scan's folder errors):
  - one chart folder with KAP, MBTiles and satellite subfolders gives four
    groups;
  - NOAA ENC and `BSB_ROOT` layouts with 11 subfolders give one group;
    exactly 10 give all of them;
  - a base-map-only folder and an empty folder give none;
  - the same folder twice gives one group; a symlinked repeat gives none;
  - name clashes get the parent's name; a root gets its full path;
  - the order is stable.
- Layer order in the chart tile:
  - a KAP pixel hides a pack pixel at the same place, whether the pack is
    coarser or finer than the KAP;
  - the pack shows where no KAP has data, over the base map;
  - with vectors painted (`render_tile_with_vectors`), an ENC pixel hides
    a pack pixel;
  - the most detailed pack is drawn last among packs;
  - every chart starts on; one switched off stays off;
  - an overlay pack is not in the chart tile; it is in the overlay tile,
    which is transparent where it has no data and "no tile" where no
    overlay pack is picked; with vectors painted, an overlay pixel is
    over an ENC pixel;
  - an overlay pack does not change which charts the chart tile picks.
- Session off: a switched-off KAP is not selected, and does not limit
  another chart's range; a vector cell switched off is not in
  `vector_cells_for`.
- Dimming: Dusk 0.8 and Night 0.3 of pack colours; no pixel is white at
  Night.

Rust, `dhruva-engine`:
- An auto group is saved and restored across a restart. Its name is known
  before the first scan ends, and the first scan draws only its charts.
- Removing its folder switches to All charts, saves it, and sends
  `ChartsChanged`.
- An unreadable folder shows All charts but keeps the id; a later readable
  scan brings it back.
- A failing store save in the fallback still shows All charts and reports
  the error.
- The switch off while an auto group is active means All charts; with the
  switch off, a saved `auto:` id is ignored.
- Save and delete refuse `auto:` ids; "Copy to my groups" on a taken name
  gives "KAP 2"; `group_covers` works with `auto:` ids.
- "Charts here" lists the centre charts plus on-screen charts at a
  suitable scale, only from the active group, sorted, with the right
  states.
- Session off sends `ChartsChanged`, is not in the store, and is gone
  after a restart. "Switch all back on" clears it; the "any switched
  off" call reports it.
- `group_covers` is false over a pack that is off.
- A read failure below the group's folder, and an empty Android scan
  without all-files access, count as "can't be read"; a bad shapefile
  base map in the folder does not.
- A `set_active_chart_group` racing a scan install is not wiped by the
  fallback save.
- Switching off the last chart under the centre is refused (failure path).
- Alarms, route following and the anchor watch behave the same with packs
  on, charts switched off and any group active. A test arms the anchor
  watch, switches every chart off and checks the alarm still sounds on a
  drag.

Flutter (each test in Compact and Comfortable, size tests also run as
Linux with `debugDefaultTargetPlatformOverride`):
- The sheet shows Groups, Overlays and Charts here in that order.
- Groups: hand-made, then "From chart folders"; a group not at the view
  centre is greyed with "No charts here" and still picks; keys 1-9 follow
  the list and do not change after panning; a key past the last group
  does nothing; key hints show on Linux in both sizes.
- Overlays: the Tides switch is in the sheet and no longer in the Menu;
  it changes `TidePrefs.layerOn`.
- Charts here: switches call the engine; "Hidden in Settings" has no
  switch; "Only chart here" is disabled; "Not drawn at this zoom" shows;
  rows refresh after a switch and on `ChartsChanged`.
- The group button shows its mark while a chart is switched off, and
  "Switch all back on" clears it.
- The sheet is no more than about half the screen high, in portrait and
  landscape; the Tides row has the `sheetRow` height.
- Tap targets: every row and switch is at least 44 px in Compact and
  48 px in Comfortable.
- Night: no white in the sheet (check the colours used in Night).
- Settings → Chart groups: auto groups with no Rename or Delete, the
  switch, "Copy to my groups".
- The "gone" and "can't be read" messages after a `ChartsChanged` that
  changes the active id.

## Decided by the user (2026-12-21)

1. Auto-group folders: each chart folder, plus each folder directly in it
   that holds charts. More than 10 such subfolders means only the chart
   folder's own group.
2. Keys: 0 is All charts; 1-9 go to hand-made groups first, then auto
   groups. The rest are picked from the list.
3. Auto groups go in their own section, "From chart folders". They are not
   renamed or deleted one by one. One switch, on by default.
   "Copy to my groups" makes an editable copy.
4. "Layers" means satellite or OSM imagery, to check reefs and shallows
   against newer imagery (first "over the charts"; under them since 11).
5. Replicate OpenCPN, with no see-through, flick or swipe.
6. The group button's sheet holds it all, not a piano bar.
7. A chart switched off in the sheet stays off until the app closes;
   Settings stays the place to hide a chart for good.
8. Groups with no chart in view are greyed with "No charts here" and can
   still be picked. Keys stay fixed.
9. One sheet for everything: Groups, Overlays, Charts here. The Tides
   switch moves there.
10. A pack with no KAP or vector chart overlapping it starts on, as it
    draws today ("Start on"). Since 11, every pack starts on (my call,
    "Packs").
11. Layer order, top down: overlays; official charts (ENC and KAP); tile
    packs; CM93 when it comes; the base map. "Official charts on top."
    *(Since 2026-12-25 this is the default order, and the user can change
    it: see `2026-12-25-chart-folder-order-design.md`.)*
    This differs from OpenCPN and keeps ruling R22.
12. `type=overlay` packs (see-through, like OpenSeaMap seamarks) go on top
    of the official charts. Since #83 they start on, count as charts,
    and every chart's switch is saved.

## Review

One independent review (2026-12-21) checked every OpenCPN citation and
the Dhruva code. Fixed from it:
- the mark on the group button and "Switch all back on";
- rows refresh while the sheet is open;
- `group_covers` counts only charts that are on;
- pack tiles start transparent and have their own cache key and cache
  (later dropped: with the layer order of decision 11, packs stay in the
  chart tile);
- the effective hidden set is built in `Quilt::new`;
- lock order around install;
- typed folder read failures;
- a definition of "Charts here" for a per-tile quilt;
- the sheet height cap;
- the Tides row height;
- the missing `type` and file-size fields (file size later not needed);
- the "basemap" cut only over charts (later dropped with decision 11);
- three OpenCPN citations.
