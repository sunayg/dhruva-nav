// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// On Settings › Charts: open the ⋯ menu [menu] of a folder row and press
/// its item [item] (its action then runs as the menu closes).
Future<void> tapFolderMenu(
  WidgetTester tester,
  String menu,
  String item,
) async {
  final button = find.byKey(Key(menu));
  await tester.ensureVisible(button);
  await tester.pump();
  await tester.tap(button);
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(Key(item)));
  await tester.pump();
}
