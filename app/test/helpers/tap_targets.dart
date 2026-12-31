// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

double floorFor(UiDensity d) => d == UiDensity.compact ? 40 : 48;

/// Every tap target on screen is at least [min] square.
void expectTargetsAtLeast(WidgetTester tester, double min, String where) {
  final view = tester.view.physicalSize / tester.view.devicePixelRatio;
  final screen = Offset.zero & view;
  final targets = [
    ...find.byType(ButtonStyleButton).evaluate(),
    ...find.byType(IconButton).evaluate(),
    ...find.byType(FloatingActionButton).evaluate(),
    ...find.byType(Checkbox).evaluate(),
    ...find.byType(Switch).evaluate(),
    ...find.byType(Slider).evaluate(),
    ...find.byType(ListTile).evaluate(),
    // A predicate: a page row's ink is an InkWell of its own kind.
    ...find.byWidgetPredicate((w) => w is InkWell).evaluate(),
  ];
  expect(targets, isNotEmpty, reason: where);
  for (final e in targets) {
    final rect = tester.getRect(find.byElementPredicate((x) => x == e));
    // Rows scrolled out of a list are not targets just now.
    if (!screen.overlaps(rect)) continue;
    expect(
      rect.width,
      greaterThanOrEqualTo(min),
      reason: '$where: ${e.widget} $rect',
    );
    expect(
      rect.height,
      greaterThanOrEqualTo(min),
      reason: '$where: ${e.widget} $rect',
    );
  }
}
