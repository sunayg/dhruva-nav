// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// Whether the choice [key] of a row of choices is the filled one.
bool segmentChosen(WidgetTester tester, String key) {
  final f = find.byKey(Key(key));
  return tester.widget<Material>(f).color ==
      Theme.of(tester.element(f)).colorScheme.primary;
}
