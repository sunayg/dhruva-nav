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

/// "Add files" (Linux), then "Folder": the picker opens, or the path box
/// where there is no picker.
Future<void> tapAddFolder(WidgetTester tester) async {
  final add = find.byKey(const Key('addFilesButton'));
  await tester.ensureVisible(add);
  await tester.pump();
  await tester.tap(add);
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(const Key('chooseFolderButton')));
  await tester.pump();
}
