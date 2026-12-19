// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:geolocator/geolocator.dart';

import '../engine/engine_api.dart';

/// Streams the device's own GPS positions into the engine.
class DeviceGps {
  DeviceGps(this.api);

  final EngineApi api;
  StreamSubscription<Position>? _sub;

  static const _knotsPerMs = 3600 / 1852;

  /// Below this speed the GPS course is noise: COG is reported unknown.
  static const minCourseSpeedKn = 0.3;

  /// Ask for location permission and start pushing fixes. Never throws: a
  /// platform without location (or a refusal) just means no device fixes.
  Future<void> start() async {
    try {
      var perm = await Geolocator.checkPermission();
      if (perm == LocationPermission.denied) {
        perm = await Geolocator.requestPermission();
      }
      if (perm == LocationPermission.denied ||
          perm == LocationPermission.deniedForever ||
          perm == LocationPermission.unableToDetermine) {
        debugPrint('Device GPS: permission $perm');
        return;
      }
      _sub =
          Geolocator.getPositionStream(
            locationSettings: const LocationSettings(
              accuracy: LocationAccuracy.best,
              distanceFilter: 0,
            ),
          ).listen(
            (p) => api.pushFix(toFix(p)),
            onError: (Object e) => debugPrint('Device GPS: $e'),
          );
    } catch (e) {
      debugPrint('Device GPS unavailable: $e');
    }
  }

  Future<void> stop() async {
    await _sub?.cancel();
    _sub = null;
  }

  /// A geolocator position as an engine fix. Unknown speed, course or
  /// accuracy (negative or not finite) become null. Android reports a
  /// heading of 0 when it has no bearing, so COG is also null unless the
  /// heading has a known accuracy (> 0) and the boat moves at least
  /// [minCourseSpeedKn].
  static PositionFixDto toFix(Position p) {
    double? known(double v) => v.isFinite && v >= 0 ? v : null;
    final speed = known(p.speed);
    final sogKn = speed == null ? null : speed * _knotsPerMs;
    final courseKnown =
        sogKn != null &&
        sogKn >= minCourseSpeedKn &&
        p.headingAccuracy.isFinite &&
        p.headingAccuracy > 0;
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
