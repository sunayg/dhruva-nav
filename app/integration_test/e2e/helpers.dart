// SPDX-License-Identifier: GPL-3.0-or-later

// Shared helpers for the end-to-end tests (issue #109). Each test is one
// file next to this one, run on an Android emulator by `app/tool/e2e.sh`;
// see docs/e2e-tests.md for how to run one and how to add one.
//
// The app is freshly installed for every run (the script reinstalls it).
// Chart downloads come from a small test server on this machine
// (app/tool/e2e_chart_server.py), forwarded into the emulator, so the app
// reaches it at http://127.0.0.1:8765. No test uses the real network.
//
// A failed step prints `E2E_SHOT <name>`; the script then saves a device
// screenshot. [E2e.screenshot] does the same on purpose.

import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/main.dart' as app;
import 'package:dhruva/map/chart_screen.dart';
import 'package:dhruva/widgets/dhruva_page.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';
import 'package:path_provider/path_provider.dart';

export 'package:dhruva/src/rust/api.dart' show ChartKindDto, JobPhaseDto;
export 'package:flutter_test/flutter_test.dart';
export 'package:latlong2/latlong.dart' show LatLng;
export 'package:material_ui/material_ui.dart' show Key, Offset;

/// The test chart server, forwarded into the emulator by the script.
const e2eServer = 'http://127.0.0.1:8765';

/// An RGB colour.
typedef Rgb = (int, int, int);

/// Base map land in Day mode (crates/dhruva-charts/src/palette.rs).
const dayLand = (0xF2, 0xE9, 0xCF);

/// Base map sea in Day mode.
const daySea = (0xD4, 0xE8, 0xF5);

/// The test pack's tiles: solid magenta (app/tool/e2e_chart_server.py),
/// zoom 10 and 11 over 15–16° E, 43–44° N.
const packMagenta = (0xFF, 0x00, 0xFF);
const packCentre = LatLng(43.5, 15.5);

/// The test pack, as the Get charts list names it.
const packRegionKey = 'region_Dhruva tests|e2e-test';

/// Its Download button in the list (one source: straight to the Download
/// screen).
const packDownloadKey = 'downloadRegion_Dhruva tests|e2e-test';
const packId = 'e2e-pack';

void _log(String m) {
  // ignore: avoid_print
  print('E2E ${DateTime.now().toIso8601String()} $m');
}

/// Declares one end-to-end test: the app starts, then [body] runs.
///
/// [firstScanHoldS] holds the engine's first chart scan that long, as a
/// large chart set's scan takes on a phone (#102).
void e2eTest(
  String name,
  Future<void> Function(E2e s) body, {
  int firstScanHoldS = 0,
}) {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  // Frames keep coming while a test waits: tiles load, the boat moves.
  binding.framePolicy = LiveTestWidgetsFlutterBindingFramePolicy.fullyLive;

  setUpAll(() async {
    app.e2eFirstScanHoldS = firstScanHoldS;
    app.e2eChartSources = await _fetchList();
  });

  testWidgets(name, (tester) async {
    final s = E2e._(tester, name);
    await s.startApp();
    await body(s);
  });
}

/// The test chart list from the script's server.
Future<String> _fetchList() async {
  final client = HttpClient();
  try {
    final req = await client
        .getUrl(Uri.parse('$e2eServer/list.json'))
        .timeout(const Duration(seconds: 10));
    final resp = await req.close().timeout(const Duration(seconds: 10));
    if (resp.statusCode != 200) {
      throw StateError('list.json: HTTP ${resp.statusCode}');
    }
    return await resp.transform(const SystemEncoding().decoder).join();
  } catch (e) {
    throw StateError(
      'The test chart server at $e2eServer is not reachable ($e). '
      'Run the tests with app/tool/e2e.sh.',
    );
  } finally {
    client.close();
  }
}

/// What a test drives the app with.
class E2e {
  E2e._(this.tester, this.name);

  final WidgetTester tester;
  final String name;

  DhruvaApp get _app => tester.widget<DhruvaApp>(find.byType(DhruvaApp));

  /// The engine the app uses.
  EngineApi get api => _app.api;

  // Starting and steps.

  /// Starts the app (the first time it opens the engine) and waits for
  /// the chart.
  Future<void> startApp() async {
    app.main();
    await until(
      'the chart',
      find.byType(ChartScreen),
      timeout: const Duration(seconds: 60),
    );
    await pause(const Duration(seconds: 1));
  }

  /// Runs one named step. When it fails: a device screenshot and one of
  /// the chart screen, then the failure goes on.
  Future<void> step(String what, Future<void> Function() body) async {
    _log('step: $what');
    try {
      await body();
    } catch (e) {
      _log('FAILED step "$what": $e');
      await screenshot('failed--$what');
      rethrow;
    }
  }

  /// A screenshot of the device (taken by the script, so system dialogs
  /// show too) and of the chart screen (saved by the app).
  Future<void> screenshot(String label) async {
    final shot = '$name--$label'.replaceAll(RegExp(r'[^A-Za-z0-9._-]+'), '_');
    // ignore: avoid_print
    print('E2E_SHOT $shot');
    // The script takes its screenshot now.
    await Future<void>.delayed(const Duration(seconds: 3));
    await _saveChart(shot);
  }

  // Waiting.

  /// Real time passes; frames keep coming.
  Future<void> pause(Duration d) async {
    await Future<void>.delayed(d);
    await tester.pump();
  }

  /// Waits until [ok] holds, pumping frames. [detail] adds to the failure
  /// message.
  Future<void> waitFor(
    String what,
    Future<bool> Function() ok, {
    Duration timeout = const Duration(seconds: 30),
    Future<String> Function()? detail,
  }) async {
    final end = DateTime.now().add(timeout);
    while (!await ok()) {
      if (DateTime.now().isAfter(end)) {
        final more = detail == null ? '' : ' (${await detail()})';
        fail('Waited ${timeout.inSeconds} s for $what$more');
      }
      await pause(const Duration(milliseconds: 250));
    }
  }

  /// Waits until [f] finds something (or nothing, with [gone]).
  Future<void> until(
    String what,
    Finder f, {
    bool gone = false,
    Duration timeout = const Duration(seconds: 30),
  }) => waitFor(
    gone ? '$what (gone)' : what,
    () async => f.evaluate().isEmpty == gone,
    timeout: timeout,
  );

  /// Waits for [text] on the screen.
  Future<void> waitForText(
    String text, {
    Duration timeout = const Duration(seconds: 30),
  }) => until('"$text"', find.text(text), timeout: timeout);

  // Screens and buttons.

  /// Taps what [f] finds, once it is there.
  Future<void> tap(Finder f, {String? what}) async {
    await until(what ?? f.describeMatch(Plurality.one), f);
    await tester.tap(f.first);
    await pause(const Duration(milliseconds: 400));
  }

  /// Whether the button [f] finds (or the one inside it) can be pressed.
  bool enabled(Finder f) {
    final b = find.descendant(
      of: f.first,
      matching: find.byWidgetPredicate((w) => w is ButtonStyleButton),
      matchRoot: true,
    );
    return b.evaluate().isNotEmpty &&
        tester.widget<ButtonStyleButton>(b.first).onPressed != null;
  }

  /// Taps the widget with this key.
  Future<void> tapKey(String key) => tap(find.byKey(Key(key)), what: key);

  /// Opens the chart menu and picks [item] ("Settings", "Routes", ...).
  Future<void> openMenu(String item) async {
    await tapKey('menuButton');
    await tap(find.widgetWithText(ListTile, item), what: '$item in the menu');
    await pause(const Duration(milliseconds: 300));
  }

  /// Back from a page (Settings, Routes, ...).
  Future<void> back() async {
    await tester.tap(find.byKey(const Key('backButton')).last);
    await pause(const Duration(milliseconds: 500));
  }

  /// From the chart: Menu, Settings, then the [row] ('charts', 'gps',
  /// 'display', 'tides' or 'about'). The page is open after it.
  Future<void> openSettingsPage(String row) async {
    await openMenu('Settings');
    await tapKey('settingsRow_$row');
    await pause(const Duration(milliseconds: 300));
  }

  /// Scrolls the open Settings page (the top page) until [f] shows.
  Future<void> scrollSettingsTo(Finder f) async {
    final list = find.descendant(
      of: find.byType(DhruvaPage).last,
      matching: find.byType(Scrollable),
    );
    await until('the settings page', list);
    await tester.scrollUntilVisible(f, 300, scrollable: list.first);
    await pause(const Duration(milliseconds: 300));
  }

  /// Press and hold for 1.5 s (the MOB buttons ask for 1 s).
  Future<void> hold(Finder f) async {
    await until('the button to hold', f);
    final g = await tester.startGesture(tester.getCenter(f.first));
    await pause(const Duration(milliseconds: 1500));
    await g.up();
    await tester.pump();
  }

  /// Turns the simulator on in Settings. It starts at the chart's centre,
  /// with the speed and course set there (5 kn, 0° unless changed).
  Future<void> simulatorOn() async {
    await openSettingsPage('gps');
    final sw = find.byKey(const Key('simulatorSwitch'));
    await scrollSettingsTo(sw);
    await tester.tap(sw);
    await waitFor('the simulator to start', () async {
      final f = api.lastFix();
      return f != null && (f.sogKn ?? 0) > 0;
    });
    // Out of the GPS page, then out of the Settings list.
    await back();
    await back();
    await until('the chart', find.byType(ChartScreen));
  }

  // The map.

  /// The chart's map (not the Get charts map).
  Finder get chartMap => find.descendant(
    of: find.byType(ChartScreen),
    matching: find.byType(FlutterMap),
  );

  /// Moves the chart to [at] at [zoom], then waits [settle] for the new
  /// tiles. Until they come, the map shows the old ones scaled, which could
  /// hide a blank tile.
  ///
  /// While the chart follows the boat (the emulator has a GPS position),
  /// a short drag first stops that, as a person's would; otherwise the
  /// chart would jump back to the boat.
  Future<void> moveMap(
    LatLng at,
    double zoom, {
    Duration settle = const Duration(seconds: 3),
  }) async {
    if (find.byTooltip('Following boat').evaluate().isNotEmpty) {
      await dragMap(const Offset(40, 40));
    }
    final map = tester.widget<FlutterMap>(chartMap.first).mapController!;
    map.move(at, zoom);
    await pause(settle);
    final c = map.camera.center;
    if ((c.latitude - at.latitude).abs() > 0.01 ||
        (c.longitude - at.longitude).abs() > 0.01) {
      fail('The chart did not stay at $at (it is at $c)');
    }
  }

  /// Pans the chart by a drag of [by] logical pixels.
  Future<void> dragMap(Offset by) async {
    await tester.dragFrom(tester.getRect(chartMap.first).center, by);
    await pause(const Duration(milliseconds: 500));
  }

  // Pixels.

  /// The chart screen as it shows now (buttons and strips included).
  Future<ui.Image> capture() async {
    final boundary = find
        .ancestor(
          of: find.byType(ChartScreen),
          matching: find.byType(RepaintBoundary),
        )
        .first;
    return tester.renderObject<RenderRepaintBoundary>(boundary).toImage();
  }

  /// The colour of one pixel of the chart screen, at logical [at].
  Future<Rgb> pixelAt(Offset at) async {
    final image = await capture();
    final b = (await image.toByteData())!;
    final x = at.dx.round().clamp(0, image.width - 1);
    final y = at.dy.round().clamp(0, image.height - 1);
    final i = (y * image.width + x) * 4;
    image.dispose();
    return (b.getUint8(i), b.getUint8(i + 1), b.getUint8(i + 2));
  }

  /// The share (0–1) of the chart screen's pixels within [tolerance] of
  /// [rgb] in every channel.
  Future<double> share(Rgb rgb, {int tolerance = 6}) async {
    final image = await capture();
    final b = (await image.toByteData())!;
    final n = _count(
      b,
      (r, g, bl) =>
          (r - rgb.$1).abs() <= tolerance &&
          (g - rgb.$2).abs() <= tolerance &&
          (bl - rgb.$3).abs() <= tolerance,
    );
    final total = image.width * image.height;
    image.dispose();
    return total == 0 ? 0 : n / total;
  }

  /// Waits until at least [min] of the chart screen is [rgb] (tiles load
  /// in the background).
  Future<void> waitForShare(
    String what,
    Rgb rgb,
    double min, {
    Duration timeout = const Duration(seconds: 30),
  }) => waitFor(
    what,
    () async => await share(rgb) >= min,
    timeout: timeout,
    detail: () async =>
        'share ${(await share(rgb)).toStringAsFixed(3)}, want $min',
  );

  /// Pixels that are white or nearly (every channel 200 or more).
  Future<int> whitePixels() async {
    final image = await capture();
    final b = (await image.toByteData())!;
    final n = _count(b, (r, g, bl) => math.min(r, math.min(g, bl)) >= 200);
    image.dispose();
    return n;
  }

  static int _count(ByteData b, bool Function(int r, int g, int b) hit) {
    var n = 0;
    for (var i = 0; i + 3 < b.lengthInBytes; i += 4) {
      if (hit(b.getUint8(i), b.getUint8(i + 1), b.getUint8(i + 2))) n++;
    }
    return n;
  }

  Future<void> _saveChart(String shot) async {
    try {
      if (find.byType(ChartScreen).evaluate().isEmpty) return;
      final image = await capture();
      final png = await image.toByteData(format: ui.ImageByteFormat.png);
      image.dispose();
      final dir = await getExternalStorageDirectory();
      if (dir == null || png == null) return;
      final f = File('${dir.path}/e2e-shots/$shot.png');
      await f.create(recursive: true);
      await f.writeAsBytes(png.buffer.asUint8List());
    } catch (e) {
      _log('no chart screenshot: $e');
    }
  }

  // Downloads.

  /// The download job of the pack [id], if any.
  DownloadJobDto? job([String id = packId]) {
    for (final j in _app.downloads!.jobs) {
      if (j.packId == id) return j;
    }
    return null;
  }
}
