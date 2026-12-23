// SPDX-License-Identifier: GPL-3.0-or-later

// Tablet performance check for the vector charts (plan: vector-charts-s57,
// Task 14, step 3). Runs the real engine on a device with a real ENC folder,
// pans and zooms over the harbour, and records frame times, the time to a
// setting change, and the time to open the charts.
//
// The ENC cells are NOT in git. `scripts/tablet_perf.sh` copies them into
// the profile APK's assets (`enc-test/`, with a MANIFEST.txt of file paths);
// this test unpacks them to the app's storage and opens them as a chart
// folder. Results go to logcat (lines tagged DHRUVA_PERF) and to
// `<external files dir>/dhruva_perf.json`, which Firebase Test Lab pulls.
//
// Build in profile mode: frame times from debug mode mean nothing.

import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/vector/draw_list.dart' show logicalPxPerMm;
import 'package:dhruva/map/vector/vector_layer.dart';
import 'package:dhruva/src/rust/frb_generated.dart';
import 'package:flutter/foundation.dart'
    show FlutterError, kProfileMode, kReleaseMode;
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart' show rootBundle;
import 'package:flutter/widgets.dart' show StatefulElement;
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:path_provider/path_provider.dart';

/// The harbour the NOAA test cells cover: East River, New York.
const _harbour = LatLng(40.755, -73.91);

void _log(String m) {
  // ignore: avoid_print
  print('DHRUVA_PERF step ${DateTime.now().toIso8601String()} $m');
}

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  binding.framePolicy = LiveTestWidgetsFlutterBindingFramePolicy.fullyLive;
  // A failing test is printed at once, with its stack.
  final report = reportTestException;
  reportTestException = (details, description) {
    _log('TEST FAILED: ${details.exceptionAsString()}\n${details.stack}');
    report(details, description);
  };

  testWidgets('pan_zoom_setting_and_open_timings', (tester) async {
    final results = <String, Object?>{
      'mode': kProfileMode ? 'profile' : (kReleaseMode ? 'release' : 'debug'),
    };

    // Unpack the ENC cells from the APK assets.
    final support = await getApplicationSupportDirectory();
    final encDir = Directory('${support.path}/enc-test');
    if (encDir.existsSync()) encDir.deleteSync(recursive: true);
    final manifest = await rootBundle.loadString('enc-test/MANIFEST.txt');
    var files = 0;
    for (final rel in const LineSplitter().convert(manifest)) {
      if (rel.trim().isEmpty) continue;
      final bytes = await rootBundle.load('enc-test/$rel');
      final f = File('${encDir.path}/$rel')..createSync(recursive: true);
      f.writeAsBytesSync(
        bytes.buffer.asUint8List(bytes.offsetInBytes, bytes.lengthInBytes),
      );
      files++;
    }
    results['enc_files'] = files;
    _log('unpacked $files files');

    // Open the engine; time until the charts are listed, then until the
    // first vector tile of the harbour is built (a cold open: the cells
    // are prepared now).
    _log('RustLib.init');
    await RustLib.init();
    final dataDir = Directory('${support.path}/perf-data')
      ..createSync(recursive: true);
    final openWatch = Stopwatch()..start();
    final api = await BridgeEngineApi.open(
      dataDir: dataDir.path,
      chartDirs: [encDir.path],
    );
    results['engine_open_ms'] = openWatch.elapsedMilliseconds;
    _log('engine open');
    final listed = Completer<void>();
    final sub = api.events().listen((e) {
      if (e.kind == EngineEventKind.chartsChanged && !listed.isCompleted) {
        listed.complete();
      }
    });
    if (api.charts().isEmpty) {
      await listed.future.timeout(const Duration(seconds: 120));
    }
    results['charts_listed_ms'] = openWatch.elapsedMilliseconds;
    _log('charts listed');
    results['charts'] = api.charts().length;
    results['chart_errors'] = api.chartErrors().length;

    // The tile under the harbour at z 14, as the map asks for it.
    const z = 14;
    final x = _lonToTileX(_harbour.longitude, z);
    final y = _latToTileY(_harbour.latitude, z);
    final tileWatch = Stopwatch()..start();
    final first = await api
        .vectorTile(z, x, y, logicalPxPerMm())
        .timeout(const Duration(seconds: 90));
    results['first_vector_tile_ms'] =
        openWatch.elapsedMilliseconds; // from open start
    results['first_vector_tile_build_ms'] = tileWatch.elapsedMilliseconds;
    results['first_vector_tile_bytes'] = first?.length ?? 0;
    _log('first vector tile');

    Future<void> writeResults() async {
      final json = const JsonEncoder.withIndent('  ').convert(results);
      for (final line in json.split('\n')) {
        // ignore: avoid_print
        print('DHRUVA_PERF $line');
      }
      final ext = await getExternalStorageDirectory();
      if (ext != null) {
        File('${ext.path}/dhruva_perf.json').writeAsStringSync(json);
      }
    }

    // Frame errors print at once: the live binding holds them until the
    // test ends, which a stalled test never does.
    final oldOnError = FlutterError.onError;
    FlutterError.onError = (d) {
      _log('FlutterError ${d.exceptionAsString()}\n${d.stack}');
      oldOnError?.call(d);
    };
    addTearDown(() => FlutterError.onError = oldOnError);

    // Frames begun (Dart side) and frames rastered (engine side), for the
    // whole test.
    var begun = 0, rastered = 0;
    SchedulerBinding.instance.addPersistentFrameCallback((_) => begun++);
    void countRaster(List<FrameTiming> t) => rastered += t.length;
    SchedulerBinding.instance.addTimingsCallback(countRaster);
    addTearDown(
      () => SchedulerBinding.instance.removeTimingsCallback(countRaster),
    );
    String diag() {
      final s = SchedulerBinding.instance;
      var images = '';
      // Not tester.state: that is guarded, and a pump may be pending.
      final f = find.byType(VectorChartLayer).evaluate();
      if (f.isNotEmpty) {
        final st = (f.first as StatefulElement).state as VectorChartLayerState;
        images =
            ' images=${st.debugImages.length} bytes=${st.debugImages.bytes}'
            ' renders=${st.debugImages.debugRenders}';
      }
      return 'begun=$begun rastered=$rastered'
          ' scheduled=${s.hasScheduledFrame} phase=${s.schedulerPhase}'
          ' framesEnabled=${s.framesEnabled}'
          ' lifecycle=${s.lifecycleState}$images';
    }

    // One frame, or a stall: if no frame comes within 8 s, the results so
    // far are written and the test fails at once, instead of waiting for
    // the run's time limit with nothing written.
    Future<void> pumpWatched(String step) async {
      final dog = Completer<bool>();
      final timer = Timer(
        const Duration(seconds: 8),
        () => dog.complete(false),
      );
      final ok = await Future.any([
        tester.pump(const Duration(milliseconds: 16)).then((_) => true),
        dog.future,
      ]);
      timer.cancel();
      if (ok) return;
      results['stalled_at'] = step;
      results['stalled_diag'] = diag();
      _log('STALL at $step: ${diag()}');
      await writeResults();
      fail('No frame for 8 s at $step: ${diag()}');
    }

    // A heartbeat every 2 s: if the UI isolate is blocked, it stops.
    final beat = Timer.periodic(
      const Duration(seconds: 2),
      (_) => _log('heartbeat ${diag()}'),
    );
    addTearDown(beat.cancel);

    // Show the app over the harbour.
    final ctl = MapController();
    await tester.pumpWidget(DhruvaApp(api: api, mapController: ctl));
    await tester.pump(const Duration(milliseconds: 200));
    _log('app pumped');
    ctl.move(_harbour, 14);
    await _settle(tester, const Duration(seconds: 4));
    _log('settled at harbour');

    // Frame timings, from the engine's own FrameTiming callback.
    final frames = <FrameTiming>[];
    void onTimings(List<FrameTiming> t) => frames.addAll(t);
    SchedulerBinding.instance.addTimingsCallback(onTimings);

    // Pan: 6 sweeps across the harbour, ~1.2 km each, 240 steps.
    var phase = 'pan';
    final marks = <String, int>{};
    marks['pan_start'] = frames.length;
    for (var i = 0; i < 240; i++) {
      final t = (i % 40) / 40.0;
      final sweep = (i ~/ 40).isEven ? t : 1 - t;
      ctl.move(
        LatLng(
          _harbour.latitude + 0.02 * (sweep - 0.5),
          _harbour.longitude + 0.04 * (sweep - 0.5),
        ),
        14,
      );
      await tester.pump(const Duration(milliseconds: 16));
    }
    await _settle(tester, const Duration(seconds: 2));
    marks['pan_end'] = frames.length;

    _log('pan done');
    // Zoom: 12 → 17 → 12, twice, 25 steps per leg.
    phase = 'zoom';
    marks['zoom_start'] = frames.length;
    for (var leg = 0; leg < 4; leg++) {
      final up = leg.isEven;
      for (var i = 0; i <= 25; i++) {
        final f = up ? i / 25 : 1 - i / 25;
        ctl.move(_harbour, 12 + 5 * f);
        await tester.pump(const Duration(milliseconds: 16));
      }
    }
    await _settle(tester, const Duration(seconds: 2));
    marks['zoom_end'] = frames.length;
    SchedulerBinding.instance.removeTimingsCallback(onTimings);
    assert(phase == 'zoom');

    _log('zoom done');
    results['pan'] = _stats(
      frames.sublist(marks['pan_start']!, marks['pan_end']!),
    );
    results['zoom'] = _stats(
      frames.sublist(marks['zoom_start']!, marks['zoom_end']!),
    );
    results['all'] = _stats(frames);

    // Print the frame numbers now: the setting change below must not be
    // able to hide them.
    for (final k in const ['pan', 'zoom', 'all']) {
      _log('frames $k ${jsonEncode(results[k])}');
    }

    // Setting change: safety depth to a new value, time until the engine
    // says the charts changed AND the harbour tile has been rebuilt.
    ctl.move(_harbour, 14);
    await _settle(tester, const Duration(seconds: 2));
    _log('setting: read');
    final before = api.s52Settings();
    _log('setting: read done $before');
    final changed = Completer<void>();
    final sub2 = api.events().listen((e) {
      if (e.kind == EngineEventKind.chartsChanged && !changed.isCompleted) {
        changed.complete();
      }
    });
    final setWatch = Stopwatch()..start();
    _log('setting: calling setS52Settings');
    api.setS52Settings(
      S52SettingsDto(
        shallowM: before.shallowM,
        safetyM: before.safetyM + 4,
        deepM: before.deepM + 10,
        category: before.category,
        text: before.text,
        showNames: before.showNames,
        showLightDescriptions: before.showLightDescriptions,
      ),
    );
    _log('setting: call returned after ${setWatch.elapsedMilliseconds} ms');
    // Poll with frames instead of awaiting a timer-backed future: the
    // chart screen repaints on the event, as it would for a person.
    while (!changed.isCompleted && setWatch.elapsedMilliseconds < 10000) {
      await pumpWatched('setting wait');
    }
    results['setting_event_ms'] = changed.isCompleted
        ? setWatch.elapsedMilliseconds
        : -1;
    _log('setting: event ${results['setting_event_ms']} ms');
    try {
      await api
          .vectorTile(z, x, y, logicalPxPerMm())
          .timeout(const Duration(seconds: 20));
      results['setting_tile_rebuilt_ms'] = setWatch.elapsedMilliseconds;
    } catch (e) {
      results['setting_tile_rebuilt_ms'] = -1;
      results['setting_tile_error'] = '$e';
    }
    _log('setting: tile ${results['setting_tile_rebuilt_ms']} ms');
    for (var i = 0; i < 6; i++) {
      await pumpWatched('setting paint $i');
    }
    results['setting_painted_ms'] = setWatch.elapsedMilliseconds;
    // Not awaited. The raw bridge stream finished a cancel only with the
    // engine's next event, which hung this test on a tablet with no
    // position source (issue #12); `events()` now cancels at once (#76),
    // and nothing here needs to wait for it.
    unawaited(sub2.cancel());
    unawaited(sub.cancel());

    _log('setting done');
    await writeResults();
    expect(results['charts'], greaterThan(0));
    expect((results['all'] as Map)['frame_count'], greaterThan(50));
  }, timeout: Timeout.none);
}

/// Pump for [d] of real time, so tiles arrive and animations end.
Future<void> _settle(WidgetTester tester, Duration d) async {
  final end = DateTime.now().add(d);
  while (DateTime.now().isBefore(end)) {
    await tester.pump(const Duration(milliseconds: 50));
  }
}

int _lonToTileX(double lon, int z) => (((lon + 180) / 360) * (1 << z)).floor();

int _latToTileY(double lat, int z) {
  final r = lat * math.pi / 180;
  final n = (1 - math.log(math.tan(r) + 1 / math.cos(r)) / math.pi) / 2;
  return (n * (1 << z)).floor();
}

Map<String, Object?> _stats(List<FrameTiming> f) {
  if (f.isEmpty) return {'frame_count': 0};
  double ms(Duration d) => d.inMicroseconds / 1000.0;
  final build = f.map((t) => ms(t.buildDuration)).toList();
  final raster = f.map((t) => ms(t.rasterDuration)).toList();
  final total = f.map((t) => ms(t.totalSpan)).toList();
  double avg(List<double> v) => v.reduce((a, b) => a + b) / v.length;
  double worst(List<double> v) => v.reduce((a, b) => a > b ? a : b);
  double pct(List<double> v, double p) {
    final s = [...v]..sort();
    return s[((s.length - 1) * p).round()];
  }

  double share(List<double> v, double limit) =>
      v.where((x) => x > limit).length / v.length;
  return {
    'frame_count': f.length,
    'avg_build_ms': avg(build),
    'worst_build_ms': worst(build),
    'avg_raster_ms': avg(raster),
    'worst_raster_ms': worst(raster),
    'avg_total_ms': avg(total),
    'p90_total_ms': pct(total, 0.9),
    'p99_total_ms': pct(total, 0.99),
    'worst_total_ms': worst(total),
    'share_over_16ms': share(total, 16.7),
    'share_over_33ms': share(total, 33.4),
    'share_build_over_16ms': share(build, 16.7),
    'share_raster_over_16ms': share(raster, 16.7),
  };
}
