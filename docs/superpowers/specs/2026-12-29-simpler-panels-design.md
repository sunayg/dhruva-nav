<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Simpler plugin panels

Approved by Sunay, 2026-12-29, as a clickable version:
`2026-12-29-simpler-panels-mocks.html` (open it in a browser). Where this text
and the mock differ, this text wins. It answers what was left of the blind
review of the weather screens: model names nobody explains, no marker on a
tapped spot, and two panels that do the same job.

No change to the plugin API (WIT, protocol). The app parts are general: they
name no plugin. The new hints are only names in a list that already exists,
and each panel must still work in an app that ignores them. So the app part
and the weather part can merge in either order.

## 1. The app, for any plugin

Every item: both sizes, Day, Dusk and Night, large text, failing test first.

**A1. A marker on the tapped spot.** While the sheet from a tap on the chart
is open (`_showObjectsAt`), draw a ring with a dot at the spot, outlined so it
shows on any layer (use the barbs' ink and outline). The sheet does not dim the
chart; a tap on the chart still closes it. If the sheet would cover the spot,
move the chart just enough. The marker goes when the sheet closes, however
that happens.

**A2. One title per panel.** The header shows the panel's own title, or the
plugin's name if it has none. No second line. Screen readers hear both when
they differ ("Get forecast, Weather"). The "has stopped" and error texts keep
naming the plugin.

**A3. Where values were read goes above them.** `PanelRows` puts its caption
over the rows, with the chart time: "At the boat, now" or "Middle of the chart,
Sun 09:00".

**A4. The main button stays in view.** A node with the hint `pin` = `bottom`
sits under the scrolling list, not in it. First one wins; later ones stay in
the list. Its off reason stays with it. If the keyboard or large text leaves
less than half the panel for the list, it goes back into the list.

**A5. The time bar steps aside while an area is chosen.** While a view-area
panel is open, no plugin's fields are drawn and the time bar is hidden. Both
go together: never hide the bar while anything on the chart still follows a
chart time that is not now (tides, for example). In that case the bar stays.
Both come back when the panel closes. The safety strips do not move.

**A6. No coordinates in the area item.** `_ViewAreaNode` shows "Move the chart
to choose the area: 120 × 90 nm" and leaves out `boxText`.

**A7. A short choice shows as buttons.** A `Choice` of 2 to 5 options shows as
one row of buttons when every label fits on one line at the current text size;
else it is the drop-down of today. The picked one is marked by more than
colour.

**A8. Times in rows are short.** In `PanelRows`, a time within 6 days of now
is written with `dayTime` ("Sun 09:00"), any other as today; " UTC" stays when
chosen. Cells are joined with ", ", and a text cell followed by a time with a
space, so "6 h old, ends Sun 09:00". Tables and facts keep full dates.

**A9. Quieter lesser buttons, and an arrow on rows that open something.** The
hint `look` = `quiet` on a normal button draws it as plain text, same tap
target. The hint `opens` = `more` on a `Rows` node puts an arrow at the end of
each row and leaves out the space for the tick.

**A10. One on and off switch.** Drop `hideButton` and "Hide <plugin>". The
plugin's menu panel starts with "Show on the chart" however it was opened,
also from a chart button. Charts keeps its switch.

**A11. The line at the time bar.** When a forecast has ended the line gets an
arrow, since a tap opens the plugin's menu panel (it does today). Without a
menu panel: no arrow.

Update `docs/plugins/writing-a-plugin.md`: the three hints, and that rows show
short times. Add the hints to the testkit's known list, so `kit.warnings()`
does not name them.

## 2. The weather plugin

**W1. One Weather panel.** `main` takes over from `which`; `which` goes from
the offers. The model button on the chart opens `main`. With nothing saved
`main` is the Get form, as today. Otherwise, top to bottom:

1. What the last job said, with its Resume, Use GFS or storage buttons.
2. `Rows` "models", no label: one row a model, the one on show ticked.
   Detail: age of the run (or "age not known"), "ends", time of the last step;
   "2 areas" when there are several. Value: wind at the boat, or current.
   When the last step is past: detail "ended", time, level Warning, no value.
3. `Update <model>`, Primary. Only for a forecast that can be updated.
4. `Get another`, Normal, in one row with Update.
5. `Delete <model>`, hint `look` = `quiet`. It asks first: "Delete GFS? You
   need internet to get it again." with Delete and Keep. For an opened file:
   "Delete club.grb2?" only.

Gone: the "Which forecast" panel, the separate "ended" block (its Update is
the main one now), the "Saved" list per download, coordinates, MB and the
"loaded" word, the "x of y MB" line. Storage is only named when it is nearly
full, with the offer there is today.

Keep: age and Update go by the oldest run still drawn (`oldest_drawn`); a
picked row shows that model at once; Update and Delete are off with "Busy"
while a job runs; a model whose forecasts have all ended stays in the list.

**W2. Choose a model.** In the Get form, `Rows` "model", hint `opens` =
`more`: one row, title the model, detail its plain line. A pick opens the list
in its place, and picking a model there closes it. The list:

- "Wind, waves and rain": GFS, ECMWF, ICON, then a quiet button "More models"
  for ECMWF fine, ICON fine, AIFS, ARPEGE, GDPS.
- "Sea currents": SMOC; RTOFS and RTOFS fine under More models.
- A model already picked is always listed, also without More.
- Under it, as a caption: "GFS comes from NOAA. The rest come from a community
  server, grib.bosun.io. The server you use sees the area you ask for."

The lines, a new `plain` key in `catalogue.toml` (tested: every model has one,
and its days agree with `max_hours`):

| Model | Line |
| --- | --- |
| GFS | Good first choice. American, 16 days. Detail 15 nm |
| ECMWF | European, 15 days. Detail 15 nm |
| ICON | German, 7 days. Detail 15 nm |
| ECMWF fine | European, 15 days. Detail 6 nm, bigger download |
| ICON fine | German, 7 days. Detail 8 nm, bigger download |
| AIFS | European, made by AI, 15 days. Detail 15 nm |
| ARPEGE | French, 4 days. Detail 15 nm |
| GDPS | Canadian, 10 days. Detail 9 nm |
| SMOC | Currents and tides, 9 days. Detail 5 nm |
| RTOFS | Currents, 8 days. Detail 15 nm |
| RTOFS fine | Currents, 8 days. Detail 6 nm, bigger download |

The licences (`about`, `licence_text`) must still be readable: list them in the
user guide and keep them in what is saved.

**W3. The rest of the Get form.** Order: Where (only with a route), area,
model, days, Wind only (GFS only), "Open a file instead" (quiet), then the
main button, hint `pin` = `bottom`: "Get GFS, 3 MB". While the model list is
open, the days, Wind only, file and main button are left out. The 10 MB
question takes the main button's place and is pinned too. "Set area" and "Too
big: zoom in" stay as the off reasons. No section heading "Get forecast": the
panel's title says it.

**W4. What to show.** No label "Show". "Wind as" only while wind is shown, with
"Barbs" and "Colours and barbs". "Pressure lines on top" not while pressure or
current is shown. Current with none saved: value "Get one".

**W5.** User guide, changelog and the tests that name `which` follow.

## 3. Checks before Sunay gets a build

- Phone 412 × 800 and 360 × 640, laptop 1366 × 768, both sizes, all three
  colour modes, against the mock's four steps.
- Forecast ended: the row, the time bar line and the slider say the same.
- With the anchor watch strip and the MOB button showing, nothing here covers
  or hides them.
- A panel with the new hints in an app without them, and the old weather
  plugin in the new app: both still work.
