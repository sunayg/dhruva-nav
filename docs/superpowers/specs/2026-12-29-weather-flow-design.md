<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Weather flow: design

**Later the same day, parts of this were replaced:** the panels by
`2026-12-29-simpler-panels-design.md`, and how wind, waves and current look
by `2026-12-29-wind-look-design.md` (barbs, and stepped Sunset wind
colours). Where they differ from this text or its prototype, they win.

Date: 2026-12-29. Status: **approved by the user for 1.0: the flow (§2, §3),
then the rewritten §4 and §5 the same day.** Points
marked (my call) were settled while writing this.
Prototype: `2026-12-29-weather-flow-mocks.html` (open it in a browser).
Plan: `../plans/2026-12-29-weather-flow.md`.
Changes §5.2, §5.4 and §5.5 of `2026-12-22-weather-plugin-design.md`.

## 0. Rules for plugins

### Rule 1: nothing is tightly coupled

The user, 2026-12-29: "The most important rule of plugin is nothing is
tightly coupled to each other." And: "App should not provide weather buttons.
It should provide buttons." In practice:

1. **The app names no plugin** and works fully with none. It has no code, word
   or test that needs a particular one.
2. **A plugin names no other plugin** and needs none. It uses data any plugin
   may publish, by what the data is and never by who made it. With none
   there, it says what is missing and the rest of it works.
3. **A plugin knows the API and nothing behind it.** Types carry meaning.
   Nothing depends on the words of a message or on an order.
4. **Each updates alone.** One stopping, failing, going or being updated
   leaves the others and the app as they were.
5. **A block that suits one plugin only is a fault.** Each is tried on a
   second, unlike use before it goes in (§4.4).

### Rules 2 to 8

Recommended to the user on 2026-12-29 and added; they may still change them.
"Today" is what the code does now.

| Rule | Today |
|---|---|
| **2. Safety stays in the app.** Alarms, MOB and anchor watch never depend on a plugin, and no plugin can cover them | Holds. The safety code doesn't mention plugins, and engine tests raise the anchor alarm while plugins fail. Notices sit under every strip and never use the alarm's sound. A panel over the chart carries MOB. An alarm ends a pick; Task 5 closes the area panel too |
| **3. Ask first.** A plugin gets only the access the person allows | Holds. Permissions are shown with a reason at install, all or nothing, and each can be switched off later. Drawing, panels and its own small folder need none. The internet is only for the hosts it names |
| **4. The person decides.** A plugin can suggest a route, mark or track, but none is saved without a yes | Holds: drafts only. Its own files and what it draws are its own and need no yes |
| **5. The app owns the look.** Plugins give words and actions; the app does size, colour, night and place | Holds. The API has colour roles and no colours, pictures or positions on the screen |
| **6. Two uses or it stays out.** A new block must suit at least two different kinds of plugin | Holds on paper (§4.4): buttons, rows and ages for tides and AIS; "value here", "outside" and `show` for any gridded data; the chart as the area for any download; `wait` for routing. The "Harbours" sample proves the first three in code |
| **7. A 1.x update never breaks a plugin.** Add only; change or remove nothing until 2.0 | **Not proven yet:** the API is not frozen. It can be kept (§4.5), with the two checks in plan Task 17 |
| **8. Say what's wrong and leave cleanly.** A stopped plugin says why in plain words. Removing it takes its buttons and layers, and asks before deleting its data | Mostly. Removing asks, then deletes everything it had. Saying why is Task 13, and Task 15 for a plugin that no longer fits |

## 1. Why

The first try on a phone: the area could not be redrawn, nothing showed after
a download, a small area was invisible until zoomed in, two models drew over
each other, a second download could not be chosen, Routing chose its own
forecast, and the error words meant nothing. The user called it "extremely
unpolished". Fixing each one leaves a form in a menu and switches in another.

**Goal:** a sailor goes from the chart to seeing wind on it in three taps,
always knows which forecast it is and how old, and can change either there.

**Not goals:** new weather sources, auto-refresh, new chart drawing styles.

**Would be a failure:** a safety strip or MOB hidden by a weather control; a
forecast lost by a failed update; an old forecast that looks fresh.

## 2. What the person does

| Step | What happens |
|---|---|
| **Menu, Weather** | Get forecast opens over the live chart. The chart draws back so all that was on screen fits above the panel, in a dashed frame |
| Move or zoom the chart | The frame stays, the area follows. No corners. With an active route: **This view / Around route**, starting on the route |
| **Get forecast, 0.3 MB** | The panel closes, the chart goes back, the chip shows progress |
| Done | Wind shows by itself, with the time bar |

On the chart while weather shows, bottom left, two buttons:

- **What** ("Wind ▾"): Wind, Gusts, Waves, Rain, Pressure, Current, each with
  its value at the boat, or mid-chart when the boat is outside the forecast.
  Also: Barbs or Colours for wind, "Pressure lines on top", Hide weather.
- **Which** ("GFS, 6 h old ▾"): one row per model, with when it was made, how
  far it reaches and the wind it gives here. Tap one to show it. Update, Get
  another, Delete.

Also:
- A colour scale over the buttons while colours are drawn.
- When nothing shown has data at the chart's time, a line at the time bar
  says so: **Weather: no data after Fri 12:00**. A tap leads to Update.
- The forecast's edge is a dotted line. When mid-chart is outside it, a
  button says **No forecast here. Get it**, and opens Get forecast there.
- A tap on the sea outside the forecast offers the same.
- Menu, Weather with a forecast saved: a "Show on the chart" switch, Get
  another forecast, and Saved.
- Charts, Layers has one switch per plugin, named after it: **Weather**.

## 3. Rules

**One forecast at a time.** One model shows, with one quantity, plus pressure
lines if asked for. Areas of that model still show together (#213). Waves is
wave height as colours with direction arrows. Current comes from its own
models, so choosing it shows a current model, and offers to get one if none
is saved.

**What shows after a download.** The new model. The quantity stays as it was
if the new forecast has it, else wind, or current for a current model. If
weather was hidden by the person, a download they asked for shows it again
(my call: they just asked for it). A forecast that comes back at start-up
changes nothing.

**Update** fetches the newest run of that model for the same area, days and
contents. The old one stays on the chart until the new one is saved whole.
Only then is the old one removed, and only if the new area covers it all.
This is the one delete without a separate tap (my call; the user approved it
in the prototype). A failed, cancelled or partial download removes nothing.

**Age** counts from the model run, not the download: "6 h old". Over 24 h it
turns to the caution colour, as today.

**Area.** The frame has the shape of the whole chart. It is never smaller
than the plugin's smallest area. If it is too big the button is off with
"Too big: zoom in". Date line boxes work as before. Typing the four edges
goes; "Open a file" stays.

**Fewer choices.** Step length and separate quantities go. The step is 3 h,
or 6 h where the model has no 3 h. "Wind only" (NOAA) is the one switch for
slow links. The ask above the size limit stays, in the panel.

**Words.** Model names are short: GFS, ECMWF, ICON. Resolution, licence and
server are in the model list. Errors say what happened and what is still
true: "No internet. Still showing the one 31 h old." Times are local, like
the rest of the app (#219 for this plugin).

**Routing** (step 2, after weather) uses the wind of the model on the chart if it covers the start,
also while the chart shows that model's gusts or waves, else the newest that
does. With weather hidden, that is the newest. A person's own pick in Routing still wins, and the
panel says "Same as the chart" when it is.

**Safety.** The two buttons, the scale and "No forecast here" sit inside the
chart, clear of MOB and the map buttons, below every strip. When the chart is
too small they go first, then the job chip. Never a strip. While Get forecast
is open the panel carries MOB. An alarm or MOB screen closes it.

**Both sizes, all colours.** Tap areas 48 px Comfortable, 40 px Compact. On a
wide screen the panels sit beside the chart and the frame is the whole chart.

## 4. Where the work lives

**The app and engine** draw, place, colour and switch off. They know grids,
units, time and places. They do not know the word "weather".
**The weather plugin** owns the two buttons, the What and Which panels, what
shows, one model at a time, Update, Delete, and every word in them.
**Routing** is step 2 and is not needed for any of this (§4.6).

### 4.1 Everything in the app that knew about weather

| Was in the app | Now |
|---|---|
| What and Which buttons | **General:** chart buttons any plugin can set |
| What and Which sheets | **Plugin panels,** opened from its buttons, using a new list of rows |
| One model at a time, groups, pressure lines, "Wind by itself" (`first_wind`) | **Plugin:** it tells the engine which of its own fields to draw, and how |
| Age and "old after 24 h" | **General:** an age the app keeps counting. The plugin says when it is old |
| Values at the boat or mid-chart | **General:** a cell that says "this field's value here". The plugin never learns where the boat is |
| "No forecast here. Get it" | **General:** a chart button can be for places outside what the plugin shows. The plugin writes the words |
| Weather switch in Charts, "Show on the chart", "Hide weather" | **General:** one on/off per plugin, held by the engine, on all three places |
| Close when the download starts, open Get forecast from Which | **General:** a plugin can open and close its own panels after a press |
| Hidden hints for Update and Delete | **Gone:** they are the plugin's own buttons |
| "Weather here" on a tap | **General:** the title is the plugin's name |
| The chart as the area, dotted edge, time bar, job chip | **General already** |
| Barbs, arrows, colours, lines, the colour scale, and names and units of wind, waves and so on | **Stays.** They are ways to draw a grid. The app must own them so that Night has no white, numbers follow the person's units, and two plugins draw wind the same way. Any plugin can use them |

### 4.2 What the plugin API gains

All of it before the freeze, because records and variants cannot change
after it. The API goes from 0.1.0 to **0.2.0**, and every plugin is rebuilt
once. From 1.0 on that does not happen again (§4.5).

```wit
// types.wit
record panel-info { id: string, title: string,
    /// Listed in the menu. A panel only reached from a button says false.
    menu: bool }

record age { since-ms: s64,
    /// Shown in the caution colour once older than this.
    old-after-ms: option<u64> }

variant cell { number(..), time(..), position(..), text(..),   // as today
    /// "6 h old". The app keeps it right, even when the plugin is stopped.
    age(age),
    /// The value of the first of these fields that has data at the boat, or
    /// at mid-chart when none has data at the boat, at the chart time. The
    /// plugin is not told the place or the value.
    field-here(list<string>) }

/// Rows a person picks from (at most 200).
record ui-rows { label: string, rows: list<ui-row>, selected: option<string> }
record ui-row { id: string, title: string, detail: list<cell>,
    value: option<cell>, level: level }
// ui-kind gains rows(ui-rows); ui-action gains pick-row(string), the row's id

record chart-button { id: string, label: list<cell>, level: level,
    /// The panel it opens. None: `on-ui("chart-buttons", id, press)`.
    opens: option<string>,
    /// Only shown when mid-chart is outside every field the plugin shows.
    outside-only: bool }

// host-error gains, so that a plugin never reads the words of a message
// (added after the user's approval, under the first rule):
    offline, timed-out, no-room, not-found

// ui
/// Replaces the plugin's buttons on the chart: at most 3.
set-chart-buttons: func(buttons: list<chart-button>) -> result<_, host-error>;
/// Only after a person's press (as `jobs.start`), and only its own panels.
open-panel: func(panel: string) -> result<_, host-error>;
close-panel: func() -> result<_, host-error>;

// fields
enum field-look { barbs, arrows, isolines, isolines-fine, shading, numbers }
record field-show { field: string, look: field-look }
/// Which of its own fields the engine draws. Replaces the last list (at
/// most 16). A field nobody asked to show is not drawn.
/// Shown fields with the same source, quantity and level draw as one: at
/// each place the newest run that has data there, as today.
show: func(fields: list<field-show>) -> result<_, host-error>;
// field-info gains (added after the user's approval; the user is told with
// the results, and it can change until the freeze):
    /// On the chart now: its plugin shows it and is switched on.
    shown: bool

// net and jobs
/// Starts a fetch and returns at once. Only in a job.
start-fetch: func(req: fetch-request) -> result<u64, host-error>;
record panel-press { panel: string, node: string, action: ui-action }
variant wake { nothing, cancelled, press(panel-press),
    fetched(tuple<u64, result<fetch-response, host-error>>) }
/// Waits up to `ms` (at most 1,000) for the next thing. A press it returns
/// counts as `on-ui` until the next `wait`.
wait: func(job: u64, ms: u32) -> result<wake, host-error>;
```

Added 2026-12-30: while a plugin draws on the chart (layer features or shown
fields) and none of it touches the view, the app hides its chart buttons,
but not `warning` ones; `outside-only` ones keep their own rule.

One thing is a promise and not a type: the hint `area` = `view` on an area
item (the live chart picks the area; without it, today's field).
`fields-changed` is also sent when `shown` changes. `list-fields` promises no
order: a plugin looks at `shown`, `source` and `run-time-ms`.

**Why `wait`.** A plugin does one thing at a time, so today a press during a
download waits until the download ends. With What and Which in the plugin,
Gusts would do nothing for minutes on a slow link. `wait` lets a job answer
presses while it downloads. Routing can use it too.

### 4.3 What stays under the app's control

- **Place and size.** Buttons sit bottom left, inside the chart, clear of MOB
  and the map buttons, below every strip, in the theme's sizes. Two rows at
  most; the rest go under one "More" button. On a small chart they go first.
- **Colours.** A plugin sends `info` or `warning`, never a colour or picture.
- **The switch.** Off hides the plugin's buttons, fields and layers, and stays
  off after a restart. Layers keep their own switches under it, as today. Only the person turns it on again, by the switch or by
  a job they started that calls `show`. The app puts "Show on the chart" at
  the top of the plugin's menu panel, and "Hide Weather" (the plugin's name)
  at the end of a panel opened from a chart button.
- **When.** Buttons of a stopped plugin go; its fields and their age stay. No
  buttons while an alarm, MOB, a pick or a route edit has the screen.
- A press can start a job or propose a draft, as today. It cannot change a
  route, an alarm or a setting of the app.

### 4.4 Tried on two other plugins

On paper; neither is being built.

- **Tidal streams.** Button "HW Dover 14:20" (text and a time) opens its
  panel. Rows of ports with height now. Streams are `current-mps` fields:
  `show` with arrows. "No tide data here" is an `outside-only` button. Values
  follow the time bar. Nothing missing.
- **AIS.** Button "12 ships, closest 0.3 nm" turns to the caution colour:
  this is why buttons and rows have a `level`, which weather alone did not
  need. Rows of ships, each with its distance and "heard 3 min ago" (an age).
  A reordering list is why a pick sends the row's id and not its number.
  Missing, and not needed for 1.0: tapping a ship on the chart, and moving
  the chart to it. Both can be new calls after the freeze. A collision alarm
  would be Rust safety work, never a plugin button.

A small sample plugin that is not about weather goes in `plugins/` and is
what the app's tests run against.

### 4.5 Each works alone: what was checked

| Question | Answer, 2026-12-29 |
|---|---|
| The app with no plugins | Fine: nothing of weather or routing shows. Its code still says "weather" in names and in the title "Weather here" (Task 4), and nothing stops that coming back (Task 15) |
| Weather with no other plugin | Fine: it names and reads no other. A route is the app's own, and optional |
| One plugin crashes, stops, goes or is updated | Only that one is touched; engine tests cover it. All plugins under open licences share one helper process: if the process itself dies, all of them restart after a second. The app and its alarms are outside it |
| Low storage | Stops every plugin on purpose, to protect the alarms |
| An old plugin on a newer app, from 1.0 | Works. Tried with Wasmtime 48: a 1.0 plugin links on a 1.1 host |
| A newer plugin on an older app, from 1.0 | Refused at install with "Needs a newer Dhruva"; the installed one stays |
| Before 1.0 | A changed API needs a rebuild. The number stayed 0.1.0 when the types changed, so an old plugin installed and then failed. 0.2.0 fixes that |
| Weather read the words of the app's errors ("no such file", "no room", "timed out") | A fault under rule 3. Now cases of `host-error` |

**The Routing plugin installed today** was built for 0.1.0. After the app
updates it stops, and only it. Its row stays in the menu and says "Routing
needs an update to work with this version of Dhruva." Its boats and settings
are kept, and saved routes are the app's own. It works again once a rebuilt
Routing is installed.

**The kinds of data are a fixed list** (wind, waves, current, sea temperature
and so on), so that plugins share data without knowing each other. A new kind
needs a newer app. It comes as a new interface and breaks nothing.

### 4.6 Step by step

The user, 2026-12-29: "do it step by step. First, let's figure out the
weather plugin."

1. **The app's blocks and the weather plugin.** Emulator, then the user's
   phone. The two are built in separate repos and only meet at the API.
2. **Routing,** once the user is happy with weather. dhruva-routing PR #4
   waits. Known already:
   - Its permission text says "Read forecasts from Weather". It must say what
     it reads, not from whom.
   - It takes wind from any plugin, but with none it only says "No forecast
     here". It must say what to do.
   - It goes by the order of the list. It must use `shown`.
   - It can do nothing without a forecast. Wind typed by hand is possible
     (its engine takes any wind grid) and is the user's choice.

## 5. Approaches weighed

- **The app owns looking at weather, the plugin owns getting it** (this
  design's first version): no API change, but only weather gets good buttons,
  and every change to them needs a new app. Turned down by the user.
- **Plugins draw their own buttons and sheets** (pictures or web pages): no
  limits, but Night, tap sizes and strips are then up to each plugin.
- **Chosen:** general blocks drawn by the app, filled in by the plugin.

Left out to keep it small: icons, a plugin reading the chart's view, badges,
buttons placed by the plugin.

## 6. Later

Models compared in a table at a point; barbs over colours; several models in
one download; updating by itself on Wi-Fi.

## 7. End-to-end test findings

From the full test of today's flow, finished on 2026-12-29.

- **#223, the keyboard covers the field in use** (sev 2). The weather panels
  lose their typed fields, but every other plugin panel still has it. Fixed
  in plan Task 6.
- **#224, corner handles have no name for TalkBack** (sev 3). Weather no
  longer uses the handles. It stays open for plugins that use the plain area
  field.
- **Low storage stops every plugin,** on purpose, but the panel said "invalid
  input" and Weather left the menu. The app now says why: Task 13.
- **A silent server took 1 min 43 s** (three 30 s tries). Now one: Task 14.
- **Wrong or raw error words** for no internet, a server fault and a damaged
  file: Tasks 13 and 14.
- **A kill during a download** lost the area and Resume: Task 14.
- **#225, an area near the date line is cut at 180°** (sev 2) when drawn.
  The new frame works its edges out past 180°; "Draw on chart" is fixed with
  it in Task 5.
- **#226, a NOAA forecast across the date line lost its eastern half**
  (sev 2). Fixed on the weather branch.
- **#228, a forecast that has run out leaves the chart empty, with no
  reason** (sev 2, and a safety matter: no barbs can be read as no wind). The
  app says it for any plugin, in a line where the chart meets the time bar:
  "Weather: no data after Fri 12:00". A tap leads to Update. The app knows
  the times of the fields it draws, so the plugin can't forget to say it:
  Tasks 18 and 19.
- **#230, failed downloads that do not say what happened** (sev 2). Most in
  Task 14. A web page in place of a forecast, a Wi-Fi sign-in, "or another
  model", and two saved areas that read the same: Task 19.
- **#229, the full-disk notice** (sev 3). The raw error: Task 13. The notice
  that stays, and its double heading: Task 18.
- **#227, grey in a drop-down at Night** (sev 3): Task 18.

Held up well: all 11 models, retries, Resume, Cancel, downloads in the
background, and a failed download never removing the old forecast.
