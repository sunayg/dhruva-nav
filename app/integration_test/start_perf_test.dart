// SPDX-License-Identifier: GPL-3.0-or-later

// Start-up time on a phone with a large chart set (issue #89). Builds the
// set in the app's external files folder (shared storage, where Android
// charts live), then opens the engine three times on the same data folder:
//
// 1. cold: nothing prepared, no saved chart list (first start);
// 2. full: prepared cells there but the chart list deleted, which is what
//    every start did before #89 (scan and open every chart);
// 3. list: a normal later start, from the saved chart list.
//
// For each it records the time to the first chart listed (not the base
// map), to the first KAP tile drawn, and to all charts listed. The chart
// files are not in git: `scripts/start_perf.sh` copies a few into the
// profile APK's assets (`start-test/`, with MANIFEST.txt), and this test
// copies each many times under new names. Results go to logcat (lines
// tagged DHRUVA_PERF) and to `<external files dir>/dhruva_perf.json`, which
// Firebase Test Lab pulls.

import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;

import 'package:dhruva/src/rust/api.dart';
import 'package:dhruva/src/rust/frb_generated.dart';
import 'package:flutter/services.dart' show rootBundle;
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:path_provider/path_provider.dart';

/// Copies of each KAP and of each ENC cell folder.
const _kapCopies = 20;
const _encCopies = 50;

void _log(String m) {
  // ignore: avoid_print
  print('DHRUVA_PERF step ${DateTime.now().toIso8601String()} $m');
}

int _lonToTileX(double lon, int z) => (((lon + 180) / 360) * (1 << z)).floor();

int _latToTileY(double lat, int z) {
  final r = lat * math.pi / 180;
  final n = (1 - math.log(math.tan(r) + 1 / math.cos(r)) / math.pi) / 2;
  return (n * (1 << z)).floor();
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('start_timings', (tester) async {
    final results = <String, Object?>{};
    final ext = (await getExternalStorageDirectory())!;
    final support = await getApplicationSupportDirectory();

    // Build the set: every asset file written N times under copyI/.
    final set = Directory('${ext.path}/Charts/start-test');
    if (set.existsSync()) set.deleteSync(recursive: true);
    final manifest = await rootBundle.loadString('start-test/MANIFEST.txt');
    final build = Stopwatch()..start();
    var files = 0;
    for (final rel in const LineSplitter().convert(manifest)) {
      if (rel.trim().isEmpty) continue;
      final data = await rootBundle.load('start-test/$rel');
      final bytes = data.buffer.asUint8List(
        data.offsetInBytes,
        data.lengthInBytes,
      );
      // rel is kap/<file> or enc/<cell>/...
      final top = rel.substring(0, rel.indexOf('/'));
      final rest = rel.substring(top.length + 1);
      final copies = top == 'kap' ? _kapCopies : _encCopies;
      for (var i = 0; i < copies; i++) {
        File('${set.path}/$top/copy$i/$rest')
          ..createSync(recursive: true)
          ..writeAsBytesSync(bytes);
        files++;
      }
    }
    results['files'] = files;
    results['set_build_ms'] = build.elapsedMilliseconds;
    _log('built $files files');

    await RustLib.init();
    final data = Directory('${support.path}/start-data');
    if (data.existsSync()) data.deleteSync(recursive: true);
    data.createSync(recursive: true);

    int? expected;
    Future<Map<String, Object?>> start(String name) async {
      final r = <String, Object?>{};
      final watch = Stopwatch()..start();
      final e = await DhruvaEngine.open(
        dataDir: data.path,
        chartDirs: [set.path],
        storageLimited: false,
        libraryDirs: const [],
      );
      r['open_ms'] = watch.elapsedMilliseconds;
      bool real(ChartInfoDto c) => c.kind != ChartKindDto.basemap;
      ChartInfoDto? kap;
      while (watch.elapsed < const Duration(minutes: 10)) {
        final charts = e.charts();
        if (r['listed_ms'] == null && charts.any(real)) {
          r['listed_ms'] = watch.elapsedMilliseconds;
          kap = charts.firstWhere((c) => c.kind == ChartKindDto.bsb);
          // The first view: a KAP at about its own scale.
          final z = (math.log(559082264 / kap.scale) / math.ln2).round().clamp(
            2,
            16,
          );
          final lat = (kap.south + kap.north) / 2;
          final lon = (kap.west + kap.east) / 2;
          await e.renderTile(
            z: z,
            x: _lonToTileX(lon, z),
            y: _latToTileY(lat, z),
            mode: ColourModeDto.day,
          );
          r['first_chart_drawn_ms'] = watch.elapsedMilliseconds;
        }
        if (expected != null && charts.length >= expected!) break;
        if (expected == null && r['listed_ms'] != null && charts.length > 1) {
          // Cold run: all listed when the count stops growing for 3 s.
          final n = charts.length;
          await Future<void>.delayed(const Duration(seconds: 3));
          if (e.charts().length == n) {
            expected = n;
            break;
          }
          continue;
        }
        await Future<void>.delayed(const Duration(milliseconds: 5));
      }
      r['all_listed_ms'] = watch.elapsedMilliseconds;
      r['charts'] = e.charts().length;
      r['chart_errors'] = e.chartErrors().length;
      // Let the background check finish before the next start.
      await Future<void>.delayed(const Duration(seconds: 5));
      e.dispose();
      _log('$name ${jsonEncode(r)}');
      return r;
    }

    results['cold'] = await start('cold');
    // As every start was before #89: no saved list.
    File('${data.path}/charts.list').deleteSync();
    results['full_scan'] = await start('full_scan');
    results['from_list'] = await start('from_list');
    results['from_list_2'] = await start('from_list_2');

    final json = const JsonEncoder.withIndent('  ').convert(results);
    for (final line in json.split('\n')) {
      // ignore: avoid_print
      print('DHRUVA_PERF $line');
    }
    File('${ext.path}/dhruva_perf.json').writeAsStringSync(json);
    set.deleteSync(recursive: true);
  });
}
