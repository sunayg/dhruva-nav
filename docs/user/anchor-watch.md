<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Anchor watch

The anchor watch wakes you if the boat leaves a circle around the anchor,
or if Dhruva can no longer tell where the boat is. When in doubt it sounds:
a false alarm is better than a missed one.

> The anchor watch is an aid, not a replacement for a proper anchor watch.
> **Not for primary navigation.**

## Where it runs

The anchor watch runs only on an always-on device fixed aboard, with a
fixed GPS marked "Boat GPS": for example a Linux computer at the chart
table with gpsd or a USB GPS receiver. It never runs on a phone's or
tablet's own GPS. A phone moves with you, and Android may close an app
to save battery: the watch would sound false alarms, or go quiet while
the boat drags.

**On a phone or tablet** (Android) the Anchor page says:

> The anchor watch runs only on an always-on device with a fixed GPS on
> the boat, not on a phone's or tablet's own GPS.

and there is no **Drop anchor** and no Boat GPS switch. The menu has no
**Anchor** row there. Later,
phones, tablets and the watch will connect to the boat's device and get
its alarms there ("connected to the boat's watch"). That is not built
yet.

If you armed the anchor watch on a phone with an older Dhruva (0.1.0),
the update does not turn it off silently: when Dhruva opens, the alarm
sounds with `NOT WATCHING THE ANCHOR — a phone or tablet can't run the
anchor watch`. Tap **Stop alarm** to turn the old watch off.

## The Boat GPS rule

The anchor alarm only uses a device that stays aboard. A phone in your
pocket moves when you move, so it would sound when you walk to the bow,
and stay quiet while the boat drags with you ashore.

The first time you drop anchor, Dhruva asks:

> Is this device fixed on the boat? The anchor alarm only uses a device
> that stays aboard.

- **Yes, fixed aboard**: this device becomes the Boat GPS and the watch
  starts.
- **No, it is carried**: the watch does not start. Dhruva says the anchor
  alarm can't be set from a carried device.

You can change the answer later in **Settings → GPS → This device is
the boat GPS**. If you turn it off while the watch is on, Dhruva asks
first: with no Boat GPS, the watch gets no positions and the GPS lost
alarm sounds after 30 seconds.

## Dropping anchor

1. Open **Menu → Anchor**. The row is there on Linux only, and says
   `Watch on` while the watch is on.
2. Set the **Radius** with the slider: 10 to 300 m, 40 m to start with.
   Allow for your scope and swinging room. While you set it, a dashed
   circle of that radius shows round the boat on the chart, where the chart
   is beside the page (on a laptop). On a phone the page covers the chart.
   The circle turns solid when the watch is on.
3. Tap **Drop anchor** when the boat is over the anchor.

The anchor goes at the boat's current position. Dhruva needs a GPS
position first; without one it says "No GPS position yet. Wait for a
position, then drop anchor."

The chart now shows the anchor and its circle to scale, and a strip across
the top of the chart says how the watch is going:

| Strip text | Meaning |
|---|---|
| `Waiting for GPS…` | Armed, but no position has come in since. |
| `Watching — boat 23 m from anchor, bearing 045°` | All well: distance and bearing from the anchor to the boat. |

Tap the strip to open the Anchor page.

To stop watching, open the Anchor page and tap **Turn off**. Dhruva
asks first, because nothing will wake you if the anchor drags.

## The alarms

When an alarm goes off, a full-screen red alarm (red on black at night)
covers every page and the sound plays. Its title says why, with the details
under it. A drawing, north up, shows the anchor, your limit as a dashed ring
and the boat, for example "Boat is north-east of the anchor". Below it are
the figures `From anchor` and `Your limit`. When the position is old, the
drawing is dimmed and the distance is the `Last distance`.

The notification says the same in one line:

| Alarm text | What happened |
|---|---|
| `ANCHOR DRAGGING — boat 61 m from the anchor` | Three good positions in a row, over at least 5 seconds, were outside the circle. |
| `GPS LOST — no position for 30 seconds` | No position at all for 30 seconds. |
| `POOR GPS ACCURACY — ±35 m, too poor to watch the anchor` | Positions came in for 30 seconds, but none was good enough. A position is too poor when its accuracy is worse than half the radius. |
| `OUTSIDE ANCHOR CIRCLE — GPS was lost; boat 58 m from the anchor` | GPS was lost, and the first good position since is outside the circle. |
| `OUTSIDE ANCHOR CIRCLE — GPS accuracy was poor; boat 58 m from the anchor` | The same, after poor accuracy. |

A single bad position never sets off the alarm, and a poor position never
counts toward dragging.

Once raised, an alarm stays raised: a GPS lost or poor accuracy alarm
lasts until a good position inside the circle comes in, and a dragging
alarm lasts until you stop it. If the boat's state changes while the
alarm is up, a `Now: …` line under the alarm says what Dhruva sees now.

### Stopping the alarm

Tap **Stop alarm**, the big button at the bottom. **This also turns the
anchor watch off.** The screen then says `Anchor watch is off` and "Nothing
will wake you until you start it again." Choose one:

- **Same spot**, if the anchor has not moved: watch the same place and radius
  again. If the boat is already outside, the alarm sounds again.
- **New spot**, if you have anchored again: watch from where the boat is now,
  with the same radius. It is off until there is a GPS position.
- **Leave off**.

If the sound could not be stopped, the screen says `SOUND MAY STILL BE
ON` and keeps the Stop button. Tap **Stop alarm** again. **Close** leaves
the screen anyway; then a `SOUND MAY STILL BE ON` strip with a
**Stop** button stays on the chart.

The alarm screen has the MOB button at the bottom, away from Stop:
"Man overboard: hold 1 s". See [MOB](mob.md).

## With the screen off

**Android** does not run the anchor watch (see
[Where it runs](#where-it-runs)).

**Linux.** There is no background service. The Anchor page says: "On this
computer the alarm only sounds while Dhruva stays open. Do not close it or
let the computer sleep." Check that your computer's sound is on and loud
enough.

## After a restart

An armed anchor watch survives closing Dhruva, a crash or a reboot: when
Dhruva opens again it watches the same anchor and radius. If the saved
watch can't be read, a strip says:

> Anchor alarm could not be restored — re-arm it

with the reason under it. Tap **Re-arm** to open the Anchor page and drop
anchor again, or **Dismiss** if you no longer need the watch.

## Other strips and notes on the Anchor page

| Text | Meaning | What to do |
|---|---|---|
| `ANCHOR WATCH NOT MONITORED — Dhruva's engine stopped sending updates. Restart Dhruva.` | The part of Dhruva that decides alarms stopped talking to the screen. The watch can't be trusted. | Restart Dhruva. |
| `GPS is off` or `No GPS found` | This device's GPS is off or not allowed (see [Troubleshooting](troubleshooting.md#gps)). The anchor watch gets no positions and will raise GPS lost. | Use the strip's button. |
| `NO ALARM SOUND PLAYER — install pw-play, paplay or gst-launch-1.0` | Linux only: no program to play the alarm sound was found when the watch was armed. The alarm would be silent. | Install one of them (see [Troubleshooting](troubleshooting.md#alarm-sound)). |
| `CAN'T CHECK THE ALARM SOUND — it may be silent` | Linux only: the check for a sound player failed. | Test the alarm before you rely on it. |
| `NO ALARM SOUND. Stay on watch.` | Dhruva could not play the alarm sound. | Stay on watch yourself. On Linux, check that `pw-play`, `paplay` or `gst-launch-1.0` is installed. |
| `The alarm service did not start in time. Keep Dhruva open with the screen on.` | Android's background service did not start. | Keep Dhruva open, screen on. |

## The simulator and the anchor watch

You can try the anchor watch with the [simulator](first-start.md#the-simulator).
The watch uses simulator positions only until the first real GPS position
arrives; from then on it uses real positions only, so a forgotten
simulator can never hide the real boat. If you start the simulator while
the watch is on, Dhruva warns you that the watch keeps using the real GPS
once it has a fix.
