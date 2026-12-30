// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/alarm_service.dart';
import 'package:flutter/foundation.dart' show setEquals;
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:dhruva_fakes/fake_alarm.dart';

/// The calls without repeats of the same set in a row (the hub tells the
/// service again after a start).
List<Set<AlarmKind>> _collapse(List<Set<AlarmKind>> calls) => [
  for (var i = 0; i < calls.length; i++)
    if (i == 0 || !setEquals(calls[i], calls[i - 1])) calls[i],
];

void main() {
  late FakeAlarmService service;
  late FakeAlarmPlayer player;
  late AlarmHub hub;

  setUp(() {
    service = FakeAlarmService();
    player = FakeAlarmPlayer();
    hub = AlarmHub(service: service, player: player);
  });
  tearDown(() => hub.dispose());

  test('keep_gps_starts_and_stops_service', () async {
    hub.setKeepGps(recording: true, following: false);
    await pumpEventQueue();
    expect(service.running, isTrue);
    expect(service.starts, 1);
    expect(service.gpsKept.last, (recording: true, following: false));
    expect(service.watching.last, isEmpty, reason: 'no alarm kind');

    hub.setKeepGps(recording: true, following: true);
    await pumpEventQueue();
    expect(service.starts, 1, reason: 'the same service');
    expect(service.gpsKept.last, (recording: true, following: true));

    hub.setKeepGps(recording: false, following: false);
    await pumpEventQueue();
    expect(service.running, isFalse);
    expect(service.stops, 1);
  });

  test('alarm_and_gps_share_one_service', () async {
    hub.setActive(AlarmKind.mob, true);
    hub.setKeepGps(recording: true, following: false); // MOB's own track
    await pumpEventQueue();
    expect(service.starts, 1);
    hub.setActive(AlarmKind.mob, false);
    await pumpEventQueue();
    expect(service.running, isTrue, reason: 'the track still records');
    expect(service.stops, 0);
    expect(service.watching.last, isEmpty);
    expect(service.gpsKept.last, (recording: true, following: false));
    hub.setKeepGps(recording: false, following: false);
    await pumpEventQueue();
    expect(service.running, isFalse);
    expect(service.starts, 1, reason: 'never a second service');
    expect(service.stops, 1);
  });

  test('gps_joining_a_running_alarm_service_starts_nothing_new', () async {
    hub.setActive(AlarmKind.anchor, true);
    await pumpEventQueue();
    hub.setKeepGps(recording: true, following: false);
    await pumpEventQueue();
    expect(service.starts, 1);
    hub.setActive(AlarmKind.anchor, false);
    await pumpEventQueue();
    expect(service.running, isTrue);
    expect(service.watching.last, isEmpty);
  });

  test('a_settings_change_the_service_cannot_make_is_told', () async {
    // Failure path: a MOB watch that did not get its options is not
    // protected in the background; the crew must see it.
    hub.setKeepGps(recording: true, following: false);
    await pumpEventQueue();
    service.failWatching = const ServiceChangeFailed('could not change');
    var told = 0;
    hub.addListener(() => told++);
    hub.setActive(AlarmKind.mob, true);
    await pumpEventQueue();
    expect(hub.serviceError, 'could not change');
    expect(told, greaterThan(0));
    // A later call that works clears it.
    service.failWatching = null;
    hub.setKeepGps(recording: true, following: true);
    await pumpEventQueue();
    expect(hub.serviceError, isNull);
  });

  test('mob_joining_a_gps_only_service_still_has_the_sound_warning', () async {
    // The sound and permission checks run when the service starts, so they
    // must run for a track too: an alarm kind may join later.
    player.soundWarning = noSoundPlayerText;
    hub.setKeepGps(recording: true, following: false);
    await pumpEventQueue();
    expect(service.starts, 1);
    expect(player.checks, 1);
    expect(service.permissionRequests, 1);
    hub.setActive(AlarmKind.mob, true);
    await pumpEventQueue();
    expect(service.starts, 1, reason: 'the same service');
    expect(hub.soundPlayerWarning, noSoundPlayerText);
  });

  test('keep_gps_that_fails_to_start_is_told', () async {
    // Failure path: the service must not start; the hub says why.
    service.startError = 'refused';
    hub.setKeepGps(recording: true, following: false);
    await pumpEventQueue();
    expect(hub.serviceError, 'refused');
    expect(service.running, isFalse);
  });

  test('anchor_disarmed_during_mob_keeps_service_up', () async {
    hub.setActive(AlarmKind.anchor, true);
    hub.setActive(AlarmKind.mob, true);
    await pumpEventQueue();
    expect(service.running, isTrue);
    hub.setActive(AlarmKind.anchor, false);
    await pumpEventQueue();
    expect(service.running, isTrue);
    expect(service.stops, 0);
    expect(service.starts, 1);
  });

  test('mob_clear_with_anchor_armed_keeps_service_up', () async {
    hub.setActive(AlarmKind.anchor, true);
    hub.setActive(AlarmKind.mob, true);
    await pumpEventQueue();
    hub.setActive(AlarmKind.mob, false);
    await pumpEventQueue();
    expect(service.running, isTrue);
    expect(service.stops, 0);
  });

  test('service_stops_when_last_kind_goes', () async {
    hub.setActive(AlarmKind.anchor, true);
    hub.setActive(AlarmKind.mob, true);
    await pumpEventQueue();
    hub.setActive(AlarmKind.anchor, false);
    await pumpEventQueue();
    expect(service.stops, 0);
    hub.setActive(AlarmKind.mob, false);
    await pumpEventQueue();
    expect(service.running, isFalse);
    expect(service.stops, 1);
  });

  test('anchor_stop_while_mob_sounds_leaves_mob_sound_on', () async {
    await hub.sound(AlarmKind.anchor, 'ANCHOR DRAGGING');
    await hub.sound(AlarmKind.mob, 'MAN OVERBOARD');
    expect(service.alarmUp, {AlarmKind.anchor, AlarmKind.mob});

    await hub.silence(AlarmKind.anchor);

    expect(player.stops, 0, reason: 'MOB still needs the sound');
    expect(player.playing, isTrue);
    expect(hub.holds(AlarmKind.anchor), isFalse);
    expect(hub.holds(AlarmKind.mob), isTrue);
    expect(service.alarmUp, {AlarmKind.mob}, reason: 'only anchor cleared');
  });

  test('mob_stop_while_anchor_sounds_leaves_anchor_sound_on', () async {
    await hub.sound(AlarmKind.anchor, 'ANCHOR DRAGGING');
    await hub.sound(AlarmKind.mob, 'MAN OVERBOARD');
    await hub.silence(AlarmKind.mob);
    expect(player.stops, 0);
    expect(player.playing, isTrue);
    expect(service.alarmUp, {AlarmKind.anchor});
  });

  test('silence_last_holder_stops_the_player', () async {
    await hub.sound(AlarmKind.anchor, 'x');
    await hub.silence(AlarmKind.anchor);
    expect(player.stops, 1);
    expect(player.playing, isFalse);
    expect(hub.holds(AlarmKind.anchor), isFalse);
    expect(service.alarmUp, isEmpty);
  });

  test('silence_last_holder_stop_fails_throws', () async {
    await hub.sound(AlarmKind.mob, 'x');
    player.failStop = StateError('player hung');
    await expectLater(hub.silence(AlarmKind.mob), throwsStateError);
    expect(hub.holds(AlarmKind.mob), isFalse);
  });

  testWidgets('silence_that_never_answers_times_out_and_throws', (
    tester,
  ) async {
    await hub.sound(AlarmKind.anchor, 'x');
    player.holdStop = Completer<void>(); // never completes
    final result = expectLater(
      hub.silence(AlarmKind.anchor),
      throwsA(isA<TimeoutException>()),
    );
    await tester.pump(playerCallTimeout + const Duration(seconds: 1));
    await result;
    expect(hub.holds(AlarmKind.anchor), isFalse);
  });

  test('silence_without_a_hold_still_tries_to_stop_a_stuck_sound', () async {
    // A Stop that failed earlier left the sound maybe on; the retry must
    // reach the player although the kind holds nothing now.
    await hub.sound(AlarmKind.anchor, 'x');
    player.failStop = StateError('hung');
    await expectLater(hub.silence(AlarmKind.anchor), throwsStateError);
    player.failStop = null;
    await hub.silence(AlarmKind.anchor);
    expect(player.stops, 2);
    expect(player.playing, isFalse);
  });

  test('kind_taking_the_sound_during_an_inflight_stop_keeps_it', () async {
    // MOB takes the sound while anchor's failing stop is in flight: the
    // stop was not needed any more, so anchor's silence returns normally
    // and MOB's sound is played again.
    await hub.sound(AlarmKind.anchor, 'x');
    final hold = player.holdStop = Completer<void>();
    final silencing = hub.silence(AlarmKind.anchor);
    await pumpEventQueue();
    await hub.sound(AlarmKind.mob, 'MAN OVERBOARD');
    player.holdStop = null;
    hold.complete();
    await silencing;
    expect(hub.holds(AlarmKind.mob), isTrue);
    expect(player.playing, isTrue);
    expect(player.plays, 2);
    expect(service.alarmUp, contains(AlarmKind.mob));
  });

  test(
    'failed_inflight_stop_after_other_kind_took_the_sound_is_not_needed',
    () async {
      await hub.sound(AlarmKind.anchor, 'x');
      final hold = player.holdStop = Completer<void>();
      final silencing = hub.silence(AlarmKind.anchor);
      await pumpEventQueue();
      await hub.sound(AlarmKind.mob, 'MAN OVERBOARD');
      player.holdStop = null;
      // The stop that was in flight now fails; MOB wants the sound on and
      // has asked for it again, so anchor's silence returns normally.
      hold.completeError(StateError('late failure'));
      await silencing;
      expect(hub.holds(AlarmKind.mob), isTrue);
      expect(player.playing, isTrue);
      expect(service.alarmUp, {AlarmKind.mob});
    },
  );

  test('sound_after_failed_stop_plays_again', () async {
    await hub.sound(AlarmKind.anchor, 'x');
    player.failStop = StateError('hung');
    await expectLater(hub.silence(AlarmKind.anchor), throwsStateError);
    expect(player.plays, 1);
    player.failStop = null;
    await hub.sound(AlarmKind.anchor, 'x');
    expect(player.plays, 2);
    expect(hub.holds(AlarmKind.anchor), isTrue);
    expect(player.playing, isTrue);
  });

  test('sound_shows_the_notification_once_per_reason', () async {
    await hub.sound(AlarmKind.anchor, 'A');
    await hub.sound(AlarmKind.anchor, 'A'); // e.g. after an interrupt
    expect(service.shown, [(AlarmKind.anchor, 'A')]);
    expect(player.plays, 2, reason: 'the player is asked each time');
    hub.updateAlarm(AlarmKind.anchor, 'B');
    expect(service.shown.last, (AlarmKind.anchor, 'B'));
  });

  test('update_alarm_ignored_when_kind_does_not_hold', () async {
    hub.updateAlarm(AlarmKind.mob, 'B');
    expect(service.shown, isEmpty);
  });

  test('sound_play_failure_throws_but_keeps_the_hold', () async {
    player.failPlay = StateError('no sound');
    await expectLater(hub.sound(AlarmKind.mob, 'x'), throwsStateError);
    expect(hub.holds(AlarmKind.mob), isTrue);
  });

  test('interrupted_is_forwarded_from_the_player', () async {
    var n = 0;
    final sub = hub.interrupted.listen((_) => n++);
    player.interrupt();
    await pumpEventQueue();
    expect(n, 1);
    await sub.cancel();
  });

  test('set_watching_sends_kinds_in_order', () async {
    hub.setActive(AlarmKind.anchor, true);
    hub.setActive(AlarmKind.mob, true);
    await pumpEventQueue();
    expect(_collapse(service.watching), [
      {AlarmKind.anchor},
      {AlarmKind.anchor, AlarmKind.mob},
    ]);
    hub.setActive(AlarmKind.anchor, false);
    hub.setActive(AlarmKind.anchor, false); // no change: not sent again
    await pumpEventQueue();
    expect(service.watching.last, {AlarmKind.mob});
    expect(_collapse(service.watching), hasLength(3));
  });

  test('start_failure_is_told_and_not_retried_on_every_change', () async {
    service.startError = 'no service';
    hub.setActive(AlarmKind.mob, true);
    await pumpEventQueue();
    expect(hub.serviceError, 'no service');
    hub.setActive(AlarmKind.anchor, true);
    await pumpEventQueue();
    expect(service.starts, 1);
  });

  test('anchor_stop_keeps_mob_over_lock_screen', () async {
    await hub.showOverLockScreen(AlarmKind.anchor, true);
    await hub.showOverLockScreen(AlarmKind.mob, true);
    await hub.showOverLockScreen(AlarmKind.anchor, false);
    expect(service.lockScreen, [true], reason: 'MOB still wants it');
    await hub.showOverLockScreen(AlarmKind.mob, false);
    expect(service.lockScreen, [true, false]);
  });

  test('lock_screen_off_for_a_kind_that_never_asked_changes_nothing', () async {
    await hub.showOverLockScreen(AlarmKind.anchor, false);
    expect(service.lockScreen, isEmpty);
  });

  test(
    'service_stays_up_while_a_kind_holds_the_sound_after_set_inactive',
    () async {
      hub.setActive(AlarmKind.mob, true);
      await hub.sound(AlarmKind.mob, 'MAN OVERBOARD');
      await pumpEventQueue();
      hub.setActive(AlarmKind.mob, false);
      await pumpEventQueue();
      expect(service.running, isTrue);
      expect(service.stops, 0);
      await hub.silence(AlarmKind.mob);
      await pumpEventQueue();
      expect(service.running, isFalse);
      expect(service.stops, 1);
    },
  );

  test('a_sound_alone_starts_the_service', () async {
    await hub.sound(AlarmKind.anchor, 'x');
    await pumpEventQueue();
    expect(service.running, isTrue);
  });

  test('watching_is_sent_again_after_the_service_started', () async {
    // A restarted service keeps its old title; the real service updates
    // it when told what is watched, so it must be told after the start.
    hub.setActive(AlarmKind.mob, true);
    await pumpEventQueue();
    final start = service.events.indexOf('start');
    expect(start, isNonNegative);
    expect(service.events.sublist(start), contains('watching:mob'));
    expect(service.events.last, 'watching:mob');
  });

  test('a_failing_notification_never_skips_the_sound', () async {
    service.failShow = StateError('no notification');
    await hub.sound(AlarmKind.mob, 'x');
    expect(player.playing, isTrue);
  });

  test('play_is_asked_before_the_notification_is_shown', () async {
    var playsWhenShown = -1;
    service.onShow = () => playsWhenShown = player.plays;
    await hub.sound(AlarmKind.mob, 'x');
    expect(playsWhenShown, 1);
  });

  test('mob_watchdog_uses_its_own_channel', () {
    expect(
      watchdogDetailsFor({AlarmKind.mob}).channelId,
      'mob_watch_stopped_v1',
    );
    expect(
      watchdogDetailsFor({AlarmKind.mob, AlarmKind.anchor}).channelId,
      'mob_watch_stopped_v1',
    );
    expect(
      watchdogDetailsFor({AlarmKind.anchor}).channelId,
      'anchor_watch_stopped',
    );
    expect(watchdogDetailsFor(const {}).channelId, 'anchor_watch_stopped');
    final d = watchdogDetailsFor({AlarmKind.mob});
    expect(d.channelName, 'MOB watch stopped');
    expect(d.fullScreenIntent, isFalse, reason: '#80: no full-screen intent');
    expect(d.additionalFlags, [4]);
    expect(d.audioAttributesUsage, AudioAttributesUsage.alarm);
  });

  test('watchdog_text_for_mob', () {
    expect(
      watchdogText({AlarmKind.mob}).title,
      'MOB WATCH STOPPED — open Dhruva',
    );
    expect(
      watchdogText({AlarmKind.mob, AlarmKind.anchor}).title,
      'MOB WATCH STOPPED — open Dhruva',
    );
    final anchor = watchdogText({AlarmKind.anchor});
    expect(anchor.title, 'ANCHOR WATCH STOPPED');
    expect(
      anchor.body,
      'Dhruva is no longer watching the anchor. Open Dhruva now.',
    );
    // Nothing known (a heartbeat from an older build): the anchor text.
    expect(watchdogText(const {}).title, 'ANCHOR WATCH STOPPED');
  });

  test('persistent_notification_text_for_each_set', () {
    expect(watchingTitle({AlarmKind.anchor}), 'Anchor watch on');
    expect(watchingTitle({AlarmKind.mob}), 'MOB watch on');
    expect(
      watchingTitle({AlarmKind.mob, AlarmKind.anchor}),
      'MOB and anchor watch on',
    );
  });

  test('heartbeat_carries_the_kinds_and_parses_back', () {
    final msg = heartbeatMessage({AlarmKind.mob, AlarmKind.anchor});
    expect(msg, {
      'beat': true,
      'kinds': ['anchor', 'mob'],
    });
    expect(parseHeartbeat(msg), {AlarmKind.anchor, AlarmKind.mob});
    expect(parseHeartbeat('heartbeat'), isNull, reason: 'not a beat any more');
    expect(
      parseHeartbeat({
        'beat': true,
        'kinds': ['x'],
      }),
      isEmpty,
    );
  });

  test('mob_alarm_notification_uses_its_own_channel_and_id', () {
    final a = alarmNotificationFor(AlarmKind.anchor, 'drag');
    final m = alarmNotificationFor(AlarmKind.mob, 'boat 40 m away');
    expect(a.id, 4101);
    expect(a.title, 'ANCHOR ALARM');
    expect(a.body, 'drag');
    expect(a.details.channelId, 'anchor_alarm_v2');
    expect(m.id, 4103);
    expect(m.title, 'MAN OVERBOARD');
    expect(m.body, 'boat 40 m away');
    expect(m.details.channelId, 'mob_alarm_v1');
    expect(m.details.channelName, 'Man overboard');
    expect(m.details.fullScreenIntent, isFalse);
    expect(m.details.playSound, isTrue);
    expect(m.details.additionalFlags, [4]);
    expect(
      (m.details.sound as RawResourceAndroidNotificationSound).sound,
      'anchor_alarm',
    );
    expect(m.details.audioAttributesUsage, AudioAttributesUsage.alarm);
  });

  test('service_start_texts_do_not_say_anchor', () async {
    // The service also runs for a MOB: its texts name neither watch.
    expect(serviceStartTimeoutText.toLowerCase(), isNot(contains('anchor')));
    service.failStart = StateError('boom');
    hub.setActive(AlarmKind.mob, true);
    await pumpEventQueue();
    expect(
      hub.serviceError,
      'The alarm service could not start. '
      'Keep Dhruva open with the screen on.',
    );
    expect(hub.serviceError!.toLowerCase(), isNot(contains('anchor')));
  });

  test('lock_screen_failure_is_retried_by_the_next_call', () async {
    service.failLockScreen = StateError('no flag');
    await expectLater(
      hub.showOverLockScreen(AlarmKind.mob, true),
      throwsStateError,
    );
    service.failLockScreen = null;
    await hub.showOverLockScreen(AlarmKind.mob, true);
    expect(service.lockScreen, [true]);
  });

  // Issue #80: no full-screen intents (Play keeps them for alarm-clock and
  // calling apps). The alarm notifications sound and carry a Stop.
  test('alarm_notifications_work_without_full_screen', () {
    for (final kind in AlarmKind.values) {
      final d = alarmNotificationFor(kind, 'why').details;
      expect(d.fullScreenIntent, isFalse, reason: kind.name);
      expect(d.importance, Importance.max, reason: kind.name);
      expect(d.priority, Priority.max, reason: kind.name);
      expect(d.category, AndroidNotificationCategory.alarm, reason: kind.name);
      expect(d.playSound, isTrue, reason: kind.name);
      expect(d.audioAttributesUsage, AudioAttributesUsage.alarm);
      expect(d.channelBypassDnd, isTrue, reason: kind.name);
      expect(d.additionalFlags, [4], reason: 'insistent: ${kind.name}');
      final stop = d.actions!.single;
      expect(stop.id, stopActionId);
      expect(
        stop.title,
        kind == AlarmKind.mob ? 'Silence' : 'Stop',
        reason: kind.name,
      );
      expect(stop.showsUserInterface, isTrue, reason: 'opens the alarm');
      expect(
        stop.cancelNotification,
        isFalse,
        reason: 'a Stop that fails must leave the alarm up',
      );
    }
  });

  test('mob_alarm_sounds_and_notifies_without_full_screen', () async {
    hub.setActive(AlarmKind.mob, true);
    await pumpEventQueue();
    await hub.sound(AlarmKind.mob, 'Man overboard');
    await pumpEventQueue();
    expect(player.plays, 1);
    expect(player.playing, isTrue);
    expect(service.shown, [(AlarmKind.mob, 'Man overboard')]);
  });

  test('recheck_warnings_clears_notification_warning', () async {
    service.notificationWarning = notificationsOffText;
    hub.setActive(AlarmKind.mob, true);
    await pumpEventQueue();
    var told = 0;
    hub.addListener(() => told++);
    service.notificationWarning = null; // turned on in the system settings
    await hub.recheckWarnings();
    expect(hub.notificationWarning, isNull);
    expect(told, 1);
  });

  test('recheck_warnings_with_nothing_on_does_nothing', () async {
    service.notificationWarning = notificationsOffText;
    await hub.recheckWarnings();
    expect(hub.notificationWarning, isNull);
  });

  test('stop_taps_on_a_notification_reach_the_hub', () async {
    final taps = <AlarmKind>[];
    final sub = hub.stopTaps.listen(taps.add);
    addTearDown(sub.cancel);
    service.tapStop(AlarmKind.mob);
    service.tapStop(AlarmKind.anchor);
    await pumpEventQueue();
    expect(taps, [AlarmKind.mob, AlarmKind.anchor]);
  });

  // Issue #79: the platform keeps a copy of what is watched, so it can
  // sound when the app is gone. At start-up it is told what is on now,
  // even when nothing is, so an old copy does not raise a false alarm.
  test('confirm_watching_tells_the_service_even_with_nothing_on', () async {
    hub.confirmWatching();
    await pumpEventQueue();
    expect(service.watching, [<AlarmKind>{}]);
    hub.setActive(AlarmKind.anchor, true);
    hub.confirmWatching();
    await pumpEventQueue();
    expect(service.watching.last, {AlarmKind.anchor});
  });

  // Issue #79: a start refused (e.g. the app was opened behind the lock
  // screen) is tried again when the app comes to the front.
  test('recheck_warnings_retries_a_failed_service_start', () async {
    service.startError = 'refused';
    hub.setActive(AlarmKind.anchor, true);
    await pumpEventQueue();
    expect(hub.serviceError, 'refused');
    expect(service.starts, 1);
    service.startError = null;
    await hub.recheckWarnings();
    await pumpEventQueue();
    expect(service.starts, 2);
    expect(service.running, isTrue);
    expect(hub.serviceError, isNull);
  });

  test('recheck_warnings_does_not_restart_a_running_service', () async {
    hub.setActive(AlarmKind.anchor, true);
    await pumpEventQueue();
    await hub.recheckWarnings();
    await pumpEventQueue();
    expect(service.starts, 1);
  });
}
