// SPDX-License-Identifier: GPL-3.0-or-later

// The charts list shows a CM93 set by its folder, with its kind, no scale,
// and a line when some of its areas have a position offset.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/charts_list_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_engine_api.dart';

ChartInfoDto cm93Set(String folder, int adjusted) => ChartInfoDto(
  path: '/charts/$folder',
  name: 'CM93: $folder',
  kind: ChartKindDto.cm93,
  south: -80,
  west: -180,
  north: 80,
  east: 180,
  scale: 4294967294,
  adjustedAreas: adjusted,
);

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      for (final view in const [Size(360, 740), Size(1280, 800)]) {
        final name =
            '${density.name}${linux ? '_on_linux' : ''}_${view.width.toInt()}';

        testWidgets('charts_list_cm93_line_$name', (tester) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            addTearDown(() => debugDefaultTargetPlatformOverride = null);
          }
          api.chartList = [
            cm93Set('none', 0),
            cm93Set('one', 1),
            cm93Set('three', 3),
          ];
          tester.view.physicalSize = view;
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(ColourModeDto.day, density: density),
              home: ChartsListScreen(api: api),
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));

          expect(find.text('CM93: none'), findsOneWidget);
          // Kind, with no scale.
          expect(find.text('CM93 (not official)'), findsNWidgets(3));
          expect(find.textContaining('1:'), findsNothing);
          expect(find.textContaining('adjusted'), findsNWidgets(2));
          expect(find.text('CM93: one — 1 area adjusted'), findsOneWidget);
          expect(find.text('CM93: three — 3 areas adjusted'), findsOneWidget);
          expect(tester.takeException(), isNull);
        });
      }
    }
  }
}
