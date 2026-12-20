// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/instrument_strip.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

const following = FollowStatusDto(
  nextIndex: 1,
  nextName: 'WP2',
  dtwNm: 1.5,
  btwDeg: 90,
  xteNm: 0.1,
  finished: false,
);

void main() {
  final folds = <bool>[];
  setUp(folds.clear);

  Future<void> pumpStrip(
    WidgetTester tester, {
    UiDensity density = UiDensity.compact,
    ColourModeDto mode = ColourModeDto.day,
    bool folded = false,
    FollowStatusDto? follow,
  }) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: Scaffold(
          body: Align(
            alignment: Alignment.bottomCenter,
            child: InstrumentStrip(
              follow: follow,
              folded: folded,
              onFoldChanged: folds.add,
            ),
          ),
        ),
      ),
    );
    // Let a theme change finish animating.
    await tester.pumpAndSettle();
  }

  double numeral(WidgetTester tester) =>
      tester.widget<Text>(find.byKey(const Key('sogValue'))).style!.fontSize!;

  testWidgets('compact_numerals_are_40', (tester) async {
    await pumpStrip(tester);
    expect(numeral(tester), 40);
    await pumpStrip(tester, density: UiDensity.comfortable);
    expect(numeral(tester), 44);
  });

  testWidgets('fold_and_unfold', (tester) async {
    await pumpStrip(tester);
    await tester.tap(find.byKey(const Key('instrumentsFoldButton')));
    expect(folds, [true]);

    await pumpStrip(tester, folded: true);
    expect(find.byKey(const Key('sogValue')), findsNothing);
    final bar = find.byKey(const Key('instrumentsFolded'));
    expect(bar, findsOneWidget);
    expect(tester.getSize(bar).height, greaterThanOrEqualTo(40));
    await tester.tap(bar);
    expect(folds, [true, false]);
  });

  testWidgets('folded_strip_shows_following_hint', (tester) async {
    await pumpStrip(tester, folded: true, follow: following);
    expect(find.text('Following route'), findsOneWidget);
    await pumpStrip(tester, folded: true);
    expect(find.text('Following route'), findsNothing);
  });

  testWidgets('comfortable_ignores_fold', (tester) async {
    await pumpStrip(tester, density: UiDensity.comfortable, folded: true);
    expect(find.byKey(const Key('sogValue')), findsOneWidget);
    expect(find.byKey(const Key('instrumentsFoldButton')), findsNothing);
  });

  testWidgets('folded_bar_night_has_no_white', (tester) async {
    const white = Color(0xFFFFFFFF);
    await pumpStrip(
      tester,
      mode: ColourModeDto.night,
      folded: true,
      follow: following,
    );
    final bar = find.byKey(const Key('instrumentsFolded'));
    for (final e
        in find.descendant(of: bar, matching: find.byType(Icon)).evaluate()) {
      expect((e.widget as Icon).color ?? IconTheme.of(e).color, isNot(white));
    }
    for (final e
        in find
            .descendant(of: bar, matching: find.byType(RichText))
            .evaluate()) {
      final style = (e.widget as RichText).text.style;
      expect(style?.color, isNot(white));
    }
  });
}
