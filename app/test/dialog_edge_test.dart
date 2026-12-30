// SPDX-License-Identifier: GPL-3.0-or-later

// A dialog's ground is the page's ground at Night and Dusk, so it has a thin
// border there.

import 'package:dhruva/anchor/anchor_sheet.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart' show UiDensity, UiSize;
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/clear_dialog.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';

/// The painted ground of the dialog that is up.
Material _ground(WidgetTester tester) => tester.widget<Material>(
  find
      .descendant(of: find.byType(Dialog), matching: find.byType(Material))
      .first,
);

void main() {
  late FakeEngineApi api;
  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    final sizes = DhruvaSizes.forDensity(
      ui == UiSize.compact ? UiDensity.compact : UiDensity.comfortable,
    );
    for (final mode in ColourModeDto.values) {
      // Both ways a dialog opens: over the app, clear of the MOB button,
      // and on a page shown alone.
      for (final inApp in [true, false]) {
        final where = '${mode.name}_${ui.name}${inApp ? '' : '_alone'}';
        testWidgets('dialog_edge_$where', (tester) async {
          if (inApp) {
            tester.view.devicePixelRatio = 1;
            tester.view.physicalSize = const Size(800, 1200);
            addTearDown(tester.view.reset);
            await tester.pumpWidget(
              DhruvaApp(
                api: api,
                alarmService: FakeAlarmService(),
                alarmPlayer: FakeAlarmPlayer(),
                initialSize: ui,
                initialMode: mode,
                initialChartView: testView,
              ),
            );
            await tester.pump(const Duration(milliseconds: 100));
            api.boat = true;
            await tester.tap(find.byKey(const Key('menuButton')));
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('menuPlace_anchor')));
            await tester.pumpAndSettle();
            final drop = find.byKey(const Key('dropAnchorButton'));
            await tester.scrollUntilVisible(
              drop,
              100,
              scrollable: find
                  .descendant(
                    of: find.byType(AnchorSheet),
                    matching: find.byType(Scrollable),
                  )
                  .first,
            );
            await tester.ensureVisible(drop);
            // Asked again, so that dropping the anchor asks in a dialog.
            api.boat = null;
            await tester.pumpAndSettle();
            await tester.tap(drop);
          } else {
            await tester.pumpWidget(
              MaterialApp(
                theme: DhruvaTheme.of(mode, density: sizes.density),
                home: Builder(
                  builder: (context) => TextButton(
                    onPressed: () => showClearDialog<void>(
                      context: context,
                      builder: (_) => const AlertDialog(title: Text('Sure?')),
                    ),
                    child: const Text('Ask'),
                  ),
                ),
              ),
            );
            await tester.tap(find.text('Ask'));
          }
          await tester.pumpAndSettle();

          final ground = _ground(tester);
          final shape = ground.shape! as RoundedRectangleBorder;
          // The corners of Flutter's own dialog, in every mode.
          expect(shape.borderRadius, BorderRadius.circular(28));
          final side = shape.side;
          if (mode == ColourModeDto.day) {
            expect(side, BorderSide.none);
            return;
          }
          final theme = DhruvaTheme.of(mode, density: sizes.density);
          expect(ground.color, theme.scaffoldBackgroundColor);
          expect(side.style, BorderStyle.solid);
          expect(side.width, sizes.noteBorder);
          expect(side.color, theme.colorScheme.primary);
          if (mode == ColourModeDto.night) {
            expect(side.color, nightRed);
          }
        });
      }
    }
  }
}
