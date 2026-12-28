// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  testWidgets('position_panel_sheet_does_not_overflow_on_a_landscape_phone', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(640, 360);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        initialSize: UiSize.comfortable,
        initialBearings: BearingMode.both,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    api.emitFix(
      const PositionFixDto(
        pos: LatLonDto(lat: 18.92, lon: 72.83),
        sogKn: 6.2,
        cogDeg: 45,
        accuracyM: 5,
        timeMs: 1766000000000,
        source: FixSourceDto.device,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('positionCell')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('positionPanel')), findsOneWidget);
    expect(tester.takeException(), isNull);
    // The MOB button is in the sheet's header and can be reached.
    expect(find.byKey(const Key('mobButton')).hitTestable(), findsOneWidget);
  });
}
