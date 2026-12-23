// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

// The safety file holds the anchor watch. A restored old copy could bring
// back a stale watch, so Android backup must leave it out (spec §7, §9 Q6).
// getApplicationSupportDirectory() is getFilesDir() on Android: domain "file".
const _res = 'android/app/src/main/res/xml';
const _names = [
  'dhruva-safety.sqlite',
  'dhruva-safety.sqlite-wal',
  'dhruva-safety.sqlite-shm',
];

void _expectExcludes(String text) {
  for (final name in _names) {
    expect(
      text,
      contains('<exclude domain="file" path="$name"/>'),
      reason: name,
    );
  }
  expect(text, isNot(contains('path="dhruva.sqlite')));
  // The platform's copy of what is watched (WatchGuard.kt): a restored old
  // copy would sound a false "Tap to resume" alarm on a new phone.
  expect(
    text,
    contains('<exclude domain="sharedpref" path="dhruva_watch_guard.xml"/>'),
  );
}

void main() {
  test(
    'data_extraction_rules excludes the safety file in cloud and transfer',
    () {
      final text = File('$_res/data_extraction_rules.xml').readAsStringSync();
      expect(text, contains('<data-extraction-rules>'));
      final cloud = RegExp(r'<cloud-backup[^>]*>([\s\S]*?)</cloud-backup>')
          .firstMatch(text)!
          .group(1)!;
      final transfer = RegExp(r'<device-transfer>([\s\S]*?)</device-transfer>')
          .firstMatch(text)!
          .group(1)!;
      _expectExcludes(cloud);
      _expectExcludes(transfer);
    },
  );

  test('backup_rules excludes the safety file', () {
    final text = File('$_res/backup_rules.xml').readAsStringSync();
    expect(text, contains('<full-backup-content>'));
    _expectExcludes(text);
  });

  test('the manifest names both rules files', () {
    final text = File('android/app/src/main/AndroidManifest.xml')
        .readAsStringSync();
    expect(
      text,
      contains('android:dataExtractionRules="@xml/data_extraction_rules"'),
    );
    expect(text, contains('android:fullBackupContent="@xml/backup_rules"'));
  });
}
