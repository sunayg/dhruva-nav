<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Widgetbook prototypes

Clickable prototypes of Dhruva screens, on the web, for a phone and a
laptop. The whole app (`DhruvaApp`) runs inside Widgetbook on the fake
engine (`app/packages/dhruva_fakes`, shared with the app's tests). Nothing
here ships in the app. CI builds it so it can't silently break.

Use it for new states and flows built from the app's own widgets. A screen
that does not exist in Dart yet is often faster as a single HTML file.

## What is here

- `lib/main.dart`: the Widgetbook tree and its side-panel toggles: Colour
  (day, dusk, night), Size (comfortable, compact) and Viewport (Phone
  393×851, Laptop 1280×800, which shows the sidebar). The app reads the
  look only at start, so it is rebuilt on a toggle; the fake engine keeps
  its state.
- `lib/world.dart`: `World`, the fake engine plus a boat that sails (one
  fix a second) and MOB guidance.
- `lib/script.dart`: the Play / Reset bar. Steps send fake-engine events
  and press the app's real buttons by key, with pointer events, so hold
  rings and button states animate as with a finger.
- `lib/use_cases.dart`: Man overboard (alarm, Silence, strip) and Safety
  strips (anchor and GPS-off strips over a page, anchor drags, Stop).
- `lib/plugin_sim.dart`: `PluginApi`, the fake engine plus fake plugins.
  A `SimPlugin` answers the app's real plugin panel with a node tree and
  takes its actions, so the panel, Menu row and drafts strip are the
  app's own code.
- `lib/weather_sim.dart`, `lib/routing_sim.dart`: the Weather and Weather
  routing panels, after the HTML mocks in `docs/superpowers/specs/`.
- `lib/plugin_use_cases.dart`: their played flows and problem cases, and
  a knobs use case each (server answer, file, route case, run time).
- `lib/panel_use_cases.dart`: `ChartPanel`, the panel over the chart on a
  narrow window, at its three heights (a knob).
- `tool/frb_web_int.sh`: the bridge patch (see below).
- `tool/serve.py`: serves the build gzipped, on one address.

## Build

From `prototypes/widgetbook`:

```bash
tool/frb_web_int.sh
flutter pub get
dhruva-build flutter build web --release --no-web-resources-cdn --no-wasm-dry-run
```

`--no-web-resources-cdn` keeps CanvasKit local: nothing loads from
Google, and it works with no internet. To try it on this computer only,
`flutter run -d chrome` works too.

## Serve over Tailscale

```bash
python3 tool/serve.py "$(tailscale ip -4)" 8765
```

Open `http://<tailscale-ip>:8765` on a phone or laptop in your tailnet.

- Use the IP address, with `http://` typed out. Chrome forces `*.ts.net`
  names to https, which this server does not speak.
- The server gzips the code (11 MB to about 4 MB); a phone on LTE dropped
  the plain download. The first load still takes several seconds.
- It binds only to the Tailscale address. Don't use `tailscale funnel`,
  which puts it on the open internet.

## Add a use case

1. In `lib/use_cases.dart`, add a `WidgetbookUseCase` under a folder and
   component, and build a `WorldStage`.
2. `setUp` puts the fake engine in its starting state (`world.api`, e.g.
   `world.armAnchor()`).
3. `steps` is the played sequence: `ScriptStep(at, label, run)`. A step
   sends an event (`world.api.emit…`, `world.gpsOff.value = true`) or
   taps a real button with `driver.press(const Key('…'))`. Give the
   button a key in the app if it has none. `driver.pressText('…')`
   taps a button by its label (plugin panels have no keys). Keep the
   label a short phrase: it is the caption.
4. Knobs (`context.knobs.boolean`) suit states to flip by hand.
5. A plugin panel: subclass `SimPlugin` (`build` returns the node tree,
   `act` takes the actions, `changed()` redraws), add it with
   `world.api.addSim`, and put the use case in `lib/plugin_use_cases.dart`.
6. Build, then check it in all three colours, both sizes and both
   viewports.

## Bridge upgrades

`tool/frb_web_int.sh` patches a copy of `flutter_rust_bridge` (version
taken from `app/pubspec.yaml`). When the app moves to a new bridge
version:

1. Set the same version in this `pubspec.yaml`.
2. Run `tool/frb_web_int.sh`. Its asserts fail loudly if a patched line
   moved; fix the patterns there, never the generated files in
   `app/lib/src/rust/`.
3. Build for the web and play both sequences.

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
