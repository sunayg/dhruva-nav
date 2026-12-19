// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:io';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/colour_mode_store.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_engine_api.dart';

class FakeModeStore implements ColourModeStore {
  final saved = <ColourModeDto>[];
  @override
  Future<void> save(ColourModeDto mode) async => saved.add(mode);
}

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  testWidgets('app_opens_in_the_saved_mode', (tester) async {
    await tester.pumpWidget(
      DhruvaApp(api: api, initialMode: ColourModeDto.night),
    );
    await tester.pump(const Duration(milliseconds: 100));
    final scaffold = tester.widget<Scaffold>(find.byType(Scaffold).first);
    expect(scaffold.backgroundColor, const Color(0xFF000000));
  });

  testWidgets('changing_the_mode_saves_it', (tester) async {
    final store = FakeModeStore();
    await tester.pumpWidget(DhruvaApp(api: api, modeStore: store));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('colourModeButton')));
    await tester.pump(const Duration(seconds: 1));
    expect(store.saved, [ColourModeDto.dusk]);
  });

  test('file_store_round_trip', () async {
    final dir = await Directory.systemTemp.createTemp('dhruva-mode');
    addTearDown(() => dir.delete(recursive: true));
    final file = File('${dir.path}/colour_mode');
    expect(await FileColourModeStore.load(file), isNull, reason: 'no file');
    await FileColourModeStore(file).save(ColourModeDto.night);
    expect(await FileColourModeStore.load(file), ColourModeDto.night);
    await file.writeAsString('purple');
    expect(await FileColourModeStore.load(file), isNull, reason: 'unknown');
  });
}
