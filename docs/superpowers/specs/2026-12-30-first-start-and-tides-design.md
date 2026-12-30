<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Simpler first start, tides, data file error and small fixes

Approved by the user on 2026-12-30 as a clickable version
(`2026-12-30-first-start-and-tides-mocks.html`), for 1.0. It answers the core
app review of 2026-12-29. The mock wins on looks, this text on behaviour.

Not here: routes and tracks, emergency screens, chart settings and Get
charts, thinning out the zoomed-out chart. They have their own designs.

## Rules

- Buttons carry a word or two.
- No safety strip folds or hides. MOB stays in reach on every sheet.
- Both sizes, and Day, Dusk and Night. Numbers come from the engine.

## 1. First start

- **GPS strip.** It gets one button. "Turn on" asks Android for the location
  permission, or opens Android's location settings when location is off.
  "Settings" opens the app's Android page once Android will not ask again.
  On Linux the button is "Set up" and opens Settings › GPS.
- **When Android asks.** Not at launch any more, only after "Turn on". With
  the permission already given, GPS starts by itself as today. Until then
  the strip shows from the first second.
- **No charts yet.** A card at the top of the chart: "No charts yet. You see
  only a rough world map.", with "Get charts" and a close button. Closed, it
  stays away until the next start. It goes when a chart is loaded.
- **No chart here.** The same card, when charts are loaded but none covers
  the middle of the view and the view is zoomed in far enough for one to be
  expected. Closed, it stays away until the next start.
- The card is not a safety strip. It gives way while a route is drawn, an
  area is picked, a MOB is placed or an alarm shows.
- **Settings › GPS** opens with the state: "GPS is working", "Looking for
  GPS" or "GPS is off", with the same button. The battery line gets a
  "Battery" row that opens Android's page.
- Mark here and Start track are both off without a position, with one line
  under the buttons that says why. Centre on boat is off and says "No
  position" when there has never been one. With an old position it says
  "Last position", as built in PR 276.

## 2. Tide and current sheet

From the top: name with distance and bearing (stays in view with MOB and
close); the height now, large, with Rising or Falling; the next high or low
with its time and how long until then; the day with arrows, and Today only
when another day shows; the curve with a height scale and a "Now" dot; the
events in columns, past ones greyed; "Time and units", folded, which says the
present choice; the source and "Predictions, not for primary navigation".

A current station shows speed, Flood or Ebb with its direction, and the next
slack. The height now stays now when another day is looked at. It is worked
out in the engine and refreshed each minute. With no prediction the sheet
says so and shows no number.

## 3. Data file error

- The strip says "Your marks, routes and tracks can't be opened". Under it:
  damaged, "Their file is damaged." with the button "Start new"; in use,
  "Another program is using them. They come back once it is done." (the
  engine tries again every 10 s; two open copies of Dhruva don't block each
  other, so the mock's "Another copy of Dhruva" would often be wrong);
  anything else, "Dhruva may need a restart or an update." While the first
  try is still running the strip says only "Opening your marks, routes and
  tracks". The technical reason is under Details in the question, and in the
  log.
- The engine says which of these it is. The app never reads the words of
  the message.
- The same error is not said again in a message at the bottom. Marks, Routes
  and Tracks say "Not available" under the strip.
- "Start new" asks first: the old marks, routes and tracks won't come back;
  the damaged file stays on the device but Dhruva can't read it; what is
  reset (marks, routes, tracks, chart groups, added chart folders, depth
  settings) and what stays (charts, anchor watch, man overboard); an earlier
  export can be imported next. Buttons "Not now" and "Start new".
- **One change from the mock.** The fix for #278 shows the depth strip while
  the file is down and after a new one is started, until the depths are
  saved. That strip replaces the mock's "Check your safety depth" card and
  its "Safety depth is at 3 m for now" line, and it is stronger: it can't be
  closed. It reads "Check your safety depth. It is back to 3 m.", with the
  button "Depths".

## 4. Small fixes

- Sheet titles share the row with MOB. This removes the empty band. The menu
  and the chart sheet get titles.
- The menu's action buttons sit in one row on a phone.
- A tapped buoy: its name first, its light on one line as on a paper chart
  (`Fl R 4s 4M`), and the depth there. The rest under Details, left aligned,
  with the chart's name and edition last. A warning about the chart itself
  stays at the top. Open water shows the depth as the title.
- A mark's sheet shows distance and bearing instead of variation.
- A mark added by holding the chart has Undo, like Mark here.
- An empty Marks page says "Press and hold the chart to add one."
- A sheet that would cover the tapped spot moves the chart so it stays seen.

Left as they are: SOG and other short forms, coordinates in lists, import and
export wording, plugin settings, and the weight of dialog buttons.
