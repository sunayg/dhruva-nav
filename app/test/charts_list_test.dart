// SPDX-License-Identifier: GPL-3.0-or-later

// The charts list shows a CM93 set by its folder, with its kind, no scale,
// and a line when some of its areas have a position offset.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/charts_list_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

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

const longName =
    'CM93: a_cm93_set_folder_with_a_really_very_long_name_that_cannot_fit_a_phone_row';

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
            cm93Set(longName.substring(6), 12),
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

          // The name is never cut or changed.
          for (final n in ['none', 'one', 'three']) {
            expect(find.text('CM93: $n'), findsOneWidget);
          }
          expect(find.text(longName), findsOneWidget);
          expect(find.textContaining('1:'), findsNothing);
          // The count rides on the kind line.
          expect(find.text('CM93 (not official)'), findsWidgets);
          for (final t in [
            ' · 1 adjusted',
            ' · 3 adjusted',
            ' · 12 adjusted',
          ]) {
            final f = find.text(t);
            expect(f, findsOneWidget, reason: t);
            final para = tester.renderObject<RenderParagraph>(f);
            expect(para.didExceedMaxLines, isFalse, reason: t);
            expect(tester.getSize(f).width, greaterThan(0), reason: t);
          }
          expect(find.bySemanticsLabel(RegExp(r'3 areas adjusted')), findsOne);
          expect(find.bySemanticsLabel(RegExp(r'1 area adjusted')), findsOne);
          expect(tester.takeException(), isNull);
        });
      }
    }
  }
}
