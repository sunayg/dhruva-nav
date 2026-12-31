// SPDX-License-Identifier: GPL-3.0-or-later

/// Changes to the chart folders, one at a time: a scan can take minutes, and
/// a folder added or removed meanwhile must not be undone by it.
library;

import 'package:flutter/foundation.dart';

import '../engine/engine_api.dart';
import 'chart_import_platform.dart';

/// The last change waiting or running, per engine.
final _turns = Expando<Future<void>>();

/// Runs [call] after the changes before it. It runs even when the page that
/// asked has closed.
Future<T> inChartTurn<T>(EngineApi api, Future<T> Function() call) {
  final run = (_turns[api] ?? Future<void>.value()).then((_) => call());
  _turns[api] = run.then<void>((_) {}, onError: (Object _) {});
  return run;
}

/// Tell the engine which Charts folders the platform has now, so an SD card
/// put back (or taken out) is seen by the next scan. Never sent when the
/// platform could not say: an empty list would mark the folders as out.
/// [platform] is null where the platform does not say (Linux).
Future<void> refreshLibraryDirs(
  EngineApi api,
  ChartImportPlatform? platform,
) async {
  if (platform == null) return;
  try {
    final dirs = await platform.libraryDirs();
    if (dirs.isNotEmpty) await api.setLibraryDirs(dirs);
  } catch (e) {
    debugPrint('Dhruva: could not refresh the Charts folders: $e');
  }
}

/// Saves the chart folders [change] makes of the ones in force when its turn
/// comes, and reads them. Returns what failed.
Future<List<ChartErrorDto>> changeChartDirs(
  EngineApi api,
  ChartImportPlatform? platform,
  List<String> Function(List<String> dirs) change,
) => inChartTurn(api, () async {
  await refreshLibraryDirs(api, platform);
  return api.setChartDirs(change(api.chartDirs()));
});

/// [p] without repeated or trailing slashes or "." parts, as the engine
/// normalises chart paths.
String normPath(String p) {
  final abs = p.startsWith('/');
  final parts = [
    for (final s in p.split('/'))
      if (s.isNotEmpty && s != '.') s,
  ];
  return (abs ? '/' : '') + parts.join('/');
}
