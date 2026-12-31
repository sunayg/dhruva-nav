// SPDX-License-Identifier: GPL-3.0-or-later

// Rows of Marks, Routes and Tracks: an open row shows its whole name, a
// closed one up to two lines at large text; a position never breaks before
// its N, S, E or W.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/position_text.dart';
import 'package:dhruva/widgets/quiet_row.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

const _name =
    'Weather route to the outer anchorage behind the north '
    'breakwater light, by the western channel and the shoals';

void main() {
  Future<void> pump(
    WidgetTester tester, {
    required bool open,
    required double scale,
    UiDensity density = UiDensity.comfortable,
    Size size = const Size(411, 914),
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = scale;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day, density: density),
        home: Scaffold(
          body: ListView(
            children: [
              QuietRow(
                key: const Key('row'),
                title: _name,
                detail: positionText(41.4487, -71.33),
                open: open,
                onTap: () {},
              ),
            ],
          ),
        ),
      ),
    );
  }

  RenderParagraph name(WidgetTester tester) =>
      tester.renderObject<RenderParagraph>(find.text(_name));

  for (final density in UiDensity.values) {
    for (final scale in [1.0, 2.0]) {
      testWidgets('open_shows_the_whole_name_${density.name}_x$scale', (
        tester,
      ) async {
        await pump(tester, open: true, scale: scale, density: density);
        expect(tester.widget<Text>(find.text(_name)).maxLines, isNull);
        expect(name(tester).didExceedMaxLines, isFalse);
        expect(tester.takeException(), isNull);
      });
    }

    for (final (scale, lines) in [(1.0, 1), (1.3, 1), (1.4, 2), (2.0, 2)]) {
      testWidgets('closed_has_${lines}_lines_${density.name}_x$scale', (
        tester,
      ) async {
        await pump(tester, open: false, scale: scale, density: density);
        final title = tester.widget<Text>(find.text(_name));
        expect(title.maxLines, lines);
        expect(title.overflow, TextOverflow.ellipsis);
      });
    }
  }

  testWidgets('a_position_breaks_only_between_the_two', (tester) async {
    final text = positionText(41.4487, -71.33);
    expect(text, '41°26.92′\u00a0N 071°19.80′\u00a0W');
    // The test font is very wide: room for one half a line, not both.
    await pump(tester, open: false, scale: 1.4);
    final p = tester.renderObject<RenderParagraph>(find.text(text));
    final half = text.indexOf(' ');
    expect(p.size.height, greaterThan(40), reason: 'two lines');
    // Every character of a half is on the line its first one is on.
    double top(int i) => p
        .getBoxesForSelection(TextSelection(baseOffset: i, extentOffset: i + 1))
        .single
        .top;
    expect({for (var i = 0; i < half; i++) top(i)}, hasLength(1));
    expect({for (var i = half + 1; i < text.length; i++) top(i)}, hasLength(1));
  });
}
