// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// The key of the page each Settings row opens.
const settingsPageKeys = {
  'charts': 'chartSettingsPage',
  'gps': 'gpsSettingsPage',
  'display': 'displaySettingsPage',
  'tides': 'tideSettingsPage',
  'plugins': 'pluginsPage',
  'apps': 'connectedAppsPage',
  'about': 'aboutPage',
};

/// On the Settings list: open the page of [row] ('charts', 'gps',
/// 'display', 'tides', 'plugins', 'apps' or 'about'), as a person taps it.
Future<void> openSettingsRow(WidgetTester tester, String row) async {
  final key = find.byKey(Key('settingsRow_$row'));
  // On a short screen the row may be below what the list has built.
  await tester.scrollUntilVisible(
    key,
    100,
    scrollable: find
        .descendant(
          of: find.byType(Scaffold).last,
          matching: find.byType(Scrollable),
        )
        .first,
  );
  await tester.pumpAndSettle();
  await tester.tap(key);
  await tester.pumpAndSettle();
  expect(find.byKey(Key(settingsPageKeys[row]!)), findsOneWidget);
}
