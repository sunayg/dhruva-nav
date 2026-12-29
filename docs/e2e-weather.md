<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Weather plugin: end-to-end test

Uses the weather plugin the way a sailor does, in the real app on an Android
emulator, and judges what shows on the screen.

The first phone test found five faults in half an hour. The tests we had
passed, because they used one comfortable area, set state from inside the
app, and checked state more than the screen. So this test:

- drives the **release app** from outside: real touches (`adb input`), the
  system file picker, the network switch, the Home button, a killed app;
- finds things by the **words on the screen**, not by widget keys;
- judges **screenshots**: an overlay counts only if the chart's pixels
  change;
- uses the areas, networks and mistakes a real trip has.

## Parts

| File (`app/tool/weather_e2e/`) | Does |
| --- | --- |
| `build.sh` | Builds the release app for x86_64 with the `e2e-net` feature |
| `standin.py`, `grib2.py` | Stand-in NOAA and grib.bosun.io servers, with made-up weather that is known in advance, and faults on request |
| `device.py` | The emulator: boot, touch, read the screen, screenshots, network |
| `cases.py` | The cases below |
| `flow.py` | The same for the new weather flow: its words, cases N0 to N20, and those of the old panel made anew |
| `run.py` | Runs them and writes `report.md`, `results.json` and screenshots |

`e2e-net` lets a file in the app's data folder send plugins to the stand-in
servers. The app never has it: `scripts/check-test-hooks-absent.sh` checks.
HTTPS, the plugin sandbox and the engine's network rules stay as they ship,
apart from the address and the certificate.

## Run

```bash
app/tool/weather_e2e/build.sh
app/tool/weather_e2e/run.py --plugin <file.dhruvaplugin>
app/tool/weather_e2e/run.py --plugin <file.dhruvaplugin> --only B3 F1
```

`--list` lists the cases. `--real` runs the few that use the real servers:
rarely, and by hand. Manual only, one emulator at a time, as in
[e2e-tests.md](e2e-tests.md). It needs what those need, and Python 3 with
numpy and Pillow.

A case has **checks** (right or wrong) and **notes** (how it feels: taps,
seconds, words). A failed check does not stop the others. A check that waits
on a known bug names it.

## Cases

**A. Plugin.** A1 install through the file picker, and what the first screen
says. A2 update over the old version, forecasts kept. A3 internet off for
plugins: the words, and the way to turn it on. A4 plugin off and on again.

**B. Area, by touch.** B1 draw a coastal area. B2 harbour-sized (5 nm). B3
move and resize a drawn area. B4 redraw after the chart moved elsewhere. B5
across the date line. B6 ocean-sized: refused or asked, and why. B7 no width
or height. B8 typed corners, wrong ones too. B10 the keyboard
leaves the field in sight. B11 a forecast across the date line.

**C. Download, each model.** C1 each of the 11 models gives its fields. C2
GFS with one field, each step length. C3 an area smaller than a grid square,
each server. C4 the newest run is not posted yet: the one before. C5 again
with nothing new: "Up to date".

**D. Bad network.** D1 offline at the start. D2 lost part-way, then back. D3
one lost request. D4 a slow link: progress moves, Cancel works at once. D5 a
server that says nothing. D6 a reply cut short. D7 HTTP 403, 404, 429, 500
and 503. D8 a web page or rubbish instead of a forecast. D9 storage full. For
each: does it say what went wrong and what to do, is an old forecast still
there, and does the next try work?

**E. Leaving.** E1 cancel, resume. E2 close the panel: the chip. E3 Home and
back. E4 the app killed part-way. E5 Download pressed twice.

**F. On the chart.** F1 what shows right after a download, with nothing else
pressed. F2 each field: on, visible, legend. F3 the time bar changes the
picture. F4 zoom and pan, out to the ocean and in to the harbour. F5 Day,
Dusk, Night, in both sizes; no white at night. F6 "Weather here" gives the
known values. F7 edges of the area, and the date line.

**G. Several forecasts.** G1 two models over one area: which shows. G2 one
model, two areas: told apart. G3 a new run over an old one. G4 delete one:
its layers go. G5 an old forecast says so. G6 after a restart: forecasts,
layers and the panel's choices.

Routing is left out: this test runs with the weather plugin alone.

**N. The new weather flow** (`--flow`, see the
[design](superpowers/specs/2026-12-29-weather-flow-design.md) and the
[simpler panels](superpowers/specs/2026-12-29-simpler-panels-design.md)). N0
the first walk: the build people have, updated, then used. N1 wind in three
taps. N2 Get pressed right after a move. N3 the date line. N4 What. N5 Which.
N6 Update, and one that fails. N7 no internet. N8 hide and show. N9 outside
the forecast. N10 far out. N11 Day, Dusk and Night. N12 the app with no
plugins. N13 update from the draft release, with the old Routing. N14 another
plugin with buttons beside it. N15 off, removed, installed again. N16 Gusts
while a download runs. N17 a safety strip up, then man overboard, with Get
forecast open. N18 around the active route. N20 open a file.

`--flow` also has G7, only the wind has run out, and G8, an old forecast shows
its age. It runs the shared cases of A, C, D, E, F and G, and leaves out those
of the old panel. All of it takes about four hours.

Some cases need more files, and say so when they have none:

| Option | For | Is |
| --- | --- | --- |
| `--other` | N14, N15 | the Harbours sample plugin |
| `--now-app`, `--now-plugin` | N0 | the app and weather plugin people have now |
| `--draft-app`, `--routing` | N13 | the draft release's split APKs and Routing plugin |

What looks like a fault and is not: the stand-in has a new port at each start
of `run.py`, so an app left running from before says "Can't reach NOAA". The
plugin asks for the two newest runs only, so a run older than that is "not
posted yet". While Play runs, the words on the screen cannot be read: judge by
pictures.

**R. Real servers** (`--real`). R1 NOAA, small coastal area, 1 day. R2 the
same from ECMWF.

## Only a phone can show

- The arm64 build of the engine and the plugin (the emulator is x86_64).
- A real mobile link: a weak signal, a carrier's proxy, 4G to wifi.
- A phone maker's battery saver stopping a download in the background.
- Fingers: whether the corner handles can be hit on a moving boat.
- Sunlight, and speed on a phone's own chip.
