// SPDX-License-Identifier: GPL-3.0-or-later

/// First start: which area of the chart list to offer for a place, and the
/// download of it from the card. The list comes with the app, so nothing
/// here uses the network before Download is pressed.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:latlong2/latlong.dart';

import '../engine/engine_api.dart';
import 'download_widgets.dart' show needsReplace;
import 'downloads_controller.dart';
import 'network_state.dart';

/// The area to offer at [p]; null when none. Of the areas whose box holds
/// [p] (not the world, not for planning only): official first, then the
/// smallest.
ChartRegion? areaFor(List<ChartRegion> all, LatLng p) {
  final here = [
    for (final r in regionsAt(all, p))
      if (!r.isWorld && !r.source.planningOnly) r,
  ];
  // Already smallest first.
  return here.where((r) => r.source.official).firstOrNull ?? here.firstOrNull;
}

/// The middle of a place's area (a town's is a point); a box with west >
/// east crosses 180°.
LatLng placeCentre(PackBoxDto area) {
  var width = area.eastDeg - area.westDeg;
  if (width < 0) width += 360;
  var lon = area.westDeg + width / 2;
  if (lon > 180) lon -= 360;
  return LatLng((area.southDeg + area.northDeg) / 2, lon);
}

/// What the card shows.
sealed class FirstCharts {
  const FirstCharts();
}

/// No place yet: "Where do you sail?".
class AskPlace extends FirstCharts {
  const AskPlace();
}

/// The area for the place, and its download if there is one.
class OfferArea extends FirstCharts {
  const OfferArea(
    this.region, {
    this.job,
    this.offline = false,
    this.busy = false,
  });

  final ChartRegion region;

  /// The area's job: waiting, running, paused, failed, or just finished.
  final DownloadJobDto? job;

  /// There is no internet.
  final bool offline;

  /// The engine was asked and has not answered: Download is off.
  final bool busy;
}

/// No area of the list holds the place.
class NoArea extends FirstCharts {
  const NoArea();
}

/// Loads the chart list, and starts, follows and cancels the download of
/// the area for the place. What needs words or a yes (mobile data, too
/// little space, charts to replace, a server's answer) is for the Download
/// page: [onDownloadPage] asks for it, and nothing is started here.
class AreaOfferController extends ChangeNotifier {
  AreaOfferController({
    required this.api,
    required this.downloads,
    required this.network,
    required this.onDownloadPage,
    this.onDone,
  }) {
    downloads.addListener(_jobsChanged);
  }

  final EngineApi api;
  final DownloadsController downloads;
  final NetworkState network;
  final void Function(ChartRegion region) onDownloadPage;

  /// A job followed here has finished: once for each.
  final void Function(DownloadJobDto job)? onDone;

  List<ChartRegion> _regions = const [];
  bool _read = false;
  bool _failed = false;
  LatLng? _place;
  ChartRegion? _region;

  /// Counts the areas offered: an answer for an older one is dropped.
  int _asked = 0;
  bool _busy = false;
  bool _offline = false;

  /// The job just started, until the engine reports it.
  String? _startedId;

  /// Jobs seen not finished, so their end is told.
  final _watched = <String>{};
  final _finished = <String>{};
  bool _disposed = false;

  /// The place the card is for; null before there is one.
  LatLng? get place => _place;

  /// Null while the list is being read.
  FirstCharts? get state {
    if (_place == null) return const AskPlace();
    if (!_read) return _failed ? const NoArea() : null;
    final region = _region;
    if (region == null) return const NoArea();
    final job = _jobOf(region);
    return OfferArea(
      region,
      job: job,
      offline: job == null
          ? _offline
          : job.phase == JobPhaseDto.paused &&
                job.pauseWhy == PauseWhyDto.noInternet,
      busy: _busy || (job == null && _startedId != null),
    );
  }

  /// Read the jobs and the chart list: the engine only, no network. Safe to
  /// call again.
  Future<void> load() async {
    if (_disposed) return;
    // The jobs first: a running one must not look like an offer.
    await downloads.load();
    try {
      final sources = await api.chartSources();
      if (_disposed) return;
      _regions = regionsOf(sources);
      _read = true;
      _failed = false;
    } on BridgeError catch (e) {
      debugPrint('Could not read the chart list: ${e.message}');
      if (_disposed) return;
      _failed = true;
    }
    _findArea();
    _jobsChanged();
  }

  void setPlace(LatLng? p) {
    if (_disposed || p == _place) return;
    _place = p;
    _findArea();
    notifyListeners();
  }

  void _findArea() {
    final p = _place;
    final found = p == null ? null : areaFor(_regions, p);
    if (found?.key != _region?.key) {
      _asked++;
      _busy = false;
      _offline = false;
      _startedId = null;
    }
    _region = found;
  }

  /// The area's job that still has something to do; else one that finished
  /// while it was followed here.
  DownloadJobDto? _jobOf(ChartRegion region) {
    final mine = downloads.jobs.where((j) => regionOfJob([region], j) != null);
    return mine.where((j) => j.phase != JobPhaseDto.done).lastOrNull ??
        mine.where((j) => _watched.contains(j.id)).lastOrNull;
  }

  void _jobsChanged() {
    if (_disposed) return;
    final done = <DownloadJobDto>[];
    final region = _region;
    for (final j in downloads.jobs) {
      final started = j.id == _startedId;
      if (started) _startedId = null;
      if (j.phase != JobPhaseDto.done) {
        if (started || (region != null && regionOfJob([region], j) != null)) {
          _watched.add(j.id);
          _offline = false;
        }
      } else {
        if (started) _watched.add(j.id);
        if (_watched.contains(j.id) && _finished.add(j.id)) done.add(j);
      }
    }
    notifyListeners();
    done.forEach(onDone ?? (_) {});
  }

  /// "Download", and "Try again". Checks what the Download page checks
  /// before it starts.
  Future<void> download() async {
    final region = _region;
    if (_disposed || region == null || _busy || _startedId != null) return;
    final job = _jobOf(region);
    if (job != null) return _again(region, job);
    final asked = _asked;
    bool stale() => _disposed || asked != _asked;
    final form = region.forms.first;
    _busy = true;
    _offline = false;
    notifyListeners();
    try {
      // Mobile data is for the page to ask about, before any call.
      var metered = await network.metered();
      if (stale()) return;
      if (metered) return onDownloadPage(region);
      final check = await api.checkPack(form.source.id, form.pack.id);
      if (stale()) return;
      // It may have come up meanwhile.
      metered = await network.metered();
      if (stale()) return;
      if (metered || !check.fits || check.replaces != null) {
        return onDownloadPage(region);
      }
      final id = await downloads.start(
        form.source.id,
        form.pack.id,
        metered: false,
      );
      if (stale()) return;
      if (downloads.jobs.any((j) => j.id == id)) {
        _watched.add(id);
      } else {
        _startedId = id;
      }
    } catch (e) {
      if (!stale()) _refused(region, e);
    } finally {
      if (!stale()) {
        _busy = false;
        notifyListeners();
      }
    }
  }

  /// Download with a job there: a lost connection is tried again; the rest
  /// (failed, no room, waiting for Wi-Fi) is for the page.
  Future<void> _again(ChartRegion region, DownloadJobDto job) async {
    if (job.phase == JobPhaseDto.done) return;
    if (job.phase != JobPhaseDto.paused && job.phase != JobPhaseDto.failed) {
      return;
    }
    if (job.phase == JobPhaseDto.failed ||
        job.pauseWhy != PauseWhyDto.noInternet) {
      return onDownloadPage(region);
    }
    final asked = _asked;
    bool stale() => _disposed || asked != _asked;
    _busy = true;
    notifyListeners();
    try {
      final metered = await network.metered();
      if (stale()) return;
      if (metered && !job.onlyUnpackLeft) return onDownloadPage(region);
      await downloads.resume(job.id, metered: false);
    } catch (e) {
      if (!stale()) _refused(region, e);
    } finally {
      if (!stale()) {
        _busy = false;
        notifyListeners();
      }
    }
  }

  void _refused(ChartRegion region, Object e) {
    if (e is BridgeError && e.kind == BridgeErrorKind.noInternet) {
      _offline = true;
      return;
    }
    // "Replace?" is a question, not a failure.
    if (!needsReplace(e)) debugPrint('Could not download from the card: $e');
    onDownloadPage(region);
  }

  /// "Cancel": the card has asked where there is something to lose.
  Future<void> cancel() async {
    final region = _region;
    if (_disposed || region == null) return;
    final job = _jobOf(region);
    if (job == null ||
        job.phase == JobPhaseDto.done ||
        job.phase == JobPhaseDto.committing) {
      return;
    }
    try {
      await downloads.cancel(job.id);
    } on BridgeError catch (e) {
      debugPrint('Could not cancel: ${e.message}');
      if (!_disposed) onDownloadPage(region);
    }
  }

  @override
  void dispose() {
    _disposed = true;
    downloads.removeListener(_jobsChanged);
    super.dispose();
  }
}
