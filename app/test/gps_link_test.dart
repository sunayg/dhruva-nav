// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/device_gps.dart';
import 'package:dhruva/gps/gps_link.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:geolocator/geolocator.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_gps_access.dart';

void main() {
  late FakeEngineApi api;
  late FakeAlarmService service;
  late AlarmHub hub;
  late DeviceGps gps;
  late List<Duration> intervals;
  late GpsLink link;

  setUp(() {
    api = FakeEngineApi();
    service = FakeAlarmService();
    hub = AlarmHub(service: service, player: FakeAlarmPlayer());
    intervals = [];
    gps = DeviceGps(
      api,
      positions: (interval) {
        intervals.add(interval);
        return StreamController<Position>.broadcast().stream;
      },
      access: FakeGpsAccess(),
    );
    link = GpsLink(api, gps, hub);
  });
  tearDown(() async {
    link.dispose();
    await gps.stop();
    hub.dispose();
    await api.close();
  });

  test('applies_initial_request', () async {
    api.gpsReq = const GpsRequestDto(
      intervalMs: 5000,
      recording: true,
      following: false,
    );
    link.start();
    await gps.start();
    await pumpEventQueue();
    expect(intervals, [const Duration(seconds: 5)]);
    expect(service.running, isTrue, reason: 'a track records');
    expect(service.gpsKept.last, (recording: true, following: false));
  });

  test('event_sets_interval_and_keep_gps', () async {
    link.start();
    await gps.start();
    await pumpEventQueue();
    expect(service.running, isFalse);

    api.emitGpsRequest(
      const GpsRequestDto(intervalMs: 5000, recording: false, following: true),
    );
    await pumpEventQueue();
    expect(intervals.last, const Duration(seconds: 5));
    expect(service.running, isTrue);
    expect(service.gpsKept.last, (recording: false, following: true));

    api.emitGpsRequest(
      const GpsRequestDto(intervalMs: 1000, recording: false, following: false),
    );
    await pumpEventQueue();
    expect(intervals.last, const Duration(seconds: 1));
    expect(service.running, isFalse, reason: 'nothing keeps the GPS now');
  });

  test('a_request_sent_during_start_is_not_lost', () async {
    // Events are subscribed to before the request is read.
    api.gpsReq = const GpsRequestDto(
      intervalMs: 1000,
      recording: false,
      following: false,
    );
    link.start();
    api.emitGpsRequest(
      const GpsRequestDto(intervalMs: 5000, recording: true, following: false),
    );
    await gps.start();
    await pumpEventQueue();
    expect(intervals.last, const Duration(seconds: 5));
    expect(service.running, isTrue);
  });

  test('dispose_stops_listening', () async {
    link.start();
    await gps.start();
    link.dispose();
    api.emitGpsRequest(
      const GpsRequestDto(intervalMs: 5000, recording: true, following: true),
    );
    await pumpEventQueue();
    expect(service.starts, 0);
    expect(intervals, [const Duration(seconds: 1)]);
  });

  test('a_failing_request_read_keeps_listening_to_events', () async {
    // Failure path: if the first read throws, a later event still applies.
    final broken = _ThrowingApi(api);
    final l = GpsLink(broken, gps, hub)..start();
    addTearDown(l.dispose);
    api.emitGpsRequest(
      const GpsRequestDto(intervalMs: 1000, recording: true, following: false),
    );
    await pumpEventQueue();
    expect(service.running, isTrue);
  });
}

class _ThrowingApi extends FakeEngineApi {
  _ThrowingApi(this._inner);
  final FakeEngineApi _inner;

  @override
  Stream<EngineEventDto> events() => _inner.events();

  @override
  GpsRequestDto gpsRequest() => throw StateError('engine busy');
}
