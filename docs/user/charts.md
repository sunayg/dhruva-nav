<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Charts: adding them and what shows

On Linux, Dhruva reads chart files where you keep them. On Android it
reads them from its own Charts folder; see [On Android](#on-android).
Dhruva can also download free charts for you: see
[Get charts](#get-charts). For other free chart sources, see the
[README](../../README.md#getting-charts).

## Chart kinds Dhruva reads

| Kind | Files | Listed on the chart as |
|---|---|---|
| Raster charts | BSB/KAP: `.kap` files | `KAP` |
| Tile packs | `.mbtiles` (raster tiles) | `pack` |
| Vector charts | S-57 ENC base cells (`.000`), with their update files (`.001`, `.002`, …) applied | `vector` |
| CM93 | a CM93 v2 set: the folder with the dictionary files and the eight-digit block folders | `CM93` |
| Base maps | OpenCPN's GSHHG folder (`poly-l-1.dat` and the other levels) or its shapefile base map (`basemap_*.shp`) | not listed |

A low-detail GSHHG world base map is built in. It is drawn only where no
other base map is found.

CM93 sets are not official charts; Dhruva says so wherever it names them.

## Get charts

**Get charts** downloads charts into Dhruva's own **Charts** folder.
Open it from **Menu → Settings → Charts → Get charts**, or from the
**Get charts** button in **On the chart** when there is no chart here.

Dhruva uses the internet for charts only when you tap: **Refresh** (at
the foot of the list), opening a pack's page (to check its size),
**Download**, **Resume**, **Check updates** and **Update**. Nothing
downloads at start-up or on its own. Alarms, the anchor watch, MOB, route
following and the chart all work with no internet.

**The list.** **Get charts** opens on the area the chart is showing and
lists the charts that cover it, smallest area first, under **In this
area**. Bigger ones come under **Bigger areas**, worldwide ones under
**Whole world**. Move the map (on a phone) or the chart (on a laptop) to
see another area. **All areas** lists everything; **This area** goes back.
**Search a place** looks through the whole world. If there are no official
charts for the area, Dhruva says so.

**Sources.** The list of sources is built in; **Refresh** fetches a newer
one from the Dhruva project. Release 0 offers:

- **OpenSeaMap** raster charts, by region, as KAP bundles or as one
  MBTiles file.
- **NOAA** electronic navigational charts (S-57), by US state or
  district.
- **GSHHG world coastline**: a finer world base map than the built-in
  one.

**Labels.** Each row shows who makes the charts, for example `Official,
NOAA` or `OpenSeaMap`, and **for planning only** where the source says
so. A pack's page also marks charts that are **Not official**. Charts
that are not official cannot replace official charts. The licence (under
**Details**) is on the pack's page too. The publisher's credit shows on
the chart while those charts are on screen. On a phone it fades after
five seconds or when you move the chart; tap **(i)** in the corner to see
it again. On a laptop it sits at the foot of the sidebar.

**Downloading.**

1. In **Get charts**, tap an area. Its page opens.
2. Check the size to download, the size on this device and the free
   space. **Details** has the format (where there is a choice), edition,
   licence and where it is saved (**Saved to**).
3. Tap **Download**. The page shows the progress, with **Pause** and
   **Cancel**. One download runs at a time; others wait their turn. A card
   on **Settings → Charts** leads back to the page.

It needs room for the download and the unpacked charts at once, plus a
margin.

When it ends, the charts are checked, unpacked and shown on the chart at
once. The page then has **Show** and **Remove**. A paused download keeps
what it has: tap **Resume** to go on, or **Discard** to delete it. After a
restart, paused downloads wait for your tap.

On Android a notification shows while a download runs, so it keeps going
with the screen off. Back on the chart screen sends Dhruva to the
background instead of closing it while a download runs.

**Mobile data.** On mobile data Dhruva says how much data a first
download uses; pick **Download** or **Wait**. A download waiting for Wi-Fi
stays paused, also after a restart: tap **Resume** when you are on Wi-Fi.
Dhruva never starts it by itself. Updates never use mobile data. On Linux
Dhruva asks NetworkManager; if it cannot tell the network type,
**Update** asks you first.

**Updates.** On **Settings → Charts**, tap **Check updates** beside **On
this device** to compare your packs with the server, then **Update**. A
newer pack downloads beside the old one and replaces it in one step; your
old charts stay in use until then.

**Where they go.** Each pack gets its own folder in the Charts folder.
**On Android, uninstalling Dhruva deletes downloaded charts**, as it does
imported ones.

## The Charts page

**Menu → Settings → Charts** has:

- **Get charts** and **Add files**.
- **On this device**: one row per folder of charts, with how many charts
  it has and where they are from. Tap a row for its page.
- **How they look**: **Depths**, **Detail** and **Groups**.

The page reads your chart folders again when you open it. If a chart looks
wrong, tap **⋯**, then **Reload**.

### A folder's page

**Shown on the chart** has a switch for each chart, with its kind and
scale, and a search field when there are more than 12. A chart switched
off here stays off after a restart. **Show** moves the chart there.
**Rename** changes the folder's name in Dhruva. **Remove** asks first: it
deletes charts that are in Dhruva's own Charts folder, and only drops a
folder you added from the list.

## Adding a chart folder (Linux)

1. Open **Menu → Settings → Charts**.
2. Tap **Add files**, then **Folder**. If the picker can't reach it (for
   example an SD card or USB drive), tap **Type path** instead, type the
   path and tap **Add**.
3. Dhruva reads the folder and every folder inside it. It shows
   `Reading charts…` while it does.

Dhruva reads the files where they are. Unzipped NOAA ENC downloads work as
they are; there is no need to move the cells out of their folders.

**On Linux**, until you add a folder, Dhruva looks in `~/Documents/Charts`
if it exists. You can also list folders, separated by `:`, in the
`DHRUVA_CHART_DIRS` environment variable.

To stop using a folder, tap its row under **On this device**, then
**Remove**. The chart files themselves are not deleted.

## On Android

Dhruva reads charts only from its own **Charts** folder. It never asks for
"All files access". Charts get into that folder in one of three ways:

- Tap **Add files**, then **Folder**: pick a folder in the system picker.
  Dhruva copies the charts in it, and in the folders inside it.
- Tap **Add files**, then **Files**: pick one or more chart files. They go
  into a folder called **Imported files**; later picks add to it.
- **USB**: copy the charts into the folder that **Add files** names, then
  open **Settings → Charts**. They show up by themselves.

Before an import copies anything, Dhruva shows the size of the charts and
the free space on the phone. It needs free space for the charts plus a
margin (5% of their size or 200 MB, whichever is more). Tap **Import** to
start; going back adds nothing.

Importing copies. It never changes or deletes your original files.

The import goes on when you leave Dhruva or lock the phone. If it stops
(Android ended Dhruva, a file could not be read, or the phone ran out of
space), what it copied is kept. Open **Settings → Charts**, tap the
"stopped" line, then **Resume** to carry on from where it stopped, or
**Discard** to delete the copy so far (Dhruva asks first). **Cancel** while
copying throws the copy away; it cannot be resumed.

To pick up new or changed files from the same folder later, tap its row,
then **Import again**; the picker opens at that folder again. Imported
files has no **Import again**, because single files have no folder to read
again. **Remove** deletes Dhruva's copy; your originals stay.

**Uninstalling Dhruva deletes the imported charts.** Keep your originals.

### Updating from version 0.1.0

Version 0.1.0 read chart folders where they were. After the update, each
of those folders is listed as **No access to** its path. Tap **⋯** beside
it, then **Import** once, or **Remove** to forget it.

### Bad chart files

A chart file that can't be read is skipped; every other chart still
loads. **Settings → Charts** then shows `1 problem file` (or how many).
Tap it for **Problem files**, which says what is wrong and what to do;
**Details** has each path and message. See
[Troubleshooting](troubleshooting.md#a-chart-file-failed).

## Choosing what shows

Tap the **chart group button** on the chart (the layers icon; it carries
a small mark while any chart is off), or **Charts** in the sidebar. **On
the chart** holds every choice:

- **Showing.** Tap it to choose a group: `All charts`, then your own
  groups, then one group per chart folder under `From chart folders`. On a
  computer, keys 0–9 pick them: 0 is all charts, 1–9 the groups in order. A
  group with nothing at the map's spot says `No charts here`.
- **Layers.** The **Tides** switch (see [Tides and currents](tides.md)),
  and the switches of installed plugins.
- **Charts here.** One row per chart folder with charts at the map's
  centre and in view. The row shows the folder's name, how many charts it
  has here, and the most detailed scale. The eye hides or shows the
  folder; it is saved, so a folder you switch off stays off after a
  restart. Switch a folder off to look under it, for example at a
  satellite tile pack under an official chart. The only folder with charts
  here stays on. Drag the handle to move a folder up or down the drawing
  order. Tap a row to see its charts, each with its own switch (a pack
  marked as an overlay says `on top`), and the pencil to change the
  folder's name.
- **Chart settings** opens the Charts page.

When the map shows nothing, Dhruva says why: `Zoom in to see your
charts` (with a button to zoom to the folder), or `Your charts here are
switched off` (with a button to switch them on).

Unless you change the order, official charts are drawn above tile packs.
Where the charts of one folder overlap, the most detailed one is drawn on
top.

## Groups

A group shows only some of your charts, for one trip or area. On **Settings
→ Charts → Groups** tap **New group**, give it a name and **Create** it,
then choose its charts. You can rename and delete your groups; the charts
themselves are never deleted. **Folder groups** also makes a group for each
folder; **Copy** turns one of those into a group you can edit.

## Depths

**Settings → Charts → Depths** sets three depths in metres, for charts that
hold depth data (S-57 and CM93). Picture charts keep their own colours.

- **Safety**: the bold line. Set it to your boat's draught plus a margin.
  The line follows the next depth line on your chart, so it can sit a
  little deeper.
- **Shallow**: darkest blue, right by the shore.
- **Deep**: palest water, from this depth on.

Change a depth with **−** and **+**, or tap the number and type. Each one
saves on its own. A depth in the wrong order is not saved; Dhruva says why
and what is still in force.

## Detail

**Settings → Charts → Detail**:

- **Show**: **Least**, **Standard** or **All**. **Least** hides buoys,
  beacons and lights.
- **Depth numbers**: show the depths written on the chart. At **All** they
  always show.
- **Text**, **Buoy names** and **Light details** switches. The last two are
  off while **Text** is off.
- **Closer charts appear**: a slider from **Later** to **Sooner**. It picks
  less or more detailed charts as you zoom in, like OpenCPN's chart zoom
  setting.

## What's on the chart

Tap something drawn on a vector chart, such as a buoy, a light or a wreck,
to see what it is. A buoy or beacon shows its name, its light as on a paper
chart (`Fl R 4s 4M`) and the depth there. A sector light has one line for
each sector, with the bearings it is seen on, taken from the sea. A wreck or
rock shows the depth over it, if the chart gives one. What the chart does not
say is left out.

A tap on open water or land does nothing. To see what is there, press and
hold (with a mouse, right click) and choose **Info**: in open water the depth
is the title. The chart's notes and areas such as a restricted area are under
**Info** too.
If the sheet would cover the spot you tapped, the chart moves so you can
still see it. The same goes for a mark's sheet and a tide station's.

Tap **Details** for the rest: everything the chart says about the object,
the other objects and areas there, and the chart's name and edition.

A vector chart may carry a note, shown at the top:

- "Some updates could not be applied; this chart may be out of date."
- "This chart has been cancelled by its producer and should not be used."
- "CM93 chart, not official."

### Adjusting a CM93 area

CM93 charts can be offset from GPS positions. Tap an object on the chart (or
hold and choose **Info**), open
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
