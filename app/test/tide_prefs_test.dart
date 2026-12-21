// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:io';

import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  late Directory dir;
  setUp(() async => dir = await Directory.systemTemp.createTemp('dhruva-tp'));
  tearDown(() => dir.delete(recursive: true));

  test('defaults_when_no_file', () async {
    final p = await FileTidePrefsStore.load(dir);
    expect(p.layerOn, isTrue);
    expect(p.unit, HeightUnit.metres);
    expect(p.zone, TideTimeZone.device);
  });

  test('defaults_when_garbage', () async {
    await File('${dir.path}/tides_layer').writeAsString('perhaps');
    await File('${dir.path}/tide_height_unit').writeAsString('cubits');
    await File('${dir.path}/tide_time_zone').writeAsBytes([0xFF, 0xFE, 0x00]);
    final p = await FileTidePrefsStore.load(dir);
    expect(p.layerOn, isTrue);
    expect(p.unit, HeightUnit.metres);
    expect(p.zone, TideTimeZone.device);
  });

  test('defaults_when_folder_missing', () async {
    final p = await FileTidePrefsStore.load(Directory('${dir.path}/nope'));
    expect(p.layerOn, isTrue);
  });

  test('round_trip', () async {
    await FileTidePrefsStore(dir).save(
      const TidePrefs(
        layerOn: false,
        unit: HeightUnit.feet,
        zone: TideTimeZone.utc,
      ),
    );
    final p = await FileTidePrefsStore.load(dir);
    expect(p.layerOn, isFalse);
    expect(p.unit, HeightUnit.feet);
    expect(p.zone, TideTimeZone.utc);
  });

  test('controller_saves_and_notifies', () async {
    final saved = <TidePrefs>[];
    final c = TidePrefsController(store: _Rec(saved));
    var n = 0;
    c.addListener(() => n++);
    c.value = c.value.copyWith(layerOn: false);
    expect(n, 1);
    expect(saved.single.layerOn, isFalse);
  });
}

class _Rec implements TidePrefsStore {
  _Rec(this.saved);
  final List<TidePrefs> saved;
  @override
  Future<void> save(TidePrefs prefs) async => saved.add(prefs);
}
