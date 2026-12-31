// SPDX-License-Identifier: GPL-3.0-or-later

// The number in a route point's dot is whole at any text size.

import 'package:dhruva/map/overlays.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  for (final highlighted in [false, true]) {
    for (final scale in [1.0, 2.0, 3.0]) {
      for (final number in [2, 88, 888]) {
        testWidgets('number_is_in_its_dot_${highlighted}_${scale}_$number', (
          tester,
        ) async {
          tester.platformDispatcher.textScaleFactorTestValue = scale;
          addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
          await tester.pumpWidget(
            MaterialApp(
              home: NumberedDot(number: number, highlighted: highlighted),
            ),
          );
          final dot = tester.getRect(
            find.descendant(
              of: find.byType(NumberedDot),
              matching: find.byType(DecoratedBox),
            ),
          );
          final text = find.text('$number');
          // Laid out on one line, and drawn inside the ring.
          final box = tester.renderObject<RenderBox>(text);
          expect(
            box.size.height,
            lessThan(16 * scale * 1.6),
            reason: 'one line',
          );
          final r = tester.getRect(text);
          expect(dot.deflate(3).expandToInclude(r), dot.deflate(3));
          expect(
            box.size.width,
            greaterThanOrEqualTo(
              box.getMaxIntrinsicWidth(double.infinity) - 0.5,
            ),
          );
          expect(
            box.size.height,
            greaterThanOrEqualTo(
              box.getMinIntrinsicHeight(double.infinity) - 0.5,
            ),
          );
        });
      }
    }
  }
}
