// SPDX-License-Identifier: GPL-3.0-or-later

// What the screen shows while a route is drawn: no time bar, no figures of
// the boat (unless a route is followed), and on a phone on its side the
// bar in a column down the left, so the chart keeps the screen.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/routes/route_edit_mode.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/instrument_strip.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';
import 'helpers/menu_pages.dart';
import 'plugins/weather_support.dart' as w;

void main() {
  late FakeEngineApi api;
  setUp(() => api = w.forecastApi());
  tearDown(() => api.close());

  const upright = Size(411, 914);
  const side = Size(914, 411);
  const laptop = Size(1280, 800);
  final timeBar = find.byKey(const Key('timeBar'));
  final figures = find.byType(InstrumentStrip);
  final mob = find.byKey(const Key('mobButton')).hitTestable();

  Future<void> start(
    WidgetTester tester, {
    Size view = upright,
    UiSize size = UiSize.comfortable,
    double scale = 1,
    bool linux = false,
  }) async {
    if (linux) {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
    }
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    if (!linux) {
      tester.view.padding = view.width > view.height
          ? const FakeViewPadding(left: 48, top: 24, bottom: 24)
          : const FakeViewPadding(top: 48, bottom: 24);
    }
    tester.platformDispatcher.textScaleFactorTestValue = scale;
    addTearDown(tester.view.reset);
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.pumpWidget(
      DhruvaApp(initialChartView: testView, api: api, initialSize: size),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> draw(WidgetTester tester) async {
    await newRouteFromMenu(tester);
    await tester.pump(const Duration(milliseconds: 200));
  }

  Future<void> addPoints(WidgetTester tester) async {
    final chart = tester.getRect(find.byType(FlutterMap));
    final at = Offset(chart.left + chart.width / 4, chart.center.dy);
    for (var i = 0; i < 2; i++) {
      await tester.tapAt(at + Offset(i * 60.0, 0));
      await tester.pump(const Duration(milliseconds: 500));
    }
  }

  for (final size in const [UiSize.comfortable, UiSize.compact]) {
    group(size.name, () {
      for (final (name, view, linux) in const [
        ('phone', upright, false),
        ('laptop', laptop, true),
      ]) {
        testWidgets('no time bar while drawing, $name', (tester) async {
          await start(tester, view: view, size: size, linux: linux);
          expect(timeBar, findsOneWidget);
          await draw(tester);
          expect(timeBar, findsNothing);
          expect(find.textContaining('not now'), findsNothing);
          await tester.tap(find.byKey(const Key('cancelEditButton')));
          await tester.pumpAndSettle();
          expect(timeBar, findsOneWidget);
        });

        testWidgets('a chart time that is not now is said, $name', (
          tester,
        ) async {
          api.chartTimeMs = w.nowMs + 12 * w.hourMs;
          await start(tester, view: view, size: size, linux: linux);
          final line = tester
              .widget<Text>(find.byKey(const Key('timeBarText')))
              .data!;
          await draw(tester);
          expect(timeBar, findsNothing);
          expect(
            find.descendant(
              of: find.byType(RouteEditBar),
              matching: find.text(line),
            ),
            findsOneWidget,
          );
        });
      }

      testWidgets('no figures while drawing on a phone', (tester) async {
        await start(tester, size: size);
        expect(figures, findsOneWidget);
        await draw(tester);
        expect(figures, findsNothing);
        // The bar sits right over the phone's own bar.
        expect(tester.getRect(find.byType(RouteEditBar)).bottom, 914 - 24);
        expect(mob, findsOneWidget);
        await tester.tap(find.byKey(const Key('cancelEditButton')));
        await tester.pumpAndSettle();
        expect(figures, findsOneWidget);
      });

      testWidgets('the figures stay while a route is followed', (tester) async {
        api.routes['r'] = const RouteDto(
          id: 'r',
          name: 'Home',
          points: [
            WaypointDto(
              id: 'a',
              pos: LatLonDto(lat: 18.9, lon: 72.8),
              name: 'WP1',
              note: '',
            ),
            WaypointDto(
              id: 'b',
              pos: LatLonDto(lat: 18.95, lon: 72.85),
              name: 'WP2',
              note: '',
            ),
          ],
        );
        await api.activateRoute('r');
        await start(tester, size: size);
        await draw(tester);
        expect(figures, findsOneWidget);
      });

      testWidgets('the figures stay on a wide window', (tester) async {
        await start(tester, view: laptop, size: size, linux: true);
        await draw(tester);
        expect(figures, findsOneWidget);
      });

      testWidgets('a strip gets the room the figures had', (tester) async {
        await start(tester, view: const Size(360, 640), size: size);
        api.emitAnchor(
          const AnchorStateDto(
            kind: AnchorStateKind.gpsLost,
            isAlarm: false,
            distanceM: 0,
            bearingDeg: 0,
          ),
        );
        await draw(tester);
        expect(tester.takeException(), isNull);
        expect(tester.getRect(find.byType(RouteEditBar)).bottom, 640 - 24);
        expect(mob, findsOneWidget);
      });

      for (final (scale, share) in const [(1.0, 0.75), (2.0, 0.6)]) {
        testWidgets('on its side the chart keeps the screen, x$scale', (
          tester,
        ) async {
          await start(tester, view: side, size: size, scale: scale);
          await draw(tester);
          await addPoints(tester);
          final chart = tester.getRect(find.byType(FlutterMap));
          expect(chart.width, greaterThanOrEqualTo(side.width * share));
          // Down to the phone's bar; nothing under it.
          expect(chart.bottom, side.height - 24);
          expect(chart.top, lessThanOrEqualTo(24));
          final bar = tester.getRect(find.byType(RouteEditBar));
          expect(bar.right, lessThanOrEqualTo(chart.left));
          final m = tester.getRect(mob);
          expect(
            m.right,
            side.width - DhruvaSizes.of(tester.element(mob)).mapButtonGap,
          );
          expect(m.bottom, lessThanOrEqualTo(chart.bottom));

          Rect at(String key) {
            final found = find.byKey(Key(key));
            expect(found.hitTestable(), findsOneWidget, reason: key);
            final r = tester.getRect(found);
            expect(
              r.height,
              greaterThanOrEqualTo(size == UiSize.compact ? 40 : 48),
              reason: key,
            );
            expect(r.bottom, lessThanOrEqualTo(chart.bottom), reason: key);
            expect(r.right, lessThanOrEqualTo(chart.left), reason: key);
            return r;
          }

          final undo = at('undoPointButton');
          final cancel = at('cancelEditButton');
          final done = at('doneButton');
          expect(undo.bottom, lessThan(cancel.top));
          expect(cancel.bottom, lessThan(done.top));
          expect(done.height, greaterThanOrEqualTo(cancel.height));

          await tester.tap(find.byKey(const Key('editPoint0')));
          await tester.pump(const Duration(milliseconds: 500));
          expect(
            at('editSelectedClose').bottom,
            lessThan(at('editSelectedDelete').top),
          );
          expect(tester.takeException(), isNull);
        });
      }

      final fade = find.descendant(
        of: find.byType(RouteEditBar),
        matching: find.byKey(const Key('moreBelowFade')),
      );

      for (final (name, view) in const [
        ('under the chart', upright),
        ('at the side', side),
      ]) {
        testWidgets('words that scroll fade out, $name', (tester) async {
          api.chartTimeMs = w.nowMs + 12 * w.hourMs;
          await start(tester, view: view, size: size);
          await draw(tester);
          await addPoints(tester);
          // Large from here: the test font overflows the menu on the way.
          tester.platformDispatcher.textScaleFactorTestValue = 2;
          for (var i = 0; i < 3; i++) {
            await tester.pump(const Duration(milliseconds: 200));
          }
          expect(fade, findsOneWidget);
        });
      }

      testWidgets('words that fit do not fade', (tester) async {
        await start(tester, size: size);
        await draw(tester);
        await addPoints(tester);
        await tester.pump();
        expect(fade, findsNothing);
      });

      testWidgets('at the side the total comes before all but warnings', (
        tester,
      ) async {
        api.chartTimeMs = w.nowMs + 12 * w.hourMs;
        api.fieldGapsAt = (_) => [
          FieldGapDto(
            plugin: 'org.example.buoys',
            pluginName: 'Buoys',
            quantities: const [],
            edgeMs: w.nowMs,
            before: false,
          ),
        ];
        await start(tester, view: side, size: size);
        await draw(tester);
        await addPoints(tester);
        double top(Finder f) => tester.getTopLeft(f).dy;
        final gap = find.byKey(const Key('fieldGap_org.example.buoys'));
        final total = find.byKey(const Key('editTotal'));
        final time = find.byKey(const Key('editChartTime'));
        expect(top(gap), lessThan(top(total)));
        expect(top(total), lessThan(top(time)));
        expect(top(time), lessThan(top(find.text('2 points'))));
        expect(
          top(find.text('2 points')),
          lessThan(top(find.byKey(const Key('legBearing')))),
        );

        await tester.tap(find.byKey(const Key('editPoint0')));
        await tester.pump(const Duration(milliseconds: 500));
        final point = find.text('Point 1 of 2');
        expect(top(gap), lessThan(top(point)));
        expect(top(point), lessThan(top(time)));
        expect(top(time), lessThan(top(find.text('Drag it to move'))));
      });

      testWidgets('turning the phone keeps the points and the selection', (
        tester,
      ) async {
        await start(tester, size: size);
        await draw(tester);
        await addPoints(tester);
        await tester.tap(find.byKey(const Key('editPoint1')));
        await tester.pump(const Duration(milliseconds: 500));
        tester.view.physicalSize = side;
        await tester.pump(const Duration(milliseconds: 200));
        expect(find.text('Point 2 of 2'), findsOneWidget);
        await tester.tap(find.byKey(const Key('editSelectedClose')));
        await tester.pump(const Duration(milliseconds: 200));
        await tester.tap(find.byKey(const Key('undoPointButton')));
        await tester.pump(const Duration(milliseconds: 200));
        expect(find.byKey(const Key('editPoint1')), findsNothing);
        expect(find.byKey(const Key('editPoint0')), findsOneWidget);
      });
    });
  }
}
