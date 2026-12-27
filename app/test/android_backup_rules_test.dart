// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

// No Dhruva data goes to Google cloud backup. A direct phone-to-phone
// transfer keeps the data, except the safety file (the anchor watch) and the
// watch guard: a copy on a new phone could bring back a stale watch
// (spec §7, §9 Q6).
// getApplicationSupportDirectory() is getFilesDir() on Android: domain
// "file". The Charts folders are getExternalFilesDirs(): domain "external".
const _res = 'android/app/src/main/res/xml';

/// A file the app keeps, as Android's backup rules name it.
typedef _Item = ({String domain, String path});

const _data = (domain: 'file', path: 'dhruva.sqlite');
const _dataWal = (domain: 'file', path: 'dhruva.sqlite-wal');
const _safety = [
  (domain: 'file', path: 'dhruva-safety.sqlite'),
  (domain: 'file', path: 'dhruva-safety.sqlite-wal'),
  (domain: 'file', path: 'dhruva-safety.sqlite-shm'),
];
const _watchGuard = (domain: 'sharedpref', path: 'dhruva_watch_guard.xml');
const _settings = (domain: 'sharedpref', path: 'FlutterSharedPreferences.xml');
const _charts = (domain: 'external', path: 'Charts/US5MA1SK.mbtiles');

const List<_Item> _everything = [
  _data,
  _dataWal,
  ..._safety,
  _watchGuard,
  _settings,
  _charts,
];

/// The body of [tag] in [text].
String _section(String text, String tag) =>
    RegExp('<$tag[^>]*>([\\s\\S]*?)</$tag>').firstMatch(text)!.group(1)!;

List<_Item> _rules(String body, String kind) => [
  for (final m in RegExp(
    '<$kind\\s+domain="([^"]+)"\\s+path="([^"]*)"\\s*/>',
  ).allMatches(body))
    (domain: m.group(1)!, path: m.group(2)!),
];

bool _covers(_Item rule, _Item item) =>
    rule.domain == item.domain &&
    (rule.path == '.' ||
        rule.path == item.path ||
        item.path.startsWith('${rule.path}/'));

/// Whether Android would copy [item] under the rules in [body]. With no
/// include, everything is in; an exclude always wins.
bool _reaches(String body, _Item item) {
  final includes = _rules(body, 'include');
  final included = includes.isEmpty || includes.any((r) => _covers(r, item));
  final excluded = _rules(body, 'exclude').any((r) => _covers(r, item));
  return included && !excluded;
}

void _expectNothingReaches(String body) {
  for (final item in _everything) {
    expect(_reaches(body, item), isFalse, reason: '$item reaches backup');
  }
  // Every domain is shut, so a file added later stays out too.
  for (final domain in ['root', 'file', 'database', 'sharedpref', 'external']) {
    expect(
      _rules(body, 'exclude'),
      contains((domain: domain, path: '.')),
      reason: domain,
    );
  }
}

void main() {
  final extraction = File('$_res/data_extraction_rules.xml').readAsStringSync();

  test('cloud backup (Android 12+) gets no Dhruva data', () {
    expect(extraction, contains('<data-extraction-rules>'));
    _expectNothingReaches(_section(extraction, 'cloud-backup'));
  });

  test('device transfer keeps the data but not the safety file', () {
    final transfer = _section(extraction, 'device-transfer');
    for (final item in [..._safety, _watchGuard]) {
      expect(_reaches(transfer, item), isFalse, reason: '$item');
    }
    for (final item in [_data, _settings, _charts]) {
      expect(_reaches(transfer, item), isTrue, reason: '$item');
    }
  });

  test('backup (Android 11 and older) gets no Dhruva data', () {
    final text = File('$_res/backup_rules.xml').readAsStringSync();
    _expectNothingReaches(_section(text, 'full-backup-content'));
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
