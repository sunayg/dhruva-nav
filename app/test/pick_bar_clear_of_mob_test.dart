// SPDX-License-Identifier: GPL-3.0-or-later

// Placing a MOB mark by hand: the panel is under the chart, clear of the
// red button and of the cross, on every screen, with the MOB strip up.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/routes/route_edit_mode.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/instrument_strip.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import 'helpers/menu_pages.dart';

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

const _noMob = MobStateDto(
  active: false,
  marks: [],
  causes: [],
  sounding: false,
  elapsedS: 0,
  tickSeq: 2,
  restored: false,
  simulatorNote: false,
);

final _mob = find.byKey(const Key('mobButton')).hitTestable();
final _bar = find.byKey(const Key('pickBar'));
final _place = find.byKey(const Key('pickPlaceButton'));
final _cancel = find.byKey(const Key('pickCancelButton'));
const _words = 'Drag the chart until the cross is where they went in.';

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

  /// The panel is whole on the screen, under the chart (so off the cross),
  /// clear of MOB, and its buttons can be pressed.
  void check(WidgetTester tester, UiSize ui, Rect mob) {
    final sizes = ui == UiSize.compact
        ? DhruvaSizes.compact
        : DhruvaSizes.comfortable;
    final chart = tester.getRect(find.byType(FlutterMap));
    final bar = tester.getRect(_bar);
    final screen = Offset.zero & tester.view.physicalSize;
    expect(_mob, findsOneWidget);
    expect(tester.getRect(_mob), mob, reason: 'MOB moved');
    expect(bar.overlaps(mob), isFalse, reason: 'bar $bar, MOB $mob');
    expect(
      bar.top >= chart.bottom - 0.1 &&
          bar.right <= screen.right &&
          bar.bottom <= screen.bottom,
      isTrue,
      reason: 'bar $bar under chart $chart',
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

  /// The message with Undo leaves the red button alone.
  void messageClearOfMob(WidgetTester tester, Rect mob) {
    final message = find
        .descendant(of: find.byType(SnackBar), matching: find.byType(Material))
        .first;
    expect(tester.getRect(message).overlaps(mob), isFalse);
    expect(_mob, findsOneWidget);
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

          // The real buttons: place (no question), undo, cancel.
          await tester.tap(_place);
          await _settle(tester);
          expect(find.byType(AlertDialog), findsNothing);
          expect(api.mobCalls, contains('moveMobMark'));
          messageClearOfMob(tester, tester.getRect(_mob));
          await tester.tap(find.widgetWithText(TextButton, 'Undo'));
          await _settle(tester);
          check(tester, ui, mob);
          await holdMob(tester);
          // A second person is marked, and placing has ended.
          expect(_bar, findsNothing);
          await pick(tester);
          await tester.tap(_cancel);
          await _settle(tester);
          expect(_bar, findsNothing);
          debugDefaultTargetPlatformOverride = null;
        });
      }

      // At 200 % the strips take most of a small phone. Place, Cancel and
      // the red button can still all be pressed.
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
          // this big; only the panel is judged here.
          final errors = <String>[];
          final report = FlutterError.onError;
          FlutterError.onError = (e) => errors.add(e.toString());
          await pump(tester, size: size, ui: ui, linux: linux, textScale: 2);
          await pick(tester);
          FlutterError.onError = report;
          expect(
            errors.where(
              (e) =>
                  e.contains('place_mark_panel.dart') ||
                  e.contains('map_buttons.dart'),
            ),
            isEmpty,
          );
          expect(tester.getRect(_bar).overlaps(tester.getRect(_mob)), isFalse);
          expect(_mob, findsOneWidget);
          final side = ui == UiSize.compact
              ? DhruvaSizes.compact.mobButton
              : DhruvaSizes.comfortable.mobButton;
          expect(tester.getSize(_mob), Size.square(side), reason: 'full size');
          expect(_place.hitTestable(), findsOneWidget);
          expect(_cancel.hitTestable(), findsOneWidget);
          FlutterError.onError = (e) => errors.add(e.toString());
          await tester.tap(_cancel);
          await _settle(tester);
          FlutterError.onError = report;
          expect(_bar, findsNothing);
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }

    testWidgets('pick_bar_spans_the_width_${ui.name}', (tester) async {
      await pump(tester, size: const Size(412, 915), ui: ui, linux: false);
      await pick(tester);
      final sizes = ui == UiSize.compact
          ? DhruvaSizes.compact
          : DhruvaSizes.comfortable;
      final bar = tester.getRect(_bar);
      expect(find.text(_words), findsOneWidget);
      expect(bar.left, 0);
      expect(bar.right, 412);
      expect(tester.getSize(_place).height, sizes.bigButton);
    });

    // The MOB strip can start a pick while a route is drawn.
    for (final size in const [Size(360, 640), Size(640, 360)]) {
      testWidgets(
        'pick_bar_while_editing_a_route_${ui.name}_${size.width.toInt()}',
        (tester) async {
          await pump(tester, size: size, ui: ui, linux: false);
          await newRouteFromMenu(tester);
          expect(find.byType(RouteEditBar), findsOneWidget);
          final mob = tester.getRect(_mob);
          await pick(tester);
          final bar = tester.getRect(_bar);
          expect(tester.getRect(_mob), mob);
          expect(bar.overlaps(mob), isFalse, reason: 'bar $bar, MOB $mob');
          expect(_place.hitTestable(), findsOneWidget);
          await holdMob(tester);
          expect(_bar, findsNothing);
          expect(find.byType(RouteEditBar), findsOneWidget);
          expect(tester.takeException(), isNull);
        },
      );
    }

    // The MOB is pressed after the drawing started.
    for (final size in const [Size(360, 640), Size(640, 360)]) {
      testWidgets(
        'mob_pressed_while_drawing_a_route_${ui.name}_${size.width.toInt()}',
        (tester) async {
          await pump(tester, size: size, ui: ui, linux: false);
          api.emitMob(_noMob);
          await _settle(tester);
          await newRouteFromMenu(tester);
          expect(find.byType(InstrumentStrip), findsNothing);
          await holdMob(tester);
          // The figures are back: they are steered by.
          expect(find.byType(InstrumentStrip), findsOneWidget);
          expect(find.byType(RouteEditBar), findsOneWidget);
          final mob = tester.getRect(_mob);
          await pick(tester);
          expect(tester.getRect(_mob), mob);
          expect(tester.getRect(_bar).overlaps(mob), isFalse);
          expect(_place.hitTestable(), findsOneWidget);
          expect(tester.takeException(), isNull);
          // Over: the chart has the room again.
          await tester.tap(_cancel);
          await _settle(tester);
          api.emitMob(_noMob);
          await _settle(tester);
          expect(find.byType(InstrumentStrip), findsNothing);
          expect(find.byType(RouteEditBar), findsOneWidget);
        },
      );
    }
  }
}
