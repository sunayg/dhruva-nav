<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Charts: adding them and what shows

Dhruva reads chart files where you keep them; it does not copy or
download them. For free chart sources, see the
[README](../../README.md#getting-charts).

## Chart kinds Dhruva reads

| Kind | Files | Shown in the chart list as |
|---|---|---|
| Raster charts | BSB/KAP: `.kap` files | `BSB raster` |
| Tile packs | `.mbtiles` (raster tiles) | `MBTiles` |
| Vector charts | S-57 ENC base cells (`.000`), with their update files (`.001`, `.002`, …) applied | `S-57 vector` |
| CM93 | a CM93 v2 set: the folder with the dictionary files and the eight-digit block folders | `CM93 (not official)` |
| Base maps | OpenCPN's GSHHG folder (`poly-l-1.dat` and the other levels) or its shapefile base map (`basemap_*.shp`) | `Base map` |

A low-detail GSHHG world base map is built in. It is drawn only where no
other base map is found.

CM93 sets are not official charts; Dhruva says so wherever it names them.

## Adding a chart folder

1. Open **Menu → Settings**. The first section is **Chart folders**.
2. Tap **Add chart folder** and pick the folder. If the picker can't
   reach it (for example an SD card or USB drive), tap **Type a path
   instead**, type the path and tap **Add this path**.
3. Dhruva reads the folder and every folder inside it. It shows
   `Reading charts…`, then how many charts loaded.

Unzipped NOAA ENC downloads work as they are; there is no need to move the
cells out of their folders.

**On Android** Dhruva asks for "All files access" the first time you add a
folder. Chart files are large and are read where they are, so Dhruva
needs it. Without it the charts can't be read.

**On Linux**, until you add a folder, Dhruva looks in `~/Documents/Charts`
if it exists. You can also list folders, separated by `:`, in the
`DHRUVA_CHART_DIRS` environment variable.

To stop using a folder, tap its **Remove folder** button. The chart files
themselves are not deleted.

### Bad chart files

A chart file that can't be read is skipped; every other chart still
loads. Under the chart count, Settings lists each failed file by its path,
with the reason. See [Troubleshooting](troubleshooting.md#a-chart-file-failed).

## Choosing what shows

Tap the **chart group button** on the chart (it shows the group's name,
or `All charts`). One sheet holds every choice:

- **Groups.** `All charts`, then your own groups, then one group per chart
  folder under `From chart folders`. On a computer, keys 0–9 pick them:
  0 is all charts, 1–9 the groups in order. A group with nothing at the
  map's spot says `No charts here`.
- **Layers.** The **Tides** switch (see [Tides and currents](tides.md)),
  and a switch for each layer an installed plugin draws.
- **Charts here.** The charts of the current group at the map's centre
  and in view, most detailed first, each with a switch.
  Switch one off to look under it, for example at a satellite tile pack
  under an official chart. These switches last until Dhruva closes; the
  group button carries a small mark while any chart is off. **Switch all
  back on** turns them all on again.

Official charts are always drawn above tile packs. Where charts overlap,
the most detailed one is drawn on top.

### In Settings

- **Chart groups**: make, rename and delete your own groups (the charts
  themselves are never deleted). **Make a group for each chart folder**
  turns the automatic groups on or off. **Copy to my groups** makes an
  automatic group into one you can edit.
- **Chart detail**: a slider from **Less detail** to **More detail**
  (-5 to +5). It picks less or more detailed charts at each zoom, like
  OpenCPN's chart zoom setting.
- **Show or hide charts**: every chart with a **Show** switch, and a
  search by name or folder. A chart hidden here stays hidden after a
  restart.

## Vector chart settings

**Settings → Vector charts** sets how S-57 and CM93 charts draw:

- **Shallow**, **Safety** and **Deep**: depths in metres that set the
  depth colours and the safety contour. Tap **Save depths** to keep them.
  Set Safety for your boat's draft plus a margin.
- **Display category**: **Base**, **Standard** or **All**.
- **Text on charts**, **Buoy and beacon names**, **Light descriptions**.

## What's on the chart

Tap a vector chart to see the **Chart objects** under your finger: buoys,
lights, depths, areas and their details.

A vector chart may carry a note:

- "Some updates could not be applied; this chart may be out of date."
- "This chart has been cancelled by its producer and should not be used."

### Adjusting a CM93 area

CM93 charts can be offset from GPS positions. Tap the chart, then
**Adjust position** in Chart objects. Set **East** and **North** in metres
until the chart lines up, then **Save**. **Reset to 0** removes the
offset. The objects sheet then says `Position adjusted by you`.

## Marks, routes and the boat

The boat is drawn pointing along its course over ground. The chart is
always north-up. On a computer, hovering the mouse over the chart shows
range and bearing from the boat to the pointer.
