<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Charts: adding them and what shows

On Linux, Dhruva reads chart files where you keep them. On Android it
reads them from its own Charts folder; see [On Android](#on-android).
Dhruva can also download free charts for you: see
[Get charts](#get-charts). For other free chart sources, see the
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

## Get charts

**Get charts** downloads free charts into Dhruva's own **Charts** folder.
Open it from **Menu → Settings → Charts → Get charts**, or from
the chart sheet's **Get charts** button when no chart covers the map.

Dhruva uses the internet only here, and only when you tap: **Refresh
list** (under **⋯**), opening a pack (to check its size), **Download**, **Resume** and
**Check for updates** (also under **⋯**). Nothing downloads at start-up or on its own.
Alarms, the anchor watch, MOB, route following and the chart all work
with no internet.

**Sources.** The list of sources is built in; **Refresh list**, under **⋯**, fetches a
newer one from the Dhruva project. Release 0 offers:

- **OpenSeaMap** raster charts, by region, as KAP bundles or as one
  MBTiles file.
- **NOAA** electronic navigational charts (S-57), by US state or
  district.
- **GSHHG world coastline**: a finer world base map than the built-in
  one.

**Labels.** Every pack shows **Official** or **Not official**, and
**Planning only** where the source says so. Charts that are not official
cannot replace official charts. The Download screen also shows the
licence and the publisher's credit. The credit shows on the chart while
those charts are on screen. On a phone it fades after five seconds or
when you move the chart; tap **(i)** in the corner to see it again. On a
laptop it sits at the foot of the sidebar.

**Downloading.**

1. In **Get charts**, find your area: on a phone, pan the small map at
   the top; on a laptop, pan the chart itself. The list shows the packs
   there, smallest first.
2. Tap **Download** on a row. A region with more than one source opens
   its choices in the row.
3. Progress shows in the row, with **Pause** and **Cancel**. One download
   runs at a time; others wait their turn.

Before it starts, the Download screen shows the download size, the size
on the device after unpacking, the free space, the licence and where it
is saved (**Saved to**). It needs room for the download and the unpacked
charts at once, plus a margin.

When it ends, the charts are checked, unpacked and shown on the chart at
once. A paused download keeps what it has: tap **Resume** to go on, or
**Discard** to delete it. After a restart, paused downloads wait for
your tap.

On Android a notification shows while a download runs, so it keeps going
with the screen off. Back on the chart screen sends Dhruva to the
background instead of closing it while a download runs.

**Mobile data.** On mobile data Dhruva says how much data a first
download uses; pick **Use mobile data** or **Wait for Wi-Fi**. A
download waiting for Wi-Fi stays paused, also after a restart: tap
**Resume** when you are on Wi-Fi. Dhruva never starts it by itself. Updates
never use mobile data: their button reads **Update on Wi-Fi**. On Linux
Dhruva asks NetworkManager; if it cannot tell, updates wait as if on
mobile data.

**Updates.** Tap **Check for updates**, under **⋯**, to compare your packs with the
server. A newer pack downloads beside the old one and replaces it in one
step; your old charts stay in use until then.

**Where they go.** Each pack gets its own folder in the Charts folder,
for example `OpenSeaMap Baltic`. **On Android, uninstalling Dhruva
deletes downloaded charts**, as it does imported ones.

## Adding a chart folder (Linux)

1. Open **Menu → Settings → Charts**.
2. Under **Folders**, tap **+ Add folder**, then **Choose a folder**. If
   the picker can't reach it (for example an SD card or USB drive), tap
   **Type a path** instead, type the path and tap **Add this path**.
3. Dhruva reads the folder and every folder inside it. It shows
   `Reading charts…`, then how many charts loaded.

Unzipped NOAA ENC downloads work as they are; there is no need to move the
cells out of their folders.

**On Linux**, until you add a folder, Dhruva looks in `~/Documents/Charts`
if it exists. You can also list folders, separated by `:`, in the
`DHRUVA_CHART_DIRS` environment variable.

To stop using a folder, tap **⋯** beside it, then **Remove**. The chart
files themselves are not deleted.

## On Android

Dhruva reads charts only from its own **Charts** folder. It never asks for
"All files access". Charts get into that folder in one of three ways:

- Tap **+ Add charts**, then **Import a folder**: pick a folder in the system picker. Dhruva copies
  the charts in it, and in the folders inside it.
- Tap **+ Add charts**, then **Import files**: pick one or more chart files. They go into a folder
  called **Imported files**; later picks add to it.
- **USB**: copy the charts to the path shown in **Settings → Charts**, then tap **Rescan charts**.

Before an import copies anything, Dhruva shows the size of the charts and
the free space on the phone. It needs free space for the charts plus a
margin (5% of their size or 200 MB, whichever is more). **Cancel** adds
nothing.

Importing copies. It never changes or deletes your original files.

The import goes on when you leave Dhruva or lock the phone. If it stops
(Android ended Dhruva, a file could not be read, or the phone ran out of
space), what it copied is kept. Open **Settings → Charts**, tap the
"stopped" line, then **Resume** to carry on from where it stopped, or
**Discard** to delete the copy so far (Dhruva asks first). **Cancel** while
copying throws the copy away; it cannot be resumed.

To pick up new or changed files from the same folder later, tap **Update**
on its row; the picker opens at that folder again. Imported files has no
Update, because single files have no folder to read again. **Remove** deletes Dhruva's copy; your originals stay.

**Uninstalling Dhruva deletes the imported charts.** Keep your originals.

### Updating from version 0.1.0

Version 0.1.0 read chart folders where they were. After the update, each
of those folders is listed as **No access to** its path. Tap **Import**
once for it, or **Remove** to forget it.

### Bad chart files

A chart file that can't be read is skipped; every other chart still
loads. Under the chart count, **Settings → Charts** lists each failed file by its path,
with the reason. See [Troubleshooting](troubleshooting.md#a-chart-file-failed).

## Choosing what shows

Tap the **chart group button** on the chart (the layers icon; it carries
a small mark while any chart is off). One sheet holds every choice:

- **Groups.** `All charts`, then your own groups, then one group per chart
  folder under `From chart folders`. On a computer, keys 0–9 pick them:
  0 is all charts, 1–9 the groups in order. A group with nothing at the
  map's spot says `No charts here`.
- **Layers.** The **Tides** switch (see [Tides and currents](tides.md)),
  and a switch for each layer an installed plugin draws.
- **Charts here.** One row per chart folder with charts at the map's
  centre and in view. The row shows the folder's name, how many charts it
  has here, and the most detailed scale. A folder of packs marked as
  overlays is tagged `on top`. Each row has a switch; it is saved, so a
  folder you switch off stays off after a restart. Switch a folder off to
  look under it, for example at a satellite tile pack under an official
  chart. The group button carries a small mark while any chart is off.
  Tap a row to see its charts, each with its own switch, and the pencil
  to change the folder's name.

When the map shows nothing, Dhruva says why: `Zoom in to see your
charts` (with a button to zoom to the folder), or `Your charts here are
switched off` (with a button to switch them on).

Official charts are always drawn above tile packs. Where charts overlap,
the most detailed one is drawn on top.

### In Settings → Charts

- **Chart groups**: make, rename and delete your own groups (the charts
  themselves are never deleted). **Make a group for each chart folder**
  turns the automatic groups on or off. **Copy to my groups** makes an
  automatic group into one you can edit.
- **Chart detail**: a slider from **Less** to **More**
  (-5 to +5). It picks less or more detailed charts at each zoom, like
  OpenCPN's chart zoom setting.
- **Show or hide charts**: every chart with a **Show** switch, and a
  search by name or folder. A chart hidden here stays hidden after a
  restart.

## Vector chart settings

**Settings → Charts → Vector charts** sets how S-57 and CM93 charts draw:

- **Shallow**, **Safety** and **Deep**: depths in metres that set the
  depth colours and the safety contour. Each depth saves when you leave
  its box (a **Saved** tick shows). If they're out of order the box turns
  red and nothing is saved. Set Safety for your boat's draft plus a margin.
- **Display category**: **Base**, **Standard** or **All**.
- **Text on charts**, **Buoy and beacon names**, **Light descriptions**.

## What's on the chart

Tap a vector chart to see what is under your finger. A buoy or beacon
shows its name, its light as on a paper chart (`Fl R 4s 4M`) and the depth
there. A sector light has one line for each sector, with the bearings it is
seen on, taken from the sea. A wreck or rock shows the depth over it, if the
chart gives one. In open water the depth is the title. What the chart does
not say is left out.
If the sheet would cover the spot you tapped, the chart moves so you can
still see it. The same goes for a mark's sheet and a tide station's.

Tap **Details** for the rest: everything the chart says about the object,
the other objects and areas there, and the chart's name and edition.

A vector chart may carry a note, shown at the top:

- "Some updates could not be applied; this chart may be out of date."
- "This chart has been cancelled by its producer and should not be used."
- "CM93 chart, not official."

### Adjusting a CM93 area

CM93 charts can be offset from GPS positions. Tap the chart, open
**Details**, then **Adjust position**. Set **East** and **North** in metres
until the chart lines up, then **Save**. **Reset to 0** removes the
offset. The sheet of a tapped object then says `Position adjusted by you`
at the top.

## Marks, routes and the boat

The boat is drawn pointing along its course over ground. The chart is
always north-up. On a computer, hovering the mouse over the chart shows
range and bearing from the boat to the pointer. With no current position
the boat is a hollow ring with a `?` (see
[When the position is old](first-start.md#when-the-position-is-old)).
