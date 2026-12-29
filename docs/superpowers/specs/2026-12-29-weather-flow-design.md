<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Weather flow: design

Date: 2026-12-29. Status: **prototype and "core flow in 1.0" approved by the
user, 2026-12-29.** Points marked (my call) were settled while writing this.
Prototype: `2026-12-29-weather-flow-mocks.html` (open it in a browser).
Plan: `../plans/2026-12-29-weather-flow.md`.
Changes §5.2, §5.4 and §5.5 of `2026-12-22-weather-plugin-design.md`.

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
- The forecast's edge is a dotted line. When mid-chart is outside it, a
  button says **No forecast here. Get it**, and opens Get forecast there.
- A tap on the sea outside the forecast offers the same.
- Menu, Weather with a forecast saved: a "Show on the chart" switch, Get
  another forecast, and Saved.
- Charts, Layers has one **Weather** switch.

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

**Routing** uses the wind forecast shown on the chart if it covers the start,
else the newest that does. A person's own pick in Routing still wins, and the
panel says "Same as the chart" when it is.

**Safety.** The two buttons, the scale and "No forecast here" sit inside the
chart, clear of MOB and the map buttons, below every strip. When the chart is
too small they go first, then the job chip. Never a strip. While Get forecast
is open the panel carries MOB. An alarm or MOB screen closes it.

**Both sizes, all colours.** Tap areas 48 px Comfortable, 40 px Compact. On a
wide screen the panels sit beside the chart and the frame is the whole chart.

## 4. Where the work lives

**Engine (Rust).** Owns what shows: one stored "weather view" (publisher,
source, group, pressure lines, wind look, hidden). It drives the layers that
are on. Draws at least one glyph for each area at any zoom. Gives each
forecast's areas.

**App (Dart).** The buttons, sheets, frame, edge and the Weather switch. No
choosing logic.

**Weather plugin.** The short panel, Update, the replace rule, the words.

**Routing plugin.** Takes the first wind forecast in the list that covers the
start.

### Plugin API: no type changes

Three rules go in the plugin guide before the freeze:

1. **Hint `area` = `view`** on an area item: the app keeps the chart live and
   sends the framed box when the chart comes to rest. An app that does not
   know the hint shows today's area field, so the panel still works.
2. **Hints `forecast-update` and `forecast-delete` = the dataset id** on a
   button (and `forecast-delete-yes`, `forecast-delete-no` on the ask). The
   app's own forecast list presses that button for the person. So no way for
   the app to start a plugin's job is needed: jobs still start only from a
   press in a panel. **Hint `close` = `start`** on a button: the app closes
   the panel when the press starts a job.
3. **`list-fields` order:** the fields of the forecast on the chart first,
   then newest run first. `fields-changed` is also sent when that changes.

The app shows Update and Delete only if the plugin's panel has those buttons,
so another weather plugin without them still gets everything else.

## 5. Approaches weighed

- **Fix today's flow** (Wind on by itself, corners that drag): done as a
  stopgap in PR #221. Leaves the long form and the hidden switches.
- **The app does all weather itself:** smoothest, but the plugin system then
  has no real user, and other weather plugins could not take part.
- **Chosen:** the app owns looking at weather, the plugin owns getting it.

## 6. Later

Models compared in a table at a point; barbs over colours; several models in
one download; updating by itself on Wi-Fi.

## 7. End-to-end test findings

The full test of today's flow was still running when this was written. Its
one finding so far, the keyboard hiding the corner being typed, goes away
with the typed corners. Later findings are added to the plan's Review Focus.
