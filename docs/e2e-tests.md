# End-to-end tests on an Android emulator

These tests drive the real app (Rust engine, Flutter UI, Android) on an
emulator on your own machine, one test at a time. They are for checking a
bug report or a risky change by hand (issue #109).

**Manual only.** Nothing runs them automatically: not CI, not a schedule,
not a git hook, not another script. They run when someone types the
command.

## Run one test

```bash
app/tool/e2e.sh --list
app/tool/e2e.sh land-at-zoom
```

A run:

1. builds the x86_64 debug app with that test as its entry point (through
   `dhruva-build`, memory-capped, Gradle with a 2 GB heap and no daemon);
2. makes the emulator AVD `dhruva-e2e` the first time (it installs the
   emulator and the Android 14 x86_64 system image with `sdkmanager`) and
   boots it headless;
3. serves a small test chart pack on a free local port and forwards it
   into the emulator as `127.0.0.1:8765`, so no test uses the real chart
   servers;
4. installs the app fresh, with every permission granted, and runs the
   test;
5. shuts the emulator down and stops the test server and Gradle.

Only one run at a time (the script holds a lock). The first run takes a
while (system image, cold Rust and Gradle builds); after that the build is
cached and a run takes a few minutes.

Exit status: 0 passed, 1 failed, 3 failed but the test waits on an open
bug (see below).

Each run keeps its output in `~/.cache/dhruva-scratch/e2e/runs/<time>-<test>/`
(the last 20 runs):

- `instrument.txt`: the test result, with the failure and stack;
- `logcat.txt`: the whole device log; `build.log`, `emulator.log`;
- `shots/device--*.png`: device screenshots, one per failed step and one
  at the end;
- `shots/app/*.png`: the chart screen as the app drew it, per failed step.

Two optional settings:

- `E2E_PUSH=<dir>` copies every file in `<dir>` into the app's own files
  folder, under `e2e-in/`, after install. A test reads them from
  `getApplicationSupportDirectory()/e2e-in`.
- `E2E_KEEP_APP=1` keeps the app and its data from the last run (no
  uninstall), to check that something survives a restart.

`weather-real` is the one test that uses the real network: it downloads a
small real forecast from NOAA NOMADS and grib.bosun.io. Run it rarely and
by hand. It needs `E2E_PUSH` pointing at a folder with a weather plugin
package under the test id `test.weather` and one small `.grib2` file; see
the notes at the top of the test.

Needs: Linux with `/dev/kvm`, the Android SDK (`~/Android/Sdk` or
`ANDROID_HOME`), Flutter, `cargo-ndk`, the Rust target
`x86_64-linux-android`, and `dhruva-build` on `PATH`.

## Add a test

One new file, `app/integration_test/e2e/<name>_test.dart`, where `<name>`
is the test's name with `_` for `-`. Then `app/tool/e2e.sh <name>` runs it.
Template:

```dart
// SPDX-License-Identifier: GPL-3.0-or-later

// e2e: my-bug-123
// One line on what the user does and what must happen (#123).
// e2e: waits on #123

import 'helpers.dart';

void main() {
  e2eTest('my-bug-123', (s) async {
    await s.step('open Settings', () async {
      await s.openMenu('Settings');
    });
    await s.step('land shows at zoom 5', () async {
      await s.back();
      await s.moveMap(const LatLng(43.5, 15.5), 5);
      await s.waitForShare('land at zoom 5', dayLand, 0.05);
    });
  });
}
```

- `// e2e: <name>` and the line after it are what `--list` shows.
- `// e2e: waits on #N` marks a test that fails until bug #N is fixed.
  Such a failure exits with 3 and says so. Drop the line once the bug is
  fixed. Don't weaken a test to make it pass.
- Wrap each part in `s.step(...)`: a failed step is named in the output
  and gets screenshots.

Helpers (`app/integration_test/e2e/helpers.dart`), on `s`:

| Helper | Does |
| --- | --- |
| `startApp()` | Starts the app; `e2eTest` does it first. Every run is a fresh install. |
| `step(name, body)` | One named step; screenshots when it fails. |
| `openMenu('Settings')` | Opens the chart menu and picks an item. |
| `back()` | Back from a page. |
| `tapKey('key')`, `tap(finder)` | Waits for a widget, then taps it. |
| `scrollSettingsTo(finder)` | Scrolls Settings to a control. |
| `simulatorOn()` | Turns the simulator on at the chart's centre. |
| `moveMap(latLng, zoom)`, `dragMap(offset)` | Zoom and pan the chart. `moveMap` first stops following the boat (the emulator has a GPS position), then waits 3 s for the tiles and checks the chart stayed there. |
| `pixelAt(offset)` | The colour of one pixel of the chart screen. |
| `share(rgb)`, `waitForShare(what, rgb, min)` | Share of the screen in a colour (e.g. `dayLand`, `packMagenta`). |
| `whitePixels()` | Count of white or near-white pixels (Night mode). |
| `waitForText('text')`, `until(what, finder)`, `waitFor(what, test)` | Wait with a timeout (30 s by default). |
| `hold(finder)` | Press and hold 1.5 s (MOB). |
| `screenshot('label')` | Device and chart-screen screenshots now. |
| `api` | The engine the app uses, to check state (charts, fixes, jobs). |
| `job()` | The test pack's download job. |

`e2eTest(name, body, firstScanHoldS: 150)` holds the engine's first chart
scan that long, as a large chart set's scan takes on a phone.

The test chart pack (`app/tool/e2e_chart_server.py`) is solid magenta at
zoom 10–11 over 15–16° E, 43–44° N; it appears as "Test pack" under
"Dhruva tests" in Get charts.

## How it works

The app opens the engine through a test-only bridge call
(`open_for_e2e_tests`) when the test sets `e2eChartSources` in
`main.dart`: the chart source list then comes from the test server, and
downloads may use `http://127.0.0.1`. The app itself never sets it; a
normal build opens the engine as always.

The weather plugin has its own end-to-end test, with stand-in forecast
servers: see [e2e-weather.md](e2e-weather.md).
