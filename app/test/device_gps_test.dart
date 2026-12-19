// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/device_gps.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:geolocator/geolocator.dart';

Position pos({
  double speed = 3.0,
  double heading = 90,
  double headingAccuracy = 5,
  double accuracy = 4,
}) => Position(
  latitude: 18.92,
  longitude: 72.83,
  timestamp: DateTime.fromMillisecondsSinceEpoch(1766000000000),
  accuracy: accuracy,
  altitude: 0,
  altitudeAccuracy: 0,
  heading: heading,
  headingAccuracy: headingAccuracy,
  speed: speed,
  speedAccuracy: 0,
);

void main() {
  test('device_fix_converts_speed_to_knots', () {
    final f = DeviceGps.toFix(pos(speed: 3.0864, heading: 45));
    expect(f.sogKn, closeTo(6.0, 0.001));
    expect(f.cogDeg, 45);
    expect(f.accuracyM, 4);
    expect(f.timeMs, 1766000000000);
    expect(f.source, FixSourceDto.device);
  });

  test('device_fix_unknown_values_are_null', () {
    final f = DeviceGps.toFix(pos(speed: -1, heading: -1, accuracy: 0));
    expect(f.sogKn, isNull);
    expect(f.cogDeg, isNull);
    expect(f.accuracyM, isNull);
  });

  test('device_fix_course_unknown_when_slow_or_no_bearing', () {
    // Android: heading 0 and no bearing accuracy means "no bearing".
    expect(DeviceGps.toFix(pos(heading: 0, headingAccuracy: 0)).cogDeg, isNull);
    // 0.1 m/s is about 0.19 kn: too slow for a course.
    expect(DeviceGps.toFix(pos(speed: 0.1)).cogDeg, isNull);
    expect(DeviceGps.toFix(pos(speed: -1)).cogDeg, isNull);
    // Moving with a real bearing: kept.
    expect(DeviceGps.toFix(pos(speed: 0.2, heading: 10)).cogDeg, 10);
  });
}
