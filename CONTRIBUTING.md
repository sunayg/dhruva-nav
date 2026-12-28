<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Contributing to Dhruva

Thank you for helping. Dhruva is a chart plotter for sailors in general:
every change must work for any boat, any waters and any chart set, not
only yours.

Read these first:

- [`CLAUDE.md`](CLAUDE.md): the project rules (safety, units, sizes,
  tests, git). They apply to people and AI assistants alike.
- [The design](docs/superpowers/specs/2026-12-19-dhruva-nav-design.md),
  and the later designs and plans next to it in `docs/superpowers/`.
  Work goes in stages; check the current plan before you build a feature.
  A big change (a new subsystem or stage) needs an approved design doc in
  `docs/superpowers/specs/` before any code.

## The layout

| Folder | What is in it |
|---|---|
| `crates/dhruva-core` | Geodesy, tile maths, colour mode, magnetic model. |
| `crates/dhruva-charts` | Chart readers (BSB/KAP, MBTiles, base maps), catalog, tile renderer. |
| `crates/dhruva-s57`, `dhruva-s52` | S-57 vector charts and their S-52 drawing. |
| `crates/dhruva-cm93` | CM93 chart sets. |
| `crates/dhruva-engine` | Store, position, simulator, route following, anchor watch, MOB, the `Engine` facade. |
| `crates/dhruva-tides` | Tide and current files, prediction, the station library. |
| `crates/dhruva-gpx` | GPX reading and writing. |
| `app/` | The Flutter app. `app/rust/` is the `flutter_rust_bridge` crate; its API is `app/rust/src/api.rs`. |

All logic lives in the Rust engine. Safety logic (anchor alarm, route
following, the Boat GPS rule, MOB) is in Rust, never in Dart. The app only
shows and asks.

## Build

You need:

- [Rust](https://rustup.rs). `rust-toolchain.toml` picks stable and the
  Android targets.
- [Flutter](https://docs.flutter.dev/get-started/install). CI uses
  Flutter 3.50.3 (stable).
- For Linux: `clang cmake ninja-build pkg-config libgtk-3-dev`.
- For Android: the Android SDK with platform `android-37`, NDK
  `28.2.13676358`, and `cargo install cargo-ndk`.

```bash
# The engine
cargo build --workspace

# The Linux app (builds the engine bridge too)
cd app
flutter pub get
flutter run -d linux

# An Android APK for 64-bit ARM
flutter build apk --debug --target-platform android-arm64
```

An Android build is heavy. If your machine struggles, open a pull request
and let CI build the APK.

After you change `app/rust/src/api.rs`, regenerate the Dart bindings in
`app/` with the codegen version that matches `flutter_rust_bridge` in
`app/pubspec.yaml` (2.13.0):

```bash
cargo install flutter_rust_bridge_codegen --version 2.13.0
flutter_rust_bridge_codegen generate
```

Never edit the generated files (`app/lib/src/rust/`,
`app/rust/src/frb_generated.rs`) by hand.

Useful while testing: `DHRUVA_SIM=1` starts the simulator at launch at the
chart centre (`DHRUVA_SIM=lat,lon` starts it there), and
`DHRUVA_CHART_DIRS=/path/one:/path/two` sets the chart folders until you
save your own (Linux).

## Test

Write the failing test first, then the code. Any change near the anchor
alarm or MOB needs a test for the failure path, not only the happy path.

Rust, from the repository root:

```bash
cargo fmt --check
cargo clippy --workspace -- -D warnings
cargo test --workspace
```

Flutter, in `app/`:

```bash
flutter analyze
dart format .
flutter test -j 1
```

Run the Flutter tests one file at a time (`-j 1`): in parallel the widget
tests hang. Widget tests use `FakeEngineApi` (`app/packages/dhruva_fakes/`), so they
need no Rust build.

### Tests with real data

Some tests need real chart or tide files, which are not in the
repository. They are `#[ignore]`d unless an environment variable points at
the data:

| Variable | Points at |
|---|---|
| `DHRUVA_TEST_CHARTS` | A folder of charts (KAP, MBTiles and so on). |
| `DHRUVA_TEST_ENC` | A folder of S-57 cells laid out as NOAA zips unpack: `<CELL>/ENC_ROOT/<CELL>/<CELL>.000`. |
| `DHRUVA_TEST_CM93` | A CM93 root: the folder with the eight-digit block folders and the dictionaries, or a folder below it. |
| `DHRUVA_TEST_TIDES` | A folder of tide files, for example OpenCPN's `tcdata` (`harmonics-dwf-20210110-free.tcd`, `HARMONICS_NO_US`, `HARMONICS_NO_US.IDX`). |

Run them with `--ignored`, for example:

```bash
DHRUVA_TEST_ENC=/path/to/enc cargo test -p dhruva-s57 -- --ignored
```

Run timing tests in release mode:

```bash
DHRUVA_TEST_ENC=/path/to/enc cargo test --release -p dhruva-s52 --test perf -- --ignored
DHRUVA_TEST_CM93=/path/to/cm93 cargo test --release -p dhruva-cm93 --test real_cm93 -- --ignored
```

## Two UI sizes

Every screen, tool and control must work in both **Comfortable**
(touch-first, the Android default) and **Compact** (laptops, the Linux
default).

- No hard-coded sizes. Read them from `DhruvaSizes.of(context)`
  (`app/lib/theme.dart`); add a field there, with a Comfortable and a
  Compact value, if you need a new one.
- Test each change in both sizes (`DhruvaTheme.of(mode, density: …)`).
  Size tests also run as Linux (`debugDefaultTargetPlatformOverride`),
  because desktop density differs.
- Floors in every size: tap targets at least 40 × 40 px (48 px or more in
  Comfortable); instrument numbers never under 40 px; safety strips, the
  alarm and MOB screens and the SIMULATOR banner never fold or hide; the
  alarm's Stop button stays full size.
- Day, Dusk and Night apply to every screen. Night has no white anywhere.

## Licence headers

Dhruva is GPL-3.0-or-later. Every source file starts with an SPDX header:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
```

Use the comment style of the file (`#` for YAML and shell,
`<!-- … -->` for Markdown). Code ported from OpenCPN (GPLv2+) is welcome;
keep its notice, and keep any Apache-2.0 notices.

The plugin system's five crates (`crates/dhruva-plugin-api`, `-sdk`,
`-protocol`, `-host` and `-testkit`), the sample plugins in `plugins/`, the
author guide in `docs/plugins/`, the two scripts plugin authors copy
(`scripts/build-plugins.sh` and `scripts/pack-plugin.sh`) and
`PluginHostService.kt` are different: they are
licensed `Apache-2.0 OR MIT`, so that anyone can write plugins under a
licence they choose. Their files use
`SPDX-License-Identifier: Apache-2.0 OR MIT`. If you send a change to one of
those paths, you agree that it is accepted under "Apache-2.0 OR MIT".
Changes to everything else are accepted under GPL-3.0-or-later. Do not copy
GPL or OpenCPN code into the permissive paths.

## Pull requests

1. Work on a branch, not on `main`.
2. Keep commit messages short and plain: a subject line, with a feature
   prefix when it helps ("Anchor watch: …"), and the why in the body.
3. Open a pull request into `main` and say what changed and why.

CI runs on every pull request, and only the jobs a change needs:

- **Rust** (when Rust files change): `cargo fmt --check`,
  `cargo clippy --workspace -- -D warnings`, `cargo test`.
- **Flutter** (when app files change): `flutter analyze` and
  `flutter test -j 1`.
- **Builds**: `flutter build linux` and `flutter build apk --debug`, on a
  pull request only when build files change; always on `main`.

Every merge to `main` also builds the Linux tarball and the Android APK
(the Deliver workflow). Releases are tagged by hand: see
[How to release](docs/releasing.md).

## What not to build

- Nothing that makes an alarm, the chart or route following depend on the
  internet or on AI.
- No menu bar or toolbar of small icons: the chart fills the screen.
- No Windows, macOS or iOS work.
- On hold for now: NMEA 0183/2000, Signal K, instruments and AIS.
- Not supported: encrypted charts (oeSENC), OpenCPN plugins, ECDIS
  certification.
