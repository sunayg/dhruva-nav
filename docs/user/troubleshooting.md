<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Troubleshooting

Dhruva fails loudly: when it can't do something that matters for safety,
it says so in a strip on the chart, and a lost GPS raises an alarm rather
than going quiet. Safety strips never fold away or hide. On a short, wide
screen they move to a column at the left of the chart; if there are more
than fit, the column scrolls and shows `▼ More below — scroll`. On a
narrow window the strips sit across the top; if they don't fit, that area
scrolls the same way, so every button in them can be reached.

## GPS

### `NO GPS POSITION — last one at …`

The GPS gave no reason but has sent nothing for 15 seconds, for example
with no view of the sky. Move the device where it can see the sky. See
[When the position is old](first-start.md#when-the-position-is-old).

### `GPS is off` or `No GPS found`

This device's GPS gives Dhruva nothing. The strip and its button say what
to do:

| Strip | What to do |
|---|---|
| `GPS is off`, **Turn on** | Tap it: allow location, or turn location on. |
| `Android does not let Dhruva use it`, **Settings** | Allow location for Dhruva there. |
| `Precise location is off`, **Settings** | Turn on precise location for Dhruva. |
| `No positions. Dhruva keeps trying.` | Check the GPS. |
| `No GPS found`, **Set up** (Linux) | Turn on location in the computer's settings. Dhruva keeps looking. |

While this strip shows, an armed anchor watch gets no positions and will
raise its GPS lost alarm after 30 seconds. That is on purpose.

On a Linux computer with no GPS you may see this strip, or the system
may give a rough position from the network instead (the boat then shows
somewhere near you, with poor accuracy). Use the
[simulator](first-start.md#the-simulator) to try Dhruva.

### GPS lost and poor accuracy alarms

See [Anchor watch](anchor-watch.md#the-alarms) and
[MOB](mob.md#alarms-during-a-mob). Move the device where it can see the
sky, and check that no other app holds the GPS.

## Restore errors

Dhruva saves the anchor watch, a MOB and route following to a safety file
on the device, so they survive a restart. If it can't read them back:

- **Anchor**: a strip says `Anchor alarm could not be restored — re-arm
  it`, with the reason under it (for example "Anchor watch state was lost.
  Arm again if needed."). Tap **Re-arm** to open the Anchor page, or
  **Dismiss**.
- **MOB**: `MOB STATE LOST ON RESTART — mark again if still needed`, and
  the MOB alarm sounds (`MAN OVERBOARD — SAVED POSITION LOST`). Press MOB
  again if someone is still in the water.
- **Route following**: "Saved route following could not be restored".
  Activate the route again.
- **Vector chart depths**: "Check your safety depth. It is back to 3 m."
  The saved depths could not be read, and 3 m may be shallower than your
  boat needs. Tap **Depths** to open the depth settings (**Settings →
  Charts → Depths**), check Shallow, Safety and Deep; each saves on
  its own. The strip stays until they are saved.

If the safety file itself was damaged, Dhruva keeps a copy of it and
names where in the reason.

## The data file strip

Marks, routes and tracks are kept in a data file, apart from the safety
file. While that file can't be used, a strip on the chart says so. The
chart, the anchor watch and MOB keep working; **Marks**, **Routes** and
**Tracks** say "Not available".

At start the strip may say "Opening your marks, routes and tracks": wait a
moment. Otherwise it says "Your marks, routes and tracks can't be opened",
and under it one of these:

- "Their file is damaged." Tap **Start new** (see below).
- "Another program is using them. They come back once it is done." Dhruva
  tries again every few seconds.
- "Dhruva may need a restart or an update."

For the last two, tap the strip to read the technical reason.

**Start new** asks first. Your old marks, routes and tracks won't come
back. The damaged file stays on the device, renamed with `.bad-` and the
time, but Dhruva can't read it. The technical reason is under **Details**.
**Not now** changes nothing.

- Reset: marks, routes, tracks, chart groups, added chart folders and depth
  settings.
- Stays: your charts, anchor watch and man overboard.

If you exported your marks before, you can
[import that file](routes-marks-tracks.md) next.

If the data file was missing, Dhruva starts a new one and says once:
"Marks, routes and tracks file was missing; a new one was started."

The chart depth settings are in the same file. When it can't be used or
was replaced, they go back to 2, 3 and 6 m, and the depth strip above asks
you to check them.

## A chart file failed

A chart file that can't be read is skipped: every other chart still
loads. **Menu → Settings → Charts** shows `1 problem file` (or how many).
Tap it: **Problem files** groups them by what is wrong and says what to do,
and **Details** has each path and message. **Try again** reads every chart
again.

A common reason is a file cut short by a broken download. Encrypted
charts (oeSENC) are not read at all, so they are not listed here either.

Other chart messages:

- `No charts in … cover this area`: the chart group you picked has no
  chart here. Pick another group or `All charts` with the chart group
  button.
- `Group … is gone: showing all charts`: the folder behind an automatic
  group was removed.
- A missing or unreadable chart folder is listed there too. On Android a
  folder Dhruva may no longer read shows as **No access to** on the Charts
  page.

## Alarm sound

- `NO ALARM SOUND PLAYER — install pw-play, paplay or gst-launch-1.0`
  (Linux): when a watch is armed Dhruva looks for a program to play the
  alarm and found none. Install PipeWire (`pw-play`), PulseAudio
  (`paplay`) or GStreamer (`gst-launch-1.0`). Until then the alarm shows
  on screen but makes no sound.
- `CAN'T CHECK THE ALARM SOUND — it may be silent` (Linux): the check
  itself failed. Test the alarm before you rely on it.
- `THE ALARM SOUND FAILED (…). Stay on watch.`: Dhruva could not play the
  alarm. On Linux, install PipeWire (`pw-play`), PulseAudio (`paplay`) or
  GStreamer (`gst-launch-1.0`).
- `SOUND MAY STILL BE ON`: stopping the sound may have failed. Tap
  **Stop**.

## Dhruva stopped watching

- `ANCHOR WATCH NOT MONITORED — Dhruva's engine stopped sending updates.
  Restart Dhruva.`
- `MOB NOT MONITORED — Dhruva's engine stopped sending updates. Restart
  Dhruva.`
- On Android, a `MOB WATCH STOPPED — open Dhruva` notification means
  Dhruva itself stopped. Open Dhruva now.
- On a phone or tablet, `NOT WATCHING THE ANCHOR — a phone or tablet
  can't run the anchor watch`: an anchor watch armed with Dhruva 0.1.0
  came back after the update. Tap **Stop alarm**; see
  [Anchor watch](anchor-watch.md#where-it-runs).

## Reporting a problem

Report bugs on the
[issue tracker](https://github.com/sunayg/dhruva-nav/issues). Say which
device and version you use (**Settings → About**), what you did, and what
the strip or message said, word for word.
