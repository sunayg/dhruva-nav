// SPDX-License-Identifier: GPL-3.0-or-later

/// What Get charts shows about downloads: the jobs the engine has (from
/// `downloads()` and `download` events), the regions made from the source
/// list, and a few helpers for drawing packs. The engine does the work;
/// this only asks and listens.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:latlong2/latlong.dart';

import '../engine/engine_api.dart';

/// Jobs the engine has, kept up to date from its events.
class DownloadsController extends ChangeNotifier {
  DownloadsController({required this.api});

  final EngineApi api;

  final _jobs = <DownloadJobDto>[];
  StreamSubscription<EngineEventDto>? _sub;
  bool _loaded = false;
  bool _loading = false;

  /// Jobs the person cancelled. The engine drops a cancelled job and says
  /// Failed("Cancelled"); that is not a failure to show, so later events
  /// for these ids are ignored.
  final _cancelled = <String>{};
  bool _disposed = false;

  /// Every job: queued, running, paused, failed and recently finished.
  List<DownloadJobDto> get jobs => List.unmodifiable(_jobs);

  /// Jobs that are not finished: the number in "Downloads (n)".
  int get activeCount => _jobs.where((j) => j.phase != JobPhaseDto.done).length;

  /// Read the jobs and listen for changes. Safe to call again: once the
  /// read worked it does nothing; after a failure or after the event
  /// stream ended it tries again. Local only: no network.
  Future<void> load() async {
    if (_loaded || _loading) return;
    _loading = true;
    try {
      await _sub?.cancel();
      _sub = api.events().listen(
        _onEvent,
        onError: (Object _) {},
        onDone: () {
          _sub = null;
          _loaded = false;
        },
      );
      final list = await api.downloads();
      if (_disposed) return;
      // Events that came while reading are newer than the list.
      for (final j in list) {
        if (!_cancelled.contains(j.id) && !_jobs.any((o) => o.id == j.id)) {
          _jobs.add(j);
        }
      }
      _loaded = true;
      notifyListeners();
    } on BridgeError {
      // Keep what events gave us; the next load() tries again.
    } finally {
      _loading = false;
    }
  }

  void _onEvent(EngineEventDto e) {
    final job = e.download;
    if (e.kind != EngineEventKind.download || job == null) return;
    if (_cancelled.contains(job.id)) return;
    final i = _jobs.indexWhere((j) => j.id == job.id);
    if (i < 0) {
      _jobs.add(job);
    } else {
      _jobs[i] = job;
    }
    if (!_disposed) notifyListeners();
  }

  /// Queue a pack's download; returns the job id. [metered]: the person
  /// agreed to use mobile data. Throws a [BridgeError].
  Future<String> start(
    String sourceId,
    String packId, {
    required bool metered,
  }) => api.downloadPack(sourceId, packId, metered: metered);

  Future<void> pause(String id) => api.pauseDownload(id);

  Future<void> resume(String id, {required bool metered}) =>
      api.resumeDownload(id, metered: metered);

  /// Cancel, discard or remove a job. Once the engine has done it the job
  /// is gone from [jobs] and its later events are ignored.
  Future<void> cancel(String id) async {
    await api.cancelDownload(id);
    _cancelled.add(id);
    _jobs.removeWhere((j) => j.id == id);
    if (!_disposed) notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    unawaited(_sub?.cancel());
    super.dispose();
  }
}

/// One way to get a region: a pack of a source.
@immutable
class ChartForm {
  const ChartForm(this.source, this.pack);

  final SourceDto source;
  final PackDto pack;

  String get key => '${source.id}/${pack.id}';

  /// "Smaller download · KAP", "Single file · MBTiles" or the plain
  /// format name.
  String get label => switch (source.format) {
    SourceFormatDto.kap => 'Smaller download · KAP',
    SourceFormatDto.mbtiles => 'Single file · MBTiles',
    SourceFormatDto.s57 => 'S-57',
    SourceFormatDto.shapefile => 'Shapefile',
    SourceFormatDto.pmtiles => 'PMTiles',
  };

  /// MBTiles is one file: nothing is unpacked.
  bool get unpacks => source.format != SourceFormatDto.mbtiles;
}

/// One row of the list: a region, with each form it comes in. The KAP and
/// MBTiles packs of one region share their `region` and publisher.
@immutable
class ChartRegion {
  const ChartRegion({
    required this.key,
    required this.title,
    required this.forms,
  });

  final String key;
  final String title;

  /// KAP first (preselected), then MBTiles, then the rest.
  final List<ChartForm> forms;

  SourceDto get source => forms.first.source;

  /// The smallest download of any form.
  BigInt get bytes =>
      forms.map((f) => f.pack.bytes).reduce((a, b) => a < b ? a : b);

  /// The edition of the first form.
  String? get edition => forms.first.pack.edition;

  PackBoxDto? get bbox {
    for (final f in forms) {
      if (f.pack.bbox != null) return f.pack.bbox;
    }
    return null;
  }

  bool get approx => forms.any((f) => f.pack.bboxApprox);
}

/// The source list as rows. A region with more than one form (KAP and
/// MBTiles) is one row, in the first source that has it. [unavailable]
/// are sources whose charts need a reader this Dhruva lacks.
({List<ChartRegion> regions, List<SourceDto> unavailable}) regionsOf(
  List<SourceDto> sources,
) {
  final order = <String>[];
  final byKey = <String, List<ChartForm>>{};
  final unavailable = <SourceDto>[];
  for (final s in sources) {
    if (s.needsReader) {
      unavailable.add(s);
      continue;
    }
    for (final p in s.packs) {
      final key = p.region != null
          ? '${s.publisher}|${p.region}'
          : '${s.id}|${p.id}';
      final forms = byKey[key];
      if (forms == null) {
        order.add(key);
        byKey[key] = [ChartForm(s, p)];
      } else {
        forms.add(ChartForm(s, p));
      }
    }
  }
  int rank(ChartForm f) => switch (f.source.format) {
    SourceFormatDto.kap => 0,
    SourceFormatDto.mbtiles => 1,
    _ => 2,
  };
  final regions = <ChartRegion>[];
  for (final key in order) {
    final forms = [...byKey[key]!]..sort((a, b) => rank(a).compareTo(rank(b)));
    regions.add(
      ChartRegion(key: key, title: forms.first.pack.name, forms: forms),
    );
  }
  return (regions: regions, unavailable: unavailable);
}

/// True when [p] is inside [box]. A box with west > east crosses 180°.
bool boxContains(PackBoxDto box, LatLng p) {
  if (p.latitude < box.southDeg || p.latitude > box.northDeg) return false;
  var lon = p.longitude % 360;
  if (lon > 180) lon -= 360;
  if (lon < -180) lon += 360;
  return box.westDeg <= box.eastDeg
      ? lon >= box.westDeg && lon <= box.eastDeg
      : lon >= box.westDeg || lon <= box.eastDeg;
}

/// The regions that cover [p], smallest download first.
List<ChartRegion> regionsAt(List<ChartRegion> all, LatLng p) {
  final here = [
    for (final r in all)
      if (r.bbox != null && boxContains(r.bbox!, p)) r,
  ]..sort((a, b) => a.bytes.compareTo(b.bytes));
  return here;
}

/// The corners of [box] as a closed ring (south-west first). For a box
/// across 180° use [crossingParts] instead.
List<LatLng> outlineOf(PackBoxDto box) => [
  LatLng(box.southDeg, box.westDeg),
  LatLng(box.southDeg, box.eastDeg),
  LatLng(box.northDeg, box.eastDeg),
  LatLng(box.northDeg, box.westDeg),
];

/// A box across 180° as two open paths, one each side of the date line,
/// that join there: drawn together they are one outline with no seam. A
/// map cannot hold a longitude past 180, so it is cut at 180.
List<List<LatLng>> crossingParts(PackBoxDto box) => [
  [
    LatLng(box.northDeg, 180),
    LatLng(box.northDeg, box.westDeg),
    LatLng(box.southDeg, box.westDeg),
    LatLng(box.southDeg, 180),
  ],
  [
    LatLng(box.northDeg, -180),
    LatLng(box.northDeg, box.eastDeg),
    LatLng(box.southDeg, box.eastDeg),
    LatLng(box.southDeg, -180),
  ],
];

const _months = [
  'Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', //
  'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec',
];

/// "2026-05-25" as "25 May 2026"; anything else as it is.
String formatEdition(String edition) {
  final m = RegExp(r'^(\d{4})-(\d{2})-(\d{2})$').firstMatch(edition);
  if (m == null) return edition;
  final month = int.parse(m[2]!);
  if (month < 1 || month > 12) return edition;
  return '${int.parse(m[3]!)} ${_months[month - 1]} ${m[1]}';
}
