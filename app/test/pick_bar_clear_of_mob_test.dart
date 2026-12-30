// SPDX-License-Identifier: GPL-3.0-or-later

// Picking a spot for a MOB mark: the bar keeps clear of the chart's MOB
// button and of the cross, on every screen, with the MOB strip up.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/routes/route_edit_mode.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

const _sizes = [
  Size(360, 640),
  Size(412, 800),
  Size(412, 915),
  Size(640, 360),
  Size(800, 360),
  Size(915, 412),
  Size(800, 600),
  Size(1280, 800),
];

const _boat = LatLonDto(lat: 18.9, lon: 72.8);

/// A MOB with a mark still to be placed, its alarm silenced.
const _mobUp = MobStateDto(
  active: true,
  marks: [
    MobMarkDto(
      id: 'm1',
      number: 1,
      pressedAtMs: 1766000000000,
      pos: null,
      placedByHand: false,
      movedByHand: false,
      simulated: false,
      lastKnown: _boat,
      lastKnownAgeS: 60,
    ),
  ],
  targetId: 'm1',
  causes: [],
  sounding: false,
  elapsedS: 700,
  tickSeq: 1,
  restored: false,
  simulatorNote: false,
);

final _mob = find.byKey(const Key('mobButton')).hitTestable();
final _bar = find.byKey(const Key('pickBar'));
final _place = find.byKey(const Key('pickPlaceButton'));
final _cancel = find.byKey(const Key('pickCancelButton'));
const _long = 'Move the chart so the cross is on the spot for MOB 1.';
const _short = 'Put the cross on the spot';

Future<void> _settle(WidgetTester tester) async {
  await tester.pump();
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> pump(
    WidgetTester tester, {
    required Size size,
    required UiSize ui,
    required bool linux,
    double textScale = 1,
  }) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = size;
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = textScale;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    api.boat = true;
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        initialSize: ui,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    api.emitMob(_mobUp);
    await _settle(tester);
    final toChart = find.byKey(const Key('mobChartButton'));
    if (toChart.evaluate().isNotEmpty) {
      await tester.tap(toChart);
      await _settle(tester);
    }
    expect(find.byKey(const Key('mobStrip')), findsOneWidget);
  }

  Future<void> pick(WidgetTester tester) async {
    final button = find.byKey(const Key('mobStripPlaceButton'));
    await tester.ensureVisible(button);
    await _settle(tester);
    await tester.tap(button);
    await _settle(tester);
    expect(_bar, findsOneWidget);
  }

  /// The bar is whole on the chart, clear of MOB and of the cross, and its
  /// buttons can be pressed.
  void check(WidgetTester tester, UiSize ui, Rect mob) {
    final sizes = ui == UiSize.compact
        ? DhruvaSizes.compact
        : DhruvaSizes.comfortable;
    final chart = tester.getRect(find.byType(FlutterMap));
    final bar = tester.getRect(_bar);
    expect(_mob, findsOneWidget);
    expect(tester.getRect(_mob), mob, reason: 'MOB moved');
    expect(bar.overlaps(mob), isFalse, reason: 'bar $bar, MOB $mob');
    expect(
      chart.contains(bar.topLeft) &&
          bar.right <= chart.right &&
          bar.bottom <= chart.bottom,
      isTrue,
      reason: 'bar $bar on chart $chart',
    );
    // The test font is far wider than the app's, so only the middle of the
    // cross, with some room round it, is asked for here.
    expect(
      bar.bottom,
      lessThanOrEqualTo(chart.center.dy - sizes.gap),
      reason: 'bar $bar, cross at ${chart.center}',
    );
    for (final button in [_place, _cancel]) {
      expect(button.hitTestable(), findsOneWidget, reason: '$button');
      final r = tester.getRect(button);
      expect(r.width, greaterThanOrEqualTo(sizes.tapFloor));
      expect(r.height, greaterThanOrEqualTo(sizes.tapFloor));
      expect(r.top >= bar.top && r.bottom <= bar.bottom, isTrue);
    }
    expect(tester.takeException(), isNull);
  }

  Future<void> holdMob(WidgetTester tester) async {
    final hold = await tester.startGesture(tester.getCenter(_mob));
    await tester.pump();
    await tester.pump(mobHoldDuration + const Duration(milliseconds: 100));
    await hold.up();
    await _settle(tester);
    expect(api.mobCalls, contains('markMob'));
    // The new press brings the MOB screen up, its alarm sounding. Once
    // that is silent (elsewhere tested), back to the chart.
    expect(find.byKey(const Key('mobScreen')), findsOneWidget);
    api.emitMob(_mobUp);
    await _settle(tester);
    final toChart = find.byKey(const Key('mobChartButton'));
    if (toChart.evaluate().isNotEmpty) {
      await tester.tap(toChart);
      await _settle(tester);
    }
  }

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      for (final size in _sizes) {
        final where =
            '${ui.name}${linux ? '_linux' : ''}_${size.width.toInt()}x'
            '${size.height.toInt()}';

        testWidgets('pick_bar_$where', (tester) async {
          await pump(tester, size: size, ui: ui, linux: linux);
          final mob = tester.getRect(_mob);
          await pick(tester);
          check(tester, ui, mob);

          // The real buttons: place, say no to the question, cancel.
          await tester.tap(_place);
          await _settle(tester);
          expect(find.byType(AlertDialog), findsOneWidget);
          await tester.tap(find.byKey(const Key('cancelButton')));
          await _settle(tester);
          await holdMob(tester);
          // The new mark is up; the pick goes on.
          expect(_bar, findsOneWidget);
          await tester.tap(_cancel);
          await _settle(tester);
          expect(_bar, findsNothing);
          debugDefaultTargetPlatformOverride = null;
        });
      }

      // At 200 % the MOB strip and the instruments leave a small phone
      // little or no chart (not the bar's to mend): there nothing of the bar
      // may overflow. With some chart left, both buttons can be pressed.
      for (final size in const [
        Size(360, 640),
        Size(640, 360),
        Size(412, 915),
        Size(915, 412),
      ]) {
        final where =
            '${ui.name}${linux ? '_linux' : ''}_${size.width.toInt()}x'
            '${size.height.toInt()}';

        testWidgets('pick_bar_at_200_percent_text_$where', (tester) async {
          // Other parts of the chart page have their own trouble with text
          // this big; only the bar is judged here.
          final errors = <String>[];
          final report = FlutterError.onError;
          FlutterError.onError = (e) => errors.add(e.toString());
          await pump(tester, size: size, ui: ui, linux: linux, textScale: 2);
          await pick(tester);
          FlutterError.onError = report;
          expect(errors.where((e) => e.contains('chart_screen.dart')), isEmpty);
          final chart = tester.getRect(find.byType(FlutterMap));
          if (chart.height >= 100) {
            expect(
              tester.getRect(_bar).overlaps(tester.getRect(_mob)),
              isFalse,
            );
            expect(_place.hitTestable(), findsOneWidget);
            expect(_cancel.hitTestable(), findsOneWidget);
            FlutterError.onError = (e) => errors.add(e.toString());
            await tester.tap(_cancel);
            await _settle(tester);
            FlutterError.onError = report;
            expect(_bar, findsNothing);
          }
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }

    testWidgets('pick_bar_keeps_the_long_look_where_it_fits_${ui.name}', (
      tester,
    ) async {
      // The test font is wider than the app's: a taller phone than the app
      // needs for the long form.
      await pump(tester, size: const Size(412, 1200), ui: ui, linux: false);
      await pick(tester);
      final sizes = ui == UiSize.compact
          ? DhruvaSizes.compact
          : DhruvaSizes.comfortable;
      final chart = tester.getRect(find.byType(FlutterMap));
      final bar = tester.getRect(_bar);
      expect(find.text(_long), findsOneWidget);
      expect(bar.left, chart.left + sizes.gap);
      expect(bar.right, chart.right - sizes.gap);
      expect(tester.getSize(_place).height, sizes.bigButton);
    });

    testWidgets('pick_bar_is_short_on_a_short_chart_${ui.name}', (
      tester,
    ) async {
      await pump(tester, size: const Size(640, 360), ui: ui, linux: false);
      await pick(tester);
      expect(find.text(_short), findsOneWidget);
      expect(find.text(_long), findsNothing);
    });

    // The MOB strip can start a pick while a route is drawn.
    for (final size in const [Size(360, 640), Size(640, 360)]) {
      testWidgets(
        'pick_bar_while_editing_a_route_${ui.name}_${size.width.toInt()}',
        (tester) async {
          await pump(tester, size: size, ui: ui, linux: false);
          await tester.tap(find.byKey(const Key('menuButton')));
          await _settle(tester);
          final newRoute = find.byKey(const Key('menuNewRoute'));
          await tester.ensureVisible(newRoute);
          await _settle(tester);
          await tester.tap(newRoute);
          await _settle(tester);
          expect(find.byType(RouteEditBar), findsOneWidget);
          final mob = tester.getRect(_mob);
          await pick(tester);
          final bar = tester.getRect(_bar);
          expect(tester.getRect(_mob), mob);
          expect(bar.overlaps(mob), isFalse, reason: 'bar $bar, MOB $mob');
          expect(_place.hitTestable(), findsOneWidget);
          await holdMob(tester);
          await tester.tap(_cancel);
          await _settle(tester);
          expect(_bar, findsNothing);
          expect(tester.takeException(), isNull);
        },
      );
    }
  }
}
