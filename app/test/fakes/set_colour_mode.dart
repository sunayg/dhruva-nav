// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/engine/engine_api.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// Change the colour mode the way a person does today: Menu, Settings, the
/// mode button, then back to the chart. The chart screen has no Colour button.
Future<void> setColourMode(WidgetTester tester, ColourModeDto mode) async {
  await tester.tap(find.byKey(const Key('menuButton')));
  await tester.pumpAndSettle();
  await tester.tap(find.text('Settings'));
  await tester.pumpAndSettle();
  final button = find.byKey(Key('mode_${mode.name}'));
  // On a short screen the mode buttons are below the first rows.
  await tester.scrollUntilVisible(
    button,
    200,
    scrollable: find.byType(Scrollable).first,
  );
  await tester.ensureVisible(button);
  await tester.pumpAndSettle();
  await tester.tap(button);
  await tester.pump();
  await tester.pump(const Duration(seconds: 1));
  await tester.tap(find.byKey(const Key('backButton')));
  await tester.pumpAndSettle();
}
