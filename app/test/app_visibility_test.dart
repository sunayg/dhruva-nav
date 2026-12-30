// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/device_gps.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:geolocator/geolocator.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_gps_access.dart';

void main() {
  late FakeEngineApi api;
  late FakeAlarmService service;
  late FakeAlarmPlayer player;

  setUp(() {
    api = FakeEngineApi();
    service = FakeAlarmService();
    player = FakeAlarmPlayer();
  });
  tearDown(() => api.close());

  Future<void> pumpApp(WidgetTester tester, {DeviceGps? gps}) async {
    tester.view.physicalSize = const Size(800, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        deviceGps: gps,
        alarmService: service,
        alarmPlayer: player,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  testWidgets('hiding_and_showing_the_app_tells_the_engine', (tester) async {
    await pumpApp(tester);
    expect(api.visibleCalls, isEmpty);
    for (final state in [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
    expect(api.visibleCalls, [false]);
    for (final state in [
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
    expect(api.visibleCalls, [false, true]);
  });

  testWidgets('app_applies_the_engines_gps_request', (tester) async {
    final intervals = <Duration>[];
    final gps = DeviceGps(
      api,
      positions: (i) {
        intervals.add(i);
        return StreamController<Position>.broadcast().stream;
      },
      access: FakeGpsAccess(),
    );
    addTearDown(gps.stop);
    await tester.runAsync(gps.start);
    await pumpApp(tester, gps: gps);
    api.emitGpsRequest(
      const GpsRequestDto(intervalMs: 5000, recording: true, following: false),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(intervals.last, const Duration(seconds: 5));
    expect(service.running, isTrue, reason: 'a track records, screen off');
    expect(service.gpsKept.last, (recording: true, following: false));
  });
}
