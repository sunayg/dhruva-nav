// SPDX-License-Identifier: GPL-3.0-or-later

// Screen readers reach the MOB strip above the pages: a page's or dialog's
// barrier must not take it out of the semantics.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

const _boat = LatLonDto(lat: 18.9, lon: 72.8);

MobStateDto _mob({bool sounding = false}) => MobStateDto(
  active: true,
  marks: const [
    MobMarkDto(
      id: 'm1',
      number: 1,
      pressedAtMs: 1766000000000,
      pos: null,
      placedByHand: false,
      movedByHand: false,
      simulated: false,
      lastKnown: _boat,
      lastKnownAgeS: 60,
    ),
  ],
  targetId: 'm1',
  causes: const [],
  sounding: sounding,
  elapsedS: 700,
  tickSeq: 1,
  restored: false,
  simulatorNote: false,
);

void main() {
  late FakeEngineApi api;
  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final size in const [Size(412, 915), Size(915, 412)]) {
      testWidgets(
        'strip_is_in_the_semantics_${ui.name}_${size.width.toInt()}',
        (tester) async {
          final handle = tester.ensureSemantics();
          tester.view.devicePixelRatio = 1;
          tester.view.physicalSize = size;
          addTearDown(tester.view.reset);
          api.boat = true;
          await tester.pumpWidget(
            DhruvaApp(
              api: api,
              initialSize: ui,
              alarmService: FakeAlarmService(),
              alarmPlayer: FakeAlarmPlayer(),
            ),
          );
          await settle(tester);
          api.emitMob(_mob());
          await settle(tester);
          final toChart = find.byKey(const Key('mobChartButton'));
          if (toChart.evaluate().isNotEmpty) {
            await tester.tap(toChart);
            await settle(tester);
          }

          void reachable() {
            expect(
              find.semantics.byLabel(RegExp('Place mark')),
              findsOne,
              reason: 'the button',
            );
            expect(
              find.semantics.byLabel(RegExp('MOB 1, time')),
              findsOne,
              reason: 'the words',
            );
          }

          reachable();
          // Over a page and a sheet too.
          final chart = tester.element(
            find.byKey(const Key('mobButton')).first,
          );
          showModalBottomSheet<void>(
            context: chart,
            builder: (_) => const SizedBox(height: 40, child: Text('sheet')),
          );
          await settle(tester);
          expect(find.text('sheet'), findsOneWidget);
          reachable();
          handle.dispose();
        },
      );
    }
  }
}
