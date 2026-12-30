<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Charts panel, Chart settings and My charts

**Status:** the decisions below are Sunay's, made on 2026-12-30 while trying a
clickable version. This write-up and its plan wait for approval. Nothing is
built and no release is set.
Open `2026-12-30-charts-panel-mocks.html` in a browser: it is the layout and
word reference, with made-up folders and a simple drawing for a map. Where it
and this text differ, this text wins.

## Why

The Charts panel mixes five jobs: the group that shows, layers (tides and
plugins), the order of the folders, charts on and off, and the way to the
settings. It has 6 controls and 3 more for each folder. A sailor opens it for
one thing: to see which charts are on the screen now, and to choose what to
see and what to hide.

Rule: **the panel holds what changes while sailing. What is set once lives in
Settings. A plugin's own settings live in the plugin only.**

## Decisions

1. The panel lists only the chart folders on the screen, each with a switch.
   A tap on the name shows its single charts.
2. No drag handles. The app orders charts itself. Saved orders are cleared.
3. Chart groups go, and with them "Showing: All charts".
4. A chart far too rough for the zoom goes under finer ones.
5. Chart settings and My charts open from Menu, Settings, not from the panel.
6. All nine chart settings stay, with today's defaults, on one page. None is
   removed, merged or hidden behind another page.
7. Tides on and off moves to Settings, Tides.
8. The Weather and Routing switches move into each plugin's own screen.
9. A plugin's own settings stay in the plugin only. This holds for every
   plugin.

Chosen while designing, shown in the clickable version, not objected to:
the title "Charts on screen"; the last chart can be hidden too; a hidden
folder keeps its place and goes grey; of two overlay packs with one scale the
smaller lies on top; a covered folder says "Under …".

Not goals: new chart formats, any change to Get charts, to when the network
is used, or to the plugin API.

## Approaches

1. **Tidy the panel we have** (headings, fewer rows). Least work, but it keeps
   the five jobs and two ways to hide a chart.
2. **One Charts screen with tabs.** Everything in one place, but the map is
   covered while you choose, so you cannot see what a switch does.
3. **One job per place.** The panel shows and hides, over the map; settings
   and files go to Settings. Chosen.

## Charts on screen (the panel)

- Opens from the Charts button, as now: a sheet on a phone, the side column
  when wide. The map stays in use beside it, and the list follows the map 300
  ms after it comes to rest, as now.
- One row for each folder with a chart that touches the screen, topmost
  drawn first. World maps are never listed.
- A row: the folder's name, one small line, a chevron when the folder has more
  than one chart, and the switch. The line has, in this order and only when
  true: "3 charts" (those on the screen), ", 1 hidden", "Zoom in to see",
  "Under Harbour pictures" (its charts lie wholly under that folder's here).
- The switch hides or shows the whole folder, everywhere. With some charts
  hidden it is on, and a tap hides all.
- The folder's charts: name, then place and scale ("Cowes · 1:8,530"). CM93
  says "CM93 (not official)". The place is the nearest name in the app's
  offline place data, left out when there is none. Charts that share a name
  show the file name in place of the place.
- **Hidden charts.** Any chart can be hidden, also the last one. When every
  chart here is hidden the panel says "All charts here are hidden", and with
  the panel closed so does a card on the map, with **Show**, which shows the
  folders here. The dot on the Charts button stays while anything is hidden.
- **No chart here.** "No charts here. You see only the world map." with **Get
  charts**. This is the only place the panel offers it.
- A renamed folder, a failed chart or a new download changes the list at once.

There is one way to hide a chart. Today there are two (a switch in the panel,
"Shown on the chart" in settings), so a chart hidden in settings cannot be
brought back in the panel.

## Which chart lies on top

Bottom to top: world map; CM93; picture packs; ENC and KAP; overlay packs.
Within ENC and KAP the finer is on top, and an ENC wins a tie. This is what
the app does today when no order was saved. Two changes:

**Ties.** Two raster charts of one kind and one scale: the one covering the
smaller area lies on top. If that is equal too, by path. Today it depends on
the order the files were found in.

**Too rough.** Every KAP and ENC lies above CM93 today, however rough it is. A
1:10,000,000 ocean chart hides a detailed harbour.

- *Stretch* is the chart's scale divided by the scale of the view
  (`view_scale(z)`, the figure the app uses everywhere). A chart is too rough
  when it is stretched **more than 8 times**, which is three zoom levels past
  its own.
- A chart that is too rough goes under every finer chart below it in the
  list: CM93 and picture packs. It is compared with what is really there: with
  a CM93 cell's own level, not with CM93 as a whole. Where CM93 has only a
  coarser cell, the KAP stays on top.
- A picture pack is judged by what it draws in the tile: where it has no
  fine pictures and enlarges coarse ones, the coarse level's scale counts.
- It holds for KAPs, ENCs and picture packs. Overlay packs always stay on top.
  A pack still never cuts an ENC: a pack's outline says little of where it has
  tiles. So a too rough ENC still lies over a finer pack.
- **It cannot leave a blank patch.** A KAP is never dropped: it is still drawn
  below, so wherever CM93 or a pack has nothing it shows, as now.
- **It cannot flicker.** The rule uses only the zoom level of the tile, so one
  zoom always gives one picture. There is one change of chart for each pass
  through the limit, like the changes the app makes today. The latitude is
  left out on purpose: with it, neighbouring tiles could decide differently.
- A tap for chart information asks the chart that is drawn.

Is 8 a good start? Worked out for typical scales: a 1:10,000,000 chart goes
under from zoom 9, 1:1,300,000 from 12, 1:400,000 from 14, 1:100,000 from 16
and 1:25,000 from 18. Chart series step by about 4, so the next finer chart
has long taken over by then. At 4, a 1:100,000 chart that is still readable
would go under one zoom level earlier; at 16, an ocean chart would still hide
a coast at zoom 9. So 8 is a sound first value. It is one constant, to be
checked on real charts before the change is merged. At 60° N the picture is
really stretched twice as much as the figure says; look there too.

**A missing or wrong scale.** A KAP with scale 0 counts as 1:100,000,000
today, so it would always be too rough. When a KAP has no scale, or one more
than 10 times off what its picture says, use the picture: metres covered by
one dot at the middle of the chart, divided by 0.0002 m (a printed dot; old
scans have 0.0001, screen-made charts about 0.00026). Packs take theirs from
their zoom levels already.

**Not touched:** a route's safety check. It has its own order, reads the
finest data and ignores what is hidden.

## People who have an order or a group now

On the first start after the change, once the charts have been read:

- **Saved order:** cleared. The message line says once: "Dhruva now orders
  charts by itself, the most detailed on top."
- **A group is picked:** every chart outside it is switched off, so the screen
  looks the same. It says once: "Chart groups are gone. The same charts still
  show." with **Charts**, which opens the panel.
- **No group picked:** nothing changes, nothing is said.
- **Charts hidden in settings** become charts switched off in the panel.
- Hand-made groups stay in the data file but nothing reads them.

It is one save: all of it or none. If it fails, or the start is cut short, the
old group still holds and the next start tries again. A chart on a memory card
that is out at that moment shows when the card is back.

New files in a folder that is wholly hidden start hidden, so a chart update
does not bring half a folder back.

The keys 0 to 9, which pick a group on Linux, do nothing any more.

## Chart settings

Menu, Settings, Chart settings. It closes the pages and opens as a panel over
the map (the side column when wide), so every change shows at once. Back
returns to Settings.

In this order, all on one page, defaults as today:

1. **Level of detail:** Least, Standard, All, with today's line under it. At
   Least the line is a warning: "Buoys, beacons and lights are hidden."
2. **Depths:** Safety, Shallow, Deep (− and +, and typing, as today), Depth
   numbers.
3. **Names and notes:** Text, Buoy names, Light details.
4. **Closer charts appear:** Later to Sooner.

- When only picture charts show here: "Harbour pictures is a picture, so it does not
  change." When only the world map shows: "Only the world map shows here. It
  does not change."
- A depth that is out of order or not a number is refused with the reason, and
  the page says what is in force, as today. Closing the panel with a depth
  still typed saves it, or says "Not saved".
- The picture of the shore from the side goes: the map shows it.
- The strip that says the safety depth was lost stays on the chart and opens
  this panel. The row in Settings says it too.

## My charts

Menu, Settings, My charts. Get charts, Add files, running downloads and
imports, problem files, Check updates, the folders on this device; then the
chart credits, which sit under the panel today and must stay in the app. A
folder has Show, Rename, Remove, Import again and its list of charts, without
switches. The row of a hidden folder says "Hidden". **Show** goes to the chart
with the panel open, where it can be switched on.

**Reload goes.** Opening the page finds new and changed files. "Try again"
under Problem files does the same full read. The one case left is a file
changed without a new size or time; removing the folder and adding it again
covers it.

## Tides

"Tides on the chart" is the first row of Settings, Tides.

## Plugins

**Rule for every plugin: its own settings are in its own screen and nowhere
else in the app.** Its screen is the panel it lists in the Menu. The app's
Plugins page stays for what is the app's: what the plugin is, what it may do,
muting its notices, install, update and remove.

- **Show on the chart.** The app already draws this switch at the top of every
  plugin's Menu panel (`panel_view.dart`). So the panel's copy only has to go.
  The switch is kept over a restart, and the panel of a plugin that is off
  still opens from the Menu, so it can be switched on again.
- **A stopped plugin.** Its screen still opens from the Menu and says "… has
  stopped" and why. What it drew stays on the chart, but today the switch is
  left out there. It must be shown, or old lines could not be hidden.
- **Layers and opacity,** today under "More" in the panel, go below that
  switch, folded under "Layers", only for a plugin that has layers.
- **Settings a plugin declares** (a form the app draws, today on the Plugins
  page) open from a **Settings** button in the head of the plugin's screen.
- **A plugin with no Menu panel** has no screen of its own. For it alone these
  three stay on its page under Plugins.

None of this changes the plugin API: the app draws all of it from what plugins
already declare. Weather declares a settings form and no layers; Routing
declares layers and no form. The isochrones switch (#338) is Routing's own.

## Floors

Both sizes, Day, Dusk and Night, 200 % text on 360 × 640. MOB and the safety
strips stay on every page and panel. All of it works offline.
