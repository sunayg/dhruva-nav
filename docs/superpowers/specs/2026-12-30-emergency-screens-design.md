<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Simpler emergency screens: design

Date: 2026-12-30. Approved by the user on the clickable version
(`2026-12-30-emergency-screens-mocks.html`), with **one tap** for placing a
mark by hand. Builds on `2026-12-30-core-safety-fixes.md`.

## Why

A blind review of the core app found the emergency screens slow to read:
labels far from their numbers, an arrow that doesn't say what "up" is,
"Position pending" with no reason and no way on, placing a mark by hand
behind a bar and a question that cover the cross, and an anchor alarm with no
picture of where the boat is.

## Decisions

- **Placing by hand is one tap, with Undo for 10 seconds.** This replaces
  the confirm that `2026-12-21-navigation-basics-design.md` asked for. The
  old position still goes into the mark's history.
- "Stop alarm" stays exactly as it is: words, size, place and what it does.
- While the MOB alarm sounds there is one button, Silence.
- Clear MOB keeps its 1 s hold and its question.
- The MOB strip, the GPS strip and the red button never fold, hide or move.
- Button labels are a word or two. Explanations sit beside a button.

Approaches weighed: a live chart inside the alarm screens (rejected: an alarm
screen must not depend on chart drawing); two taps for placing (rejected by
the user as slower); the drawing and arrow from engine state alone (chosen).

## Engine

- `undo_mob_move(id)`: takes back the last move of mark `id`. With a history,
  the last old position returns. A mark first placed by hand goes back to
  pending, with its 10 minutes still counted from the press. Nothing to take
  back is `InvalidInput`; an unknown id is `NotFound`. It saves and sends the
  MOB event as `move_mob_mark` does.
- `AnchorState::Dragging` also carries the bearing from the anchor to the
  boat. `GpsLost` and `PoorAccuracy` carry the last good distance and bearing,
  if there was one. Display only: no alarm rule changes.
- `AnchorState::Watching` carries no distance or bearing until a good fix
  since arming; then it does, also at exactly 0 m. The app shows "Waiting for
  GPS…" only while there is none.

## MOB screen

- **Arrow:** in a ring. At the ring's top: "Your course" when moving (arrow
  relative to COG), "North" when stopped. Under it, large, in words:
  Ahead / Ahead, to starboard / To starboard / Behind, to starboard / Behind /
  Behind, to port / To port / Ahead, to port; or "To the north-east" when
  north is up. Eight sectors of 45°, centred on their direction.
- **Within 10 m** of the mark, with a live fix of known good accuracy (no
  GPS-lost or poor-accuracy cause): no arrow and no bearing (a dash); three
  rings and "You are at the mark". The distance stays. With GPS lost the last
  arrow stays, dimmed.
- **Figures** in a two-column grid, label above number: Bearing, Distance,
  Time, and the position under "Where they went in", "Placed by hand" or
  "Moved by hand", with "Allow for drift" below it once silenced. Never under
  40 px for the numbers. Dimmed while GPS is lost, except Time.
- **No position:** no dashes for bearing and distance. Instead a notice with
  the reason ("No position. Location is off on this device." from the GPS-off
  reason; "No position yet. Looking for GPS."; after 10 minutes "No
  position."), a line "Place the mark on the chart so Dhruva can point to
  it.", and once silenced a filled **Place mark** above Chart. The last known
  position shows with its age, never as the mark. The alarm block's title is
  "MOB 1, NO POSITION", not "MOB MARKED".
- **Clear MOB** is small, at the end of the content, with "Hold 1 s" beside
  it. Chart stays pinned at the foot, where Silence was.
- **The question:** "Clear MOB 1?" or "Clear all MOBs?"; "The alarm and the
  arrow stop. The place is kept in Marks." (or, for a mark with no position,
  that it is not kept); buttons "Go back" and "Clear".
- **Large windows** (at least 700 wide and 600 high): arrow left, figures
  right, both large. Short windows keep their two columns. Phones: one column.
- **Chart** centres the chart on the target: its mark, else its last known
  place, else the boat. It zooms in to 12 if further out, never out. While a
  mark is being placed, the chart is not moved.

## MOB strip

Label above each number, in one row where it fits: "MOB 1" over the bearing,
"Distance", "Time". A chevron at the right shows that it opens the screen.
With no position: the time, "No position", and **Place mark** in the same
row; the button is not shown while placing. Every note that shows today still
shows.
While the alarm sounds, or may, the strip also has its cause and a full-size
**Silence**; the note that only repeats the cause is left out. It never scrolls.
On a short screen the numbers then keep their size at large text.
To keep it low: on a computer it says only "Keep Dhruva open and the computer
awake.", and it leaves out "SIMULATED" while the SIMULATOR banner is up right
under it.

## Placing by hand

- A panel under the chart, in the place of the instrument strip, never on the
  chart: "Drag the chart until the cross is where they went in.", Cancel and
  Place. A tap on the chart puts the cross there.
- The cross is at the middle of the chart that is left. Starting to place
  moves the chart to the mark's position, else its last known one, else the
  boat's last.
- The other map buttons step aside; the red button keeps its place and works.
- The names of old MOB marks step aside while placing; the pins stay.
- **Place** puts the mark down at once. "MOB 1 placed" with **Undo** shows for
  10 s. Undo takes the move back and goes on placing. If a move or an undo
  fails, it says why.
- "Move mark here" from a mark's sheet uses the same panel.
- A new alarm cause while placing does not open the MOB screen: the sound and
  notification go off as always, and Silence is in the strip. A new press, or
  an anchor alarm screen that already hides the chart, opens it as before.

## On the chart

The live mark is a red ring with a dot, not the button's picture. Its label is
on the side away from the boat.

## Anchor alarm screen

- Title on its own: ANCHOR DRAGGING, GPS LOST, POOR GPS ACCURACY, OUTSIDE
  ANCHOR CIRCLE, or the existing text for the other causes. What it adds
  today (30 seconds, the accuracy) is a line below.
- A drawing, north up: the anchor, the limit as a dashed ring, the boat and a
  line to it. Below: "Boat is north-east of the anchor". Then the figures
  "From anchor" and "Your limit". With no live position: dimmed, "Last
  distance". With nothing known: no drawing, only the limit. A drawing that
  fails never takes the screen down.
- The notification's words do not change.
- **After Stop alarm** (the sound has stopped): normal page colours with a red
  border, "Anchor watch is off", "Nothing will wake you until you start it
  again." Two rows with a button each: "Anchor has not moved" / **Same spot**;
  "You have anchored again" / **New spot**. If the boat is outside the limit,
  Same spot's text says so and that the alarm sounds again. New spot is off,
  with "Needs a GPS position first.", while the position is old. **Leave
  off** at the foot.
- A stop that failed keeps the red screen, "SOUND MAY STILL BE ON" and Stop
  alarm. Closing anyway is **Close**, with "The sound may still be on." above.
- The red button's line is "Man overboard: hold 1 s", next to the button.

## Failures on these screens

No exception text is shown; it goes to the log. A sound that did not start
says "NO ALARM SOUND. Stay on watch.", one that did not stop "Sound may still
be on — tap … again.", and a failed engine call adds only the engine's own
words.

## Anchor page

It fits a laptop: smaller words and gaps, and the buttons **Drop anchor** and
**Turn off** (under the line that says the watch is on; a screen reader says
"Turn the anchor watch off").

## Dialogs at Dusk and Night

A dialog has the same ground as the page under it, so it has a thin border in
the theme's colour (red at Night). Day is unchanged.
