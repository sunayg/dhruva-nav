// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:geolocator/geolocator.dart';

import '../engine/engine_api.dart';
import 'gps_access.dart';
import 'gps_off.dart';

export 'gps_access.dart';
export 'gps_off.dart';

/// Streams the device's own GPS positions into the engine.
///
/// Android is never asked for the location permission at [start], only by
/// [turnOn], which the person presses.
///
/// The feed never just stops: when the position stream fails or ends
/// (location turned off, the platform service restarted) it is dropped
/// and taken again after a back-off, and [off] says why there is no GPS
/// meanwhile. An engine error on one fix is logged and the feed goes on.
class DeviceGps {
  /// [positions] and [access] replace geolocator in tests.
  DeviceGps(this.api, {this.positions, GpsAccess? access})
    : access = access ?? DeviceGpsAccess();

  final EngineApi api;

  /// A new position stream on each call, asked to deliver a fix about
  /// every `interval`.
  final Stream<Position> Function(Duration interval)? positions;

  /// The permission, location being on, and the settings pages.
  final GpsAccess access;

  /// Why the device GPS is off (shown on the chart), or null while it is
  /// working or still starting.
  final off = ValueNotifier<GpsOff?>(null);

  StreamSubscription<Position>? _sub;
  Timer? _retry;
  bool _stopped = false;

  /// True from the moment there is permission until [stop].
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

  /// Start pushing fixes if location may be used already; else say why not
  /// through [off]. Never asks, never throws.
  Future<void> start() async {
    _stopped = false;
    await _startIfAllowed();
  }

  Future<void> _startIfAllowed() async {
    final GpsPermission permission;
    var locationOn = true;
    try {
      permission = await access.check();
      if (permission != GpsPermission.granted) {
        locationOn = await access.locationOn();
      }
    } catch (e) {
      debugPrint('Device GPS unavailable: $e');
      if (!_stopped && !_active) off.value = GpsOff.unavailable;
      return;
    }
    if (_stopped || _active) return;
    switch (permission) {
      case GpsPermission.granted:
        _begin();
      case GpsPermission.deniedForever:
        off.value = GpsOff.refused;
      case GpsPermission.denied:
        // Android's check never says "for good": keep what a request said.
        if (off.value != GpsOff.refused) {
          off.value = locationOn ? GpsOff.notAllowed : GpsOff.locationOff;
        }
    }
  }

  void _begin() {
    _active = true;
    off.value = null;
    _subscribe();
  }

  /// The person pressed "Turn on" or "Settings": ask for the permission, or
  /// open the settings page that can put it right. Never throws.
  Future<void> turnOn() async {
    _stopped = false;
    try {
      if (off.value == GpsOff.refused || off.value == GpsOff.imprecise) {
        await access.openAppSettings();
        return;
      }
      if (!await access.locationOn()) {
        await access.openLocationSettings();
        return;
      }
      var permission = await access.check();
      if (permission != GpsPermission.granted) {
        permission = await access.request();
      }
      if (_stopped) return;
      switch (permission) {
        case GpsPermission.deniedForever:
          if (!_active) off.value = GpsOff.refused;
        case GpsPermission.denied:
          if (!_active) off.value = GpsOff.notAllowed;
        case GpsPermission.granted:
          if (!_active) {
            _begin();
          } else if (off.value != null) {
            _restart();
          }
      }
    } catch (e) {
      debugPrint('Device GPS: turning on failed: $e');
    }
  }

  /// A man overboard needs a position at once: ask for the permission if
  /// Android still asks. Never leaves the app for a settings page. Never
  /// throws.
  Future<void> askForMob() async {
    if (off.value != GpsOff.notAllowed) return;
    try {
      if (!await access.locationOn()) {
        if (off.value == GpsOff.notAllowed) off.value = GpsOff.locationOff;
        return;
      }
    } catch (e) {
      debugPrint('Device GPS: check failed: $e');
      return;
    }
    await turnOn();
  }

  /// The app is in front again, perhaps from a settings page: start, or
  /// subscribe at once, if the GPS now can. Never asks.
  Future<void> recheck() async {
    if (_stopped) return;
    if (!_active) return _startIfAllowed();
    if (off.value == null || off.value == GpsOff.stopped) return;
    try {
      if (!await access.locationOn()) return;
      if (await access.check() != GpsPermission.granted) return;
    } catch (e) {
      debugPrint('Device GPS: check failed: $e');
      return;
    }
    if (!_stopped && off.value != null) _restart();
  }

  /// Drop the stream and any pending retry, and subscribe now.
  void _restart() {
    final old = _sub;
    _sub = null;
    unawaited(old?.cancel());
    _retry?.cancel();
    _backOff = minBackOff;
    off.value = null;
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

  static const _channel = EventChannel('org.dhruvanav.dhruva/gps');

  /// Android's plain GPS provider, read by `GpsSource.kt` (geolocator
  /// would use the fused provider, which mixes in phone sensors). Errors
  /// are mapped to the exceptions [_offKind] knows.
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
        onError: (Object e) => _lost(_offKind(e), e),
        onDone: () => _lost(GpsOff.stopped, 'the stream ended'),
      );
    } catch (e) {
      _lost(_offKind(e), e);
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
  void _lost(GpsOff why, Object detail) {
    if (_stopped) return;
    // Retries come every few seconds: log only a new reason.
    if (off.value != why) {
      debugPrint('Device GPS: $detail; retrying every few seconds');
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

  static GpsOff _offKind(Object e) => switch (e) {
    LocationServiceDisabledException() => GpsOff.locationOff,
    PermissionDeniedException() => GpsOff.notAllowed,
    PlatformException(code: 'precise') => GpsOff.imprecise,
    _ => GpsOff.stopped,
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
