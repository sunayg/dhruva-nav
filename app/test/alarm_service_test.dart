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
}
