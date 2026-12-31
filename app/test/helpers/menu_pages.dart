// SPDX-License-Identifier: GPL-3.0-or-later

// What the menu's rows lead to: a new route from the Routes page, and a
// track from the Tracks page.

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// Opens the menu if it is not showing, and the page of the row [place].
Future<void> openPlaceFromMenu(WidgetTester tester, String place) async {
  // A plugin's panel beside the chart folds the sidebar.
  final folded = find.byKey(const Key('sidebarOpen')).hitTestable();
  if (folded.evaluate().isNotEmpty) {
    await tester.tap(folded);
    await tester.pumpAndSettle();
  }
  final menu = find.byKey(const Key('menuButton')).hitTestable();
  if (menu.evaluate().isNotEmpty) {
    await tester.tap(menu);
    await tester.pumpAndSettle();
  }
  final row = find.byKey(Key('menuPlace_$place'));
  await tester.ensureVisible(row);
  await tester.pumpAndSettle();
  await tester.tap(row);
  await tester.pumpAndSettle();
}

/// Menu › Routes › New route.
Future<void> newRouteFromMenu(WidgetTester tester) async {
  await openPlaceFromMenu(tester, 'routes');
  await tester.tap(find.byKey(const Key('newRouteButton')));
  await tester.pumpAndSettle();
}

/// Menu › Tracks › Start track or Stop track, and back again.
Future<void> toggleTrackFromMenu(WidgetTester tester) async {
  await openPlaceFromMenu(tester, 'tracks');
  await tester.tap(find.byKey(const Key('trackToggleButton')));
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(const Key('backButton')).last);
  await tester.pumpAndSettle();
}
