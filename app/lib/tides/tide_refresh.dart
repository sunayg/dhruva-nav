// SPDX-License-Identifier: GPL-3.0-or-later

/// Keeps the station markers current (ruling 9): fetch when the map stops
/// moving (300 ms), every 5 minutes and when the engine says the tide data
/// changed. The fetch is an async bridge call and never blocks the UI. A
/// reply for an older view is dropped, and only one fetch runs at a time.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';

import '../engine/engine_api.dart';
import 'tide_prefs.dart';

/// Markers are hidden, and not fetched, below this map zoom.
const tideMinZoom = 7.0;

/// The most stations asked of the engine for one view.
const tideMaxStations = 300;

const tideDebounce = Duration(milliseconds: 300);
const tideRefreshEvery = Duration(minutes: 5);

/// The part of the map the markers depend on. `west > east` means the view
/// crosses 180 degrees.
@immutable
class TideView {
  const TideView({
    required this.south,
    required this.west,
    required this.north,
    required this.east,
    required this.zoom,
  });

  factory TideView.fromCamera(MapCamera camera) {
    final b = camera.visibleBounds;
    var west = b.west;
    var east = b.east;
    if (east - west >= 360) {
      west = -180;
      east = 180;
    } else {
      west = _wrap(west);
      east = _wrap(east);
    }
    return TideView(
      south: b.south.clamp(-90.0, 90.0),
      west: west,
      north: b.north.clamp(-90.0, 90.0),
      east: east,
      zoom: camera.zoom,
    );
  }

  static double _wrap(double lon) => ((lon + 180) % 360 + 360) % 360 - 180;

  final double south;
  final double west;
  final double north;
  final double east;
  final double zoom;
}

class TideStationsController extends ChangeNotifier {
  TideStationsController({
    required this.api,
    required this.prefs,
    DateTime Function()? now,
  }) : _now = now ?? DateTime.now {
    prefs.addListener(_onPrefs);
    _wasOn = prefs.value.layerOn;
    if (_wasOn) _startTimer();
  }

  final EngineApi api;
  final ValueListenable<TidePrefs> prefs;
  final DateTime Function() _now;

  List<TideStationStateDto> _stations = const [];
  TideView? _view;
  Timer? _debounce;
  Timer? _periodic;
  bool _wasOn = true;
  bool _running = false;
  bool _dirty = false;
  bool _disposed = false;

  /// When the markers were last read well.
  DateTime? _lastGood;

  /// Bumped on every view change and refresh request; a reply is used only
  /// if it still carries the current number.
  int _generation = 0;

  /// The stations of the latest view that finished loading.
  List<TideStationStateDto> get stations => _stations;

  /// Whether the layer is on (the only preference the layer reads).
  bool get enabled => prefs.value.layerOn;

  TideView? get view => _view;

  /// The map moved: the new view counts at once (an older reply is dropped)
  /// and the fetch follows when the map has been still for 300 ms.
  void _startTimer() {
    _periodic ??= Timer.periodic(tideRefreshEvery, (_) => refreshNow());
  }

  void _stopTimer() {
    _periodic?.cancel();
    _periodic = null;
  }

  void viewChanged(TideView view) {
    if (_disposed) return;
    _view = view;
    _generation++;
    _debounce?.cancel();
    _debounce = Timer(tideDebounce, _request);
  }

  /// Fetch again for the current view (new tide data, or the 5 minutes).
  void refreshNow() => _request();

  void _onPrefs() {
    final on = prefs.value.layerOn;
    if (on == _wasOn) return;
    _wasOn = on;
    if (on) {
      _startTimer();
      _request();
    } else {
      _stopTimer();
      _generation++;
      _stations = const [];
      notifyListeners();
    }
  }

  void _request() {
    final v = _view;
    if (_disposed || v == null || !enabled || v.zoom < tideMinZoom) return;
    _generation++;
    if (_running) {
      _dirty = true;
      return;
    }
    unawaited(_fetch());
  }

  Future<void> _fetch() async {
    final v = _view;
    if (v == null) return;
    _running = true;
    final generation = _generation;
    try {
      final reply = await api.tideStationsIn(
        v.south,
        v.west,
        v.north,
        v.east,
        _now().millisecondsSinceEpoch,
        tideMaxStations,
      );
      if (!_disposed && generation == _generation) {
        _stations = reply;
        _lastGood = _now();
        notifyListeners();
      }
    } catch (e) {
      // Keep the markers shown for one refresh period; the next refresh
      // tries again. Older markers go, so no stale current arrow stays up.
      debugPrint('Tide stations not read: $e');
      final good = _lastGood;
      if (!_disposed &&
          generation == _generation &&
          _stations.isNotEmpty &&
          (good == null || _now().difference(good) > tideRefreshEvery)) {
        _stations = const [];
        notifyListeners();
      }
    } finally {
      _running = false;
    }
    if (_dirty && !_disposed) {
      _dirty = false;
      _request();
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _debounce?.cancel();
    _periodic?.cancel();
    prefs.removeListener(_onPrefs);
    super.dispose();
  }
}
