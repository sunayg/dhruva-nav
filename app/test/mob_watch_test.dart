// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_watch.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

MobStateDto _mob({
  bool active = true,
  bool sounding = true,
  List<MobCauseDto> causes = const [
    MobCauseDto(kind: MobCauseKind.press, acknowledged: false),
  ],
  bool restored = false,
  int elapsedS = 0,
  int tickSeq = 0,
}) => MobStateDto(
  active: active,
  marks: active
      ? const [
          MobMarkDto(
            id: 'mob-mark-1',
            number: 1,
            pressedAtMs: 0,
            pos: LatLonDto(lat: 10, lon: 70),
            placedByHand: false,
            movedByHand: false,
            simulated: false,
          ),
        ]
      : const [],
  targetId: active ? 'mob-mark-1' : null,
  causes: active ? causes : const [],
  sounding: active && sounding,
  elapsedS: elapsedS,
  tickSeq: tickSeq,
  restored: restored,
  simulatorNote: false,
);

void main() {
  late FakeEngineApi api;
  late FakeAlarmService service;
  late FakeAlarmPlayer player;
  late AlarmHub hub;
  late MobWatch watch;

  setUp(() {
    api = FakeEngineApi();
    service = FakeAlarmService();
    player = FakeAlarmPlayer();
    hub = AlarmHub(service: service, player: player);
    watch = MobWatch(api: api, hub: hub);
  });
  tearDown(() {
    hub.dispose();
    return api.close();
  });

  /// A widget test that disposes the watch before the pending-timer check,
  /// which runs before tearDown.
  void mobTest(String name, Future<void> Function(WidgetTester) body) =>
      testWidgets(name, (tester) async {
        // Made here, not in setUp: setUp runs outside the test's fake
        // clock, so its streams and timers would not follow tester.pump.
        api = FakeEngineApi();
        service = FakeAlarmService();
        player = FakeAlarmPlayer();
        hub = AlarmHub(service: service, player: player);
        watch = MobWatch(api: api, hub: hub);
        try {
          await body(tester);
        } finally {
          watch.dispose();
        }
      });

  Future<void> settle(WidgetTester tester, [int ms = 1]) =>
      tester.pump(Duration(milliseconds: ms));

  // Issue #80: Stop on the MOB alarm notification silences, as the
  // screen's button does. The MOB stays active.
  mobTest('notification_stop_tap_silences_mob', (tester) async {
    api.mob = _mob();
    watch.start();
    await settle(tester);
    expect(player.playing, isTrue);
    service.tapStop(AlarmKind.mob);
    await settle(tester);
    expect(api.mobCalls, contains('silenceMob'));
    expect(watch.active, isTrue);
  });

  mobTest('anchor_stop_tap_does_not_silence_mob', (tester) async {
    api.mob = _mob();
    watch.start();
    await settle(tester);
    service.tapStop(AlarmKind.anchor);
    await settle(tester);
    expect(api.mobCalls, isNot(contains('silenceMob')));
  });

  group('state', () {
    mobTest('start_reads_state_and_restore_error', (tester) async {
      api.mob = _mob(restored: true);
      api.mobRestoreErrorText = 'bad row';
      watch.start();
      await settle(tester);
      expect(watch.active, isTrue);
      expect(watch.restoreError, 'bad row');
      expect(watch.showFullScreen, isTrue, reason: 'a restored MOB shows');
      expect(player.playing, isTrue);
    });

    mobTest('restore_error_is_re_read_on_every_mob_event', (tester) async {
      watch.start();
      await settle(tester);
      expect(watch.restoreError, isNull);
      // A late loss: the engine sets the error and sends a MOB event.
      api.mobRestoreErrorText = 'the safety file could not be read';
      api.emitMob(_mob());
      await settle(tester);
      expect(watch.restoreError, 'the safety file could not be read');
      // A late merge clears it.
      api.mobRestoreErrorText = null;
      api.emitMob(_mob());
      await settle(tester);
      expect(watch.restoreError, isNull);
    });

    mobTest('start_never_throws_when_the_engine_does', (tester) async {
      final bad = _ThrowingApi();
      final w = MobWatch(api: bad, hub: hub);
      addTearDown(w.dispose);
      addTearDown(bad.close);
      w.start();
      await settle(tester);
      expect(w.restoreError, isNotNull);
    });
  });

  group('hub', () {
    mobTest('sounding_state_drives_hub', (tester) async {
      watch.start();
      api.emitMob(_mob());
      await settle(tester);
      expect(player.playing, isTrue);
      expect(hub.holds(AlarmKind.mob), isTrue);
      expect(service.alarmUp, {AlarmKind.mob});
      expect(service.running, isTrue);
      expect(service.lockScreen.last, isTrue);

      api.emitMob(
        _mob(
          sounding: false,
          causes: const [
            MobCauseDto(kind: MobCauseKind.press, acknowledged: true),
          ],
        ),
      );
      await settle(tester);
      expect(player.playing, isFalse);
      expect(hub.holds(AlarmKind.mob), isFalse);
      expect(service.alarmUp, isEmpty);
      expect(service.running, isTrue, reason: 'still a MOB: service stays');
    });

    mobTest('mob_ending_stops_sound_service_and_lock_screen', (tester) async {
      watch.start();
      api.emitMob(_mob());
      await settle(tester);
      api.emitMob(_mob(active: false));
      await settle(tester);
      expect(player.playing, isFalse);
      expect(service.running, isFalse);
      expect(service.lockScreen.last, isFalse);
      expect(watch.active, isFalse);
    });

    mobTest('player_interrupt_sounds_again_while_sounding', (tester) async {
      watch.start();
      api.emitMob(_mob());
      await settle(tester);
      final plays = player.plays;
      player.interrupt();
      await settle(tester);
      expect(player.plays, greaterThan(plays));
      expect(player.playing, isTrue);
    });

    mobTest('interrupt_while_silenced_stays_quiet', (tester) async {
      watch.start();
      api.emitMob(_mob(sounding: false));
      await settle(tester);
      final plays = player.plays;
      player.interrupt();
      await settle(tester);
      expect(player.plays, plays);
    });

    mobTest('failed_stop_says_sound_may_be_on_and_retries', (tester) async {
      watch.start();
      api.emitMob(_mob());
      await settle(tester);
      player.failStop = StateError('no stop');
      api.emitMob(_mob(sounding: false));
      await settle(tester);
      expect(watch.soundMayBeOn, isTrue);
      expect(watch.soundError, contains('Sound may still be on'));
      player.failStop = null;
      watch.silence();
      await settle(tester);
      expect(watch.soundMayBeOn, isFalse);
      expect(player.playing, isFalse);
    });

    mobTest('hub_failures_never_throw_out_of_the_watch', (tester) async {
      player.failPlay = StateError('no audio');
      service.failShow = StateError('no notification');
      service.failStart = StateError('no service');
      watch.start();
      api.emitMob(_mob());
      await settle(tester);
      watch.press();
      await settle(tester);
      expect(watch.active, isTrue);
      expect(watch.soundError, isNotNull, reason: 'the failed sound is told');
    });

    mobTest('anchor_holding_the_sound_is_not_stopped_by_mob_end', (
      tester,
    ) async {
      await hub.sound(AlarmKind.anchor, 'ANCHOR DRAGGING');
      watch.start();
      api.emitMob(_mob());
      await settle(tester);
      api.emitMob(_mob(active: false));
      await settle(tester);
      expect(player.playing, isTrue);
      expect(hub.holds(AlarmKind.anchor), isTrue);
    });
  });

  group('full screen', () {
    mobTest('press_opens_full_screen_and_chart_shrinks_it', (tester) async {
      watch.start();
      watch.press();
      await settle(tester);
      expect(watch.showFullScreen, isTrue);
      watch.showChart();
      expect(watch.showFullScreen, isFalse);
    });

    mobTest('new_cause_after_silence_reopens_full_screen', (tester) async {
      watch.start();
      watch.press();
      await settle(tester);
      watch.silence();
      await settle(tester);
      watch.showChart();
      expect(watch.showFullScreen, isFalse);
      expect(watch.sounding, isFalse);

      api.emitMob(
        _mob(
          causes: const [
            MobCauseDto(kind: MobCauseKind.press, acknowledged: true),
            MobCauseDto(kind: MobCauseKind.gpsLost, acknowledged: false),
          ],
        ),
      );
      await settle(tester);
      expect(watch.showFullScreen, isTrue);
      expect(player.playing, isTrue);
    });

    mobTest('same_unacknowledged_cause_does_not_reopen', (tester) async {
      watch.start();
      watch.press();
      await settle(tester);
      watch.showChart();
      api.emitMob(_mob()); // the same state again, a tick later
      await settle(tester);
      expect(watch.showFullScreen, isFalse);
    });

    // #314: a new cause while a mark is being placed stays on the chart.
    const gpsLostCauses = [
      MobCauseDto(kind: MobCauseKind.press, acknowledged: true),
      MobCauseDto(kind: MobCauseKind.gpsLost, acknowledged: false),
    ];

    Future<void> silencedAtStrip(WidgetTester tester) async {
      watch.start();
      watch.press();
      await settle(tester);
      watch.silence();
      await settle(tester);
      watch.showChart();
      await settle(tester);
    }

    mobTest('new_cause_while_placing_sounds_but_stays_on_the_chart', (
      tester,
    ) async {
      await silencedAtStrip(tester);
      watch.startPlacing('mob-mark-1');
      api.emitMob(_mob(causes: gpsLostCauses, tickSeq: 1));
      await settle(tester);
      expect(watch.showFullScreen, isFalse);
      expect(watch.placingId, 'mob-mark-1');
      expect(player.playing, isTrue);
      expect(service.shown.last.$1, AlarmKind.mob);
      expect(service.lockScreen.last, isTrue);
    });

    mobTest('new_cause_while_placing_with_the_anchor_alarm_up', (tester) async {
      var anchorUp = false;
      watch.dispose();
      watch = MobWatch(api: api, hub: hub, anchorAlarmUp: () => anchorUp);
      await silencedAtStrip(tester);
      watch.startPlacing('mob-mark-1');
      anchorUp = true;
      api.emitMob(_mob(causes: gpsLostCauses, tickSeq: 1));
      await settle(tester);
      expect(watch.showFullScreen, isTrue);
    });

    mobTest('a_press_while_placing_opens_the_screen', (tester) async {
      await silencedAtStrip(tester);
      watch.startPlacing('mob-mark-1');
      watch.press();
      await settle(tester);
      expect(watch.showFullScreen, isTrue);
      expect(watch.placingId, isNull);
    });

    mobTest('lock_screen_follows_full_screen_or_sound', (tester) async {
      watch.start();
      api.emitMob(_mob(sounding: false));
      await settle(tester);
      expect(watch.showFullScreen, isTrue);
      expect(service.lockScreen.last, isTrue);
      watch.showChart();
      await settle(tester);
      expect(service.lockScreen.last, isFalse);
    });
  });

  group('press', () {
    mobTest('press_marks_and_a_second_press_is_a_second_mark', (tester) async {
      watch.start();
      watch.press();
      await settle(tester);
      expect(api.mobCalls, ['markMob']);
      expect(watch.state.marks, hasLength(1));
      watch.press();
      await settle(tester);
      expect(api.mobCalls, ['markMob', 'markMob']);
      expect(watch.state.marks, hasLength(2));
    });

    mobTest('press_failure_still_shows_error_not_crash', (tester) async {
      api.markMobError = StateError('engine gone');
      watch.start();
      watch.press();
      await settle(tester);
      expect(watch.error, 'MOB could not be marked. Press again.');
      // The engine's own words are still told.
      api.markMobError = const BridgeError(
        kind: BridgeErrorKind.store,
        message: 'disk full',
      );
      watch.press();
      await settle(tester);
      expect(watch.error, 'MOB could not be marked: disk full. Press again.');
      api.markMobError = null;
      watch.press(); // the next press still works
      await settle(tester);
      expect(watch.active, isTrue);
      expect(watch.error, isNull);
    });

    mobTest('press_after_silence_sounds_again', (tester) async {
      watch.start();
      watch.press();
      await settle(tester);
      watch.silence();
      await settle(tester);
      expect(player.playing, isFalse);
      watch.press();
      await settle(tester);
      expect(player.playing, isTrue);
      expect(watch.showFullScreen, isTrue);
    });
  });

  group('lock screen', () {
    mobTest('failed_lock_screen_call_is_retried', (tester) async {
      service.failLockScreen = StateError('no window flag');
      watch.start();
      api.emitMob(_mob(tickSeq: 0));
      await settle(tester);
      expect(service.lockScreen, isEmpty);
      service.failLockScreen = null;
      api.emitMob(_mob(tickSeq: 1));
      await settle(tester);
      expect(service.lockScreen, [true]);
    });
  });

  group('after dispose', () {
    mobTest('press_after_dispose_makes_no_timer_and_does_not_throw', (
      tester,
    ) async {
      watch.start();
      watch.dispose();
      watch.press();
      expect(api.mobCalls, ['markMob'], reason: 'a press is never lost');
      // A pending timer would fail the test's end.
    });
  });

  group('monitor lost', () {
    mobTest('events_done_during_mob_sounds_monitor_lost', (tester) async {
      watch.start();
      api.emitMob(
        _mob(
          sounding: false,
          causes: const [
            MobCauseDto(kind: MobCauseKind.press, acknowledged: true),
          ],
        ),
      );
      await settle(tester);
      expect(player.playing, isFalse);
      await api.close();
      await settle(tester);
      expect(watch.monitorLost, isTrue);
      expect(player.playing, isTrue);
      expect(
        service.shown.last.$2,
        'MAN OVERBOARD — NOT MONITORED\nRestart Dhruva. Tap to open.',
      );
    });

    mobTest('events_done_without_mob_is_not_monitor_lost', (tester) async {
      watch.start();
      await api.close();
      await settle(tester);
      expect(watch.monitorLost, isFalse);
      expect(player.playing, isFalse);
    });

    mobTest('no_mob_event_for_10s_sounds_monitor_lost', (tester) async {
      watch.start();
      api.emitMob(_mob(sounding: false));
      await settle(tester);
      await tester.pump(const Duration(seconds: 9));
      expect(watch.monitorLost, isFalse);
      expect(player.playing, isFalse);
      await tester.pump(const Duration(seconds: 2));
      expect(watch.monitorLost, isTrue);
      expect(player.playing, isTrue);
      expect(
        service.shown.last.$2,
        'MAN OVERBOARD — NOT MONITORED\nRestart Dhruva. Tap to open.',
      );
    });

    mobTest('a_mob_event_every_second_is_never_lost', (tester) async {
      watch.start();
      for (var i = 0; i < 30; i++) {
        api.emitMob(_mob(sounding: false, tickSeq: i + 1));
        await tester.pump(const Duration(seconds: 1));
      }
      expect(watch.monitorLost, isFalse);
      expect(player.playing, isFalse);
    });

    mobTest('monitor_lost_clears_when_events_resume', (tester) async {
      watch.start();
      api.emitMob(_mob(sounding: false));
      await tester.pump(const Duration(seconds: 11));
      expect(watch.monitorLost, isTrue);
      api.emitMob(_mob(sounding: false, tickSeq: 11));
      await settle(tester);
      expect(watch.monitorLost, isFalse);
      expect(player.playing, isFalse, reason: 'the lost-monitor sound ends');
    });

    mobTest('action_events_are_not_heartbeats', (tester) async {
      // The stream is open but the engine's tick is stuck: tickSeq never
      // moves. Silence sends an event, which is not a sign of life.
      watch.start();
      api.emitMob(_mob(sounding: false));
      await tester.pump(const Duration(seconds: 11));
      expect(watch.monitorLost, isTrue);
      watch.silence();
      await settle(tester);
      expect(watch.monitorLost, isTrue, reason: 'an action is not a tick');
      expect(player.playing, isFalse);
      await tester.pump(const Duration(minutes: 1, seconds: 30));
      expect(player.playing, isFalse, reason: 'quiet for the full 2 minutes');
      await tester.pump(const Duration(seconds: 40));
      expect(player.playing, isTrue);
    });

    mobTest('state_lost_with_no_marks_ticks_are_heartbeats', (tester) async {
      // After a StateLost restore the MOB is active with no marks, so
      // elapsedS stays 0 for ever. Ticks still prove the engine is alive.
      watch.start();
      api.emitMob(
        const MobStateDto(
          active: true,
          marks: [],
          causes: [
            MobCauseDto(kind: MobCauseKind.stateLost, acknowledged: true),
          ],
          sounding: false,
          elapsedS: 0,
          tickSeq: 0,
          restored: true,
          simulatorNote: false,
        ),
      );
      await settle(tester);
      for (var i = 0; i < 30; i++) {
        await tester.pump(const Duration(seconds: 1));
        api.tickMob();
      }
      expect(api.mob.elapsedS, 0);
      expect(watch.monitorLost, isFalse);
      expect(player.playing, isFalse);
      watch.silence(); // an action: still no false alarm after it
      await tester.pump(const Duration(seconds: 1));
      api.tickMob();
      await tester.pump(const Duration(seconds: 1));
      expect(watch.monitorLost, isFalse);
    });

    mobTest('silence_after_monitor_lost_from_sounding_state_stops', (
      tester,
    ) async {
      watch.start();
      api.emitMob(_mob()); // sounding
      await settle(tester);
      await api.close();
      await settle(tester);
      expect(watch.monitorLost, isTrue);
      expect(player.playing, isTrue);
      watch.silence();
      await settle(tester);
      expect(player.playing, isFalse);
    });

    mobTest('silence_stops_monitor_lost_sound_then_it_sounds_again', (
      tester,
    ) async {
      watch.start();
      api.emitMob(_mob(sounding: false));
      await settle(tester);
      await api.close(); // the engine is gone: nothing more will arrive
      await settle(tester);
      expect(player.playing, isTrue);
      watch.silence();
      await settle(tester);
      expect(player.playing, isFalse);
      expect(watch.monitorLost, isTrue, reason: 'still not monitored');
      await tester.pump(resoundMobAfter + const Duration(seconds: 1));
      expect(player.playing, isTrue);
    });

    mobTest('mob_ending_clears_the_watchdog', (tester) async {
      watch.start();
      api.emitMob(_mob());
      await settle(tester);
      api.emitMob(_mob(active: false));
      await tester.pump(const Duration(seconds: 30));
      expect(watch.monitorLost, isFalse);
      expect(player.playing, isFalse);
    });
  });

  group('a failed call with no words from the engine', () {
    const silent = BridgeError(kind: BridgeErrorKind.store, message: '');

    mobTest('press', (tester) async {
      api.markMobError = silent;
      watch.start();
      watch.press();
      await settle(tester);
      expect(watch.error, 'MOB could not be marked. Press again.');
    });

    mobTest('silence_clear_move_and_undo', (tester) async {
      watch.start();
      watch.press();
      await settle(tester);
      api.silenceMobError = silent;
      watch.silence();
      await settle(tester);
      expect(
        watch.error,
        'Could not silence MOB. Something went wrong. Try again.',
      );
      api.clearMobError = silent;
      expect(await watch.clear(), isNull);
      expect(
        watch.error,
        'Could not clear MOB. It is still on. Something went wrong. '
        'Try again.',
      );
      expect(watch.active, isTrue);
      api.moveMobMarkError = silent;
      expect(
        watch.moveMark('m1', const LatLonDto(lat: 1, lon: 2)),
        'Could not move the mark. Something went wrong. Try again.',
      );
      api.undoMobMoveError = silent;
      expect(
        watch.undoMove('m1'),
        'Could not undo. Something went wrong. Try again.',
      );
    });
  });

  group('actions', () {
    for (final offset in const [
      Duration(hours: 5, minutes: 30),
      Duration(hours: -3),
      Duration.zero,
    ]) {
      mobTest('clear_gives_the_device_offset_${offset.inMinutes}', (
        tester,
      ) async {
        final local = MobWatch(api: api, hub: hub, utcOffset: () => offset);
        addTearDown(local.dispose);
        local.start();
        local.press();
        await settle(tester);
        expect(await local.clear(), isNotNull);
        expect(api.clearMobUtcOffsetMin, offset.inMinutes);
      });
    }

    mobTest('clear_returns_the_report_and_failure_is_null_with_text', (
      tester,
    ) async {
      watch.start();
      watch.press();
      await settle(tester);
      api.clearMobError = BridgeError(
        kind: BridgeErrorKind.store,
        message: 'disk full',
      );
      expect(await watch.clear(), isNull);
      expect(watch.error, contains('disk full'));
      expect(watch.active, isTrue);
      api.clearMobError = null;
      final report = await watch.clear();
      expect(report, isNotNull);
      await settle(tester);
      expect(watch.active, isFalse);
      expect(watch.error, isNull);
    });

    mobTest('set_target_and_move_mark_tell_failures', (tester) async {
      watch.start();
      watch.press();
      await settle(tester);
      watch.setTarget('mob-mark-1');
      expect(api.mobCalls, contains('setMobTarget'));
      expect(
        watch.moveMark('mob-mark-1', const LatLonDto(lat: 1, lon: 2)),
        isNull,
      );
      expect(
        watch.moveMark('nope', const LatLonDto(lat: 1, lon: 2)),
        isNotNull,
      );
      watch.setTarget('nope');
      expect(watch.error, isNotNull);
    });
  });

  group('key', () {
    mobTest('ctrl_space_and_pause_press_plain_space_does_not', (tester) async {
      watch.start();
      expect(watch.handleKey(_down(LogicalKeyboardKey.space)), isFalse);
      expect(api.mobCalls, isEmpty);
      expect(watch.handleKey(_down(LogicalKeyboardKey.pause)), isTrue);
      expect(api.mobCalls, ['markMob']);
      expect(watch.handleKey(_up(LogicalKeyboardKey.pause)), isFalse);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      expect(watch.handleKey(_down(LogicalKeyboardKey.space)), isTrue);
      expect(api.mobCalls, ['markMob', 'markMob']);
      expect(watch.handleKey(_repeat(LogicalKeyboardKey.space)), isFalse);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      expect(api.mobCalls, hasLength(2));
    });
  });

  group('fake engine', () {
    test('move_mob_mark_keeps_the_late_fill_and_last_known', () {
      api.mob = const MobStateDto(
        active: true,
        marks: [
          MobMarkDto(
            id: 'm',
            number: 1,
            pressedAtMs: 5,
            pos: LatLonDto(lat: 1, lon: 1),
            filledLateS: 7,
            placedByHand: false,
            movedByHand: false,
            simulated: true,
            accuracyM: 3,
            lastKnown: LatLonDto(lat: 2, lon: 2),
            lastKnownAgeS: 9,
          ),
        ],
        causes: [],
        sounding: false,
        elapsedS: 0,
        tickSeq: 0,
        restored: false,
        simulatorNote: false,
      );
      api.moveMobMark('m', const LatLonDto(lat: 3, lon: 3));
      final m = api.mob.marks.single;
      expect(m.pos, const LatLonDto(lat: 3, lon: 3));
      expect(m.filledLateS, 7);
      expect(m.lastKnown, const LatLonDto(lat: 2, lon: 2));
      expect(m.lastKnownAgeS, 9);
      expect(m.accuracyM, 3);
      expect(m.simulated, isTrue);
    });

    test('undo_mob_move_takes_back_the_last_move_only_once', () {
      api.markMob();
      final id = api.mob.marks.single.id;
      final before = api.mob.marks.single;
      // Placed by hand from pending, then moved.
      api.moveMobMark(id, const LatLonDto(lat: 3, lon: 3));
      final placed = api.mob.marks.single;
      expect(before.pos, isNull);
      api.moveMobMark(id, const LatLonDto(lat: 4, lon: 4));
      api.undoMobMove(id);
      expect(api.mob.marks.single, placed);
      api.undoMobMove(id);
      expect(api.mob.marks.single, before);
      expect(() => api.undoMobMove(id), throwsA(isA<BridgeError>()));
      expect(() => api.undoMobMove('nope'), throwsA(isA<BridgeError>()));
    });

    test('mark_mob_while_active_unacknowledges_press_and_sounds', () {
      api.mob = _mob(
        sounding: false,
        causes: const [
          MobCauseDto(kind: MobCauseKind.press, acknowledged: true),
          MobCauseDto(kind: MobCauseKind.gpsLost, acknowledged: true),
        ],
      );
      api.markMob();
      expect(api.mob.sounding, isTrue);
      final press = api.mob.causes.firstWhere(
        (c) => c.kind == MobCauseKind.press,
      );
      expect(press.acknowledged, isFalse);
      final gps = api.mob.causes.firstWhere(
        (c) => c.kind == MobCauseKind.gpsLost,
      );
      expect(gps.acknowledged, isTrue, reason: 'other causes stay as they are');
    });
  });
}

KeyEvent _down(LogicalKeyboardKey k) => KeyDownEvent(
  physicalKey: PhysicalKeyboardKey.space,
  logicalKey: k,
  timeStamp: Duration.zero,
);
KeyEvent _up(LogicalKeyboardKey k) => KeyUpEvent(
  physicalKey: PhysicalKeyboardKey.space,
  logicalKey: k,
  timeStamp: Duration.zero,
);
KeyEvent _repeat(LogicalKeyboardKey k) => KeyRepeatEvent(
  physicalKey: PhysicalKeyboardKey.space,
  logicalKey: k,
  timeStamp: Duration.zero,
);

/// An engine that throws on every MOB read.
class _ThrowingApi extends FakeEngineApi {
  @override
  MobStateDto mobState() => throw StateError('no mob state');
  @override
  String? mobRestoreError() => throw StateError('no restore error');
}
