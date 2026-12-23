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

  final permissions = RegExp(
    r'<uses-permission android:name="android\.permission\.([A-Z_]+)"',
  ).allMatches(text).map((m) => m[1]!).toSet();

  // The watch's permissions (MOB, and the anchor watch where it runs).
  const watch = {
    'ACCESS_FINE_LOCATION',
    'ACCESS_COARSE_LOCATION',
    'FOREGROUND_SERVICE',
    'FOREGROUND_SERVICE_LOCATION',
    'POST_NOTIFICATIONS',
    'WAKE_LOCK',
    'RECEIVE_BOOT_COMPLETED',
    'MODIFY_AUDIO_SETTINGS',
  };

  // Chart downloads (Get charts).
  const downloads = {
    'INTERNET',
    'ACCESS_NETWORK_STATE',
    'FOREGROUND_SERVICE_DATA_SYNC',
  };

  test('declares_exactly_the_known_permissions', () {
    // Any new or dropped permission fails here; docs/privacy.md lists
    // the same set.
    expect(permissions, {...watch, ...downloads});
  });

  test('has_the_download_service', () {
    expect(
      text,
      matches(
        RegExp(
          r'<service\s+android:name="\.ChartDownloadService"\s+'
          r'android:foregroundServiceType="dataSync"\s+'
          r'android:exported="false"\s*/>',
        ),
      ),
    );
  });

  test('anchor_service_unchanged', () {
    expect(
      text,
      contains(
        '<service\n'
        '            android:name="com.pravera.flutter_foreground_task.service.ForegroundService"\n'
        '            android:foregroundServiceType="location"\n'
        '            android:exported="false" />',
      ),
    );
  });
}
