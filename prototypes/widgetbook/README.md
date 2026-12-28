<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Widgetbook spike (2026-12-28)

A trial: can Widgetbook give clickable prototypes of Dhruva screens, on
the web, that open on a phone and a laptop? Not part of the app or CI.

## What is here

- The whole app (`DhruvaApp`) runs inside Widgetbook, fed by the app's
  fake engine (`app/test/fakes`, linked here as `lib/fakes`). A small
  `World` moves the boat (one fix a second) and computes MOB guidance.
- Side-panel toggles: Colour (day, dusk, night), Size (comfortable,
  compact), Viewport (Phone 393×851, Laptop 1280×800, which shows the
  sidebar). The app reads the look only at start, so it is rebuilt on a
  toggle; the fake engine keeps its state.
- Use cases: Man overboard (played sequence: hold MOB, alarm, Silence,
  Chart, strip; or the alarm sounding), and Safety strips (played: anchor
  strip, open Marks, GPS off over the page, anchor drags, Stop alarm; or
  knobs for GPS off and anchor drags).
- `lib/script.dart`: a Play / Reset bar. Steps send fake-engine events
  and press the app's real buttons by key (pointer events, so the MOB
  hold ring and button states animate as with a finger).

## Build and serve

```bash
tool/frb_web_int.sh          # once, and after a flutter_rust_bridge bump
flutter pub get
dhruva-build flutter build web --release --no-web-resources-cdn --no-wasm-dry-run
python3 tool/serve.py "$(tailscale ip -4)" 8765   # gzips the 11 MB of code to about 4 MB for phones
```

`--no-web-resources-cdn` keeps CanvasKit local: nothing loads from
Google, and it works with no internet.

## What blocks a web build of the app

1. **i64 is BigInt on the web.** `flutter_rust_bridge` makes every Rust
   `i64` a Dart `BigInt` on the web and an `int` elsewhere. The app's
   code uses those fields as `int`, so the first build failed with 67
   errors in 13 app files (MOB, tides, plugins, GPS, chart import,
   `engine_api.dart`) and the fake. Every screen meets this, because
   `engine_api.dart` re-exports the generated DTOs: 77 of 120 app files
   import it, and only `main.dart` and `engine_api.dart` import the
   generated API directly.
   Worked around here without touching generated files:
   `tool/frb_web_int.sh` makes a gitignored copy of the bridge in which
   i64 is an `int` on the web too (and `Int64List` uses `dart:typed_data`).
   That is only safe because the Rust engine never runs on the web.
   A clean fix in the app would be DTOs for widgets that hold no i64
   (or the bridge's own option for this, if one comes), which is a big
   change, not worth it for prototypes.
2. **`dart:io` `Platform` at run time.** It compiles but throws on the
   web. `DhruvaApp` takes fakes for the notice sound, settings platform,
   GPX files and network state. One top-level getter, `alarmLimitation`
   (used by the MOB strip, chart screen and anchor sheet), could not be
   injected, so it got a `kIsWeb` guard (no change on Linux or Android).
   On the web it shows the desktop text, also on the Phone viewport.
3. **Vector chart tiles fail** (the fake reads a sample file with `File`);
   the chart shows the plain grid. Fine for UI prototypes, but a
   prototype that needs real chart art would need canned tiles.
