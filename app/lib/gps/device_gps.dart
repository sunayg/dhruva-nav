// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:geolocator/geolocator.dart';

import '../engine/engine_api.dart';

/// Streams the device's own GPS positions into the engine.
///
/// The feed never just stops: when the position stream fails or ends
/// (location turned off, the platform service restarted) it is dropped
/// and taken again after a back-off, and [off] says why there is no GPS
/// meanwhile. An engine error on one fix is logged and the feed goes on.
class DeviceGps {
  /// [positions] and [permission] replace geolocator in tests.
  DeviceGps(this.api, {this.positions, this.permission});

  final EngineApi api;

  /// A new position stream on each call, asked to deliver a fix about
  /// every `interval`.
  final Stream<Position> Function(Duration interval)? positions;

  /// Null when location may be used, else why not. Asked once, at
  /// [start]: never again from the retry loop.
  final Future<String?> Function()? permission;

  /// Why the device GPS is off (shown on the chart), or null while it is
  /// working or still starting.
  final off = ValueNotifier<String?>(null);

  StreamSubscription<Position>? _sub;
  Timer? _retry;
  bool _stopped = false;

  /// True from the moment [start] has permission until [stop].
  bool _active = false;

  /// The fix interval the engine asked for; 1 s until it says otherwise.
  Duration _interval = defaultInterval;
  static const defaultInterval = Duration(seconds: 1);

  /// The wait before the next subscription: doubles after each failure up
  /// to [maxBackOff], back to [minBackOff] after a fix. The cap is low so
  /// fixes come back within a few seconds once location is on again,
  /// however long it was off (#162): nothing tells this feed when that
  /// happens. A retry while location is off is cheap (the source fails at
  /// once).
  static const minBackOff = Duration(seconds: 1);
  static const maxBackOff = Duration(seconds: 4);
  Duration _backOff = minBackOff;

  static const _knotsPerMs = 3600 / 1852;

  /// Below this speed the GPS course is noise: COG is reported unknown.
  static const minCourseSpeedKn = 0.3;

  /// Ask for location permission and start pushing fixes. Never throws: a
  /// platform without location (or a refusal) just means no device fixes,
  /// told through [off].
  Future<void> start() async {
    _stopped = false;
    String? refused;
    try {
      refused = await (permission ?? _geolocatorPermission)();
    } catch (e) {
      refused = 'Device GPS unavailable: $e';
    }
    if (_stopped) return;
    if (refused != null) {
      debugPrint('Device GPS: $refused');
      off.value = refused;
      return;
    }
    _active = true;
    _subscribe();
  }

  /// Ask for a fix about every [interval] (the engine picks it). A new
  /// interval drops the current stream and takes a new one; a pending
  /// retry is replaced by that subscription, never added to it. Before
  /// [start] the interval is only remembered.
  void setInterval(Duration interval) {
    if (interval == _interval) return;
    _interval = interval;
    if (!_active || _stopped) return;
    final old = _sub;
    _sub = null;
    unawaited(old?.cancel());
    _retry?.cancel();
    _subscribe();
  }

  static Future<String?> _geolocatorPermission() async {
    var perm = await Geolocator.checkPermission();
    if (perm == LocationPermission.denied) {
      perm = await Geolocator.requestPermission();
    }
    return switch (perm) {
      LocationPermission.denied ||
      LocationPermission.deniedForever => 'Location permission refused',
      LocationPermission.unableToDetermine => 'Location permission unknown',
      _ => null,
    };
  }

  static const _channel = EventChannel('org.dhruvanav.dhruva/gps');

  /// Android's plain GPS provider, read by `GpsSource.kt` (geolocator
  /// would use the fused provider, which mixes in phone sensors). Errors
  /// are mapped to the exceptions [_offText] knows.
  static Stream<Position> _androidGpsPositions(Duration interval) => _channel
      .receiveBroadcastStream({'intervalMs': interval.inMilliseconds})
      .transform(
        StreamTransformer<dynamic, Position>.fromHandlers(
          handleData: (m, sink) =>
              sink.add(positionFromMap(Map<Object?, Object?>.from(m as Map))),
          handleError: (e, st, sink) {
            if (e is PlatformException) {
              if (e.code == 'disabled') {
                sink.addError(const LocationServiceDisabledException(), st);
                return;
              }
              if (e.code == 'permission') {
                sink.addError(const PermissionDeniedException('denied'), st);
                return;
              }
            }
            sink.addError(e, st);
          },
        ),
      );

  /// A map from `GpsSource.fixMap` as a position. -1.0 (unknown) stays
  /// -1.0: [toFix] turns it into null.
  @visibleForTesting
  static Position positionFromMap(Map<Object?, Object?> m) {
    double d(String k) => (m[k] as num).toDouble();
    return Position(
      latitude: d('lat'),
      longitude: d('lon'),
      timestamp: DateTime.fromMillisecondsSinceEpoch(
        (m['timeMs'] as num).toInt(),
        isUtc: true,
      ),
      accuracy: d('accuracyM'),
      altitude: 0,
      altitudeAccuracy: 0,
      heading: d('bearingDeg'),
      headingAccuracy: 0,
      speed: d('speedMs'),
      speedAccuracy: 0,
    );
  }

  static Stream<Position> _geolocatorPositions(Duration interval) =>
      Geolocator.getPositionStream(
        locationSettings: const LocationSettings(
          accuracy: LocationAccuracy.best,
          distanceFilter: 0,
        ),
      );

  void _subscribe() {
    _retry = null;
    if (_stopped) return;
    try {
      final source =
          positions ??
          (defaultTargetPlatform == TargetPlatform.android
              ? _androidGpsPositions
              : _geolocatorPositions);
      _sub = source(_interval).listen(
        _onPosition,
        onError: (Object e) => _lost(_offText(e)),
        onDone: () => _lost('The device GPS stopped sending positions'),
      );
    } catch (e) {
      _lost(_offText(e));
    }
  }

  void _onPosition(Position p) {
    _backOff = minBackOff;
    off.value = null;
    try {
      api.pushFix(toFix(p));
    } catch (e) {
      // The engine refused this one fix; the GPS itself is fine.
      debugPrint('Device GPS: fix not taken: $e');
    }
  }

  /// Drop the stream (an errored geolocator stream may stay open and would
  /// double every fix after a resubscribe) and take it again later.
  void _lost(String why) {
    if (_stopped) return;
    // Retries come every few seconds: log only a new reason.
    if (off.value != why) {
      debugPrint('Device GPS: $why; retrying every few seconds');
    }
    off.value = why;
    final old = _sub;
    _sub = null;
    unawaited(old?.cancel());
    _retry?.cancel();
    _retry = Timer(_backOff, _subscribe);
    _backOff = Duration(
      milliseconds: math.min(
        _backOff.inMilliseconds * 2,
        maxBackOff.inMilliseconds,
      ),
    );
  }

  static String _offText(Object e) => switch (e) {
    LocationServiceDisabledException() =>
      'Location is turned off on this device',
    PermissionDeniedException() => 'Location permission refused',
    PlatformException(code: 'precise') =>
      'Precise location is off: turn it on for Dhruva in Android settings',
    _ => 'Device GPS error: $e',
  };

  Future<void> stop() async {
    _stopped = true;
    _active = false;
    _retry?.cancel();
    _retry = null;
    await _sub?.cancel();
    _sub = null;
  }

  /// A geolocator position as an engine fix. Unknown speed, course or
  /// accuracy (negative or not finite) become null. COG counts only while
  /// the boat moves at least [minCourseSpeedKn]: at rest the GPS course is
  /// noise (Android reports heading 0 when it has no bearing). Heading
  /// accuracy is ignored, as many chipsets never report it.
  static PositionFixDto toFix(Position p) {
    double? known(double v) => v.isFinite && v >= 0 ? v : null;
    final speed = known(p.speed);
    final sogKn = speed == null ? null : speed * _knotsPerMs;
    final courseKnown = sogKn != null && sogKn >= minCourseSpeedKn;
    return PositionFixDto(
      pos: LatLonDto(lat: p.latitude, lon: p.longitude),
      sogKn: sogKn,
      cogDeg: courseKnown ? known(p.heading) : null,
      accuracyM: p.accuracy.isFinite && p.accuracy > 0 ? p.accuracy : null,
      timeMs: p.timestamp.millisecondsSinceEpoch,
      source: FixSourceDto.device,
    );
  }
}
