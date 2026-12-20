// SPDX-License-Identifier: GPL-3.0-or-later

// Desktop GPU check for the vector charts (ruling R36): opens a real ENC
// folder in the real engine, pans and zooms over it on a fixed script, and
// records each frame's build and raster time. The numbers are relative:
// compare a change against the commit before it on the same machine.
//
// Run from `app/` in profile mode (debug frame times mean nothing):
//
//   flutter drive --profile -d linux \
//     --driver=test_driver/integration_test.dart \
//     --target=integration_test/vector_perf_desktop_test.dart \
//     --dart-define=DHRUVA_ENC_DIR=$HOME/Documents/Charts/ENC-test
//
// It prints lines tagged DHRUVA_PERF, and writes the same JSON to
// DHRUVA_PERF_OUT when that is set. The ENC cells are not in git; the
// script works on any charts with a harbour at [_centre] (set
// DHRUVA_PERF_LAT / DHRUVA_PERF_LON for others).

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/src/rust/frb_generated.dart';
import 'package:flutter/foundation.dart' show kProfileMode, kReleaseMode;
import 'package:flutter/scheduler.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:latlong2/latlong.dart';

const _encDir = String.fromEnvironment('DHRUVA_ENC_DIR');
const _out = String.fromEnvironment('DHRUVA_PERF_OUT');
const _lat = String.fromEnvironment('DHRUVA_PERF_LAT', defaultValue: '40.755');
const _lon = String.fromEnvironment('DHRUVA_PERF_LON', defaultValue: '-73.91');

/// By default the harbour the NOAA test cells cover: East River, New York.
final _centre = LatLng(double.parse(_lat), double.parse(_lon));

void _log(String m) {
  // ignore: avoid_print
  print('DHRUVA_PERF $m');
}

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  binding.framePolicy = LiveTestWidgetsFlutterBindingFramePolicy.fullyLive;

  testWidgets('vector_pan_zoom_frame_times', (tester) async {
    expect(_encDir, isNotEmpty, reason: 'set --dart-define=DHRUVA_ENC_DIR');
    final results = <String, Object?>{
      'mode': kProfileMode ? 'profile' : (kReleaseMode ? 'release' : 'debug'),
    };

    await RustLib.init();
    final data = Directory.systemTemp.createTempSync('dhruva-perf-');
    addTearDown(() => data.deleteSync(recursive: true));
    final api = await BridgeEngineApi.open(
      dataDir: data.path,
      chartDirs: [_encDir],
    );
    final listed = Completer<void>();
    final sub = api.events().listen((e) {
      if (e.kind == EngineEventKind.chartsChanged && !listed.isCompleted) {
        listed.complete();
      }
    });
    addTearDown(sub.cancel);
    if (api.charts().isEmpty) {
      await listed.future.timeout(const Duration(seconds: 120));
    }
    results['charts'] = api.charts().length;

    final ctl = MapController();
    await tester.pumpWidget(DhruvaApp(api: api, mapController: ctl));
    await tester.pump(const Duration(milliseconds: 200));
    // Every tile of every zoom the script visits, built once, so the
    // timed runs measure painting and not the engine's first build.
    for (var z = 12.0; z <= 17; z += 0.5) {
      ctl.move(_centre, z);
      await _settle(tester, const Duration(milliseconds: 600));
    }
    await _pan(tester, ctl);
    ctl.move(_centre, 14);
    await _settle(tester, const Duration(seconds: 2));

    final frames = <FrameTiming>[];
    void onTimings(List<FrameTiming> t) => frames.addAll(t);
    SchedulerBinding.instance.addTimingsCallback(onTimings);

    // Three timed runs of the same script; the report keeps each.
    for (var run = 0; run < 3; run++) {
      final p0 = frames.length;
      await _pan(tester, ctl);
      await _settle(tester, const Duration(seconds: 1));
      final p1 = frames.length;
      await _zoom(tester, ctl);
      await _settle(tester, const Duration(seconds: 1));
      final p2 = frames.length;
      results['pan_$run'] = _stats(frames.sublist(p0, p1));
      results['zoom_$run'] = _stats(frames.sublist(p1, p2));
    }
    SchedulerBinding.instance.removeTimingsCallback(onTimings);
    results['all'] = _stats(frames);

    final json = const JsonEncoder.withIndent('  ').convert(results);
    for (final line in json.split('\n')) {
      _log(line);
    }
    if (_out.isNotEmpty) File(_out).writeAsStringSync(json);
    expect(results['charts'], greaterThan(0));
  }, timeout: Timeout.none);
}

/// Six sweeps across the harbour at zoom 14, one step per frame.
Future<void> _pan(WidgetTester tester, MapController ctl) async {
  for (var i = 0; i < 240; i++) {
    final t = (i % 40) / 40.0;
    final sweep = (i ~/ 40).isEven ? t : 1 - t;
    ctl.move(
      LatLng(
        _centre.latitude + 0.02 * (sweep - 0.5),
        _centre.longitude + 0.04 * (sweep - 0.5),
      ),
      14,
    );
    await tester.pump(const Duration(milliseconds: 16));
  }
}

/// Zoom 12 to 17 and back, twice, 25 steps a leg.
Future<void> _zoom(WidgetTester tester, MapController ctl) async {
  for (var leg = 0; leg < 4; leg++) {
    final up = leg.isEven;
    for (var i = 0; i <= 25; i++) {
      final f = up ? i / 25 : 1 - i / 25;
      ctl.move(_centre, 12 + 5 * f);
      await tester.pump(const Duration(milliseconds: 16));
    }
  }
}

/// Pump for [d] of real time, so tiles arrive.
Future<void> _settle(WidgetTester tester, Duration d) async {
  final end = DateTime.now().add(d);
  while (DateTime.now().isBefore(end)) {
    await tester.pump(const Duration(milliseconds: 50));
  }
}

Map<String, Object?> _stats(List<FrameTiming> f) {
  if (f.isEmpty) return {'frame_count': 0};
  double ms(Duration d) => d.inMicroseconds / 1000.0;
  final build = f.map((t) => ms(t.buildDuration)).toList();
  final raster = f.map((t) => ms(t.rasterDuration)).toList();
  double avg(List<double> v) => v.reduce((a, b) => a + b) / v.length;
  double pct(List<double> v, double p) {
    final s = [...v]..sort();
    return s[((s.length - 1) * p).round()];
  }

  double r2(double v) => (v * 100).roundToDouble() / 100;
  return {
    'frame_count': f.length,
    'avg_build_ms': r2(avg(build)),
    'avg_raster_ms': r2(avg(raster)),
    'p50_raster_ms': r2(pct(raster, 0.5)),
    'p90_raster_ms': r2(pct(raster, 0.9)),
    'worst_raster_ms': r2(pct(raster, 1)),
  };
}
