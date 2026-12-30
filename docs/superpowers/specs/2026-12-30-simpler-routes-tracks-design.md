# Simpler routes and tracks

Approved by Sunay on 2026-12-30, from the clickable version
(`2026-12-30-simpler-routes-tracks-mocks.html`, open it in a browser). It
covers routes drawn by hand and followed in the app, and track recording,
not the routing plugin. For 1.0.

## Why

The blind review of the core app (2026-12-29) found:

- While drawing, a wrong point can't be undone on a phone.
- The route chosen in the list isn't drawn on the chart, so it can't be
  checked before Follow (#272).
- While following, the chart shows neither the route's name nor a way to
  stop or skip a point.
- Nothing on the chart shows that a track is recording.

Not goals: new screens, route alarms (#57), renaming routes, changes to how
a point is reached.

Renaming, track gaps and bolding only the leg being sailed came later:
see `../plans/2026-12-30-route-track-names-gaps-and-messages.md`, which
wins where the two differ.

## What changes

### Drawing

- **Undo** takes back the last change, whatever it was: a point added,
  moved or deleted. One drag is one change. It is off when there is nothing
  to undo. It never eats into a saved route that was opened for editing:
  undoing everything gives the saved route back.
- Phone: the bar under the chart has Cancel, Undo and Done, and above them
  the total length, the number of points and the last leg. With no point:
  "Tap the chart to add points". With one: "1 point" and "Drag to move, tap
  to delete".
- Laptop: the same three buttons in the sidebar, the total under the name,
  and one line under the list: "Drag a point to move it. Tap it to delete."
- Tapping a point selects it: it is drawn filled. No sheet opens. Phone:
  the bar says "Point 2 of 3" with Close and Delete. Laptop: its row opens
  with Delete; tapping the row selects it too. While a point is selected, a
  tap on the chart only clears the selection.
- Cancel asks only when there is something to lose (Undo is on): "Discard
  this route?" or, for a saved route, "Discard your changes?", with Keep and
  Discard.

### Choosing

- One route at a time can be **shown**: dashed, with its numbered points,
  under the followed route's line. The followed route itself is never drawn
  twice.
- Laptop: opening a row in Routes shows that route and moves the chart to
  it. Closing the row, leaving Routes or starting an edit takes it away.
- Phone: an open row has Follow, **Show**, Edit and ⋯. Show closes the page
  and puts the route on the chart, with a bar under the chart: name, length
  and points, Close and Follow.
- After Done, the saved route is shown the same way (phone: the bar; laptop:
  Routes with its row open), unless it is the one being followed.

### Following

- One line sits with the instruments, not on the chart: the route's name,
  "To point 2 of 5", and **Stop**. Phone: above the numbers. Laptop: left of
  them. It stays when the Compact numbers are folded.
- Stop asks first: "Stop following?", the route's name "stays in your
  routes.", Keep and Stop. The same question comes from the Routes page.
- Tapping the name opens Routes with that route open. Its buttons are Stop,
  **Skip**, Edit and ⋯. The leg being sailed is bold, the ones done are
  grey, and "Following" is the first word of the grey line, so the name is
  no longer cut short.
- Skip goes on to the next point at once, with "Now to point 3" and Undo for
  8 seconds. It is off at the last point. The leg's line starts at the
  skipped point, as drawn on the chart, so XTE is measured from that line.
- The line shows with no GPS too: the name and Stop never depend on a fix.
- During a man overboard, following is suspended as today and the line goes.

### Recording

- While a track records, a "Recording" chip with a red dot sits at the top
  left of the chart, above any plugin job chips. It never covers a safety
  strip. A tap opens Tracks.
- The path being recorded is drawn as a dotted line behind the boat. For
  a long track, only its last 2000 points.
- The buttons say "Stop track" (with the red dot) and "Start track";
  "· recording" goes. On the Tracks page, Start track is the filled main
  button, like New route, and "Recording" moves into the grey line.

## Rules that hold

- Button labels are a word or two. Every size and colour mode works; no
  white at night; nothing hides a safety strip or the MOB button.
- All logic is in Rust: Skip is an engine call, saved in the safety file, so
  a restart keeps it. It is refused when the route or the point has changed
  since the screen was drawn, and during a man overboard.
- When the safety strips need the room, they win: SOG and COG stay whole, as
  today. The follow line comes after the numbers on a short screen, and where
  putting it first would take the MOB button's room.

## Approaches considered

| | Approach | Trade-off | |
|---|---|---|---|
| A | Name and Stop with the instruments | Always in one place, costs the phone's chart one line | **Chosen** |
| B | A card floating on the chart | Covers the chart, and fights with plugin buttons and chips | Rejected |
| C | Stop only behind a tap on the line | One row less busy, but the review's point was that Stop isn't seen | Rejected |

Stop with an Undo message instead of a question was rejected: a wet screen
can press Stop, and the message is gone in 8 seconds.
