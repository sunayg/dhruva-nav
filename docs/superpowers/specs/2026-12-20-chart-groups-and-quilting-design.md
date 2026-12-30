# Chart groups, scaling and quilting — design

Date: 2026-12-20. Status: approved by the user 2026-12-20. Builds on the stage 0–1 design
(`2026-12-19-dhruva-nav-design.md`).

## Why

Testing the Linux build on real charts showed two problems:

- **Packs at only zoom 16 drew blank at wider zooms.** The user's CMAP and satellite MBTiles packs hold only zoom 16, so the map stayed empty until zoomed to street level.
- **No way to choose between overlapping chart sets.** A satellite pack and a CMAP pack of the same detail cover the same water, and nothing let the user say which one to show.

The user asked for OpenCPN's chart groups and for its chart scaling and quilting.

## How OpenCPN does it (read from source, 2026-12-20)

Source files on GitHub: `gui/src/quilt.cpp`, `gui/src/mbtiles/mbtiles.cpp`, `gui/src/chartdbs.cpp`, `gui/include/gui/chartdbs.h` and `gui/src/chcanv.cpp`.

### Chart groups
- A group is a name plus a list of elements.
- An element is a folder or a single chart. A folder element may exclude listed subfolders or charts ("missing names").
- A chart is in the group if its path is under an element and not excluded.
- Group 0, "All active charts", always exists.
- Switching groups:
  - from the chart canvas, by menu or the keys 0–9;
  - if no chart in the new group covers the view, it warns.
- The world background map is drawn whatever the group.

### Usable scale range per chart
- Zoom-in limit: native scale ÷ 4, about 2 zoom levels. The most detailed chart may be overzoomed without limit.
- Zoom-out limit:
  - KAP: native scale × the user's zoom modifier;
  - MBTiles: × 4;
  - the least detailed chart in view: × 24, so something always shows when zoomed far out.
- Ranges of neighbouring charts are stretched so they overlap and leave no holes. A stretch may at most double a chart's range.

### Reference chart
- On each zoom, the most detailed chart whose range contains the on-screen scale becomes the reference.

### Quilt
- OpenCPN draws the reference chart plus charts **less detailed** than it, which fill the areas the reference doesn't cover.
- Charts more detailed than the reference are not drawn until you zoom in to their range. This avoids clutter and slow drawing from detail shrunk far down.
- Stacking is by scale, with the most detailed on top. Equal scales stack in no particular order.
- Coverage uses each chart's real outline (PLY) minus its no-cover areas.
- The user can hide single charts from the quilt.

### MBTiles drawing
- A pack is drawn from its own zoom levels, scaled to the view; it never draws from levels it doesn't have.
- It is skipped when the view scale is more than 20 × the scale of its lowest zoom and the pack has more than 500 tiles. Small packs draw at any zoom.

### Zoom modifier
- A display setting, from −5 to +5, shifts every chart's switch point toward more or less detail.

## What Dhruva will do

### Chart groups
- Same model as OpenCPN:
  - a group has a name and elements (a folder or a single chart);
  - a folder element can exclude subfolders or charts;
  - "All charts" always exists and is the default.
- **Settings → Chart groups:** create, rename and delete groups, and add or remove elements by picking from the chart folders.
- **Chart screen:** a group button shows the current group's name, and tapping it opens the group list. On desktop, the keys 0–9 also switch group.
- When switching, if no chart in the new group covers the current view, a short message says so.
- Base maps (GSHHG and the shapefile base map) always draw, whatever the group.
- Groups and the chosen group are saved in the store and survive restarts.
- The engine filters by group, so every client (app, MCP server, watch) sees the same set.

### Scaling and quilting
- Each chart gets a usable scale range, using OpenCPN's rules above, including the hole-filling stretch.
- At each zoom, Dhruva draws the most detailed charts whose range fits and fills the gaps with less detailed charts. More detailed charts stay hidden until you zoom into their range, as in OpenCPN.
- Stacking stays as today: most detailed on top, real coverage outline.
- Equal-scale overlap is resolved by groups, not by guessing.
- MBTiles draw from their nearest own zoom level, scaled down or up, with OpenCPN's underzoom cut-off for large packs.
- **Detail setting:** Settings → Display gets a "Chart detail" slider (−5 to +5), the same as OpenCPN's zoom modifier.
- **Hide a chart:** a chart can be hidden from the quilt, for example from the chart list. This is a per-chart "do not show", kept across restarts.

### Changed 2026-12-30: charts side by side (#297)
- A chart loses the × 24 reach only to a chart that takes over from it: the same family, more than 1.25 times its scale, and over more than 5 % of its height and width. Touching charts and near-equal scales keep it. OpenCPN gives the × 24 to one chart on the screen.
- A tile pack loses it to any KAP or ENC over more than that strip, measured on either box.
- Hole filling looks only at those same coarser charts.
- A tile draws every chart over it that reaches its zoom. There is no reference chart and no zoom-in limit (÷ 4) any more: the limit is only used to stretch a finer chart's reach.
- "Show" of a downloaded pack fits its area; if none of its charts draws at that zoom, the map goes on to the lowest zoom where one does.

## Approaches considered
1. **Per-view reference chart, like OpenCPN.** One reference is picked for the whole screen. This matches OpenCPN exactly, but fights Dhruva's tile-based renderer (tiles are cached and drawn independently).
2. **Per-tile selection that applies the same ranges.** Each map tile picks charts from OpenCPN's usable-scale ranges at that tile's zoom. The result on screen is the same where charts are consistent, and it keeps tile caching. **Chosen.**
3. **Keep today's rule (any chart within 4 zoom levels).** Rejected: it draws detailed charts shrunk far down, which is cluttered and slow, and it caused the blank-pack bug.

## Out of scope (this round)
- OpenCPN's "piano" chart bar at the bottom of the screen.
- CM93 and S-57/ENC chart formats.

## Left to the builder
- Storage schema, bridge API shape and widget layout.
- How group membership is computed and cached.
- The exact tile-cache invalidation when the group, detail setting or hidden charts change.
