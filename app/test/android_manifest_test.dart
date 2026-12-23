// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

const _manifest = 'android/app/src/main/AndroidManifest.xml';

void main() {
  final text = File(_manifest).readAsStringSync();

  // Issue #79: Google Play reviews background location (a video and a
  // form). The watch keeps "while in use" access through its foreground
  // service, so the app does not declare it.
  test('manifest_has_no_background_location', () {
    expect(text, isNot(contains('ACCESS_BACKGROUND_LOCATION')));
  });

  // Issue #80: Google Play keeps full-screen intents for alarm-clock and
  // calling apps. The alarm sounds and notifies without it.
  test('manifest_has_no_full_screen_intent', () {
    expect(text, isNot(contains('USE_FULL_SCREEN_INTENT')));
  });

  // Issue #79: after a reboot or an update an active MOB must sound,
  // never stay silent.
  test('manifest_has_the_watch_guard', () {
    expect(text, contains('android:name=".DhruvaApplication"'));
    expect(text, contains('android:name=".WatchGuardReceiver"'));
    expect(text, contains('android.intent.action.BOOT_COMPLETED'));
    expect(text, contains('android.intent.action.MY_PACKAGE_REPLACED'));
    expect(text, contains('android.permission.RECEIVE_BOOT_COMPLETED'));
  });

  // Android reads charts only from Dhruva's own Charts folder, so no build
  // asks for storage access (issue #81).
  test('the manifest asks for no storage access', () {
    for (final name in [
      'MANAGE_EXTERNAL_STORAGE',
      'READ_EXTERNAL_STORAGE',
      'requestLegacyExternalStorage',
    ]) {
      expect(text, isNot(contains(name)), reason: name);
    }
  });
}
