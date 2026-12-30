<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Simpler chart settings and downloads

**Status:** approved for 1.0 on 2026-12-30, as the clickable prototype
`2026-12-30-simpler-chart-settings-mocks.html`. Open it in a browser: it is
the word and layout reference. Where this text and the prototype differ, this
text wins.

## Why

Chart settings today is one long page: folders, groups, "Show or hide
charts", "Vector charts", a detail slider, "Rescan" and "Rebuild", then a list
of raw file paths and errors. Get charts lists Nevada first wherever you sail,
because the US packs have no map box. A sailor needs three things: get charts,
see what is on the device, and set the safety depth.

## Goals

- From Charts to a running download in three taps.
- One short page that says what is on the device and if anything is wrong.
- The safety depth is easy to find and says what it does.
- Problems in plain words, with what to do. The raw text stays, under Details.
- Button labels are one or two words.

Not goals: new chart formats, automatic updates, any change to how charts are
read, picked or drawn, or to when the network is used.

## Approaches

1. **Reorder the page we have.** Least work, but it keeps five overlapping
   ways to manage charts (folders, list, groups, rescan, rebuild).
2. **A wizard on first start.** Helps once; every later visit is as before.
3. **One short page by task, details one tap down.** Chosen, from the
   prototype. More screens change, but each is small, and old ones go.

## Screens

Every page is a `DhruvaPage`, so the MOB button and the safety strips stay.

### Charts (`ChartSettingsPage`)

- Buttons **Get charts** (filled; only with downloads) and **Add files**.
- One card per download that is not done; a tap opens its Download page.
- An import that runs or has stopped keeps its line (Android).
- "N problem files / Your other charts work" when there are any; a tap opens
  Problem files.
- **On this device**: one row per set and folder. Line: "5 charts, 1 hidden ·
  Official, NOAA" / "· OpenSeaMap" / "· Your files". A tap opens the folder.
  With downloaded packs there is a quiet **Check updates**, which looks only
  when tapped. The answer shows in place: "1 update · 5 MB to download" with
  **Update**, or "Everything is up to date." A pack that could not be checked
  says so.
- Old folders the platform no longer lets us read (Android) stay as rows "No
  access to …", with **Import** and **Remove** in ⋯.
- **How they look**: **Depths** ("Safety depth 3 m"), **Detail** ("Standard"),
  **Groups** (names, or "None yet"; only with charts). When the saved depths
  could not be read, Depths says "Back to the defaults. Check them." in the
  warning colour. Detail at Least says "Least. Buoys and lights are hidden."
- ⋯ holds **Reload**: "Reload charts?", every chart is read again. It
  replaces "Rescan charts" and "Rebuild chart list". Opening the page checks
  the folders by itself, once, in the background ("Reading charts…"), so a USB
  copy shows up. It does not do so while an import or a scan runs.
- With no charts: "No charts yet. You see only a rough world map, not for
  sailing by."

### Add files

A dialog. Android: **Folder**, **Files**, the USB line with the real folder,
"Uninstalling Dhruva deletes its copies. Keep your originals.", **Cancel**.
Linux: **Folder** and **Type path**; its files stay where they are, so there
is no uninstall line.

### A folder

"Your files · 48 MB" or "Official, NOAA · 3 MB", then "Shown on the chart":
each chart with a switch, "Harbour · 1:12,000" under it (kind and "N areas
adjusted" for CM93). More than 12 charts get a search field. **Show** moves
the chart there. **Import again** (own imported sets, Android), **Rename**,
**Remove** (asks; a folder that is only listed says its files stay). This
replaces the "Show or hide charts" page.

Names: a rename shows here, on the Charts page, in "Charts here" and in the
automatic group. A finished download gives its folder the pack's title as its
name, unless the user already named it, so the list says "Rhode Island", not
"NOAA Office of Coast Survey Rhode Island".

### Problem files

Grouped by the engine's **problem kind**, never by reading the text in Dart:

| Kind | Heading | Text |
| --- | --- | --- |
| `partlyDamaged` | Partly damaged | These charts show, but parts can be missing. Get a new copy before you sail by them. |
| `unreadable` | Can't be read | Damaged or cut short, so they are left out. Copy or download them again. |
| `unsupported` | Not supported | Dhruva can't read this kind of chart, so they are left out. |
| `cancelled` | Withdrawn | The chart maker has cancelled these charts, so they are left out. Get the new ones. |
| `updateIgnored` | Update not used | The chart shows, but without this update. Get a new copy. |
| `missing` | Not found | If they are on a memory card, put the card back in. |
| `other` | Something else | Look under Details. |

`noAccess` is not listed here on Android, where it has its own row. Elsewhere
it is under "No access: Dhruva is not allowed to read these." Each row: the
file name and "In <folder>". **Details** opens the full path and the engine's
message. **Try again** is pinned at the bottom and reads every chart again.
Then: gone from the list, or still there. An empty list says "All your charts
can be read."

A partly damaged chart is found when it is drawn, so it can appear later.

### Get charts

- "Search a place" on top: finds packs by name.
- It lists what covers the **area in view** (Sunay, 2026-12-30: "it should be
  showing me what's available for the region I'm looking at"). This replaces
  the cross of the prototype. Phone: a map that opens as wide as the chart
  was. Laptop: the chart is the map; the outlines stay as today.
- "In this area" with the place, then the packs, smallest **area** first.
  Packs of 100 square degrees or more are under "Bigger areas", a world pack
  under "Whole world", and one with no box under "Area not known", so none
  goes missing.
- **All areas** lists everything by source; **This area** goes back. Search
  always looks through the whole world.
- More than 12 in view: the nearest first, and "Zoom in to see fewer."
- No official pack here, or no pack at all: it says so.
- A row: name, "Official, NOAA" or "OpenSeaMap", and the size, "On device" or
  what its download is doing. A tap opens its page. No Download buttons and no
  format badges in the list.
- Foot: "List from 23 Dec 2026" and **Refresh**. Sources that need a newer
  Dhruva come after it, as now.
- Texts for: nothing here, nothing found, no internet.

### Download page

Map with the pack's box; who makes it and any warning; to download / on this
device / free; Details with the format (KAP first, Single file second),
edition, licence, folder, and the uninstall line. **Download** is pinned at
the bottom. A hand-drawn box says "The box is a rough guide."

The page stays open: progress with **Pause** and **Cancel**, then **Resume**
and **Discard**, then **Show** and **Remove** with "On this device. 5 charts,
9 MB." What could not be read and the credit show there too, so the separate
result page goes. Mobile data: "You're on mobile data. This uses 48 MB." with
**Download** and **Wait**. Not enough space, no internet and a lost connection
each say what to do. Replacing a folder still asks first. An update still
never runs on mobile data. When Dhruva can't tell the network type, **Update**
asks first.

### Depths

A side view of the shore coloured by the three depths, then Safety first,
Shallow and Deep, each with −, the value (tap to type) and +. The page says:
"The bold line. Set it to your boat's draught plus a margin. The line follows
the next depth line on your chart, so it can sit a little deeper." A wrong
order is not saved and says why, and what is still in force. The three are
still checked and saved as a set by the engine. "For charts that hold depth
data. Picture charts keep their own colours." Steps: 0.5 m below 10 m, 1 m
above. The picture uses the S-52 colours of the colour mode.

The strip that says the saved depths could not be read opens this page.

### Detail

Least / Standard / All with one line each; Least warns "Buoys, beacons and
lights are hidden." Switches Text, Buoy names, Light details (the last two off
while Text is off). The slider "Closer charts appear", Later to Sooner, is
today's chart detail.

### Groups

One line on what a group is, **New group** (its dialog's button is
**Create**), rows, and "Folder groups" as a switch.

### The chart sheet, "On the chart"

- "Showing: All charts" opens the choice of groups (one tap to choose; the
  keys 0 to 9 work on the chart as now).
- Tides, plugins and their layers as today.
- "Charts here": eye, name, handle. The folder that must stay on says "The
  only charts here, so they stay on" in place of a lock.
- No charts here: "No charts here / You see only a rough world map." and
  **Get charts**.
- Last row "Chart settings · Safety depth 3 m".
- The automatic group of the app's own Charts folder is left out when it
  holds the same charts as "All charts".

## Engine

- `ChartErrorDto.kind` (table above), made in the engine crate beside the
  texts it classifies. `no_access` stays.
- `chart_folder_name(folder)`: the name shown for a folder.
- `Pack.title` (optional) in the source list: the name to show. `name` stays,
  because the folder on disk is made from it: a new `name` would leave an
  installed pack behind at its next update. Only the districts need a title.
- Boxes for the 45 US packs, from the chart outlines in NOAA's product
  catalogue (`tools/chart-sources/noaa_boxes.py`).
- `list_version` 2.

## Failure and safety

- Nothing here touches alarms, MOB, GPS or route following.
- Showing, hiding and depths work offline. Only size checks, downloads,
  Check updates and Refresh use the network, and only when tapped (opening a
  Download page asks the server for the size, as now).
- A failed save shows the engine's message and what is still in force.
- The background check on opening never removes a chart that is on the chart
  now, unless its file is gone (the engine's own rule).
- Both sizes, Day, Dusk and Night, Linux and Android, and large text: the
  main button stays reachable.
