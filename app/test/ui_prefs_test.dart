// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:io';

import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('auto_resolves_by_platform', () {
    expect(resolveUiSize(UiSize.auto, TargetPlatform.linux), UiDensity.compact);
    expect(
      resolveUiSize(UiSize.auto, TargetPlatform.android),
      UiDensity.comfortable,
    );
    for (final p in [TargetPlatform.linux, TargetPlatform.android]) {
      expect(resolveUiSize(UiSize.comfortable, p), UiDensity.comfortable);
      expect(resolveUiSize(UiSize.compact, p), UiDensity.compact);
    }
  });

  test('ui_size_file_round_trip', () async {
    final dir = await Directory.systemTemp.createTemp('dhruva-ui');
    addTearDown(() => dir.delete(recursive: true));

    var prefs = await FileUiPrefsStore.load(dir);
    expect(prefs.size, UiSize.auto, reason: 'no file');
    expect(prefs.instrumentsFolded, isFalse, reason: 'no file');

    final store = FileUiPrefsStore(dir);
    await store.saveSize(UiSize.compact);
    await store.saveInstrumentsFolded(true);
    prefs = await FileUiPrefsStore.load(dir);
    expect(prefs.size, UiSize.compact);
    expect(prefs.instrumentsFolded, isTrue);

    await File('${dir.path}/ui_size').writeAsString('purple');
    await File('${dir.path}/instruments_folded').writeAsString('maybe');
    prefs = await FileUiPrefsStore.load(dir);
    expect(prefs.size, UiSize.auto, reason: 'unknown');
    expect(prefs.instrumentsFolded, isFalse, reason: 'unknown');
  });

  test('bearing_mode_file_round_trip', () async {
    final dir = await Directory.systemTemp.createTemp('dhruva-ui');
    addTearDown(() => dir.delete(recursive: true));

    expect((await FileUiPrefsStore.load(dir)).bearings, BearingMode.trueOnly);
    final store = FileUiPrefsStore(dir);
    for (final b in BearingMode.values) {
      await store.saveBearings(b);
      expect((await FileUiPrefsStore.load(dir)).bearings, b);
    }
    await File('${dir.path}/bearings').writeAsString('sideways');
    expect((await FileUiPrefsStore.load(dir)).bearings, BearingMode.trueOnly);
  });

  test('hold_hint_file_round_trip', () async {
    final dir = await Directory.systemTemp.createTemp('dhruva-ui');
    addTearDown(() => dir.delete(recursive: true));

    expect((await FileUiPrefsStore.load(dir)).holdHintSeen, isFalse);
    await FileUiPrefsStore(dir).saveHoldHintSeen();
    expect((await FileUiPrefsStore.load(dir)).holdHintSeen, isTrue);
  });
}
