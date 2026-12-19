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

  test('device_fix_course_known_only_when_moving', () {
    // Moving at 5 kn due north, no bearing accuracy reported: COG 000°.
    final north = DeviceGps.toFix(
      pos(speed: 5 * 1852 / 3600, heading: 0, headingAccuracy: 0),
    );
    expect(north.cogDeg, 0);
    // About 0.1 kn: stationary, the course is noise.
    expect(DeviceGps.toFix(pos(speed: 0.05, heading: 0)).cogDeg, isNull);
    expect(DeviceGps.toFix(pos(speed: -1)).cogDeg, isNull);
  });
}
