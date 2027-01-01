<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Man overboard (MOB)

> Dhruva helps you get back to the spot. It does not replace your MOB
> drill, a throwable, or a call for help. **Not for primary navigation.**

## Marking the spot

The MOB button is the round red button with the MOB symbol. It is the
first of the buttons on the chart and it never hides. Pages opened over
the chart carry it in their header, and the anchor alarm screen has it at
the bottom. On a laptop it is at the top of the sidebar. There is always
exactly one MOB button, also over a dialog or a menu.

**Press and hold it for 1 second.** A ring fills round the edge while you
hold. Letting go early does nothing, so a brush of the hand cannot set it
off.

When the ring is full:

- Dhruva marks the position, from a GPS position no older than 30 seconds.
- The alarm sounds and the full-screen MOB screen opens over every page.
- A route you were following is paused (you can resume it later).
- Track recording starts, if it was not on already. **Clear** ends that track.
- The chart goes back to now when you press MOB, if you had moved its time.

The MOB uses this device's GPS. It does not need the Boat GPS setting, so
a carried phone works too.

**On Android**, with the screen off or Dhruva in the background, the
alarm sounds at full volume and shows a notification with **Stop**; tap
it to open the MOB screen. If Android closes Dhruva during a MOB, or the
phone restarts or Dhruva is updated, a `MOB WATCH STOPPED — open Dhruva`
alarm sounds: tap **Tap to resume the MOB watch** to open Dhruva again.

## The MOB screen

The top line says `MAN OVERBOARD`. While the alarm sounds, a block under it
says why, and **Silence** is the one button at the bottom. Then:

- a big arrow pointing to the mark, with the same in words, such as `Ahead`
  or `Behind, to port`. While the boat moves, the top of the ring is
  `Your course`: straight up means dead ahead. When the boat is stopped, it
  is `North`, and the words say `To the north-east`. Within 10 m of the mark
  there is no arrow; the screen says `You are at the mark`;
- **Bearing** and **Distance** from the boat to the mark;
- **Time** since the press;
- the mark's position, under `Where they went in`. Allow for drift.

The buttons:

- **Silence** stops the sound. It does not clear the MOB.
- **Chart** takes its place once the sound is off. It shows the chart at the
  mark, with a red ring on it and a line from the boat. A MOB strip across
  the top of the chart keeps showing bearing, distance and time. Tap the
  strip to get the MOB screen back.
- **Clear MOB** is small and at the end of the page on purpose. Hold it for
  1 second, then answer **Clear** to "Clear MOB 1?", or **Go back**. The
  place is kept in Marks.

## When the position is not known

If there was no recent GPS position at the press, the mark has no position
yet. Dhruva never shows an old position as the mark. It fills the mark from
the next good position within 10 minutes of the press. Meanwhile the screen
says `No position yet. Looking for GPS.`, or why the GPS is off, and may show
the last known position with its age.

You can also put the mark where you see the person:

1. Tap **Place mark**, on the MOB screen once the sound is off or on the MOB
   strip.
2. Drag the chart until the cross is where they went in.
3. Tap **Place**. The mark is down at once. **Undo** shows for 10 seconds,
   in case the cross was wrong.

To move a MOB mark that has a position, tap it on the chart and choose **Move
mark here**. It works the same way. The old position is kept in the mark's
history.

The red button and **Silence** keep working while you place a mark.

## More than one person

Hold the MOB button again (it is at the top of the MOB screen, far from
Silence) to add a second mark. The marks are numbered MOB 1, MOB 2, and
so on. Tap a mark's button under the numbers to make it the target; the
screen says `Target: MOB 2`.

## Alarms during a MOB

| Alarm notice | Meaning |
|---|---|
| `MAN OVERBOARD` | The press. |
| `MAN OVERBOARD — GPS LOST` | No GPS position for 30 seconds. The arrow and numbers are from the last position: `GPS LOST. Old position.` If there never was one: `NO GPS. No position yet.` |
| `MAN OVERBOARD — GPS POOR` | Positions came in for 30 seconds, but none was better than 100 m: `POOR GPS ACCURACY — numbers may be wrong`. |
| `MAN OVERBOARD — SAVED MOB LOST` | Dhruva restarted and could not read the saved MOB. |

Other lines you may see:

- `MOB NOT SAVED — will be lost if Dhruva closes`: the MOB could not be
  written to the device. Keep Dhruva open.
- `MOB STATE LOST ON RESTART — mark again if still needed`.
- `Restored after restart`: the MOB was saved and came back after a
  restart.
- `MOB NOT MONITORED — Dhruva's engine stopped sending updates. Restart
  Dhruva.`
- `SIMULATOR ON — MOB uses the device GPS`: a real MOB never uses a
  simulated position once a real GPS position has come in.

## Clearing

While the marks are being saved the button shows `Clearing…` and can't be
pressed again. After **Clear MOB**, Dhruva says `MOB cleared`. Each mark is saved as a
waypoint named like `MOB 1 14:32`, with this device's local time of the
press. A mark
still pending is saved at its last known position, with a note. A mark
with no position at all is named in a note and not saved. If a route
was paused by the MOB, Dhruva asks `Resume …?`, with the route's name: **Resume** or
**Not now**. The red button is on this screen too. A new man overboard takes the
screen away; a paused route is offered again at the next Clear.

Clearing also stops and saves the track that man overboard started. If the
track has any points, Dhruva says `Track saved`, or `Track not saved yet`
while the last of it is still being written. A track you were already
recording, or started yourself, goes on.
