// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/alarm/alarm_hub.dart' show AlarmKind;
import 'package:dhruva/anchor/alarm_service.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter/services.dart';
import 'package:flutter_foreground_task/flutter_foreground_task.dart'
    show FlutterForegroundTask;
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
    List<Object?> guardWrites() => [
      for (final c in calls)
        if (c.method == 'setWatchGuard') c.arguments,
    ];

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
      late List<String> fgtCalls;
      late List<Map<Object?, Object?>> optionUpdates;
      late bool failUpdate;
      late bool failRestart;
      Completer<void>? holdStartService;
      Completer<void>? holdRestart;

      /// What the native service keeps in its preferences: like the plugin
      /// (ForegroundTaskOptions.updateData), an update or start that leaves
      /// out a key removes it (stopWithTask).
      late Map<String, Object?> native;

      void writeNative(Map<Object?, Object?> args) {
        for (final k in ['allowWakeLock', 'allowAutoRestart']) {
          if (args[k] != null) native[k] = args[k];
        }
        if (args['stopWithTask'] != null) {
          native['stopWithTask'] = args['stopWithTask'];
        } else {
          native.remove('stopWithTask');
        }
      }

      setUp(() {
        noteCalls = [];
        fgtCalls = [];
        optionUpdates = [];
        failUpdate = false;
        failRestart = false;
        holdStartService = null;
        holdRestart = null;
        native = {};
        startFails = false;
        running = false;
        final m =
            TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
        m.setMockMethodCallHandler(fgt, (call) async {
          fgtCalls.add(call.method);
          // updateService with options is what reaches the native service.
          if (call.method == 'updateService') {
            final args = call.arguments as Map<Object?, Object?>;
            if (failUpdate) throw PlatformException(code: 'refused');
            // A mode change sends options alone; notification updates carry
            // them along with the text.
            if (args['notificationContentTitle'] == null) {
              optionUpdates.add(args);
            }
            writeNative(args);
          }
          if (call.method == 'startService') {
            writeNative(call.arguments as Map<Object?, Object?>);
          }
          if (call.method == 'restartService') {
            final hold = holdRestart;
            holdRestart = null; // held once
            if (hold != null) await hold.future;
            if (failRestart) throw PlatformException(code: 'refused');
          }
          switch (call.method) {
            case 'isRunningService':
              return running;
            case 'stopService':
              running = false;
              return null;
            case 'startService':
              final hold = holdStartService;
              if (hold != null) await hold.future;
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

      bool shown4102() => noteCalls.any((c) => c.method == 'show');

      group('GPS only', () {
        test('gps_only_uses_no_wake_lock_and_stops_with_task', () async {
          final s = AndroidAlarmService();
          await s.setWatching({}, recording: true);
          expect(await s.start(), isNull);
          final o = FlutterForegroundTask.foregroundTaskOptions!;
          expect(o.allowWakeLock, isFalse);
          expect(o.stopWithTask, isTrue);
          expect(o.allowAutoRestart, isFalse);
          await s.stop();
        });

        test('alarm_kind_uses_wake_lock_and_survives_the_task', () async {
          final s = AndroidAlarmService();
          await s.setWatching({AlarmKind.mob});
          expect(await s.start(), isNull);
          final o = FlutterForegroundTask.foregroundTaskOptions!;
          expect(o.allowWakeLock, isTrue);
          expect(o.stopWithTask, isFalse);
          expect(o.allowAutoRestart, isTrue);
          await s.stop();
        });

        test('mob_joins_gps_only_restarts_with_alarm_options', () async {
          final s = AndroidAlarmService();
          await s.setWatching({}, recording: true);
          await s.start();
          expect(fgtCalls, isNot(contains('restartService')));
          await s.setWatching({AlarmKind.mob}, recording: true);
          expect(fgtCalls, contains('restartService'));
          final o = FlutterForegroundTask.foregroundTaskOptions!;
          expect(o.allowWakeLock, isTrue);
          expect(o.stopWithTask, isFalse);
          expect(o.allowAutoRestart, isTrue);
          // The native service reads its options from updateService.
          expect(optionUpdates, hasLength(1));
          expect(optionUpdates.single['allowWakeLock'], isTrue);
          expect(optionUpdates.single['allowAutoRestart'], isTrue);
          expect(optionUpdates.single['stopWithTask'], isFalse);
          expect(
            fgtCalls.lastIndexOf('restartService'),
            greaterThan(fgtCalls.indexOf('updateService')),
            reason: 'options first, then the restart',
          );
          await s.stop();
        });

        test('last_alarm_kind_leaving_goes_back_to_gps_only', () async {
          final s = AndroidAlarmService();
          await s.setWatching({AlarmKind.anchor}, recording: true);
          await s.start();
          fgtCalls.clear();
          await s.setWatching({}, recording: true);
          expect(fgtCalls, contains('restartService'));
          final o = FlutterForegroundTask.foregroundTaskOptions!;
          expect(o.allowWakeLock, isFalse);
          expect(o.stopWithTask, isTrue);
          expect(o.allowAutoRestart, isFalse);
          expect(optionUpdates, hasLength(1));
          expect(optionUpdates.single['allowWakeLock'], isFalse);
          expect(optionUpdates.single['allowAutoRestart'], isFalse);
          expect(optionUpdates.single['stopWithTask'], isTrue);
          await s.stop();
        });

        test('same_mode_change_does_not_restart', () async {
          final s = AndroidAlarmService();
          await s.setWatching({}, recording: true);
          await s.start();
          await s.setWatching({}, recording: true, following: true);
          expect(fgtCalls, isNot(contains('restartService')));
          expect(optionUpdates, isEmpty);
          await s.stop();
        });

        test('notification_updates_keep_the_native_options', () async {
          // The plugin drops stopWithTask from an update that omits it.
          final s = AndroidAlarmService();
          await s.setWatching({}, recording: true);
          await s.start();
          await s.setWatching({}, recording: true, following: true);
          expect(native['stopWithTask'], isTrue, reason: 'GPS only');
          await s.setWatching({AlarmKind.mob}, recording: true);
          expect(native['stopWithTask'], isFalse);
          expect(native['allowWakeLock'], isTrue);
          await s.setWatching({AlarmKind.mob}, recording: false);
          expect(native['stopWithTask'], isFalse, reason: 'alarm mode');
          await s.stop();
        });

        test('watchdog_warning_keeps_the_alarm_options', () async {
          running = true;
          var now = Duration.zero;
          final h = WatchdogHandler(elapsed: () => now);
          h.onReceiveData(heartbeatMessage({AlarmKind.mob}));
          now = const Duration(seconds: 31);
          h.onRepeatEvent(DateTime.now());
          await pumpEventQueue();
          expect(native['stopWithTask'], isFalse);
          expect(native['allowWakeLock'], isTrue);
        });

        test('opposite_change_during_a_mode_change_is_not_lost', () async {
          // A: the last alarm kind leaves (GPS only). B: one comes back
          // while A's restart is still in flight.
          final s = AndroidAlarmService();
          await s.setWatching({AlarmKind.mob}, recording: true);
          await s.start();
          optionUpdates.clear();
          holdRestart = Completer<void>();
          final hold = holdRestart!;
          final a = s.setWatching({}, recording: true);
          await pumpEventQueue();
          final b = s.setWatching({AlarmKind.mob}, recording: true);
          await pumpEventQueue();
          hold.complete();
          await Future.wait([a, b]);
          expect(optionUpdates.first['stopWithTask'], isTrue);
          expect(optionUpdates.last['stopWithTask'], isFalse);
          expect(optionUpdates.last['allowWakeLock'], isTrue);
          expect(native['stopWithTask'], isFalse, reason: 'MOB is watched');
          expect(native['allowAutoRestart'], isTrue);
          await s.stop();
        });

        test(
          'service_left_from_an_earlier_run_gets_this_runs_options',
          () async {
            running = true; // left by an earlier run, maybe in GPS-only mode
            final s = AndroidAlarmService();
            await s.setWatching({AlarmKind.mob});
            expect(await s.start(), isNull);
            expect(optionUpdates, hasLength(1));
            expect(optionUpdates.single['allowWakeLock'], isTrue);
            expect(optionUpdates.single['allowAutoRestart'], isTrue);
            expect(optionUpdates.single['stopWithTask'], isFalse);
            expect(fgtCalls, contains('restartService'));
            await s.stop();
          },
        );

        test('alarm_joining_during_a_gps_only_start_is_applied', () async {
          final s = AndroidAlarmService();
          await s.setWatching({}, recording: true);
          holdStartService = Completer<void>();
          final starting = s.start();
          await pumpEventQueue();
          // MOB pressed while the GPS-only start is still running.
          await s.setWatching({AlarmKind.mob}, recording: true);
          expect(optionUpdates, isEmpty, reason: 'not started yet');
          holdStartService!.complete();
          expect(await starting, isNull);
          expect(optionUpdates, hasLength(1));
          expect(optionUpdates.single['allowWakeLock'], isTrue);
          expect(optionUpdates.single['stopWithTask'], isFalse);
          expect(optionUpdates.single['allowAutoRestart'], isTrue);
          expect(fgtCalls, contains('restartService'));
          await s.stop();
        });

        test('failed_mode_change_during_start_is_reported', () async {
          final s = AndroidAlarmService();
          await s.setWatching({}, recording: true);
          holdStartService = Completer<void>();
          final starting = s.start();
          await pumpEventQueue();
          await s.setWatching({AlarmKind.mob}, recording: true);
          failUpdate = true;
          holdStartService!.complete();
          expect(await starting, contains('could not change its settings'));
          await s.stop();
        });

        test('failed_mode_change_is_reported_and_tried_again', () async {
          final s = AndroidAlarmService();
          await s.setWatching({}, recording: true);
          await s.start();
          failUpdate = true;
          await expectLater(
            s.setWatching({AlarmKind.mob}, recording: true),
            throwsA(isA<ServiceChangeFailed>()),
          );
          // The next call tries the change again and now works.
          failUpdate = false;
          await s.setWatching({AlarmKind.mob}, recording: true);
          expect(optionUpdates, hasLength(1));
          expect(optionUpdates.single['stopWithTask'], isFalse);
          await s.stop();
        });

        test('failed_restart_is_reported_and_tried_again', () async {
          final s = AndroidAlarmService();
          await s.setWatching({AlarmKind.mob});
          await s.start();
          failRestart = true;
          await expectLater(
            s.setWatching({}, recording: true),
            throwsA(isA<ServiceChangeFailed>()),
          );
          failRestart = false;
          fgtCalls.clear();
          await s.setWatching({}, recording: true);
          expect(fgtCalls, contains('restartService'));
          await s.stop();
        });

        test('gps_only_start_never_writes_an_alarm_guard', () async {
          // WatchGuard (boot and restart) acts only on stored alarm kinds.
          final s = AndroidAlarmService();
          await s.setWatching({}, recording: true);
          await s.start();
          expect(guardWrites(), everyElement(isEmpty));
          await s.stop();
        });

        test('gps_only_watchdog_is_silent', () async {
          var now = Duration.zero;
          final h = WatchdogHandler(elapsed: () => now);
          h.onReceiveData(heartbeatMessage({}));
          now = const Duration(seconds: 31);
          h.onRepeatEvent(DateTime.now());
          await pumpEventQueue();
          expect(shown4102(), isFalse, reason: 'no warning for a track');
        });

        test('gps_only_service_stops_when_app_gone', () async {
          running = true;
          var now = Duration.zero;
          final h = WatchdogHandler(elapsed: () => now);
          h.onReceiveData(heartbeatMessage({}));
          now = const Duration(seconds: 31);
          h.onRepeatEvent(DateTime.now());
          await pumpEventQueue();
          expect(fgtCalls, contains('stopService'));
          expect(running, isFalse);
        });

        test('alarm_watchdog_still_warns_and_never_stops', () async {
          // Failure path: with an alarm kind watched, a dead app is
          // warned about, not silently stopped.
          running = true;
          var now = Duration.zero;
          final h = WatchdogHandler(elapsed: () => now);
          h.onReceiveData(heartbeatMessage({AlarmKind.mob}));
          now = const Duration(seconds: 31);
          h.onRepeatEvent(DateTime.now());
          await pumpEventQueue();
          expect(shown4102(), isTrue);
          expect(fgtCalls, isNot(contains('stopService')));
          expect(running, isTrue);
        });

        test('watchdog_with_no_heartbeat_yet_still_warns', () async {
          // A service restarted by Android before any heartbeat: warn.
          running = true;
          var now = Duration.zero;
          final h = WatchdogHandler(elapsed: () => now);
          now = const Duration(seconds: 31);
          h.onRepeatEvent(DateTime.now());
          await pumpEventQueue();
          expect(shown4102(), isTrue);
          expect(fgtCalls, isNot(contains('stopService')));
        });
      });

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

  test('gps_only_notification_texts', () {
    expect(watchingTitle({}, recording: true), 'Recording track');
    expect(
      watchingBody({}, recording: true),
      'Dhruva is recording your track. Tap to open.',
    );
    expect(watchingTitle({}, following: true), 'Following route');
    expect(
      watchingBody({}, following: true),
      'Dhruva is following your route. Tap to open.',
    );
    expect(
      watchingTitle({}, recording: true, following: true),
      'Recording track and following route',
    );
    expect(
      watchingBody({}, recording: true, following: true),
      'Dhruva is recording your track and following your route. '
      'Tap to open.',
    );
  });

  test('alarm_kinds_win_over_gps_texts', () {
    expect(
      watchingTitle({AlarmKind.mob}, recording: true, following: true),
      'MOB watch on',
    );
    expect(
      watchingBody({AlarmKind.anchor}, recording: true),
      'Dhruva is watching the anchor. Tap to open.',
    );
    expect(
      watchingBody({AlarmKind.mob, AlarmKind.anchor}, following: true),
      'Dhruva is watching for man overboard and the anchor. Tap to open.',
    );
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
