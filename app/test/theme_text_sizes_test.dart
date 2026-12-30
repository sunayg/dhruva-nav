// SPDX-License-Identifier: GPL-3.0-or-later

/// Text that takes its style from a component theme (list rows, dialogs,
/// snack bars, pop-up menus, tooltips) has the size the theme asks for.
library;

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  for (final density in UiDensity.values) {
    final row = density == UiDensity.comfortable ? 22.0 : 16.0;
    for (final linux in [false, true]) {
      for (final mode in ColourModeDto.values) {
        final name = '${density.name}_${linux}_${mode.name}';

        ThemeData theme() {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
          return DhruvaTheme.of(mode, density: density);
        }

        test('component_styles_have_sizes_$name', () {
          final t = theme();
          final styles = <String, (TextStyle?, double)>{
            'list row': (t.listTileTheme.titleTextStyle, row),
            'dialog title': (t.dialogTheme.titleTextStyle, 22),
            'dialog content': (t.dialogTheme.contentTextStyle, 16),
            'snack bar': (t.snackBarTheme.contentTextStyle, 16),
            'pop-up menu': (t.popupMenuTheme.textStyle, 16),
            'pop-up menu item': (
              t.popupMenuTheme.labelTextStyle?.resolve({}),
              16,
            ),
            'pop-up menu item, off': (
              t.popupMenuTheme.labelTextStyle?.resolve({WidgetState.disabled}),
              16,
            ),
            'tooltip': (t.tooltipTheme.textStyle, 16),
          };
          for (final e in styles.entries) {
            expect(e.value.$1?.fontSize, e.value.$2, reason: e.key);
          }
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('component_text_shows_at_size_$name', (tester) async {
          final data = theme();
          final tip = GlobalKey<TooltipState>();
          await tester.pumpWidget(
            MaterialApp(
              theme: data,
              home: Scaffold(
                body: Column(
                  children: [
                    const ListTile(title: Text('a row')),
                    Tooltip(
                      key: tip,
                      message: 'a tip',
                      child: const Icon(Icons.info),
                    ),
                    PopupMenuButton<int>(
                      itemBuilder: (_) => const [
                        PopupMenuItem(value: 1, child: Text('an item')),
                        PopupMenuItem(
                          value: 2,
                          enabled: false,
                          child: Text('an off item'),
                        ),
                      ],
                    ),
                  ],
                ),
              ),
            ),
          );
          TextStyle shown(String text) =>
              tester.renderObject<RenderParagraph>(find.text(text)).text.style!;
          expect(shown('a row').fontSize, row);

          tip.currentState!.ensureTooltipVisible();
          await tester.pumpAndSettle();
          expect(shown('a tip').fontSize, 16);
          Tooltip.dismissAllToolTips();
          await tester.pumpAndSettle();

          await tester.tap(find.byType(PopupMenuButton<int>));
          await tester.pumpAndSettle();
          expect(shown('an item').fontSize, 16);
          expect(shown('an off item').fontSize, 16);
          // An item that is off still looks off.
          expect(shown('an off item').color, data.disabledColor);
          await tester.tap(find.text('an item'));
          await tester.pumpAndSettle();

          final context = tester.element(find.text('a row'));
          ScaffoldMessenger.of(context)
              .showSnackBar(const SnackBar(content: Text('a message')));
          await tester.pumpAndSettle();
          expect(shown('a message').fontSize, 16);

          showDialog<void>(
            context: context,
            builder: (_) => const AlertDialog(
              title: Text('a title'),
              content: Text('some words'),
            ),
          );
          await tester.pumpAndSettle();
          expect(shown('a title').fontSize, 22);
          expect(shown('some words').fontSize, 16);
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }
  }
}
