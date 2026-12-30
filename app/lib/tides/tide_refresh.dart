// SPDX-License-Identifier: GPL-3.0-or-later

/// Keeps the station markers current (ruling 9): fetch when the map stops
/// moving (300 ms), every 5 minutes and when the engine says the tide data
/// changed. The fetch is an async bridge call and never blocks the UI. A
/// reply for an older view is dropped, and only one fetch runs at a time.
///
/// The markers follow the time bar. A change of time fetches at once; a
/// reply for a slightly older chosen time is still shown (Play moves faster
/// than a slow device reads), and the newest is read after it.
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
    this.at,
  }) : _now = now ?? DateTime.now {
    prefs.addListener(_onPrefs);
    at?.addListener(_onTime);
    _wasOn = prefs.value.layerOn;
    if (_wasOn) _startTimer();
  }

  final EngineApi api;
  final ValueListenable<TidePrefs> prefs;
  final DateTime Function() _now;

  /// The time chosen on the time bar; null while the chart is on now.
  final ValueListenable<int?>? at;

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

  /// The chosen time the markers shown were read for.
  int? _shownFor;

  /// Bumped on every view change, on a refresh and when the layer goes off;
  /// a reply is used only if it still carries the current number. A change
  /// of time does not bump it.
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
  void refreshNow() {
    _generation++;
    _request();
  }

  bool get _canFetch {
    final v = _view;
    return !_disposed && v != null && enabled && v.zoom >= tideMinZoom;
  }

  void _onTime() {
    if (_canFetch) return _request();
    // Nothing can be read now: those of another time must not come back.
    if (_stations.isNotEmpty && _shownFor != at?.value) _clear();
  }

  void _clear() {
    _stations = const [];
    notifyListeners();
  }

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
      _clear();
    }
  }

  void _request() {
    if (!_canFetch) return;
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
    final asked = at?.value;
    try {
      final reply = await api.tideStationsIn(
        v.south,
        v.west,
        v.north,
        v.east,
        asked ?? _now().millisecondsSinceEpoch,
        tideMaxStations,
      );
      // A reply for a chosen time is not shown at now, nor the other way.
      if (!_disposed &&
          generation == _generation &&
          (asked == null) == (at?.value == null)) {
        _stations = reply;
        _shownFor = asked;
        _lastGood = _now();
        notifyListeners();
      }
    } catch (e) {
      // Markers of the time wanted are kept for one refresh period; the
      // next refresh tries again. Older ones go, and those of another time
      // go at once: no stale current arrow stays up.
      debugPrint('Tide stations not read: $e');
      final good = _lastGood;
      if (!_disposed &&
          _stations.isNotEmpty &&
          (_shownFor != at?.value ||
              generation == _generation &&
                  (good == null ||
                      _now().difference(good) > tideRefreshEvery))) {
        _clear();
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
    at?.removeListener(_onTime);
    super.dispose();
  }
}
