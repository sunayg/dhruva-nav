# Menus: simpler, with a sidebar on wide screens — design

Date: 2026-12-25. Status: approved by the user (2026-12-25).
Mocks: `2026-12-25-menu-redesign-mocks.html` (open it with no `#` to see
every picture; `#c1` etc. shows one). Pictures named below by their id.

## Why

The owner finds Dhruva's menus too complicated. Settings is one long page
of 12 sections; the Menu mixes places (Marks, Routes) with actions (New
route, Start recording); the map keeps a Day/Dusk/Night button that is
used twice a day. On a laptop every list is still a phone-shaped bottom
sheet or a full page that covers the chart.

This design makes the menus simpler on every device, and on a wide window
puts them in a sidebar so the chart stays in view while you work.

## Goals

- The chart screen holds only what is used often.
- One menu, split into **actions** (do it now) and **places** (open a
  list), the same on phone and laptop.
- Settings becomes a short list of pages, each about one thing.
- Marks, Routes and Tracks work the same way as each other.
- On a wide window, a sidebar replaces the floating buttons, the Menu
  sheet and the full pages, so the chart is never covered.
- Fewer taps or no more taps for common tasks while sailing; one more tap
  is accepted for set-up tasks in Settings.

## Non-goals

- No new features beyond **Mark here** (below), the anchor radius
  preview circle, and pack outlines on the main chart in Get charts
  (wide). No change to what the engine does.
- One new key only: **Esc** goes back one step in the sidebar (then
  folds it). Keys 0–9 (chart groups) and Pause / Ctrl+Space (MOB) stay
  as they are.
- No automatic Day/Dusk/Night by sunrise and sunset (a possible later
  issue).
- No change to the alarm screen, the MOB screen, the safety strips, the
  SIMULATOR banner or the instrument strip.
- No Windows, macOS or iOS work.

## Anti-goals (failure even if it works)

- Anything floats over the chart on a wide window other than the readout
  box and the chart's own marks and symbols.
- A toolbar of small icons, on any device.
- MOB can't be seen or reached, on any screen, in any size, with the
  sidebar open, folded, or on any page.
- A safety strip, the alarm, MOB screen or SIMULATOR banner folds or
  hides.
- White anywhere at Night.
- Headings that describe the UI's logic ("Do now", "Open"). Groups are
  shown by shape and space; labels use plain sailing words.

## Constraints (from CLAUDE.md and earlier designs)

- Compact and Comfortable both work; sizes come from `DhruvaSizes`
  (new fields need a Compact and a Comfortable value).
- Tap targets ≥ 40 px, ≥ 48 px in Comfortable. Instrument numbers ≥ 40 px.
- Day, Dusk and Night apply to every new panel and page.
- Linux desktop and Android (min API 26).
- The anchor watch shows only where it is allowed (fixed Boat GPS); it is
  hidden on Android for now (#86).

### Earlier decisions this design changes

1. **UI size design (2026-12-20), non-goal "no change to the layout based
   on window size".** The sidebar appears by window width. The size
   setting still decides Compact or Comfortable sizes inside it.
2. **Chart folder order design (#106, 2026-12-25): "Laptop: bottom sheet
   as today (no side panel)".** On a wide window the Charts sheet now
   opens in the sidebar. On a narrow window it stays the bottom sheet,
   unchanged.
3. **The Colour button on the chart** goes; colour moves into the menu.
4. **The chart group button shows the group's name** ("All charts"). It
   becomes the layers icon only.

## Approaches considered

### Where the menus go on a wide screen

| | Approach | Trade-off | |
|---|---|---|---|
| A | The floating buttons move into a thin strip at the side; Menu still opens a sheet; pages still cover the chart | Small change; the chart is still covered by every page (mock `a`) | Rejected |
| B | **The menu lives in a sidebar; every place opens inside it** | Bigger change; the chart stays in view, e.g. pick a route and see it (mocks `b2`, `c1`) | **Chosen** |

### When the sidebar appears

| | Approach | Trade-off | |
|---|---|---|---|
| 1 | **By window width** | Automatic; a tablet held sideways gets it; a narrow laptop window gets the phone layout | **Chosen** |
| 2 | By the Size setting (Compact = sidebar) | Easy to explain; tablets never get it; a touch-screen laptop on Comfortable loses it | Rejected |

### Where actions go

| | Approach | Trade-off | |
|---|---|---|---|
| a | **At the top of the menu / sidebar** | 2 taps on a phone, always visible on a laptop; no extra button | **Chosen** |
| b | A strip of labelled action buttons along the chart | 1 tap, but costs chart space all the time | Rejected |
| c | A second "Actions" button next to Menu | Two buttons to choose between | Rejected |

## The design

### 1. Two layouts, chosen by window width

- **Narrow** (phones, narrow windows): the chart with floating buttons,
  as today, minus Colour.
- **Wide** (laptops, tablets held sideways): the chart and a sidebar on
  the right. No buttons float over the chart.
- The switch is by the window's width in logical pixels. The cut-off and
  a small gap between switching up and down (so dragging a window edge
  doesn't flicker) are the builder's call; aim at "a small laptop screen
  gets the sidebar, a phone in landscape doesn't".
- The size setting (Auto / Comfortable / Compact) still sets the size of
  everything in both layouts. A tablet in Comfortable gets a touch-sized
  sidebar.
- **Crossing the cut-off keeps what is open.** A place open in the
  sidebar becomes the same place as a full page when the window narrows,
  and the other way round. So a place's state lives outside the sidebar.
- **Short, wide screens.** Today the safety strips move to a column on
  the left when the screen is short (`stripsBeside`, keeping
  `sideChartFloor` for the chart). If the strips' column, the sidebar
  and `sideChartFloor` don't all fit, the sidebar folds by itself (MOB
  and Centre stay in the folded strip). The strips never give way.

### 2. The chart screen, narrow (phone)

From the top: SIMULATOR banner and safety strips (unchanged), readout
box, chart, instrument strip (unchanged). Floating buttons, bottom right:

1. **MOB** (unchanged, hold to raise).
2. **Charts**: the layers icon only, no group name. The tooltip says
   "Charts". The small mark when some charts are switched off stays.
   Opens today's Charts sheet (#106), unchanged.
3. **Menu**.
4. **Centre on boat**.

The Colour button is gone. In Compact the slim strip holds Menu and
Centre (two, not three).

Switching groups with keys 0–9 shows a short message, "Group: <name>",
since the button no longer shows the name.

### 3. The chart screen, wide (laptop) — mock `c1`

The sidebar on the right, full height between the top strips and the
instrument strip:

- **Top, always there:** MOB and a "Centre on boat" button.
- **Below:** the menu (section 4), or the place opened from it. A place
  has a header with **‹** (back to the menu) and its title, and on some
  pages a **⋯** for rare actions.
- **Bottom:** "Fold the sidebar", and the credit line (section 9).
- **Folded:** a thin strip with MOB, Centre and a button to open the
  sidebar again (as mock `a`, without Charts and Menu). The fold state is
  kept across restarts (builder's call if that turns out awkward).
- The sidebar's width is a new `DhruvaSizes` field (about 300 px
  Compact, more in Comfortable). The chart gets the rest.
- MOB keeps its full size (`DhruvaSizes.mobButton`) in the sidebar and
  in the folded strip.
- **Everything that opens over the chart today opens in the sidebar on
  wide** (my call, from the review): what's at a tapped point, the mark
  sheet, the MOB mark sheet, the position panel, the tide panel, the
  CM93 offset sheet, the GPX import preview, a route point's sheet, and
  the pushed pages below a place (Download, chart import, group edit,
  tide credits). Each opens as a place on top of whatever the sidebar
  showed; ‹ returns to it. The tide panel's graph may need the sidebar to
  widen while it is open (builder's call).
- **Editing a route (wide):** the sidebar shows the route's name, its
  point list with legs, **Undo point**, **Done** and **Cancel** (today's
  `RouteEditBar`, moved). MOB and Centre stay at the top. Tapping the
  chart adds a point, as today. Narrow keeps today's edit mode.
- On a narrow window, anything the sidebar would show opens as today: the
  menu as a bottom sheet, places as full pages, the Charts sheet as a
  bottom sheet. The app's own MOB button shows over every sheet and page,
  as today (the mocks of the phone menu leave it out by mistake).

### 4. The menu — mocks `c1` (wide), `c2` (narrow)

Two groups, no headings: big labelled buttons above, a list below.

**Actions** (2 × n grid of large buttons, icon + label):

| Button | Does | Notes |
|---|---|---|
| **Mark here** | Drops a mark at the boat's position now, named "Mark 25 Dec 14:32" (date and 24 h local time) | The sheet closes, the mark shows on the chart, and an "Undo" message stays about 8 s. Disabled, with a short reason, when there is no fix or the fix is stale (the same rule as the GPS-off strip). |
| **Start track** | Starts recording | Becomes **Stop track · recording** with a red dot while recording. Outlined like the other buttons: filled red is kept for MOB. |
| **New route** | Goes straight to drawing a route on the chart | Same as today's "New route" |
| **Drop anchor** | Opens the Anchor place set to arm (section 8) | Linux: always shown; disabled with "Needs a boat GPS (Settings › GPS)" until this device is the Boat GPS. Android: hidden, as today. Reads **Anchor watch on** when armed and opens its status |

**Places** (list rows with ›): **Charts** (wide only; narrow keeps its
layers button), **Marks**, **Routes**, **Tracks**, **Settings**.

The separate "Anchor" item of today's menu goes; the Drop anchor button
is the way in. The Tracks row while recording shows a red dot.

Under the buttons, one full-width three-way choice: **Day | Dusk |
Night**, the current one filled (the same control as Base | Standard |
All). Each mode is one tap once the menu is open, and Night never jumps
to Day by accident. It replaces the cycling Colour button the mocks
`c1`/`c2` show (chosen by the user after the review: a cycling button
went from Night straight to bright Day).

Taps on a phone: Mark here, track, new route, any colour mode, anchor:
2 each.
On a laptop: 1 click each, always visible.

### 5. Settings — mocks `e1`, `e2`

A list of five rows, each with a grey line showing what is set now:

| Row | Grey line example | Page holds |
|---|---|---|
| **Charts** | 3 folders · 2 groups | §5.1 |
| **GPS** | Simulator on | §5.2 |
| **Display** | Compact · True bearings | §5.3 |
| **Tides** | 2 tide files · metres | §5.4 |
| **About** | Version 0.2.0 | §5.5 |

Colour mode leaves Settings (it is in the menu). Nothing new goes deeper
than Settings › page › one more page; today's deeper pages (editing a
group, tide credits) stay as they are.

Fields save on their own (when you leave the box or press Enter); there
are no Save buttons. A small "Saved" tick shows by the box for a moment.
A bad value turns the box red with a plain message saying how to fix it,
and nothing is saved until it is fixed. Leaving the page with a bad value
keeps the old value and says so in a message.

#### 5.1 Charts — mocks `f1`, `f2`

1. **Get charts ›** (grey line "Download chart packs").
2. **Folders** heading, one row per folder: name and chart count, **⋯**
   with Remove, Update (downloaded and imported sets, as today) and, on
   Android when access is lost, Import. Below:
   **+ Add folder** (Linux) or **+ Add charts** (Android: folder or
   files). "Type a path instead" moves inside the add step.
3. **Chart groups ›** (today's page).
4. **Show or hide charts ›** (today's page, single charts).
5. **Vector charts ›** (grey line shows safety depth and category).
6. **Chart detail** slider (Less … More), inline.
7. **Rebuild chart list**, a plain text button at the bottom.

Android's "no access" notices and any import errors keep showing on this
page as today.

#### 5.1.1 Vector charts — mocks `g1`, `g2`

- **Depths**: Shallow, Safety, Deep side by side, "m" inside each box;
  Safety drawn in the accent colour. Auto-save; if the order is wrong
  (shallow ≤ safety ≤ deep), a red box and "Safety must be between
  shallow and deep" (or the matching message). The explanatory line and
  the Save button and "Not saved" go.
- **Display category**: one three-way choice, Base / Standard / All.
- Three switches, no heading: Text on charts, Buoy and beacon names,
  Light descriptions.
- The S-52 restore error notice stays at the top when present.

#### 5.2 GPS — mocks `h1`, `h2`

- **This device is the boat GPS** switch with its one-line question.
  Shown only where the anchor watch is allowed; not shown on Android.
- **Simulator** switch, one grey line ("A pretend boat at the chart's
  centre. Off again after a restart."). When on: **Speed (kn)** and
  **Course (°T)** boxes, auto-saving.
- Later position sources (NMEA etc., on hold) will live on this page.

#### 5.3 Display — mocks `h1`, `h2`

- **Size**: Auto / Comfortable / Compact, grey line "Auto picks
  <size> here."
- **Bearings**: True / Magnetic / Both.
- **Variation**: shown only when Bearings is Magnetic or Both.
  Automatic / Manual. Automatic shows the model name and "Valid to
  <year>", and a **Load WMM file** text button (Remove file when one is
  loaded). Manual shows one auto-saving box ("like 3.5 W or 2 E").

#### 5.4 Tides — mocks `h1`, `h2`

- **Tide files**: the built-in stations with a switch; added files with
  **⋯** (Remove); **+ Add tide files** ("Type a path instead" inside the
  add step). The "No tide data" notice stays when every set is off.
- **Height**: Metres / Feet.
- **Time zone**: Device / Station / UTC.
- **Credits**, a text button.

#### 5.5 About

Name, version, licence line, and the "Not for primary navigation" box.
Also the map data credits (section 9).

### 6. Marks, Routes, Tracks — mocks `i1` (wide), `i2` (narrow)

The same pattern on all three:

- **Rows are quiet**: name and one grey line. Tapping a row opens it
  (one open at a time) to show its buttons: the main one filled, one
  more, and **⋯** for the rest. Delete is under ⋯ and still asks first.
- **Wide**: tapping a row also shows it on the chart straight away
  (centre on a mark, fit a route or track), while the list stays open.
- **Narrow**: the main button is **Show on chart**, which closes the page
  and zooms to it, as today.
- **Import GPX** and **Export all** move to the **⋯** next to the title.

| Page | Top | Row grey line | Open row buttons | ⋯ |
|---|---|---|---|---|
| Marks | Search box with count; newest first | Position | Go to (wide) / Show on chart (narrow), Rename | Delete; on narrow also Go to |
| Routes | **+ New route** | Length · points; FOLLOWING tag on the active one, which sits first | Follow / Stop following, Edit; the legs (bearing, distance) listed | Export, Delete |
| Tracks | **Start track / Stop track** (red when recording) | Length · duration; RECORDING on the live one, which sits first | Show on chart / Hide, Export | Delete |

Today's separate "Stop following" button at the top of Routes goes; Stop
following is the open active route's main button, and the active route's
row is open when the page opens. Deleting the followed route or the
recording track first asks to stop it, and says so. Rename already
exists in the mark sheet on the chart; the list just reaches it too.

### 7. Charts in the sidebar (wide) — mock `j1`

The same contents as the #106 Charts sheet: groups (with their 0–9 key
hint and a tick on the current one), the Tides switch, and "Charts here"
with eye and drag handle per folder. Heading "Charts here" (the "· top
draws over bottom" part can go; the drag handles say it). In the sidebar,
"Charts here" refreshes when the chart stops moving, not only when it
opens. As in today's sheet, when no chart covers the view, "All charts"
says "No charts here" with a **Get charts** button. Narrow windows keep
the bottom sheet as it is.

### 8. Anchor — mocks `j2`, `j3`

Only where the anchor watch is allowed (Linux today). Wide: a place in
the sidebar. Narrow (a narrow Linux window): the same contents as a full
page, without the preview circle being visible behind it.

- **Not armed**: the radius slider with its value, **Drop anchor here**.
  While the Anchor place is open and not armed, a dashed circle of that
  radius is drawn around the boat on the chart and follows the slider.
- **Armed**: a status box (distance from the anchor, radius), **Turn the
  anchor watch off** (still asks: "Nothing will wake you if the anchor
  drags."). The armed circle on the chart is solid.
- Every notice the anchor page shows today stays (sound may be on,
  restore error, monitor lost, service error, notification and sound
  player warnings, not allowed here).
- Arming is still refused on any source other than the Boat GPS (engine
  rule, unchanged). The anchor strip on the chart still opens this place.

### 8a. Get charts — mocks `j4` (wide), `j5` (narrow)

- **Wide:** no map of its own. The packs' outlines are drawn on the main
  chart while Get charts is open (dashed for packs not downloaded, solid
  for downloaded). The sidebar lists the packs over the chart in view,
  smallest first; pan the chart and the list follows. Each row: name,
  format, size, and **Download** (or a progress bar and "Downloading",
  or "Downloaded"). Tapping a row's name fits the chart to its outline.
- **Narrow:** a map on top (today's pack map) and the same list under
  it.
- The three tabs (Map, List, Downloads) go. Progress shows in the rows;
  "Check for updates" and "Refresh list" go to the **⋯**. A region with
  more than one source opens its rows' choices in place (as the open rows
  in section 6) instead of today's separate Download screen; the detail
  is the builder's call.
- The offline notice and errors show at the top of the list, as today.

### 9. Map data credit

The OpenStreetMap Foundation's attribution guidelines
(osmfoundation.org/wiki/Licence/Attribution_Guidelines, read 2026-12-25)
allow the credit in a corner of the map or next to it, and allow it to
fade after five seconds or on the first pan or zoom, if it can still be
found (an (i) button or About).

- **Narrow**: today's credit box shows when the chart opens and whenever
  the credit text changes, then fades after five seconds or on the first
  pan or zoom. A small **(i)** button (≥ tap floor) stays in that corner
  and brings it back. "Not for primary navigation" stays part of the
  credit text, as today, and fades with it (my call; it is always in
  About).
- **Wide**: the credit sits as one line at the bottom of the sidebar, and
  never fades. When folded, the narrow rule applies. (So the credit
  never floats over the chart on wide.)
- About also lists the credits.
- OpenSeaMap's own licence page could not be read (404); the builder
  should check its terms before shipping the fade.

### 10. Night and sizes

Every new panel, button, grid and page uses the theme's colours: red on
black at Night, no white. At Night everything is red, so
filled red stays for MOB only: Stop track is an outlined button with a
red dot, and the FOLLOWING and RECORDING tags are outlined text. The
builder adds Night mocks (or golden tests) for the menu and the list
pages. Every new
size goes into `DhruvaSizes` with a Compact and a Comfortable value.

## Taps, before and after (phone)

| Task | Before | After |
|---|---|---|
| Day / Night | 1 | 2 |
| Centre on boat | 1 | 1 |
| Switch chart group | 2 | 2 |
| Start / stop a track | 2 | 2 |
| New route | 2 | 2 |
| Mark at the boat | — (hold on the chart, aimed) | 2 |
| Follow a route | 3 (Menu, Routes, Activate) | 4 (Menu, Routes, row, Follow); kept at 4 by the user's choice, rows stay quiet |
| Drop anchor (where allowed) | 3 | 3 |
| Get charts | 3 + scroll | 4 (Menu, Settings, Charts, Get charts) |
| Size, Simulator | 3 + scroll | 4, no scroll |

On a laptop every action is 1 click, and nothing covers the chart.

## Left to the builder

- The width cut-off and the gap between switching layouts.
- Sidebar widths per size; the folded strip's width.
- Icons (the mocks use placeholders).
- Animations (sidebar fold, row open).
- Whether the fold state is saved.
- Exact error messages for auto-saving boxes, in plain words.
- Whether the Settings › Charts page scrolls inside the sidebar on short
  windows (it may; no scroll area inside another).
- The order of plans: this can ship in parts (menu split and Colour, then
  Settings pages, then the sidebar, then list pages), each a PR.
