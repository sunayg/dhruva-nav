// SPDX-License-Identifier: GPL-3.0-or-later

/// What Get charts shows about downloads: the jobs the engine has (from
/// `downloads()` and `download` events), the regions made from the source
/// list, and a few helpers for drawing packs. The engine does the work;
/// this only asks and listens.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart' show LatLngBounds;
import 'package:latlong2/latlong.dart';

import '../engine/engine_api.dart';
import '../settings/chart_import_controller.dart' show formatBytes;

/// Jobs the engine has, kept up to date from its events.
class DownloadsController extends ChangeNotifier {
  DownloadsController({required this.api, DateTime Function()? now})
    : _now = now ?? DateTime.now;

  final EngineApi api;
  final DateTime Function() _now;

  /// Told at once when a person starts or resumes a job, with the call's
  /// answer (the job id). The Android service starts from this, once the
  /// answer is a job, and from nothing else.
  void Function(Future<String> id)? onUserStart;

  /// Set while the Android service runs: Back then moves the app to the
  /// background instead of leaving it, which would end the downloads.
  Future<void> Function()? moveToBack;

  /// Per downloading job: the last progress seen and the speed so far.
  final _rates = <String, _Rate>{};

  final _jobs = <DownloadJobDto>[];
  StreamSubscription<EngineEventDto>? _sub;
  bool _loaded = false;
  bool _loading = false;

  /// Jobs the person cancelled. The engine drops a cancelled job and ends
  /// it failed; that is not a failure to show, so later events for these
  /// ids are ignored. A job the engine had to keep (e.g. its old charts
  /// could not be put back) is shown again: see [_keptAfterCancel].
  final _cancelled = <String>{};

  /// A cancelled job that the engine kept, failed, which the person must
  /// see. The engine sets the flag; its failure text is only shown.
  static bool _keptAfterCancel(DownloadJobDto j) =>
      j.phase == JobPhaseDto.failed && j.keptAfterCancel;
  bool _disposed = false;

  /// Every job: queued, running, paused, failed and recently finished.
  List<DownloadJobDto> get jobs => List.unmodifiable(_jobs);

  final _newer = <String>{};

  /// Packs ("source/pack") the last "Check for updates" found newer on
  /// the server.
  Set<String> get newerOnServer => Set.unmodifiable(_newer);

  /// Keep what a "Check for updates" found, for the list's rows.
  void noteUpdates(List<PackUpdateDto> found) {
    _newer
      ..clear()
      ..addAll([
        for (final u in found)
          if (u.newer && u.error == null) '${u.pack.sourceId}/${u.pack.packId}',
      ]);
    if (!_disposed) notifyListeners();
  }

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
        if (_cancelled.contains(j.id) && _keptAfterCancel(j)) {
          _cancelled.remove(j.id);
        }
        if (!_cancelled.contains(j.id) && !_jobs.any((o) => o.id == j.id)) {
          _jobs.add(j);
          _measure(j);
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
    if (_cancelled.contains(job.id)) {
      if (!_keptAfterCancel(job)) return;
      _cancelled.remove(job.id);
    }
    _measure(job);
    final i = _jobs.indexWhere((j) => j.id == job.id);
    if (i < 0) {
      _jobs.add(job);
    } else {
      _jobs[i] = job;
    }
    if (!_disposed) notifyListeners();
  }

  /// How fast job [id] downloads, in bytes a second; null until two
  /// progress reports came.
  double? speedOf(String id) => _rates[id]?.bytesPerSecond;

  /// About how long job [id] needs to finish downloading at [speedOf].
  Duration? timeLeftOf(String id) {
    final speed = speedOf(id);
    final job = _jobs.where((j) => j.id == id).firstOrNull;
    if (speed == null || speed <= 0 || job == null) return null;
    final left = (job.totalBytes - job.doneBytes).toDouble();
    if (left <= 0) return Duration.zero;
    return Duration(milliseconds: (left / speed * 1000).round());
  }

  /// Note a job's progress. Only a downloading job has a speed; it starts
  /// again after a pause.
  void _measure(DownloadJobDto job) {
    if (job.phase != JobPhaseDto.downloading) {
      _rates.remove(job.id);
      return;
    }
    final now = _now();
    final done = job.doneBytes.toDouble();
    final r = _rates[job.id];
    if (r == null || done < r.bytes) {
      _rates[job.id] = _Rate(now, done, null);
      return;
    }
    final seconds = now.difference(r.at).inMilliseconds / 1000;
    if (seconds <= 0) return;
    final speed = (done - r.bytes) / seconds;
    // Smoothed, so one slow second does not swing the time left.
    final smooth = r.bytesPerSecond == null
        ? speed
        : r.bytesPerSecond! * 0.7 + speed * 0.3;
    _rates[job.id] = _Rate(now, done, smooth);
  }

  /// Queue a pack's download; returns the job id. [metered]: the person
  /// agreed to use mobile data. Throws a [BridgeError].
  Future<String> start(
    String sourceId,
    String packId, {
    required bool metered,
    bool replace = false,
    bool waitForWifi = false,
  }) {
    final f = api.downloadPack(
      sourceId,
      packId,
      metered: metered,
      replace: replace,
      waitForWifi: waitForWifi,
    );
    // Held for Wi-Fi: nothing runs yet, so no service.
    if (!waitForWifi) onUserStart?.call(f);
    return f;
  }

  Future<void> pause(String id) => api.pauseDownload(id);

  Future<void> resume(
    String id, {
    required bool metered,
    bool replace = false,
  }) {
    final f = api.resumeDownload(id, metered: metered, replace: replace);
    onUserStart?.call(f.then((_) => id));
    return f;
  }

  /// Cancel, discard or remove a job. Once the engine has done it the job
  /// is gone from [jobs] and its later events are ignored.
  Future<void> cancel(String id) async {
    final wasFailed = _jobs.any(
      (j) => j.id == id && j.phase == JobPhaseDto.failed,
    );
    await api.cancelDownload(id);
    // The engine's answer to a running job may already have come: kept.
    final now = _jobs.where((j) => j.id == id).firstOrNull;
    if (!wasFailed && now != null && _keptAfterCancel(now)) return;
    _cancelled.add(id);
    _rates.remove(id);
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

/// The last progress of a downloading job and its speed (bytes/s).
class _Rate {
  const _Rate(this.at, this.bytes, this.bytesPerSecond);

  final DateTime at;
  final double bytes;
  final double? bytesPerSecond;
}

/// One way to get a region: a pack of a source.
@immutable
class ChartForm {
  const ChartForm(this.source, this.pack);

  final SourceDto source;
  final PackDto pack;

  String get key => '${source.id}/${pack.id}';

  /// The format's name.
  String get label => switch (source.format) {
    SourceFormatDto.kap => 'KAP',
    SourceFormatDto.mbtiles => 'MBTiles',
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

  PackBoxDto? get bbox {
    for (final f in forms) {
      if (f.pack.bbox != null) return f.pack.bbox;
    }
    return null;
  }

  bool get approx => forms.any((f) => f.pack.bboxApprox);

  /// The box spans the world: listed apart, and never drawn or fitted.
  bool get isWorld {
    final b = bbox;
    return b != null && b.eastDeg - b.westDeg >= 359;
  }

  /// The box in square degrees, so lists can put the closest fit first; a
  /// region with no box counts as endless.
  double get areaSqDeg {
    final b = bbox;
    if (b == null) return double.infinity;
    var width = b.eastDeg - b.westDeg;
    if (width < 0) width += 360;
    return width * (b.northDeg - b.southDeg);
  }
}

/// Regions this large or larger are listed apart from the local ones.
const biggerAreaSqDeg = 100.0;

int _byArea(ChartRegion a, ChartRegion b) {
  final area = a.areaSqDeg.compareTo(b.areaSqDeg);
  return area != 0 ? area : a.bytes.compareTo(b.bytes);
}

/// The regions whose name holds [query], case ignored: the earlier in the
/// name the better, then the smaller area.
List<ChartRegion> searchRegions(List<ChartRegion> all, String query) {
  final q = query.trim().toLowerCase();
  int at(ChartRegion r) => r.title.toLowerCase().indexOf(q);
  return [
    for (final r in all)
      if (at(r) >= 0) r,
  ]..sort((a, b) {
    final first = at(a).compareTo(at(b));
    return first != 0 ? first : _byArea(a, b);
  });
}

/// The region that has job [j]'s pack; null when the list no longer does.
ChartRegion? regionOfJob(List<ChartRegion> all, DownloadJobDto j) => all
    .where(
      (r) => r.forms.any(
        (f) => f.source.id == j.sourceId && f.pack.id == j.packId,
      ),
    )
    .firstOrNull;

/// A publisher's short name, as the engine cuts it too: "NOAA Office of
/// Coast Survey" is "NOAA".
String shortPublisher(String publisher) {
  final first = publisher.split(' ').first;
  return first == first.toUpperCase() ? first : publisher;
}

/// Who a source's charts are from, as the lists say it: "Official, NOAA"
/// or "OpenSeaMap". Charts not to sail by say so.
String sourceLine(SourceDto s) {
  if (s.planningOnly) return '${s.publisher} · for planning only';
  if (!s.official) return s.publisher;
  return 'Official, ${shortPublisher(s.publisher)}';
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

/// Whether [box] and the [view] share any ground. A box across 180° is two
/// boxes. The view's middle and width are used, not its edges (a map cuts
/// those at ±180°), so it is tried one turn each way too.
bool boxIntersects(PackBoxDto box, LatLngBounds view) {
  if (box.northDeg < view.south || box.southDeg > view.north) return false;
  if (view.longitudeWidth >= 360) return true;
  final west = view.longitudeCenter - view.longitudeWidth / 2;
  final east = view.longitudeCenter + view.longitudeWidth / 2;
  final parts = box.westDeg <= box.eastDeg
      ? [(box.westDeg, box.eastDeg)]
      : [(box.westDeg, 180.0), (-180.0, box.eastDeg)];
  for (final (w, e) in parts) {
    for (final turn in const [-360.0, 0.0, 360.0]) {
      if (west + turn <= e && east + turn >= w) return true;
    }
  }
  return false;
}

/// Whether [a] and [b] share ground: an edge in common is not enough. A box
/// with west > east crosses 180°; a box without size is a point.
bool boxesOverlap(PackBoxDto a, PackBoxDto b) {
  if (a.southDeg >= b.northDeg || b.southDeg >= a.northDeg) return false;
  double east(PackBoxDto x) =>
      x.eastDeg < x.westDeg ? x.eastDeg + 360 : x.eastDeg;
  // One turn each way, so longitudes across 180° meet.
  return const [
    -360.0,
    0.0,
    360.0,
  ].any((turn) => a.westDeg < east(b) + turn && b.westDeg + turn < east(a));
}

/// The regions for a place's area [at], smallest first. A pack of the whole
/// world is for no place in particular.
List<ChartRegion> regionsFor(List<ChartRegion> all, PackBoxDto at) => [
  for (final r in all)
    if (r.bbox != null && !r.isWorld && boxesOverlap(r.bbox!, at)) r,
]..sort(_byArea);

/// The regions that cover [p], smallest area first.
List<ChartRegion> regionsAt(List<ChartRegion> all, LatLng p) {
  final here = [
    for (final r in all)
      if (r.bbox != null && boxContains(r.bbox!, p)) r,
  ]..sort(_byArea);
  return here;
}

/// The regions whose box shares ground with [view], smallest area first.
List<ChartRegion> regionsIn(List<ChartRegion> all, LatLngBounds view) => [
  for (final r in all)
    if (r.bbox != null && boxIntersects(r.bbox!, view)) r,
]..sort(_byArea);

/// [list] (all with a box) by how far the middle of its box is from the
/// middle of [view], nearest first. For ordering only: flat, not geodesy.
List<ChartRegion> nearestFirst(List<ChartRegion> list, LatLngBounds view) {
  final lat = (view.north + view.south) / 2;
  final squash = math.cos(lat * math.pi / 180);
  double away(ChartRegion r) {
    final b = r.bbox!;
    var width = b.eastDeg - b.westDeg;
    if (width < 0) width += 360;
    final turned = (b.westDeg + width / 2 - view.longitudeCenter + 180) % 360;
    final dx = (turned - 180) * squash;
    final dy = (b.southDeg + b.northDeg) / 2 - lat;
    return dx * dx + dy * dy;
  }

  return [...list]..sort((a, b) {
    final byDistance = away(a).compareTo(away(b));
    return byDistance != 0 ? byDistance : _byArea(a, b);
  });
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

/// "342 of 815 MB": the unit once when both sizes share it.
String bytesOf(num done, num total) {
  final d = formatBytes(done);
  final t = formatBytes(total);
  final unit = t.split(' ').last;
  if (d.endsWith(' $unit') && !d.startsWith('<')) {
    return '${d.substring(0, d.length - unit.length - 1)} of $t';
  }
  return '$d of $t';
}

/// A speed in bytes a second as "4.1 MB/s".
String formatSpeed(double bytesPerSecond) {
  final mbs = bytesPerSecond / 1e6;
  return mbs >= 10 ? '${mbs.round()} MB/s' : '${mbs.toStringAsFixed(1)} MB/s';
}

/// Find a pack of the list by its source and pack ids.
({SourceDto source, PackDto pack})? findPack(
  List<SourceDto> sources,
  String sourceId,
  String packId,
) {
  for (final s in sources) {
    if (s.id != sourceId) continue;
    for (final p in s.packs) {
      if (p.id == packId) return (source: s, pack: p);
    }
  }
  return null;
}

/// The box round the charts below [folder]; null when it holds none.
PackBoxDto? chartsBox(List<ChartInfoDto> charts, String folder) {
  final dir = folder.endsWith('/') ? folder : '$folder/';
  PackBoxDto? box;
  for (final c in charts) {
    if (!c.path.startsWith(dir)) continue;
    box = box == null
        ? PackBoxDto(
            westDeg: c.west,
            southDeg: c.south,
            eastDeg: c.east,
            northDeg: c.north,
          )
        : PackBoxDto(
            westDeg: c.west < box.westDeg ? c.west : box.westDeg,
            southDeg: c.south < box.southDeg ? c.south : box.southDeg,
            eastDeg: c.east > box.eastDeg ? c.east : box.eastDeg,
            northDeg: c.north > box.northDeg ? c.north : box.northDeg,
          );
  }
  return box;
}
