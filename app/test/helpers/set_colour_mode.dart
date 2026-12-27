// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/engine/engine_api.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// Change the colour mode the way a person does: Menu, then the Day | Dusk |
/// Night choice. The choice closes the menu, back at the chart.
Future<void> setColourMode(WidgetTester tester, ColourModeDto mode) async {
  await tester.tap(find.byKey(const Key('menuButton')));
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(Key('colourChoice_${mode.name}')));
  await tester.pump();
  await tester.pump(const Duration(seconds: 1));
  await tester.pumpAndSettle();
}
