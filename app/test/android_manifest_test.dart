// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

// Android reads charts only from Dhruva's own Charts folder, so no build
// asks for storage access (issue #81).
void main() {
  test('the manifest asks for no storage access', () {
    final text = File('android/app/src/main/AndroidManifest.xml')
        .readAsStringSync();
    for (final name in [
      'MANAGE_EXTERNAL_STORAGE',
      'READ_EXTERNAL_STORAGE',
      'requestLegacyExternalStorage',
    ]) {
      expect(text, isNot(contains(name)), reason: name);
    }
  });

  final text = File('android/app/src/main/AndroidManifest.xml')
      .readAsStringSync();
  final permissions = RegExp(
    r'<uses-permission android:name="android\.permission\.([A-Z_]+)"',
  ).allMatches(text).map((m) => m[1]!).toSet();

  // The anchor watch's permissions, as they were before the downloader.
  const anchor = {
    'ACCESS_FINE_LOCATION',
    'ACCESS_COARSE_LOCATION',
    'ACCESS_BACKGROUND_LOCATION',
    'FOREGROUND_SERVICE',
    'FOREGROUND_SERVICE_LOCATION',
    'POST_NOTIFICATIONS',
    'WAKE_LOCK',
    'USE_FULL_SCREEN_INTENT',
    'MODIFY_AUDIO_SETTINGS',
  };

  test('has_internet_and_datasync', () {
    // Exactly these three are new; any other new permission fails here.
    expect(permissions.difference(anchor), {
      'INTERNET',
      'ACCESS_NETWORK_STATE',
      'FOREGROUND_SERVICE_DATA_SYNC',
    });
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
    expect(permissions, containsAll(anchor));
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
