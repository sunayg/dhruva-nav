// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/layout/wide.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';

/// Pumps a [WideScope] in a window of [width]; [seen] gets the answer.
Future<void> pumpAt(WidgetTester tester, double width, List<bool> seen) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = Size(width, 600);
  await tester.pumpWidget(
    MaterialApp(
      home: WideScope(
        child: Builder(
          builder: (context) {
            seen.add(isWide(context));
            return const SizedBox();
          },
        ),
      ),
    ),
  );
}

void main() {
  testWidgets('wide_at_900_narrow_at_859', (tester) async {
    addTearDown(tester.view.reset);
    final seen = <bool>[];
    await pumpAt(tester, 900, seen);
    expect(seen.last, isTrue);
    await pumpAt(tester, 859, seen);
    expect(seen.last, isFalse);
  });

  testWidgets('no_flip_between_860_and_899', (tester) async {
    addTearDown(tester.view.reset);
    final seen = <bool>[];
    await pumpAt(tester, 700, seen);
    expect(seen.last, isFalse);
    await pumpAt(tester, 880, seen);
    expect(seen.last, isFalse, reason: 'growing to 880 stays narrow');
    await pumpAt(tester, 900, seen);
    expect(seen.last, isTrue);
    await pumpAt(tester, 880, seen);
    expect(seen.last, isTrue, reason: 'shrinking to 880 stays wide');
    await pumpAt(tester, 860, seen);
    expect(seen.last, isTrue, reason: '860 is not below the cut-off');
    await pumpAt(tester, 859, seen);
    expect(seen.last, isFalse);
  });

  testWidgets('first_build_between_cutoffs_is_narrow', (tester) async {
    addTearDown(tester.view.reset);
    final seen = <bool>[];
    await pumpAt(tester, 880, seen);
    expect(seen.last, isFalse);
  });

  testWidgets('no_scope_means_narrow', (tester) async {
    late bool wide;
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) {
            wide = isWide(context);
            return const SizedBox();
          },
        ),
      ),
    );
    expect(wide, isFalse);
  });

  test('sidebar_sizes_exist_in_both_densities', () {
    final c = DhruvaSizes.forDensity(UiDensity.comfortable);
    final k = DhruvaSizes.forDensity(UiDensity.compact);
    expect(c.sidebarWidth, 360);
    expect(k.sidebarWidth, 300);
    expect(c.sidebarFoldedWidth, 96);
    expect(k.sidebarFoldedWidth, 76);
  });
}
