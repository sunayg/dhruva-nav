# Dhruva: rules for every change

Dhruva is an open-source marine chart plotter for sailors in general, meant
to do what OpenCPN does. It is a public project: never fit it to one
person's charts, waters or boat. The design is in
`docs/superpowers/specs/2026-12-19-dhruva-nav-design.md`; read it before
any large change. Later designs and plans sit next to it in
`docs/superpowers/`.

## What must never happen
- An alarm, the chart or route following depends on AI or on internet
  access. Safety features work offline and with AI switched off.
- An AI assistant changes the active route, alarms or settings without a
  person saying yes. AI changes are drafts that wait for approval.
- Dhruva looks and feels like OpenCPN with new paint: no menu bar, no
  toolbar of small icons; the chart fills the screen.
- Dhruva is tied to one AI vendor. It has no assistant of its own: any AI
  app connects through Dhruva's MCP server, and only after a person lets it
  in.
- Dhruva's MCP server is reachable from the public internet.

## Layout and architecture
- `crates/dhruva-core`: geodesy, tile maths, colour mode.
- `crates/dhruva-charts`: chart readers (BSB/KAP, MBTiles, GSHHG and
  shapefile base maps), catalog, tile renderer.
- `crates/dhruva-engine`: store, position, simulator, route following,
  anchor watch, the `Engine` facade.
- `crates/dhruva-tides`: tide and current data readers (XTide TCD,
  IDX/HARMONIC), prediction, and the station library.
- `crates/dhruva-plugin-*`: the plugin system's permissive crates
  (`Apache-2.0 OR MIT`): `-api` (WIT), `-sdk` (guest SDK, not a workspace
  member), `-protocol` (engine to host messages) and `-host`, the
  plugin-host process that runs Wasmtime. The engine never links Wasmtime.
  `-testkit` (not a workspace member) is the test kit for plugin authors; it
  runs a plugin in-process with fakes and turns on the host's `testkit`
  feature, which the engine and the app never do.
- `crates/dhruva-ai-tools`: the AI gate and the tools an AI app may use.
  The app's bridge takes only the gate (feature `gate`).
- `crates/dhruvad`: Dhruva's MCP server, a separate Linux program. Only it
  may use `rmcp`.
- `plugins/`: sample and test plugins (from stage 4 Task 4), own Cargo
  workspace, `Apache-2.0 OR MIT`.
- `app/`: Flutter app. `app/rust/` is the `flutter_rust_bridge` crate;
  its API is `app/rust/src/api.rs`, generated Dart goes to
  `app/lib/src/rust/` (`flutter_rust_bridge_codegen generate` in `app/`).
  Never edit generated files by hand.
- `watch/`: Zepp OS watch app (skeleton until stage 7).
- All logic lives in the Rust engine. Safety logic (anchor alarm, route
  following, the Boat GPS rule) lives in Rust, never in Dart. The app only
  shows and asks.
- Position enters the engine only through `Engine::push_fix` or the
  simulator. A simulator fix is used exactly like a device fix.
- The anchor watch runs only on an always-on device with a fixed GPS
  marked "Boat GPS", never a phone's or tablet's own GPS. Arming on any
  other source is refused.
- Dart reaches the engine through the abstract `EngineApi`
  (`app/lib/engine/engine_api.dart`). Widget tests use `FakeEngineApi`
  (`app/packages/dhruva_fakes/`).

## Scope
- Platforms: Linux desktop and Android (min API 29, Android 10: Wasmtime needs membarrier, which Android 8–9 lack or block), plus the Zepp OS
  watch. No Windows, macOS or iOS work.
- On hold until there is a boat with NMEA: NMEA 0183/2000, Signal K,
  instruments, AIS. Leave room for them (position sources are pluggable),
  but don't build them.
- Not supported: encrypted o-charts (oeSENC), OpenCPN plugins, ECDIS
  certification. The app says "Not for primary navigation".
- Work goes in stages (design §8). Don't build a later stage's features
  early; check the current plan in `docs/superpowers/plans/`.

## Units and names
- Distances in nautical miles (`_nm`), speeds in knots (`_kn`), bearings in
  degrees true 0–360 (`_deg`), anchor radius and accuracy in metres (`_m`).
  Put the unit in the name.
- Magnetic bearings end in `_mag_deg`; variation is `var_deg`, east
  positive. Plain `_deg` is always true. Nothing magnetic is stored, and no
  alarm or route logic uses magnetic values.
- 1 nm = 1852 m (`M_PER_NM`). Earth radius 3440.065 nm.
- Chart tiles: 256 px Web Mercator, XYZ (y down). MBTiles rows are TMS:
  `tile_row = 2^z - 1 - y`.

## Two UI sizes: build and test both
Every screen, tool and control must work in both Compact and Comfortable.

- No hard-coded sizes. Read them from the theme:
  `DhruvaSizes.of(context)` (`app/lib/theme.dart`). Add a field there,
  with a Comfortable and a Compact value, if you need a new one.
- Comfortable is the touch-first size; Compact is for laptops.
  Auto picks Compact on Linux and Comfortable on Android.
- Test each change in both sizes (`DhruvaTheme.of(mode, density: …)`).
  Size tests also run as Linux (`debugDefaultTargetPlatformOverride`),
  because desktop density differs from Android.

## Floors that hold in every size
- Tap targets at least 40 × 40 px (48 px or more in Comfortable).
- Instrument numbers never under 40 px.
- Safety strips (anchor watch, man overboard, GPS off, restore error,
  monitor lost, sound may be on), the alarm and MOB screens and the
  SIMULATOR banner never fold or hide.
- The alarm's Stop button stays full size (56 px).
- Night mode: no white anywhere. Screens are red on black; vector charts
  use the S-52 night colours. Day, Dusk and Night apply to every screen
  and to every chart.

## Safety and failure
- Fail safe: a lost GPS or lost contact raises an alarm, never silence.
- A bad chart file is reported by name and skipped; every other chart
  still loads. Chart readers must not panic on bad input.
- An armed anchor watch survives an app kill or a restart.
- Caches are bounded (by entries or bytes). Large chart sets are normal.
- Any change near the anchor alarm needs a test for the failure path, not
  only the happy path.

## Bug severity
Every bug issue gets one label. Features get none.
- `sev 1: safety`: an alarm, MOB, GPS loss or route following fails in
  normal use. Blocks a release; fix it first, with a failure-path test.
- `sev 2: broken`: a normal task fails or the app shows wrong
  information. Blocks a release.
- `sev 3: polish`: extreme setups (huge text, split screen, tiny
  windows), gaps of a few milliseconds, flaky tests, looks. No milestone;
  fix it only when there's time.

A review finding blocks a merge only if it is Sev 1 or 2. File Sev 3
findings as issues with the label, and merge.

## Code and tests
- Licence GPL-3.0-or-later. Every source file starts with an SPDX header
  (`SPDX-License-Identifier: GPL-3.0-or-later`). Exception, decided
  2026-12-21 (plugin design §11): these are `Apache-2.0 OR MIT` and hold
  no GPL or OpenCPN code: `crates/dhruva-plugin-api`,
  `crates/dhruva-plugin-sdk`, `crates/dhruva-plugin-protocol`,
  `crates/dhruva-plugin-host` (and the Android host library built from
  it), `crates/dhruva-plugin-testkit`, `plugins/`, `docs/plugins/`,
  `scripts/build-plugins.sh`, `scripts/pack-plugin.sh` (plugin authors copy
  these two), and
  `app/android/app/src/main/kotlin/org/dhruvanav/dhruva/plugins/PluginHostService.kt`.
  The five crates depend on no GPL, LGPL or AGPL crate (the kit never on
  `dhruva-engine`)
  (`scripts/check-plugin-licences.sh`, which runs `cargo deny` with
  `deny.toml`). OpenCPN code (GPLv2+) may be ported elsewhere; keep its
  notice and any Apache-2.0 notices.
- Write the failing test first, then the code.
- Rust: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings` and
  `cargo test --workspace` must pass.
- Flutter, in `app/`: `flutter analyze`, `dart format`, and
  `flutter test -j 1` (one file at a time: in parallel the widget tests
  hang). CI also builds `flutter build linux` and `flutter build apk --debug`:
  on PRs only when build files change; always on main.
- Plugin test kit: `cargo test --manifest-path
  crates/dhruva-plugin-testkit/Cargo.toml` (outside the workspace, needs
  `scripts/build-plugins.sh` first; CI runs it in the `test` job).
- Real-chart tests are `#[ignore]`d unless `DHRUVA_TEST_CHARTS` points at a
  chart folder.
- Real ENC tests are `#[ignore]`d unless `DHRUVA_TEST_ENC` points at a
  folder of S-57 cells laid out as NOAA zips unpack
  (`<CELL>/ENC_ROOT/<CELL>/<CELL>.000`). Run timing tests with `--release`:
  `cargo test --release -p dhruva-s52 --test perf -- --ignored`.
- Real CM93 tests are `#[ignore]`d unless `DHRUVA_TEST_CM93` points at a
  CM93 root (the folder holding the eight-digit block folders and the
  dictionaries, or below them). Run the timing test with `--release`:
  `cargo test --release -p dhruva-cm93 --test real_cm93 -- --ignored`.
- Real tide-file tests are `#[ignore]`d unless `DHRUVA_TEST_TIDES` points
  at a folder of tide files, e.g. OpenCPN's `tcdata`
  (`harmonics-dwf-20210110-free.tcd`, `HARMONICS_NO_US`,
  `HARMONICS_NO_US.IDX`).
- No network access at runtime in engine or app code, unless a design
  allows it for that feature.

## Git
- Commit messages: a short plain-English subject, with a feature prefix
  when it helps ("Anchor watch: …", "MBTiles: …"). Say why in the body.
- Work on a branch and open a pull request into `main`. A fix for the
  0.x line goes into `release/0.x` instead (fixes only there), and
  `release/0.x` is then merged into `main`. See `docs/releasing.md`.
  Push, open PRs and merge only when the user asks.
- Plain, short English in docs, UI text and messages.

## Design docs and notes
- Notes, research and small doc changes live in the repo
  (`docs/superpowers/`) and go in with the ongoing work branch's PR.
  No PR just for a note.
- A big design (a new stage or subsystem, e.g. the plugin system) gets
  its own design doc in `docs/superpowers/specs/`, approved before any
  code is written; the plan and code then follow.
- Small changes need no design doc; the why goes in the commit or PR.
