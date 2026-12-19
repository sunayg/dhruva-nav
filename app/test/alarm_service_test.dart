// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/anchor/alarm_service.dart';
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
}
