// SPDX-License-Identifier: GPL-3.0-or-later

/// What is on the device, as the Charts pages list it: one set per folder,
/// with its name, where it came from and its charts.
library;

import '../downloads/downloads_controller.dart' show sourceLine;
import '../engine/engine_api.dart';
import 'chart_dirs.dart';
import 'old_charts.dart';

/// The record source of a chart set a download made.
const downloadSourcePrefix = 'download:';

/// One folder of charts: a set in the app's Charts folder, a folder the
/// person listed, or one that holds charts and is neither.
class ChartSet {
  const ChartSet({
    required this.path,
    required this.name,
    required this.isLibrary,
    this.bytes,
    this.library,
    this.sourceId,
    this.packId,
    required this.from,
    required this.charts,
    required this.hidden,
    this.cancelled = const [],
  });

  /// Normalised with [normPath].
  final String path;

  /// The name shown, as the engine gives it.
  final String name;

  /// A set in the app's Charts folder: Remove deletes it.
  final bool isLibrary;

  /// Its size on the device; null for a folder that is only listed.
  final BigInt? bytes;
  final LibrarySetDto? library;

  /// The source and pack a download made it from.
  final String? sourceId;
  final String? packId;

  /// "Official, NOAA", "OpenSeaMap", "Your files".
  final String from;

  /// Its charts, base maps left out, by name.
  final List<ChartInfoDto> charts;

  /// How many of [charts] are hidden (switched off in "Charts on screen").
  final int hidden;

  /// The names of the cells left out because their maker cancelled them,
  /// in order.
  final List<String> cancelled;
}

/// The charts that are hidden: switched off, or hidden in Settings.
Set<String> hiddenPaths(EngineApi api) => {
  for (final p in api.hiddenCharts()) normPath(p),
  for (final p in api.switchedOffCharts()) normPath(p),
};

/// The sets of [sets], then the listed folders, then any other folder that
/// holds charts (files copied straight into the Charts folder), so that no
/// chart is left without a place to hide it. A chart counts in the deepest
/// folder that holds it. [sources] names the downloaded sets. Without
/// [withHidden] no set counts hidden charts: a caller that shows none is
/// spared asking.
List<ChartSet> chartSetsOf(
  EngineApi api, {
  required List<LibrarySetDto> sets,
  required List<SourceDto> sources,
  bool withHidden = true,
}) {
  final folders = <String, LibrarySetDto?>{
    for (final s in sets) normPath(s.path): s,
  };
  for (final d in api.chartDirs()) {
    folders.putIfAbsent(normPath(d), () => null);
  }
  final inside = {for (final f in folders.keys) f: <ChartInfoDto>[]};
  final loose = <String, List<ChartInfoDto>>{};
  final charts = [
    for (final c in api.charts())
      if (c.kind != ChartKindDto.basemap) c,
  ]..sort((a, b) => a.name.compareTo(b.name));
  for (final c in charts) {
    final path = normPath(c.path);
    var at = path;
    while (!inside.containsKey(at) && at.lastIndexOf('/') > 0) {
      at = at.substring(0, at.lastIndexOf('/'));
    }
    final held = inside[at];
    if (held != null) {
      held.add(c);
    } else {
      final end = path.lastIndexOf('/');
      final parent = end <= 0 ? '/' : path.substring(0, end);
      (loose[parent] ??= []).add(c);
    }
  }
  final cancelled = <String, Set<String>>{};
  for (final e in api.chartErrors()) {
    if (e.kind != ChartProblemDto.cancelled) continue;
    var at = normPath(e.path);
    while (!inside.containsKey(at) && at.lastIndexOf('/') > 0) {
      at = at.substring(0, at.lastIndexOf('/'));
    }
    (cancelled[at] ??= {}).add(cellName(e.path));
  }
  final hidden = withHidden ? hiddenPaths(api) : const <String>{};
  final byId = {for (final s in sources) s.id: s};

  ChartSet setOf(String path, LibrarySetDto? set, List<ChartInfoDto> held) {
    final record = set?.source;
    String? sourceId, packId;
    if (record != null && record.startsWith(downloadSourcePrefix)) {
      final id = record.substring(downloadSourcePrefix.length).split('/');
      sourceId = id.first;
      packId = id.skip(1).join('/');
    }
    final source = byId[sourceId];
    return ChartSet(
      path: path,
      name: api.chartFolderName(path),
      isLibrary: set != null,
      bytes: set?.bytes,
      library: set,
      sourceId: sourceId,
      packId: packId,
      from: sourceId == null
          ? 'Your files'
          : source == null
          ? 'Downloaded'
          : sourceLine(source),
      charts: held,
      hidden: held.where((c) => hidden.contains(normPath(c.path))).length,
      cancelled: [...?cancelled[path]]..sort(),
    );
  }

  return [
    for (final MapEntry(:key, :value) in folders.entries)
      setOf(key, value, inside[key]!),
    for (final MapEntry(:key, :value) in loose.entries) setOf(key, null, value),
  ];
}
