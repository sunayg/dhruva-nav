// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/theme.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// At Night only MOB is filled red: no filled button inside [page], and a
/// MOB button on screen drawn in the MOB colour. In Day and Dusk the
/// page's main buttons stay filled.
void expectOnlyMobFilledAtNight(
  WidgetTester tester,
  Finder page, {
  required bool night,
}) {
  final filled = find.descendant(of: page, matching: find.byType(FilledButton));
  if (!night) {
    expect(filled, findsWidgets, reason: 'Day and Dusk keep filled buttons');
    return;
  }
  expect(filled, findsNothing, reason: 'only MOB is filled at Night');
  final mob = find.byKey(const Key('mobButton')).hitTestable();
  expect(mob, findsOneWidget);
  final disc = tester.widget<DecoratedBox>(
    find.descendant(of: mob, matching: find.byType(DecoratedBox)).first,
  );
  final colors = Theme.of(tester.element(mob)).extension<DhruvaColors>()!;
  expect((disc.decoration as BoxDecoration).color, colors.mob);
  expect(colors.mob, nightRed);
}
