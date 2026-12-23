// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/alarm/alarm_hub.dart' show AlarmKind;
import 'package:dhruva/anchor/alarm_service.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('android_service_sets_lock_screen_over_channel', () async {
    final calls = <MethodCall>[];
    const channel = MethodChannel('org.dhruvanav.dhruva/alarm_volume');
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call);
      return null;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));

    final s = AndroidAlarmService();
    await s.showOverLockScreen(true);
    await s.showOverLockScreen(false);
    expect(calls.map((c) => (c.method, c.arguments)), [
      ('showOverLockScreen', true),
      ('showOverLockScreen', false),
    ]);
  });

  // Final review: the watchdog times heartbeats on a monotonic clock, so
  // a wall-clock change can neither raise nor hide the warning.
  test('heartbeat_monitor_is_overdue_after_30_s_without_a_beat', () {
    var now = Duration.zero;
    final m = HeartbeatMonitor(elapsed: () => now);
    now = const Duration(seconds: 29);
    expect(m.overdue, isFalse);
    now = const Duration(seconds: 30);
    expect(m.overdue, isTrue);
    m.beat();
    expect(m.overdue, isFalse);
    now = const Duration(seconds: 59);
    expect(m.overdue, isFalse);
    now = const Duration(seconds: 60);
    expect(m.overdue, isTrue);
  });

  test('heartbeat_monitor_uses_a_stopwatch_by_default', () {
    expect(HeartbeatMonitor().overdue, isFalse);
  });

  group('android channel', () {
    const channel = MethodChannel('org.dhruvanav.dhruva/alarm_volume');
    late List<MethodCall> calls;
    Object? Function(MethodCall call)? answer;

    setUp(() {
      calls = [];
      answer = null;
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(channel, (call) async {
            calls.add(call);
            return answer?.call(call);
          });
    });
    tearDown(
      () => TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(channel, null),
    );

    // Issue #80.
    test('full_screen_allowed_is_no_problem', () async {
      answer = (_) => true;
      expect(await AndroidAlarmService().fullScreenProblem(), isNull);
      expect(calls.single.method, 'canUseFullScreenIntent');
    });

    test('full_screen_refused_is_a_warning', () async {
      answer = (_) => false;
      expect(
        await AndroidAlarmService().fullScreenProblem(),
        fullScreenOffText,
      );
    });

    test('full_screen_check_that_fails_is_a_warning', () async {
      answer = (_) => throw PlatformException(code: 'x');
      expect(
        await AndroidAlarmService().fullScreenProblem(),
        fullScreenOffText,
      );
    });

    test('open_full_screen_settings_over_channel', () async {
      await AndroidAlarmService().openFullScreenSettings();
      expect(calls.single.method, 'openFullScreenIntentSettings');
    });

    // Issue #79: the copy of what is watched is written even before the
    // service runs, and cleared by a stop.
    test('set_watching_writes_the_watch_guard', () async {
      final s = AndroidAlarmService();
      await s.setWatching({AlarmKind.mob, AlarmKind.anchor});
      await s.setWatching({});
      expect(calls.map((c) => c.method), ['setWatchGuard', 'setWatchGuard']);
      expect(calls[0].arguments, ['anchor', 'mob']);
      expect(calls[1].arguments, isEmpty);
    });

    test('stop_clears_the_watch_guard', () async {
      await AndroidAlarmService().stop();
      expect(calls.first.method, 'setWatchGuard');
      expect(calls.first.arguments, isEmpty);
    });

    // Issue #79 failure path: notification 4102 is also the "Tap to
    // resume" alarm. A start that fails must leave it sounding.
    group('start', () {
      const fgt = MethodChannel('flutter_foreground_task/methods');
      const notes = MethodChannel('dexterous.com/flutter/local_notifications');
      late List<MethodCall> noteCalls;
      late bool startFails;
      late bool running;

      setUp(() {
        noteCalls = [];
        startFails = false;
        running = false;
        final m =
            TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
        m.setMockMethodCallHandler(fgt, (call) async {
          switch (call.method) {
            case 'isRunningService':
              return running;
            case 'startService':
              if (startFails) {
                throw PlatformException(code: 'refused');
              }
              running = true;
              return null;
            default:
              return null;
          }
        });
        m.setMockMethodCallHandler(notes, (call) async {
          noteCalls.add(call);
          return call.method == 'initialize' ? true : null;
        });
      });
      tearDown(() {
        final m =
            TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
        m.setMockMethodCallHandler(fgt, null);
        m.setMockMethodCallHandler(notes, null);
      });

      bool cancelled4102() => noteCalls.any(
        (c) =>
            c.method == 'cancel' &&
            (c.arguments == 4102 ||
                (c.arguments is Map && (c.arguments as Map)['id'] == 4102)),
      );

      test('failed_start_leaves_the_resume_alarm_up', () async {
        startFails = true;
        final s = AndroidAlarmService();
        expect(await s.start(), isNotNull);
        expect(cancelled4102(), isFalse);
        await s.stop(); // timers
      });

      test('started_service_clears_the_resume_alarm', () async {
        final s = AndroidAlarmService();
        expect(await s.start(), isNull);
        expect(cancelled4102(), isTrue);
        await s.stop();
      });
    });

    test('watch_guard_that_fails_does_not_throw', () async {
      answer = (_) => throw PlatformException(code: 'x');
      await AndroidAlarmService().setWatching({AlarmKind.anchor});
    });
  });

  test('stop_tap_kind_reads_the_alarm_notification_ids', () {
    NotificationResponse tap(int? id, String? action) => NotificationResponse(
      notificationResponseType: action == null
          ? NotificationResponseType.selectedNotification
          : NotificationResponseType.selectedNotificationAction,
      id: id,
      actionId: action,
    );
    expect(
      stopTapKind(tap(alarmNotificationFor(AlarmKind.anchor, '').id, 'stop')),
      AlarmKind.anchor,
    );
    expect(
      stopTapKind(tap(alarmNotificationFor(AlarmKind.mob, '').id, 'stop')),
      AlarmKind.mob,
    );
    expect(stopTapKind(tap(4101, null)), isNull, reason: 'a tap, not Stop');
    expect(stopTapKind(tap(4100, 'stop')), isNull);
    expect(stopTapKind(tap(null, 'stop')), isNull);
  });
}
