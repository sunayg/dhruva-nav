// SPDX-License-Identifier: GPL-3.0-or-later

// Route editing on a small phone (#129), upright and sideways, in both
// sizes, as Android and as Linux: MOB stays whole on the chart and the
// chart keeps room to add points. At double-size text in a narrow window
// (#132) the bar still fits: MOB, Cancel and Done all stay on screen.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/routes/route_edit_mode.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';

void main() {
  late FakeEngineApi api;
  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  final mob = find.byKey(const Key('mobButton')).hitTestable();

  for (final size in const [UiSize.comfortable, UiSize.compact]) {
    for (final linux in const [false, true]) {
      for (final (name, view, scale) in const [
        // A small phone (#129).
        ('phone_upright', Size(360, 640), 1.0),
        ('phone_sideways', Size(640, 360), 1.0),
        // Double-size text in a narrow window (#132).
        ('narrow_x2', Size(600, 900), 2.0),
        ('narrow_sideways_x2', Size(850, 600), 2.0),
      ]) {
        {
          final where = '${size.name}_${linux ? 'linux' : 'android'}_$name';

          Future<void> startEditing(WidgetTester tester) async {
            if (linux) {
              debugDefaultTargetPlatformOverride = TargetPlatform.linux;
              addTearDown(() => debugDefaultTargetPlatformOverride = null);
            }
            tester.view.physicalSize = view;
            tester.view.devicePixelRatio = 1;
            tester.platformDispatcher.textScaleFactorTestValue = scale;
            addTearDown(tester.view.reset);
            addTearDown(
              tester.platformDispatcher.clearTextScaleFactorTestValue,
            );
            await tester.pumpWidget(
              DhruvaApp(
                initialChartView: testView,
                api: api,
                initialSize: size,
              ),
            );
            await tester.pump(const Duration(milliseconds: 100));
            // The SIMULATOR banner takes its room too, as on a real phone.
            api.setSimulator(
              const SimConfigDto(
                start: LatLonDto(lat: 18.92, lon: 72.83),
                sogKn: 6,
                cogDeg: 250,
              ),
            );
            await tester.pump(const Duration(milliseconds: 100));
            await tester.tap(find.byKey(const Key('menuButton')));
            await tester.pumpAndSettle();
            final item = find.byKey(const Key('menuNewRoute'));
            await tester.ensureVisible(item);
            await tester.pumpAndSettle();
            await tester.tap(item);
            await tester.pumpAndSettle();
          }

          /// MOB: one, whole, full size, on the chart; Cancel and Done on
          /// screen; the chart keeps room to tap points beside MOB.
          void expectRoom(WidgetTester tester) {
            expect(tester.takeException(), isNull);
            final sizes = DhruvaSizes.of(
              tester.element(find.byKey(const Key('doneButton'))),
            );
            final screen = Offset.zero & view;
            final chart = tester.getRect(find.byType(FlutterMap));
            expect(mob, findsOneWidget);
            final m = tester.getRect(mob);
            expect(m.size, Size.square(sizes.mobButton), reason: '$m');
            expect(screen.intersect(m), m, reason: 'MOB on screen: $m');
            expect(chart.intersect(m), m, reason: 'MOB on the chart: $chart');
            // Room for MOB with its gap above and below; points are tapped
            // in the chart's width beside it (below). At double-size text
            // the SIMULATOR banner and the instruments grow too, so there
            // only MOB and one gap are asked.
            expect(
              chart.height,
              greaterThanOrEqualTo(
                sizes.mobButton + (scale == 1.0 ? 2 : 1) * sizes.mapButtonGap,
              ),
              reason: 'chart $chart',
            );
            // At normal text the count and the leg show whole: nothing to
            // scroll to.
            if (scale == 1.0) {
              final text = tester.state<ScrollableState>(
                find.descendant(
                  of: find.byType(RouteEditBar),
                  matching: find.byType(Scrollable),
                ),
              );
              expect(text.position.maxScrollExtent, 0, reason: 'bar text');
            }
            for (final k in const ['cancelEditButton', 'doneButton']) {
              final b = find.byKey(Key(k));
              expect(b.hitTestable(), findsOneWidget, reason: k);
              final r = tester.getRect(b);
              expect(screen.intersect(r), r, reason: '$k on screen: $r');
            }
          }

          testWidgets('route_edit_fits_$where', (tester) async {
            await startEditing(tester);
            expectRoom(tester);

            // Points go in where the chart is tapped, left of MOB.
            final chart = tester.getRect(find.byType(FlutterMap));
            final at = Offset(chart.left + chart.width / 3, chart.center.dy);
            for (var i = 0; i < 3; i++) {
              await tester.tapAt(at + Offset(i * 60.0, 0));
              await tester.pump(const Duration(milliseconds: 500));
            }
            expectRoom(tester);

            // With a point selected: Close and Delete on screen, and MOB
            // still whole on the chart.
            await tester.tap(find.byKey(const Key('editPoint0')));
            await tester.pump(const Duration(milliseconds: 500));
            expect(tester.takeException(), isNull);
            final screen = Offset.zero & view;
            for (final k in const ['editSelectedClose', 'editSelectedDelete']) {
              final b = find.byKey(Key(k));
              expect(b.hitTestable(), findsOneWidget, reason: k);
              final r = tester.getRect(b);
              expect(screen.intersect(r), r, reason: '$k on screen: $r');
            }
            expect(mob, findsOneWidget);
            final m = tester.getRect(mob);
            expect(
              tester.getRect(find.byType(FlutterMap)).intersect(m),
              m,
              reason: 'MOB on the chart',
            );
            await tester.tap(find.byKey(const Key('editSelectedClose')));
            await tester.pump(const Duration(milliseconds: 500));
            await tester.tap(find.byKey(const Key('doneButton')));
            await tester.pump(const Duration(milliseconds: 100));
            expect(api.savedRoutes.single.points, hasLength(3));
          });
        }
      }
    }
  }
}
