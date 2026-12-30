// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:io';

import 'package:dhruva/alarm/alarm_hub.dart' show AlarmKind;
import 'package:dhruva/anchor/alarm_service.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter/services.dart';
import 'package:flutter_foreground_task/flutter_foreground_task.dart'
    show FlutterForegroundTask;
import 'package:flutter_test/flutter_test.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  // The web check (for prototypes) must not change Linux or Android.
  group('alarm limitation', () {
    const desktop =
        'On this computer the alarm only sounds while Dhruva stays open. '
        'Do not close it or let the computer sleep.';

    test('android_has_no_limitation', () {
      expect(alarmLimitationFor(web: false, android: true), isNull);
    });

    test('linux_says_keep_the_app_open', () {
      expect(alarmLimitationFor(web: false, android: false), desktop);
    });

    test('web_shows_the_desktop_text', () {
      // In a browser on a phone too: the web keeps no alarm in the background.
      expect(alarmLimitationFor(web: true, android: true), desktop);
      expect(alarmLimitationFor(web: true, android: false), desktop);
    });

    test('getter_matches_this_platform', () {
      expect(alarmLimitation, Platform.isAndroid ? isNull : desktop);
    });
  });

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
      Completer<void>? holdStartService;
      Completer<void>? holdUpdate;

      /// Every stopWithTask value any start or update sent.
      late List<Object?> sentStopWithTask;

      /// What the native service keeps in its preferences: like the plugin
      /// (ForegroundTaskOptions.updateData), an update or start that leaves
      /// out a key removes it (stopWithTask).
      late Map<String, Object?> native;

      void writeNative(Map<Object?, Object?> args) {
        if (args.containsKey('stopWithTask')) {
          sentStopWithTask.add(args['stopWithTask']);
        }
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
        holdStartService = null;
        holdUpdate = null;
        sentStopWithTask = [];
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
            // A mode change is an update that changes the options the native
            // service holds; other updates repeat them with new text.
            final changes =
                args['allowAutoRestart'] != native['allowAutoRestart'];
            final held = holdUpdate;
            if (held != null && changes) {
              holdUpdate = null; // held once
              await held.future;
            }
            if (failUpdate) throw PlatformException(code: 'refused');
            if (changes) optionUpdates.add(args);
            writeNative(args);
          }
          if (call.method == 'startService') {
            writeNative(call.arguments as Map<Object?, Object?>);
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

      late Directory guardDir;
      setUp(() {
        // The watchdog's copy of the watch guard, in a scratch folder.
        guardDir = Directory(
          '${Platform.environment['HOME']}/.cache/dhruva-scratch/t6-guard',
        )..createSync(recursive: true);
        final f = File('${guardDir.path}/watch_guard_kinds');
        if (f.existsSync()) f.deleteSync();
        watchGuardFile = () async => f;
      });

      /// Wait (real time) until [done]: the guard copy is written to a real
      /// file first, so the service calls come a little later.
      Future<void> until(bool Function() done) async {
        for (var i = 0; i < 400 && !done(); i++) {
          await Future<void>.delayed(const Duration(milliseconds: 5));
        }
        expect(done(), isTrue, reason: 'gave up waiting');
      }

      bool shown4102() => noteCalls.any((c) => c.method == 'show');

      group('GPS only', () {
        test('gps_only_keeps_wake_lock_and_never_stops_with_task', () async {
          final s = AndroidAlarmService();
          await s.setWatching({}, recording: true);
          expect(await s.start(), isNull);
          final o = FlutterForegroundTask.foregroundTaskOptions!;
          expect(o.allowWakeLock, isTrue, reason: 'fixes with the screen off');
          expect(o.stopWithTask, isFalse, reason: 'it would end the service');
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

        test('mob_joins_gps_only_changes_options_without_restart', () async {
          final s = AndroidAlarmService();
          await s.setWatching({}, recording: true);
          await s.start();
          await s.setWatching({AlarmKind.mob}, recording: true);
          final o = FlutterForegroundTask.foregroundTaskOptions!;
          expect(o.allowWakeLock, isTrue);
          expect(o.stopWithTask, isFalse);
          expect(o.allowAutoRestart, isTrue);
          // The native service reads its options from updateService.
          expect(optionUpdates, hasLength(1));
          expect(optionUpdates.single['allowWakeLock'], isTrue);
          expect(optionUpdates.single['allowAutoRestart'], isTrue);
          expect(optionUpdates.single['stopWithTask'], isFalse);
          expect(native['allowAutoRestart'], isTrue);
          await s.stop();
        });

        test('last_alarm_kind_leaving_goes_back_to_gps_only', () async {
          final s = AndroidAlarmService();
          await s.setWatching({AlarmKind.anchor}, recording: true);
          await s.start();
          await s.setWatching({}, recording: true);
          final o = FlutterForegroundTask.foregroundTaskOptions!;
          expect(o.allowWakeLock, isTrue);
          expect(o.stopWithTask, isFalse, reason: 'it would end the service');
          expect(o.allowAutoRestart, isFalse);
          expect(optionUpdates, hasLength(1));
          expect(optionUpdates.single['allowWakeLock'], isTrue);
          expect(optionUpdates.single['allowAutoRestart'], isFalse);
          expect(optionUpdates.single['stopWithTask'], isFalse);
          await s.stop();
        });

        test('mode_change_never_restarts_the_service', () async {
          // The last writer wins on the native action: a restart followed
          // by a text update would become an update and skip the wake lock.
          final s = AndroidAlarmService();
          await s.setWatching({}, recording: true);
          await s.start();
          await s.setWatching({AlarmKind.mob}, recording: true); // to alarm
          await s.setWatching({}, recording: true); // and back
          expect(fgtCalls, isNot(contains('restartService')));
          expect(optionUpdates, hasLength(2));
          // The options and the notification go in one update.
          expect(optionUpdates[0]['allowAutoRestart'], isTrue);
          expect(optionUpdates[0]['notificationContentTitle'], 'MOB watch on');
          expect(optionUpdates[1]['allowAutoRestart'], isFalse);
          expect(
            optionUpdates[1]['notificationContentTitle'],
            'Recording track',
          );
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
          expect(native['stopWithTask'], isFalse, reason: 'GPS only');
          expect(native['allowAutoRestart'], isFalse);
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
          // while A's update is still in flight.
          final s = AndroidAlarmService();
          await s.setWatching({AlarmKind.mob}, recording: true);
          await s.start();
          optionUpdates.clear();
          final hold = holdUpdate = Completer<void>();
          final a = s.setWatching({}, recording: true);
          await until(() => holdUpdate == null); // A's update is held
          final b = s.setWatching({AlarmKind.mob}, recording: true);
          await pumpEventQueue();
          hold.complete();
          await Future.wait([a, b]);
          expect(optionUpdates.first['allowAutoRestart'], isFalse);
          expect(optionUpdates.last['allowAutoRestart'], isTrue);
          expect(optionUpdates.last['stopWithTask'], isFalse);
          expect(native['stopWithTask'], isFalse, reason: 'MOB is watched');
          expect(native['allowAutoRestart'], isTrue);
          await s.stop();
        });

        test('no_path_ever_sends_stop_with_task_true', () async {
          // The plugin stops a service with stopWithTask at screen-off.
          final s = AndroidAlarmService();
          await s.setWatching({}, recording: true);
          await s.start(); // GPS-only start
          await s.setWatching({}, recording: true, following: true);
          await s.setWatching({AlarmKind.mob}, recording: true); // to alarm
          await s.setWatching({AlarmKind.mob});
          await s.setWatching({}, recording: true); // back to GPS only
          failUpdate = true;
          await expectLater(
            s.setWatching({AlarmKind.anchor}, recording: true),
            throwsA(isA<ServiceChangeFailed>()),
          );
          failUpdate = false;
          await s.setWatching({AlarmKind.anchor}, recording: true);
          await s.setWatching({}, recording: true);
          failUpdate = true;
          await expectLater(
            s.setWatching({AlarmKind.mob}, recording: true),
            throwsA(isA<ServiceChangeFailed>()),
          );
          failUpdate = false;
          await s.setWatching({}, recording: true);
          await s.stop();
          expect(sentStopWithTask, isNotEmpty);
          expect(sentStopWithTask, everyElement(isFalse));
          expect(native['stopWithTask'], isNot(true));
        });

        test('restarted_gps_only_service_stops_silently', () async {
          running = true;
          var now = Duration.zero;
          final h = WatchdogHandler(
            elapsed: () => now,
            readGuard: () async => <AlarmKind>{},
          );
          now = const Duration(seconds: 31);
          h.onRepeatEvent(DateTime.now());
          await pumpEventQueue();
          expect(fgtCalls, contains('stopService'));
          expect(shown4102(), isFalse);
        });

        test('restarted_alarm_service_still_warns', () async {
          running = true;
          var now = Duration.zero;
          final h = WatchdogHandler(
            elapsed: () => now,
            readGuard: () async => {AlarmKind.mob},
          );
          now = const Duration(seconds: 31);
          h.onRepeatEvent(DateTime.now());
          await pumpEventQueue();
          expect(shown4102(), isTrue);
          expect(fgtCalls, isNot(contains('stopService')));
        });

        test('unreadable_guard_still_warns', () async {
          running = true;
          var now = Duration.zero;
          final h = WatchdogHandler(
            elapsed: () => now,
            readGuard: () async => throw const FileSystemException('gone'),
          );
          now = const Duration(seconds: 31);
          h.onRepeatEvent(DateTime.now());
          await pumpEventQueue();
          expect(shown4102(), isTrue);
          expect(fgtCalls, isNot(contains('stopService')));
        });

        test('missing_guard_file_still_warns', () async {
          running = true;
          var now = Duration.zero;
          final h = WatchdogHandler(elapsed: () => now); // the real read
          now = const Duration(seconds: 31);
          h.onRepeatEvent(DateTime.now());
          await Future<void>.delayed(const Duration(milliseconds: 100));
          expect(shown4102(), isTrue);
          expect(fgtCalls, isNot(contains('stopService')));
        });

        test('guard_copy_is_written_before_the_service_starts', () async {
          final s = AndroidAlarmService();
          final f = await watchGuardFile();
          holdStartService = Completer<void>();
          final starting = s.setWatching({AlarmKind.mob}).then((_) {
            return s.start();
          });
          await Future<void>.delayed(const Duration(milliseconds: 100));
          expect(f.readAsStringSync(), 'mob', reason: 'before startService');
          holdStartService!.complete();
          await starting;
          expect(await readWatchGuardKinds(), {AlarmKind.mob});
          await s.stop();
          expect(await readWatchGuardKinds(), isEmpty);
        });

        testWidgets('a_hung_platform_call_is_a_failure_not_a_block', (
          tester,
        ) async {
          watchGuardFile = () async => throw const FileSystemException('x');
          final s = AndroidAlarmService();
          await s.setWatching({}, recording: true);
          await s.start();
          holdUpdate = Completer<void>(); // never answers
          final hung = expectLater(
            s.setWatching({AlarmKind.mob}, recording: true),
            throwsA(isA<ServiceChangeFailed>()),
          );
          await tester.pump(const Duration(seconds: 11));
          await hung;
          // The next call is not blocked behind the hung one.
          holdUpdate = null;
          await s.setWatching({AlarmKind.mob}, recording: true);
          expect(native['allowWakeLock'], isTrue);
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
            expect(fgtCalls, isNot(contains('restartService')));
            await s.stop();
          },
        );

        test('alarm_joining_during_a_gps_only_start_is_applied', () async {
          final s = AndroidAlarmService();
          await s.setWatching({}, recording: true);
          holdStartService = Completer<void>();
          final starting = s.start();
          await until(() => fgtCalls.contains('startService'));
          // MOB pressed while the GPS-only start is still running.
          await s.setWatching({AlarmKind.mob}, recording: true);
          expect(optionUpdates, isEmpty, reason: 'not started yet');
          holdStartService!.complete();
          expect(await starting, isNull);
          expect(optionUpdates, hasLength(1));
          expect(optionUpdates.single['allowWakeLock'], isTrue);
          expect(optionUpdates.single['stopWithTask'], isFalse);
          expect(optionUpdates.single['allowAutoRestart'], isTrue);
          expect(fgtCalls, isNot(contains('restartService')));
          await s.stop();
        });

        test('failed_mode_change_during_start_is_reported', () async {
          final s = AndroidAlarmService();
          await s.setWatching({}, recording: true);
          holdStartService = Completer<void>();
          final starting = s.start();
          await until(() => fgtCalls.contains('startService'));
          await s.setWatching({AlarmKind.mob}, recording: true);
          failUpdate = true;
          holdStartService!.complete();
          expect(
            await starting,
            'The alarm service could not change its settings. '
            'Keep Dhruva open with the screen on.',
          );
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
        expect(
          await s.start(),
          'The alarm service could not start. '
          'Keep Dhruva open with the screen on.',
        );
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

  test('mob_notification_text_comes_from_the_reason', () {
    final n = alarmNotificationFor(
      AlarmKind.mob,
      'MAN OVERBOARD — GPS LOST\nNumbers are from the last fix. Tap to open.',
    );
    expect(n.title, 'MAN OVERBOARD — GPS LOST');
    expect(n.body, 'Numbers are from the last fix. Tap to open.');
  });

  test('mob_notification_text_fallbacks', () {
    final plain = alarmNotificationFor(AlarmKind.mob, 'one line');
    expect(plain.title, 'MAN OVERBOARD');
    expect(plain.body, 'one line');
    final empty = alarmNotificationFor(AlarmKind.mob, '');
    expect(empty.title, 'MAN OVERBOARD');
    expect(empty.body, 'Man overboard — tap to open');
  });

  test('mob_action_says_silence_and_the_anchors_says_stop', () {
    final mob = alarmNotificationFor(AlarmKind.mob, '').details.actions!.single;
    final anchor = alarmNotificationFor(
      AlarmKind.anchor,
      '',
    ).details.actions!.single;
    expect(mob.title, 'Silence');
    expect(anchor.title, 'Stop');
    expect(mob.id, stopActionId);
    expect(anchor.id, stopActionId);
    expect(mob.showsUserInterface, isTrue);
    expect(mob.cancelNotification, isFalse);
  });
}
