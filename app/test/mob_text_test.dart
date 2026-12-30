// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/device_gps.dart';
import 'package:dhruva/mob/mob_text.dart';
import 'package:dhruva/mob/mob_watch.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:geolocator/geolocator.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

MobMarkDto _mark(int n) => MobMarkDto(
  id: 'mob-mark-$n',
  number: n,
  pressedAtMs: n * 1000,
  pos: const LatLonDto(lat: 10, lon: 70),
  placedByHand: false,
  movedByHand: false,
  simulated: false,
);

MobStateDto _state({
  bool active = true,
  bool sounding = true,
  int marks = 1,
  int target = 1,
  List<MobCauseDto> causes = const [
    MobCauseDto(kind: MobCauseKind.press, acknowledged: false),
  ],
}) => MobStateDto(
  active: active,
  marks: [for (var i = 1; i <= marks; i++) _mark(i)],
  targetId: 'mob-mark-$target',
  causes: causes,
  sounding: sounding,
  elapsedS: 0,
  tickSeq: 0,
  restored: false,
  simulatorNote: false,
);

MobCauseDto _c(MobCauseKind k, {bool ack = false, double? accuracyM}) =>
    MobCauseDto(kind: k, acknowledged: ack, accuracyM: accuracyM);

void main() {
  late FakeEngineApi api;
  late AlarmHub hub;
  late MobWatch watch;

  setUp(() {
    api = FakeEngineApi();
    hub = AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer());
    watch = MobWatch(api: api, hub: hub);
  });
  tearDown(() async {
    watch.dispose();
    hub.dispose();
    await api.close();
  });

  MobAlarmCause? causeOf(MobStateDto s) {
    watch.state = s;
    return mobAlarmCause(watch);
  }

  test('cause_order_is_the_priority', () {
    expect(MobAlarmCause.values, [
      MobAlarmCause.monitorLost,
      MobAlarmCause.stateLost,
      MobAlarmCause.gpsLost,
      MobAlarmCause.poorAccuracy,
      MobAlarmCause.secondMark,
      MobAlarmCause.press,
    ]);
  });

  test('each_cause_is_picked', () {
    expect(causeOf(_state()), MobAlarmCause.press);
    expect(
      causeOf(_state(causes: [_c(MobCauseKind.gpsLost)])),
      MobAlarmCause.gpsLost,
    );
    expect(
      causeOf(_state(causes: [_c(MobCauseKind.poorAccuracy)])),
      MobAlarmCause.poorAccuracy,
    );
    expect(
      causeOf(_state(causes: [_c(MobCauseKind.stateLost)])),
      MobAlarmCause.stateLost,
    );
  });

  test('second_mark_is_a_press_with_more_than_one_mark', () {
    expect(causeOf(_state(marks: 2, target: 2)), MobAlarmCause.secondMark);
    expect(causeOf(_state(marks: 1)), MobAlarmCause.press);
  });

  test('two_causes_the_first_in_order_wins', () {
    expect(
      causeOf(
        _state(causes: [_c(MobCauseKind.press), _c(MobCauseKind.gpsLost)]),
      ),
      MobAlarmCause.gpsLost,
    );
    expect(
      causeOf(
        _state(causes: [_c(MobCauseKind.gpsLost), _c(MobCauseKind.stateLost)]),
      ),
      MobAlarmCause.stateLost,
    );
    expect(
      causeOf(
        _state(
          marks: 2,
          causes: [_c(MobCauseKind.press), _c(MobCauseKind.poorAccuracy)],
        ),
      ),
      MobAlarmCause.poorAccuracy,
    );
  });

  test('acknowledged_causes_do_not_count', () {
    expect(
      causeOf(
        _state(
          causes: [_c(MobCauseKind.gpsLost, ack: true), _c(MobCauseKind.press)],
        ),
      ),
      MobAlarmCause.press,
    );
  });

  test('null_when_silenced_or_inactive', () {
    expect(
      causeOf(
        _state(sounding: false, causes: [_c(MobCauseKind.gpsLost, ack: true)]),
      ),
      isNull,
    );
    expect(causeOf(_state(active: false, sounding: false)), isNull);
    expect(watch.alarmSounding, isFalse);
  });

  test('sounding_with_no_unacknowledged_cause_still_says_a_cause', () {
    // The engine says it sounds: never show a silenced screen then.
    expect(
      causeOf(_state(causes: [_c(MobCauseKind.press, ack: true)])),
      MobAlarmCause.press,
    );
  });

  test('monitor_lost_wins_over_all_and_ends_when_silenced', () async {
    watch.start();
    api.emitMob(
      _state(causes: [_c(MobCauseKind.gpsLost), _c(MobCauseKind.stateLost)]),
    );
    await Future<void>.delayed(Duration.zero);
    expect(mobAlarmCause(watch), MobAlarmCause.stateLost);
    await api.close();
    await Future<void>.delayed(Duration.zero);
    expect(watch.monitorLost, isTrue);
    expect(mobAlarmCause(watch), MobAlarmCause.monitorLost);
    expect(watch.alarmSounding, isTrue);
  });

  test('monitor_lost_sounds_when_the_engine_is_quiet', () async {
    watch.start();
    api.emitMob(
      _state(sounding: false, causes: [_c(MobCauseKind.press, ack: true)]),
    );
    await Future<void>.delayed(Duration.zero);
    expect(watch.alarmSounding, isFalse);
    await api.close();
    await Future<void>.delayed(Duration.zero);
    expect(watch.alarmSounding, isTrue);
    expect(mobAlarmCause(watch), MobAlarmCause.monitorLost);
    watch.silence();
    expect(watch.alarmSounding, isFalse, reason: 'silenced until it re-sounds');
    expect(mobAlarmCause(watch), isNull);
  });

  group('words', () {
    test('block_text_per_cause', () {
      final one = _state();
      final two = _state(marks: 2, target: 2);
      expect(mobCauseText(MobAlarmCause.press, one), (
        title: 'MOB MARKED',
        line: 'Keep pointing at them.',
      ));
      expect(mobCauseText(MobAlarmCause.secondMark, two), (
        title: 'MOB 2 MARKED',
        line: 'The arrow now points to MOB 2.',
      ));
      expect(mobCauseText(MobAlarmCause.gpsLost, one), (
        title: 'GPS LOST',
        line: 'Arrow and numbers are from the last fix.',
      ));
      expect(mobCauseText(MobAlarmCause.stateLost, one), (
        title: 'SAVED MOB LOST',
        line: 'Mark again if still needed.',
      ));
      expect(mobCauseText(MobAlarmCause.monitorLost, one), (
        title: 'MOB NOT MONITORED',
        line: 'Restart Dhruva.',
      ));
    });

    test('poor_accuracy_uses_the_rounded_value', () {
      final s = _state(
        causes: [_c(MobCauseKind.poorAccuracy, accuracyM: 84.6)],
      );
      expect(mobCauseText(MobAlarmCause.poorAccuracy, s), (
        title: 'GPS POOR',
        line: 'Numbers may be off by about 85 m.',
      ));
      expect(
        mobNotificationText(MobAlarmCause.poorAccuracy, s).body,
        'Numbers may be off by about 85 m. Tap to open.',
      );
    });

    test('poor_accuracy_without_a_value', () {
      final s = _state(causes: [_c(MobCauseKind.poorAccuracy)]);
      expect(
        mobCauseText(MobAlarmCause.poorAccuracy, s).line,
        'Numbers may be wrong.',
      );
      expect(
        mobNotificationText(MobAlarmCause.poorAccuracy, s).body,
        'Numbers may be wrong. Tap to open.',
      );
    });

    test('second_mark_uses_the_targets_number', () {
      final s = _state(marks: 3, target: 3);
      expect(mobCauseText(MobAlarmCause.secondMark, s).title, 'MOB 3 MARKED');
      expect(
        mobNotificationText(MobAlarmCause.secondMark, s).title,
        'MAN OVERBOARD — MOB 3',
      );
    });

    test('notification_text_per_cause', () {
      final one = _state();
      expect(mobNotificationText(MobAlarmCause.press, one), (
        title: 'MAN OVERBOARD',
        body: 'MOB 1 marked. Tap to open.',
      ));
      expect(
        mobNotificationText(
          MobAlarmCause.secondMark,
          _state(marks: 2, target: 2),
        ),
        (
          title: 'MAN OVERBOARD — MOB 2',
          body: 'Second mark made. Tap to open.',
        ),
      );
      expect(mobNotificationText(MobAlarmCause.gpsLost, one), (
        title: 'MAN OVERBOARD — GPS LOST',
        body: 'Numbers are from the last fix. Tap to open.',
      ));
      expect(mobNotificationText(MobAlarmCause.stateLost, one), (
        title: 'MAN OVERBOARD — SAVED MOB LOST',
        body: 'Mark again if still needed. Tap to open.',
      ));
      expect(mobNotificationText(MobAlarmCause.monitorLost, one), (
        title: 'MAN OVERBOARD — NOT MONITORED',
        body: 'Restart Dhruva. Tap to open.',
      ));
      expect(
        mobNotificationText(
          MobAlarmCause.poorAccuracy,
          _state(causes: [_c(MobCauseKind.poorAccuracy, accuracyM: 40)]),
        ).title,
        'MAN OVERBOARD — GPS POOR',
      );
    });

    test('mob_reason_is_title_newline_body', () {
      expect(
        mobReason(_state(causes: [_c(MobCauseKind.gpsLost)])),
        'MAN OVERBOARD — GPS LOST\nNumbers are from the last fix. Tap to open.',
      );
      expect(mobReason(_state()), 'MAN OVERBOARD\nMOB 1 marked. Tap to open.');
    });
  });

  group('direction words', () {
    test('relative_to_the_course', () {
      final table = <double, String>{
        0: 'Ahead',
        22.4: 'Ahead',
        22.5: 'Ahead, to starboard',
        45: 'Ahead, to starboard',
        67.5: 'To starboard',
        90: 'To starboard',
        135: 'Behind, to starboard',
        180: 'Behind',
        225: 'Behind, to port',
        270: 'To port',
        315: 'Ahead, to port',
        337.4: 'Ahead, to port',
        337.5: 'Ahead',
        359.9: 'Ahead',
        360: 'Ahead',
        -90: 'To port',
      };
      table.forEach((a, words) {
        expect(mobDirectionWords(a, northUp: false), words, reason: '$a');
      });
    });

    test('north_up', () {
      final table = <double, String>{
        0: 'To the north',
        45: 'To the north-east',
        90: 'To the east',
        135: 'To the south-east',
        180: 'To the south',
        225: 'To the south-west',
        270: 'To the west',
        315: 'To the north-west',
        338: 'To the north',
      };
      table.forEach((a, words) {
        expect(mobDirectionWords(a, northUp: true), words, reason: '$a');
      });
    });
  });

  group('at the mark (10 m)', () {
    MobStateDto at(
      double metres, {
      List<MobCauseKind> causes = const [],
      bool guidance = true,
    }) => MobStateDto(
      active: true,
      marks: [_mark(1)],
      targetId: 'mob-mark-1',
      guidance: guidance
          ? MobGuidanceDto(
              distanceNm: metres / 1852,
              bearingDeg: 10,
              boat: const LatLonDto(lat: 10, lon: 70),
            )
          : null,
      causes: [for (final k in causes) _c(k, ack: true)],
      sounding: false,
      elapsedS: 0,
      tickSeq: 0,
      restored: false,
      simulatorNote: false,
    );

    test('within_10_m_with_a_good_live_fix', () {
      expect(mobAtMark(at(0)), isTrue);
      expect(mobAtMark(at(9.9)), isTrue);
      expect(mobAtMark(at(10)), isTrue);
      expect(mobAtMark(at(10.1)), isFalse);
      expect(mobAtMark(at(500)), isFalse);
      expect(mobAtMark(at(3, causes: [MobCauseKind.press])), isTrue);
    });

    test('never_with_gps_lost_or_poor_or_no_live_fix', () {
      expect(mobAtMark(at(3, causes: [MobCauseKind.gpsLost])), isFalse);
      expect(mobAtMark(at(3, causes: [MobCauseKind.poorAccuracy])), isFalse);
      expect(mobAtMark(at(3, guidance: false)), isFalse);
      expect(mobAtMark(at(3), stale: true), isFalse);
    });
  });

  group('why there is no position', () {
    test('table', () {
      const off = 'Location is turned off on this device';
      const table = <(String?, int), String>{
        (null, 0): 'No position yet. Looking for GPS.',
        (null, 599): 'No position yet. Looking for GPS.',
        (null, 600): 'No position.',
        (off, 0): 'No position. Location is off on this device.',
        (off, 900): 'No position. Location is off on this device.',
        ('Location permission refused', 0):
            'No position. Location permission refused.',
        ('Device GPS error: x.', 0): 'No position. Device GPS error: x.',
      };
      table.forEach((k, words) {
        expect(mobNoPositionReason(k.$1, k.$2), words, reason: '$k');
      });
    });

    test('no_bearing_to_a_placed_mark', () {
      const table = <String?, String>{
        null: mobWaitingForGpsText,
        'Location is turned off on this device':
            'Location is off on this device.',
        'Location permission refused': 'Location permission refused.',
        'Device GPS error: x.': 'Device GPS error: x.',
      };
      table.forEach((k, words) => expect(mobNoGpsText(k), words));
    });

    test('the_location_off_words_match_what_the_device_gps_says', () async {
      final gps = DeviceGps(
        api,
        permission: () async => null,
        positions: (_) =>
            Stream.error(const LocationServiceDisabledException()),
      );
      await gps.start();
      await Future<void>.delayed(Duration.zero);
      expect(
        mobNoPositionReason(gps.off.value, 0),
        'No position. Location is off on this device.',
      );
      await gps.stop();
    });
  });

  group('the clear question', () {
    MobMarkDto m(int n, {bool pos = true}) => MobMarkDto(
      id: 'mob-mark-$n',
      number: n,
      pressedAtMs: n,
      pos: pos ? const LatLonDto(lat: 1, lon: 2) : null,
      placedByHand: false,
      movedByHand: false,
      simulated: false,
    );

    test('table', () {
      expect(mobClearQuestion([m(1)]), (
        title: 'Clear MOB 1?',
        body: 'The alarm and the arrow stop. The place is kept in Marks.',
      ));
      expect(mobClearQuestion([m(2)]).title, 'Clear MOB 2?');
      expect(mobClearQuestion([m(1, pos: false)]), (
        title: 'Clear MOB 1?',
        body:
            'The alarm and the arrow stop. MOB 1 has no position, so it is '
            'not kept.',
      ));
      expect(mobClearQuestion([m(1), m(2)]), (
        title: 'Clear all MOBs?',
        body: 'The alarm and the arrow stop. The places are kept in Marks.',
      ));
      expect(mobClearQuestion([m(1), m(2, pos: false)]), (
        title: 'Clear all MOBs?',
        body:
            'The alarm and the arrow stop. The place is kept in Marks. '
            'MOB 2 has no position, so it is not kept.',
      ));
      expect(
        mobClearQuestion([m(1, pos: false), m(2, pos: false)]).body,
        'The alarm and the arrow stop. MOB 1, 2 have no position, so they '
        'are not kept.',
      );
      expect(mobClearQuestion(const []), (
        title: 'Clear MOB?',
        body: 'The alarm stops.',
      ));
    });
  });

  test('a_block_with_no_position_says_so', () {
    MobStateDto none(int marks) => MobStateDto(
      active: true,
      marks: [
        for (var i = 1; i <= marks; i++)
          MobMarkDto(
            id: 'mob-mark-$i',
            number: i,
            pressedAtMs: i,
            placedByHand: false,
            movedByHand: false,
            simulated: false,
          ),
      ],
      targetId: 'mob-mark-$marks',
      causes: const [],
      sounding: true,
      elapsedS: 0,
      tickSeq: 0,
      restored: false,
      simulatorNote: false,
    );
    expect(mobCauseText(MobAlarmCause.press, none(1)), (
      title: 'MOB 1, NO POSITION',
      line: 'Keep pointing at them.',
    ));
    expect(mobCauseText(MobAlarmCause.secondMark, none(2)), (
      title: 'MOB 2, NO POSITION',
      line: 'Keep pointing at them.',
    ));
    expect(mobCauseText(MobAlarmCause.gpsLost, none(1)), (
      title: 'GPS LOST',
      line: 'MOB 1 has no position yet.',
    ));
  });
}
