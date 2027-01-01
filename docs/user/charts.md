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
Open it from **Menu → Settings → My charts → Get charts**, or from the
**Get charts** button in **Charts on screen** when there is no chart here.
With no charts at all, the card on the chart offers the charts for where
you are (see [First start](first-start.md)).

Dhruva uses the internet for charts only when you tap: **Refresh** (at
the foot of the list), opening a pack's page (to check its size),
**Download**, **Resume**, **Check updates** and **Update**. Nothing
downloads at start-up or on its own. Alarms, the anchor watch, MOB, route
following and the chart all work with no internet.

**The list.** **Get charts** opens on the area the chart is showing and
lists the charts that cover it, smallest area first, under **This
area**. Bigger ones, up to the whole world, come under **Bigger areas**. Move the map (on a phone) or the chart (on a laptop) to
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
NOAA` or `OpenSeaMap`, and **Planning only** where the source says
so. A pack's page also marks charts that are **Not official**. Charts
that are not official cannot replace official charts. The licence (under
**Details**) is on the pack's page too. The publisher's credit shows on
the chart while those charts are on screen. On a phone it fades after
five seconds or when you move the chart; tap **(i)** in the corner to see
it again. On a laptop it sits at the foot of the sidebar. All credits are
also listed on **My charts**.

**Downloading.**

1. In **Get charts**, tap an area. Its page opens.
2. Check the size to download, the size on this device and the free
   space. **Details** has the format (where there is a choice), edition,
   licence and where it is saved (**Saved to**).
3. Tap **Download**. The page shows the progress, with **Pause** and
   **Cancel**. One download runs at a time; others wait their turn. A card
   on **Settings → My charts** leads back to the page.

It needs room for the download and the unpacked charts at once, plus a
margin.

When it ends, the charts are checked, unpacked and shown on the chart at
once. The page then has **Show** and **Remove**. A paused download keeps
what it has: tap **Resume** to go on, or **Remove** to delete it. After a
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

**Updates.** On **Settings → My charts**, tap **Check updates** beside **On
this device** to compare your packs with the server, then **Update**. A
newer pack downloads beside the old one and replaces it in one step; your
old charts stay in use until then.

**Where they go.** Each pack gets its own folder in the Charts folder.
**On Android, uninstalling Dhruva deletes downloaded charts**, as it does
imported ones.

## My charts

**Menu → Settings → My charts** is for your chart files. It has:

- **Get charts** and **Add files**.
- Running downloads and imports, and any problem files.
- **Check updates** beside **On this device**.
- One row for each folder of charts, with how many charts it has and where
  they are from. A folder that is hidden says `Hidden`. Tap a row for its
  page.
- The chart credits.

The page finds new and changed files when you open it. If a file was
changed but its size and time stayed the same, remove the folder and add it
again.

### A folder's page

It has **Show**, **Rename**, **Remove**, **Import again** (on Android) and
the list of the folder's charts. There are no switches here. **Show** goes
to the chart with [Charts on screen](#charts-on-screen) open, where you can
switch a chart on. **Rename** changes the folder's name in Dhruva.
**Remove** asks first: it deletes charts that are in Dhruva's own Charts
folder, and only drops a folder you added from the list.

## Adding a chart folder (Linux)

1. Open **Menu → Settings → My charts**.
2. Tap **Add files**, then **Folder**. If the picker can't reach it (for
   example an SD card or USB drive), tap **Type path** instead, type the
   path and tap **Add**.
3. Dhruva reads the folder and every folder inside it. It shows
   `Reading charts…` while it does.

To add single chart files, tap **Add files**, then **Files**, and pick one
or more. **Type path** also takes the path of one chart file. A file that
is not a chart Dhruva can read is listed under problem files.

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
  open **Settings → My charts**. They show up by themselves.

Before an import copies anything, Dhruva shows the size of the charts and
the free space on the phone. It needs free space for the charts plus a
margin (5% of their size or 200 MB, whichever is more). Tap **Import** to
start; going back adds nothing.

Importing copies. It never changes or deletes your original files.

The import goes on when you leave Dhruva or lock the phone. If it stops
(Android ended Dhruva, a file could not be read, or the phone ran out of
space), what it copied is kept. Open **Settings → My charts**, tap the
"stopped" line, then **Resume** to carry on from where it stopped, or
**Remove** to delete the copy so far (Dhruva asks first). **Cancel** while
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
loads. **Settings → My charts** then shows `1 problem file` (or how many).
Tap it for **Problem files**, which says what is wrong and what to do;
**Details** has each path and message. See
[Troubleshooting](troubleshooting.md#a-chart-file-failed).

## Charts on screen

Tap the **Charts** button on the chart (the layers icon), or **Charts** in
the sidebar. **Charts on screen** opens: a
[panel over the chart](first-start.md#panels-on-a-phone) on a phone, the
sidebar on a wide window. You can still use the map, and the list follows it.

There is one row for each folder with a chart on the screen, the top one
drawn first. World maps are not listed.

- **The switch** hides or shows the whole folder, everywhere. It stays so
  after a restart. A hidden folder keeps its place and goes grey. If only
  some of its charts are hidden, the switch is on; tap it to hide them all.
- **The small line** under the name may say `3 charts` (those on the
  screen), `1 hidden`, `Zoom in to see`, or `Covered by Harbour pictures` (its
  charts are wholly covered here by that folder).
- **Tap the name** of a folder with more than one chart to see its charts,
  each with its own switch. A chart's line gives the place and scale, like
  `Cowes · 1:8,530`, or `CM93 (not official)`. Charts with the same name
  show the file name in place of the place.

You can hide any chart, also the last one. If every chart here is hidden,
the panel says `All charts here are hidden`, and so does a card on the map
with **Show**. New files in a folder that is wholly hidden start hidden.

With no chart on the screen the panel says `No charts here. You see only the
world map.` and has **Get charts**. When the map shows nothing because you
are too far out, Dhruva says `Zoom in to see your charts`, with a **Zoom**
button.

Switch a folder off to look under it, for example at a satellite pack under
an official chart.

The panel holds what changes while sailing. What you set once is in
Settings: [Chart settings](#chart-settings), [My charts](#my-charts) and
[tides](tides.md). A plugin's switch is in its own screen (see
[Weather](weather.md#a-plugins-own-screen)).

## Which chart is on top

Dhruva orders the charts itself. You do not sort them.

1. From bottom to top: world map, CM93, picture packs, ENC and KAP charts,
   overlay packs.
2. Among ENC and KAP charts the most detailed is on top, and an ENC wins a
   tie.
3. If two other charts have the same scale, the smaller one is on top.
4. A KAP, ENC or picture pack stretched more than 4 times (two zoom levels
   past its own) goes under finer CM93 and picture packs, though an ENC
   still stays over a pack.
5. Where nothing finer has data, the rough chart still shows. Overlay packs
   are always on top.

This is only for the chart you see. Checking a route does not use it, and
reads hidden charts too.

### If you had groups or your own order

Chart groups are gone, and so is your own order. On the first start after
the update, Dhruva says so once. If you had a group picked, the charts
outside it are switched off, so the screen looks the same. Switch them on
again in **Charts on screen**. The number keys no longer pick a group.

## Chart settings

**Menu → Settings → Chart settings** opens a panel over the map, so you see
each change at once. **Back** returns to Settings. All the settings are on
one page.

**Level of detail**: **Least**, **Standard** or **All**. **Least** hides
buoys, beacons and lights.

**Depths**, in metres, for charts that hold depth data (S-57 and CM93).
Picture charts keep their own colours.

- **Safety**: the bold line. Set it to your boat's draught plus a margin.
  The line follows the next depth line on your chart, so it can sit a
  little deeper.
- **Shallow**: darkest blue, right by the shore.
- **Deep**: palest water, from this depth on.

Change a depth with **−** and **+**, or tap the number and type. Each one
saves on its own. A depth in the wrong order is not saved; Dhruva says why
and what is still in force. **Depth numbers** shows the depths written on
the chart. At **All** they always show.

**Names and notes**: **All text**, **Buoy names** and **Light details**. The
last two are off while **All text** is off.

**Preferred charts**: a slider from **Wide area** to **Close-up**. Towards
**Close-up**, detailed charts show from further out. It works like OpenCPN's
chart zoom setting.

If only picture charts or the world map show here, the panel says that they
do not change.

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
