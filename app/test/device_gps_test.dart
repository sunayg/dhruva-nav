// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/device_gps.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:geolocator/geolocator.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_gps_access.dart';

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
        access: FakeGpsAccess(),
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
      expect(gps.off.value, GpsOff.locationOff);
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
      access: FakeGpsAccess(),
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
      expect(gps.off.value, GpsOff.locationOff);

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
      final offValues = <GpsOff?>[];
      gps.off.addListener(() => offValues.add(gps.off.value));
      await gps.start();
      await tester.pump(const Duration(minutes: 4));
      final before = feeds.length;
      await tester.pump(const Duration(minutes: 1));
      expect(api.pushed, isEmpty);
      expect(gps.off.value, GpsOff.locationOff);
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
      expect(gps.off.value, GpsOff.imprecise);
      await tester.pump(const Duration(seconds: 1));
      expect(feeds, hasLength(2), reason: 'still retries');
    });

    testWidgets('interval_change_before_start_is_remembered', (tester) async {
      gps.setInterval(const Duration(seconds: 5));
      await gps.start();
      expect(intervals, [const Duration(seconds: 5)]);
    });
  });

  // Android is asked for the permission only after "Turn on".
  group('permission', () {
    late FakeEngineApi api;
    late FakeGpsAccess access;
    late List<StreamController<Position>> feeds;
    late DeviceGps gps;

    setUp(() {
      api = FakeEngineApi();
      feeds = [];
      access = FakeGpsAccess(permission: GpsPermission.denied);
      gps = DeviceGps(
        api,
        access: access,
        positions: (interval) {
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

    testWidgets('never_asked_start_does_not_ask_and_says_off', (tester) async {
      await gps.start();
      await tester.pump(const Duration(minutes: 5));
      expect(access.calls, isEmpty);
      expect(gps.off.value, GpsOff.notAllowed);
      expect(feeds, isEmpty);
    });

    testWidgets('turn_on_asks_and_starts', (tester) async {
      await gps.start();
      await gps.turnOn();
      expect(access.calls, ['request']);
      expect(gps.off.value, isNull);
      feeds.single.add(pos());
      await tester.pump();
      expect(api.pushed, hasLength(1));
    });

    testWidgets('refused_once_stays_off_and_can_be_asked_again', (
      tester,
    ) async {
      access.answer = GpsPermission.denied;
      await gps.start();
      await gps.turnOn();
      expect(gps.off.value, GpsOff.notAllowed);
      expect(feeds, isEmpty);
      await gps.turnOn();
      expect(access.calls, ['request', 'request']);
    });

    testWidgets('refused_for_good_then_opens_the_app_page', (tester) async {
      access.answer = GpsPermission.deniedForever;
      await gps.start();
      await gps.turnOn();
      expect(gps.off.value, GpsOff.refused);
      await gps.turnOn();
      expect(access.calls, ['request', 'app']);
      // Android's check only says "denied": the kind is not forgotten.
      await gps.recheck();
      expect(gps.off.value, GpsOff.refused);
      expect(feeds, isEmpty);
    });

    testWidgets('location_off_opens_location_settings', (tester) async {
      access.isLocationOn = false;
      await gps.start();
      expect(gps.off.value, GpsOff.locationOff);
      await gps.turnOn();
      expect(access.calls, ['location']);
      expect(feeds, isEmpty);
    });

    testWidgets('back_from_location_settings_offers_the_permission', (
      tester,
    ) async {
      access.isLocationOn = false;
      await gps.start();
      access.isLocationOn = true;
      await gps.recheck();
      expect(gps.off.value, GpsOff.notAllowed);
      expect(access.calls, isEmpty, reason: 'never asks by itself');
    });

    testWidgets('location_on_again_is_taken_at_once_on_resume', (tester) async {
      access.permission = GpsPermission.granted;
      access.isLocationOn = false;
      await gps.start();
      feeds.last.addError(const LocationServiceDisabledException());
      await tester.pump();
      expect(gps.off.value, GpsOff.locationOff);
      await gps.recheck();
      expect(feeds, hasLength(1), reason: 'still off');
      access.isLocationOn = true;
      await gps.recheck();
      expect(feeds, hasLength(2), reason: 'no wait for the retry');
      expect(gps.off.value, isNull);
      await tester.pump(const Duration(seconds: 10));
      expect(feeds.where((c) => c.hasListener), hasLength(1));
    });

    testWidgets('already_allowed_starts_without_asking', (tester) async {
      access.permission = GpsPermission.granted;
      await gps.start();
      expect(access.calls, isEmpty);
      expect(gps.off.value, isNull);
      expect(feeds, hasLength(1));
      await gps.recheck();
      expect(feeds, hasLength(1), reason: 'a working feed is left alone');
    });

    testWidgets('back_from_the_app_page_starts_by_itself', (tester) async {
      access.answer = GpsPermission.deniedForever;
      await gps.start();
      await gps.turnOn();
      access.permission = GpsPermission.granted;
      await gps.recheck();
      expect(gps.off.value, isNull);
      expect(feeds, hasLength(1));
      await gps.recheck();
      expect(feeds, hasLength(1), reason: 'one stream');
    });

    test('linux_has_no_permission_to_ask', () {
      expect(
        DeviceGpsAccess.permissionFrom(
          LocationPermission.unableToDetermine,
          platform: TargetPlatform.linux,
        ),
        GpsPermission.granted,
      );
      expect(
        DeviceGpsAccess.permissionFrom(
          LocationPermission.unableToDetermine,
          platform: TargetPlatform.android,
        ),
        GpsPermission.denied,
      );
    });

    test('unavailable_says_no_gps', () {
      expect(gpsOffWords(GpsOff.unavailable, linux: false), (
        title: 'NO GPS',
        detail: "Can't get location",
        button: 'Turn on',
      ));
      expect(gpsOffSentence(GpsOff.unavailable), "No GPS. Can't get location.");
      // The others, and Linux, are as before.
      expect(gpsOffSentence(GpsOff.notAllowed), 'GPS is off.');
      expect(gpsOffWords(GpsOff.notAllowed, linux: false).title, 'GPS is off');
      expect(
        gpsOffWords(GpsOff.unavailable, linux: true).title,
        'No GPS found',
      );
    });

    test('one_button_for_each_kind', () {
      String? button(GpsOff k, {bool linux = false}) =>
          gpsOffWords(k, linux: linux).button;
      expect(button(GpsOff.notAllowed), 'Turn on');
      expect(button(GpsOff.locationOff), 'Turn on');
      expect(button(GpsOff.refused), 'Settings');
      expect(button(GpsOff.imprecise), 'Settings');
      expect(button(GpsOff.stopped), isNull, reason: 'it retries itself');
      for (final k in GpsOff.values) {
        expect(button(k, linux: true), 'Set up');
      }
    });
  });
}
