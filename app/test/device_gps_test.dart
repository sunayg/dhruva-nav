// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/device_gps.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:geolocator/geolocator.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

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

  test('position_from_map_keeps_minus_one_as_unknown', () {
    // Shaped like GpsSource.fixMap: int time, -1.0 for unknown values.
    final p = DeviceGps.positionFromMap({
      'timeMs': 1766000000000,
      'lat': 18.92,
      'lon': 72.83,
      'speedMs': -1.0,
      'bearingDeg': 123.0,
      'accuracyM': -1.0,
    });
    expect(p.heading, 123.0);
    expect(p.timestamp.millisecondsSinceEpoch, 1766000000000);
    final f = DeviceGps.toFix(p);
    expect(f.sogKn, isNull);
    expect(f.cogDeg, isNull, reason: 'no speed: course unknown');
    expect(f.accuracyM, isNull);
    final moving = DeviceGps.toFix(
      DeviceGps.positionFromMap({
        'timeMs': 1766000000000,
        'lat': 18.92,
        'lon': 72.83,
        'speedMs': 3.0,
        'bearingDeg': 123.0,
        'accuracyM': 4.0,
      }),
    );
    expect(moving.cogDeg, 123.0);
    expect(moving.accuracyM, 4.0);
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

  // Final review: the feed never just stops.
  group('feed', () {
    late FakeEngineApi api;
    late List<StreamController<Position>> feeds;
    late List<Duration> intervals;
    late DeviceGps gps;

    setUp(() {
      api = FakeEngineApi();
      feeds = [];
      intervals = [];
      gps = DeviceGps(
        api,
        permission: () async => null,
        positions: (interval) {
          intervals.add(interval);
          final c = StreamController<Position>();
          feeds.add(c);
          return c.stream;
        },
      );
    });
    tearDown(() async {
      await gps.stop();
      await api.close();
    });

    testWidgets('engine_error_on_a_fix_does_not_end_the_feed', (tester) async {
      await gps.start();
      api.failPushFix = const BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'bad fix',
      );
      feeds.last.add(pos());
      await tester.pump();
      feeds.last.add(pos());
      await tester.pump();
      expect(api.pushed, hasLength(1));
      expect(feeds, hasLength(1), reason: 'still on the first subscription');
      expect(gps.off.value, isNull, reason: 'the GPS itself is fine');
    });

    testWidgets('error_says_gps_off_and_resubscribes_with_back_off', (
      tester,
    ) async {
      await gps.start();
      var cancelled = false;
      feeds.last.onCancel = () => cancelled = true;
      feeds.last.addError(const LocationServiceDisabledException());
      await tester.pump();
      expect(gps.off.value, contains('Location is turned off'));
      expect(cancelled, isTrue, reason: 'the old stream is let go');

      await tester.pump(const Duration(seconds: 1));
      expect(feeds, hasLength(2));
      feeds.last.addError(const LocationServiceDisabledException());
      await tester.pump(const Duration(seconds: 1));
      expect(feeds, hasLength(2), reason: 'waits longer each time');
      await tester.pump(const Duration(seconds: 1));
      expect(feeds, hasLength(3));

      feeds.last.add(pos());
      await tester.pump();
      expect(gps.off.value, isNull);
      expect(api.pushed, hasLength(1));
    });

    // #162: a source that fails at once while location is off, as
    // `GpsSource.kt` does.
    DeviceGps offGps(bool Function() locationOff) => DeviceGps(
      api,
      permission: () async => null,
      positions: (interval) {
        final c = StreamController<Position>();
        if (locationOff()) c.addError(const LocationServiceDisabledException());
        feeds.add(c);
        return c.stream;
      },
    );

    testWidgets('location_back_after_a_long_off_resumes_in_seconds', (
      tester,
    ) async {
      // #162: on a trip, location was off for 33 s and the next fix came
      // 34 s after it was turned on again. However long it was off, fixes
      // must come back within a few seconds (above all during a MOB).
      var locationOff = true;
      await gps.stop();
      gps = offGps(() => locationOff);
      await gps.start();
      await tester.pump(const Duration(seconds: 90));
      expect(gps.off.value, contains('Location is turned off'));

      locationOff = false;
      await tester.pump(DeviceGps.maxBackOff);
      final live = feeds.where((c) => c.hasListener).toList();
      expect(live, hasLength(1), reason: 'subscribed again within the wait');
      live.single.add(pos());
      await tester.pump();
      expect(api.pushed, hasLength(1));
      expect(gps.off.value, isNull);
      expect(
        DeviceGps.maxBackOff,
        lessThanOrEqualTo(const Duration(seconds: 5)),
        reason: 'a few seconds at most',
      );
    });

    testWidgets('location_still_off_keeps_gps_off_and_keeps_trying', (
      tester,
    ) async {
      // Failure path: while location stays off no fix is pushed, so the
      // engine's GPS lost alarm keeps sounding (it goes by fix age), and
      // the reason stays on the chart: never silence, never a give-up.
      await gps.stop();
      gps = offGps(() => true);
      final offValues = <String?>[];
      gps.off.addListener(() => offValues.add(gps.off.value));
      await gps.start();
      await tester.pump(const Duration(minutes: 4));
      final before = feeds.length;
      await tester.pump(const Duration(minutes: 1));
      expect(api.pushed, isEmpty);
      expect(gps.off.value, contains('Location is turned off'));
      expect(offValues, isNot(contains(null)), reason: 'never shown as on');
      expect(
        feeds.length - before,
        greaterThanOrEqualTo(10),
        reason: 'still retrying every few seconds after 4 minutes',
      );
      await gps.stop(); // drops the pending retry before the timer check
    });

    testWidgets('stream_that_ends_resubscribes', (tester) async {
      await gps.start();
      await feeds.last.close();
      await tester.pump();
      expect(gps.off.value, isNotNull);
      await tester.pump(const Duration(seconds: 1));
      expect(feeds, hasLength(2));
    });

    testWidgets('set_interval_resubscribes_with_new_interval', (tester) async {
      await gps.start();
      var cancelled = false;
      feeds.last.onCancel = () => cancelled = true;
      gps.setInterval(const Duration(seconds: 5));
      await tester.pump();
      expect(intervals, [
        const Duration(seconds: 1),
        const Duration(seconds: 5),
      ]);
      expect(cancelled, isTrue, reason: 'the first stream is let go');
      feeds.last.add(pos());
      await tester.pump();
      expect(api.pushed, hasLength(1));
    });

    testWidgets('same_interval_does_nothing', (tester) async {
      await gps.start();
      gps.setInterval(const Duration(seconds: 1));
      await tester.pump();
      expect(intervals, [const Duration(seconds: 1)]);
      expect(feeds, hasLength(1));
    });

    testWidgets('interval_change_during_retry_gives_one_stream', (
      tester,
    ) async {
      await gps.start();
      feeds.last.addError(const LocationServiceDisabledException());
      await tester.pump();
      expect(feeds, hasLength(1), reason: 'waiting to retry');
      gps.setInterval(const Duration(seconds: 5));
      await tester.pump();
      await tester.pump(const Duration(seconds: 70));
      final live = feeds.where((c) => c.hasListener).toList();
      expect(live, hasLength(1), reason: 'one stream after the retry');
      expect(intervals.last, const Duration(seconds: 5));
      live.single.add(pos());
      await tester.pump();
      expect(api.pushed, hasLength(1));
    });

    testWidgets('precise_location_off_says_so_and_retries', (tester) async {
      await gps.start();
      feeds.last.addError(PlatformException(code: 'precise'));
      await tester.pump();
      expect(
        gps.off.value,
        'Precise location is off: turn it on for Dhruva in Android settings',
      );
      await tester.pump(const Duration(seconds: 1));
      expect(feeds, hasLength(2), reason: 'still retries');
    });

    testWidgets('interval_change_before_start_is_remembered', (tester) async {
      gps.setInterval(const Duration(seconds: 5));
      await gps.start();
      expect(intervals, [const Duration(seconds: 5)]);
    });

    testWidgets('permission_refused_says_so_and_does_not_retry', (
      tester,
    ) async {
      gps = DeviceGps(
        api,
        permission: () async => 'Location permission refused',
        positions: (interval) {
          final c = StreamController<Position>();
          feeds.add(c);
          return c.stream;
        },
      );
      await gps.start();
      await tester.pump(const Duration(minutes: 5));
      expect(gps.off.value, 'Location permission refused');
      expect(feeds, isEmpty);
    });
  });
}
