// SPDX-License-Identifier: GPL-3.0-or-later

// The time bar (weather plan, Task B5): it shows while a forecast is on,
// says when the chart is not at now, plays an hour every half second, never
// covers a safety strip, and works in both UI sizes and in Night.

import 'dart:async';
import 'dart:ui' show Paragraph;

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/wide.dart';
import 'package:dhruva/map/chart_screen.dart' show AnchorStrip;
import 'package:dhruva/plugins/field_format.dart';
import 'package:dhruva/plugins/panel_units.dart';
import 'package:dhruva/plugins/time_bar.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:dhruva/widgets/instrument_strip.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import '../plugin_ui_support.dart';
import 'weather_support.dart' as w;
import '../helpers/menu_pages.dart';

/// The panel over the chart, with a plugin's panel in it.
final _pluginPanel = find.ancestor(
  of: find.byType(PluginPanelView),
  matching: find.byKey(const Key('chartPanel')),
);

Duration _india(DateTime _) => const Duration(hours: 5, minutes: 30);

void main() {
  late FakeEngineApi api;
  late ChartTimeController controller;

  setUp(() {
    api = w.forecastApi();
    controller = ChartTimeController(api: api, nowMs: () => w.nowMs);
  });
  tearDown(() => api.close());

  Future<void> pumpBar(WidgetTester tester, Variant v) async {
    // Its timers must be gone before the test ends.
    addTearDown(controller.dispose);
    await controller.refresh();
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: Align(
          alignment: Alignment.bottomCenter,
          child: TimeBar(controller: controller, units: w.units),
        ),
      ),
    );
  }

  test(
    'a move by hand reads the rows again (the run shown may change)',
    () async {
      addTearDown(controller.dispose);
      await controller.refresh();
      final before = api.fieldLayersCalls;
      controller.seek(w.nowMs + 3 * w.hourMs);
      await Future<void>.delayed(Duration.zero);
      expect(api.fieldLayersCalls, greaterThan(before));
      final afterSeek = api.fieldLayersCalls;
      controller.now();
      await Future<void>.delayed(Duration.zero);
      expect(api.fieldLayersCalls, greaterThan(afterSeek));
    },
  );

  group('the chosen time', () {
    test('is null at now and follows every move', () async {
      addTearDown(controller.dispose);
      await controller.refresh();
      final seen = <int?>[];
      controller.chosen.addListener(() => seen.add(controller.chosen.value));
      expect(controller.chosen.value, isNull);
      controller.seek(w.nowMs + 3 * w.hourMs);
      expect(controller.chosen.value, w.nowMs + 3 * w.hourMs);
      controller.now();
      await Future<void>.delayed(Duration.zero);
      expect(seen, [w.nowMs + 3 * w.hourMs, null]);
    });

    test('is read at the start', () {
      api.chartTimeMs = w.nowMs + w.hourMs;
      final c = ChartTimeController(api: api, nowMs: () => w.nowMs);
      addTearDown(c.dispose);
      addTearDown(controller.dispose);
      expect(c.chosen.value, w.nowMs + w.hourMs);
    });

    test('is never a later time once nothing moves with time', () async {
      addTearDown(controller.dispose);
      await controller.refresh();
      final seen = <int?>[];
      controller.chosen.addListener(() => seen.add(controller.chosen.value));
      // Set behind the controller's back, and the forecast goes off.
      api.chartTimeMs = w.nowMs + w.hourMs;
      api.fieldLayerList = [w.windLayer(on: false)];
      await controller.refresh();
      expect(seen, isEmpty);
      expect(controller.time.isNow, isTrue);
    });
  });

  group('the bar', () {
    eachVariant('shows now, then not now in the caution colour', (
      tester,
      v,
    ) async {
      await pumpBar(tester, v);
      expect(find.text('Tue 14:00  now'), findsOneWidget);
      expect(find.byKey(const Key('timeBarNow')), findsNothing);
      expect(find.byKey(const Key('timeBarOffset')), findsNothing);
    });

    // The thumb used to sit on the last step, as if that were now.
    eachVariant('no thumb where the slider has no such time', (
      tester,
      v,
    ) async {
      final slider = find.descendant(
        of: find.byKey(const Key('timeSlider')),
        matching: find.byType(CustomPaint),
      );
      final radius =
          (v.density == UiDensity.compact
                  ? DhruvaSizes.compact
                  : DhruvaSizes.comfortable)
              .timeBarButton *
          0.2;
      // A day after the last step, still at now: the text says so.
      api.fieldLayerList = [
        w.windLayer(run: w.nowMs - 96 * w.hourMs, hours: 72),
      ];
      await pumpBar(tester, v);
      expect(find.text('Tue 14:00  now'), findsOneWidget);
      expect(slider, isNot(paints..circle(radius: radius)));
      // Back into the data, and the thumb is there.
      await tester.tap(find.byKey(const Key('timeBarPrevious')));
      await tester.pump();
      expect(find.text('Showing Mon 28 Dec 14:00, not now'), findsOneWidget);
      expect(slider, paints..circle(radius: radius));
      // A forecast that starts later than now is the same.
      controller.now();
      api.fieldLayerList = [w.windLayer(run: w.nowMs + 6 * w.hourMs)];
      await controller.refresh();
      await tester.pump();
      expect(slider, isNot(paints..circle(radius: radius)));
    });

    eachVariant('not_now_caution_shown', (tester, v) async {
      await pumpBar(tester, v);
      // Wed 02:00 is 12 h on.
      controller.seek(DateTime.utc(2026, 12, 30, 2).millisecondsSinceEpoch);
      await tester.pump();
      final text = find.byKey(const Key('timeBarText'));
      expect(
        find.text('Showing Wed 30 Dec 02:00, not now'),
        findsOneWidget,
        reason: 'the line says so',
      );
      final theme = Theme.of(tester.element(text));
      final style = tester.widget<Text>(text).style!;
      expect(style.color, theme.extension<DhruvaColors>()!.warning);
      expect(find.text('+12 h'), findsOneWidget);
      expect(find.byKey(const Key('timeBarNow')), findsOneWidget);
      // The engine was told, and Now takes it back.
      expect(api.chartTimeSets.last, isNotNull);
      await tester.tap(find.byKey(const Key('timeBarNow')));
      await tester.pump();
      expect(api.chartTimeSets.last, isNull);
      expect(find.text('Tue 14:00  now'), findsOneWidget);
      expect(find.byKey(const Key('timeBarNow')), findsNothing);
    });

    for (final width in [411.0, 320.0]) {
      eachVariant('not_now_line_shows_the_whole_time_${width.toInt()}', (
        tester,
        v,
      ) async {
        await controller.refresh();
        addTearDown(controller.dispose);
        await pumpPage(
          tester,
          v,
          Scaffold(
            body: Align(
              alignment: Alignment.bottomCenter,
              child: TimeBar(controller: controller, units: w.units),
            ),
          ),
          view: Size(width, 914),
        );
        controller.seek(DateTime.utc(2026, 12, 30, 2).millisecondsSinceEpoch);
        await tester.pump();
        expect(tester.takeException(), isNull);
        final text = find.byKey(const Key('timeBarText'));
        expect(find.text('Showing Wed 30 Dec 02:00, not now'), findsOneWidget);
        expect(
          tester.widget<Text>(text).overflow,
          isNot(TextOverflow.ellipsis),
        );
        // Laid out whole: no line is cut, and it stays inside the screen.
        final box = tester.renderObject<RenderParagraph>(text);
        expect(box.didExceedMaxLines, isFalse);
        final r = tester.getRect(text);
        expect(r.left, greaterThanOrEqualTo(0));
        expect(r.right, lessThanOrEqualTo(width));
        final now = tester.getRect(find.byKey(const Key('timeBarNow')));
        expect(now.right, lessThanOrEqualTo(width));
        expect(find.text('+12 h'), findsOneWidget);
      });
    }

    eachVariant('play is a play icon, and pause while playing', (
      tester,
      v,
    ) async {
      await pumpBar(tester, v);
      expect(find.byIcon(Icons.play_arrow), findsOneWidget);
      expect(find.byIcon(Icons.fast_forward), findsNothing);
      expect(find.byTooltip('Play'), findsOneWidget);
      await tester.tap(find.byKey(const Key('timeBarPlay')));
      await tester.pump();
      expect(find.byIcon(Icons.pause), findsOneWidget);
      expect(find.byTooltip('Pause'), findsOneWidget);
    });

    eachVariant('Now is in the strong text colour of the mode', (
      tester,
      v,
    ) async {
      await pumpBar(tester, v);
      controller.seek(w.nowMs + 12 * w.hourMs);
      await tester.pump();
      final button = tester.widget<TextButton>(
        find.byKey(const Key('timeBarNow')),
      );
      final colour = button.style!.foregroundColor!.resolve({});
      final theme = Theme.of(tester.element(find.byKey(const Key('timeBar'))));
      expect(colour, theme.colorScheme.onSurface);
      if (v.night) {
        // Red on black: no white.
        expect(colour!.r * 255 > 235 && colour.g * 255 > 235, isFalse);
      }
    });

    eachVariant('previous and next step through the forecast steps', (
      tester,
      v,
    ) async {
      await pumpBar(tester, v);
      await tester.tap(find.byKey(const Key('timeBarNext')));
      await tester.pump();
      expect(api.chartTimeMs, w.nowMs + w.hourMs);
      await tester.tap(find.byKey(const Key('timeBarNext')));
      await tester.pump();
      expect(api.chartTimeMs, w.nowMs + 2 * w.hourMs);
      await tester.tap(find.byKey(const Key('timeBarPrevious')));
      await tester.pump();
      expect(api.chartTimeMs, w.nowMs + w.hourMs);
    });

    eachVariant('play_steps_one_hour_per_half_second', (tester, v) async {
      await pumpBar(tester, v);
      await tester.tap(find.byKey(const Key('timeBarPlay')));
      await tester.pump();
      expect(controller.playing, isTrue);
      expect(api.chartTimeSets, isEmpty, reason: 'nothing before 0.5 s');
      await tester.pump(const Duration(milliseconds: 500));
      expect(api.chartTimeMs, w.nowMs + w.hourMs);
      await tester.pump(const Duration(milliseconds: 500));
      await tester.pump(const Duration(milliseconds: 500));
      expect(api.chartTimeMs, w.nowMs + 3 * w.hourMs);
      expect(find.byIcon(Icons.pause), findsOneWidget);
      // Pause stops it where it is.
      await tester.tap(find.byKey(const Key('timeBarPlay')));
      await tester.pump();
      await tester.pump(const Duration(seconds: 2));
      expect(api.chartTimeMs, w.nowMs + 3 * w.hourMs);
      expect(controller.playing, isFalse);
    });

    testWidgets('a tap and a drag on the slider move the time', (tester) async {
      await pumpBar(
        tester,
        const Variant(UiDensity.comfortable, false, ColourModeDto.day),
      );
      final rect = tester.getRect(find.byKey(const Key('timeSlider')));
      // The middle of 72 h of forecast from the run, in whole minutes.
      await tester.tapAt(rect.center);
      await tester.pump();
      final steps = controller.steps;
      expect(
        api.chartTimeMs!,
        closeTo((steps.first + steps.last) / 2, 2 * w.hourMs),
      );
      // The chart follows a drag, and the lift commits where it ends.
      final before = api.chartTimeSets.length;
      final g = await tester.startGesture(rect.center);
      await g.moveBy(Offset(rect.width / 8, 0));
      await g.moveBy(Offset(rect.width / 8, 0));
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.chartTimeSets.length, greaterThan(before));
      await g.up();
      await tester.pump();
      expect(
        api.chartTimeMs!,
        closeTo(steps.first + (steps.last - steps.first) * 0.75, 2 * w.hourMs),
      );
    });

    testWidgets('play stops at the last step', (tester) async {
      api.fieldLayerList = [w.windLayer(hours: 2)];
      // Run starts 8 h before now: only 2 h of forecast are left to play.
      api.fieldLayerList = [w.windLayer(run: w.nowMs - w.hourMs, hours: 3)];
      await pumpBar(
        tester,
        const Variant(UiDensity.compact, false, ColourModeDto.day),
      );
      await tester.tap(find.byKey(const Key('timeBarPlay')));
      for (var i = 0; i < 6; i++) {
        await tester.pump(const Duration(milliseconds: 500));
      }
      expect(controller.playing, isFalse);
      expect(api.chartTimeMs, w.nowMs + 2 * w.hourMs);
    });

    testWidgets('no plugin system: the time stays at now and play stops', (
      tester,
    ) async {
      api.chartTimeWorks = false;
      await pumpBar(
        tester,
        const Variant(UiDensity.comfortable, false, ColourModeDto.day),
      );
      await tester.tap(find.byKey(const Key('timeBarNext')));
      await tester.pump();
      // The engine did not move: the bar still says now (it reads back).
      expect(find.text('Tue 14:00  now'), findsOneWidget);
      expect(find.byKey(const Key('timeBarNow')), findsNothing);
      await tester.tap(find.byKey(const Key('timeBarPlay')));
      await tester.pump(const Duration(milliseconds: 500));
      await tester.pump(const Duration(milliseconds: 500));
      expect(controller.playing, isFalse);
      expect(find.text('Tue 14:00  now'), findsOneWidget);
    });

    testWidgets('hidden while no forecast is on, and back to now', (
      tester,
    ) async {
      await pumpBar(
        tester,
        const Variant(UiDensity.compact, false, ColourModeDto.day),
      );
      expect(find.byKey(const Key('timeBar')), findsOneWidget);
      controller.seek(w.nowMs + 5 * w.hourMs);
      await tester.pump();
      api.fieldLayerList = [w.windLayer(on: false)];
      await controller.refresh();
      await tester.pump();
      expect(find.byKey(const Key('timeBar')), findsNothing);
      expect(api.chartTime().isNow, isTrue, reason: 'no forecast left behind');
    });

    for (final density in UiDensity.values) {
      for (final (where, size, wide) in const [
        ('wide', Size(1366, 768), true),
        ('phone', Size(412, 915), false),
      ]) {
        testWidgets('the arrows and Play by the line, $where ${density.name}', (
          tester,
        ) async {
          tester.view.physicalSize = size;
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          addTearDown(controller.dispose);
          await controller.refresh();
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(ColourModeDto.day, density: density),
              home: WideScope(
                child: Scaffold(
                  body: Align(
                    alignment: Alignment.bottomCenter,
                    child: TimeBar(controller: controller, units: w.units),
                  ),
                ),
              ),
            ),
          );
          final sizes = DhruvaSizes.forDensity(density);
          final slider = find.byKey(const Key('timeSlider'));
          final box = tester.getRect(slider);
          final line = wide
              ? sizes.timeBarButton / 2
              : sizes.timeBarButton * 0.36;
          expect(
            find.descendant(of: slider, matching: find.byType(CustomPaint)),
            paints..line(p1: Offset(0, line), p2: Offset(box.width, line)),
          );
          for (final k in ['timeBarPrevious', 'timeBarNext', 'timeBarPlay']) {
            final button = tester.getRect(find.byKey(Key(k)));
            expect(button.height, sizes.timeBarButton);
            // Wide: on the line. A phone: as before.
            expect(
              button.center.dy - box.top,
              closeTo(wide ? line : sizes.timeBarButton / 2, 0.5),
              reason: k,
            );
          }
          if (!wide) expect(box.height, sizes.timeBarButton);
        });
      }
    }

    eachVariant('buttons_meet_tap_floor_in_both_sizes', (tester, v) async {
      await pumpBar(tester, v);
      controller.seek(w.nowMs + 12 * w.hourMs);
      await tester.pump();
      expectFloor(tester, v.floor, v.name);
      final slider = tester.getRect(find.byKey(const Key('timeSlider')));
      expect(slider.height, greaterThanOrEqualTo(v.floor));
      final bar = tester.getRect(find.byKey(const Key('timeBar')));
      final sizes = DhruvaSizes.forDensity(v.density);
      expect(bar.height, greaterThanOrEqualTo(sizes.timeBarHeight));
    });

    eachVariant('Night: no white', (tester, v) async {
      await pumpBar(tester, v);
      controller.seek(w.nowMs + 12 * w.hourMs);
      await tester.pump();
      await expectNoWhite(tester, v);
    });
  });

  group('along a range', () {
    int at(int day, [int hour = 0, int minute = 0]) =>
        DateTime.utc(2026, 12, day, hour, minute).millisecondsSinceEpoch;

    /// Wed 06:00 to Fri 06:00: two days, after now (Tue 14:00).
    final trip = (from: at(30, 6), to: at(32, 6));

    /// Holds now.
    final today = (from: at(29, 12), to: at(29, 20));

    ChartTimeController make({PanelUnits units = w.units}) {
      controller.dispose();
      controller = ChartTimeController(
        api: api,
        nowMs: () => w.nowMs,
        units: () => units,
      );
      return controller;
    }

    Future<ChartTimeController> ready({PanelUnits units = w.units}) async {
      final c = make(units: units);
      addTearDown(c.dispose);
      await c.refresh();
      return c;
    }

    Future<void> settled() => Future<void>.delayed(Duration.zero);

    test('the ends and the steps are the range\'s', () async {
      final c = await ready();
      final whole = c.steps;
      c.setSpan(trip);
      expect((c.first, c.last), (trip.from, trip.to));
      expect(c.steps.length, 49);
      expect(c.steps[1] - c.steps[0], w.hourMs);
      c.setSpan(null);
      expect(c.steps, whole);
      expect((c.first, c.last), (whole.first, whole.last));
    });

    test('a time outside goes to its start, once', () async {
      final c = await ready();
      var told = 0;
      c.addListener(() => told++);
      c.setSpan(trip);
      expect(c.chosen.value, trip.from);
      expect(told, greaterThan(0));
      c.now();
      await settled();
      expect(c.time.isNow, isTrue);
      // Never again by itself: not the minute's read, not the same range.
      await c.refresh();
      c.setSpan((from: trip.from, to: trip.to));
      await c.refresh();
      expect(c.time.isNow, isTrue);
      // Another route is another range.
      c.setSpan((from: trip.from, to: trip.to + w.hourMs));
      expect(c.chosen.value, trip.from);
    });

    testWidgets("the minute's refresh never moves the time again", (
      tester,
    ) async {
      final c = make();
      addTearDown(c.dispose);
      await c.refresh();
      c.setSpan(trip);
      c.seek(trip.from + 3 * w.hourMs);
      final sets = api.chartTimeSets.length;
      await tester.pump(const Duration(minutes: 3));
      expect(api.chartTimeSets.length, sets);
      expect(c.chosen.value, trip.from + 3 * w.hourMs);
    });

    test('a time inside stays, now too', () async {
      final c = await ready();
      c.setSpan(today);
      expect(c.time.isNow, isTrue);
      expect(api.chartTimeSets, isEmpty);
      c.setSpan(null);
      expect(api.chartTimeSets, isEmpty);
    });

    test('closing goes back to now if only the app moved the time', () async {
      final c = await ready();
      c.setSpan(trip);
      c.setSpan(null);
      expect(c.time.isNow, isTrue);
    });

    test('a second range that moves it again keeps that', () async {
      final c = await ready();
      c.setSpan(trip);
      c.setSpan((from: at(31), to: at(31, 12)));
      expect(c.chosen.value, at(31));
      c.setSpan(null);
      expect(c.time.isNow, isTrue);
    });

    test('a time the person chose stays when it closes', () async {
      final moves = <String, void Function(ChartTimeController)>{
        'seek': (c) => c.seek(trip.from + w.hourMs),
        'next': (c) => c.next(),
        'previous': (c) {
          c.seek(trip.to);
          c.previous();
        },
        'play': (c) {
          c.togglePlay();
          c.stopPlay();
        },
        'drag': (c) {
          c.drag(trip.from + w.hourMs);
          c.seek(trip.from + w.hourMs);
        },
      };
      for (final MapEntry(key: how, value: move) in moves.entries) {
        api.setChartTime(null);
        final c = make();
        await c.refresh();
        c.setSpan(trip);
        move(c);
        final chosen = c.chosen.value;
        expect(chosen, isNotNull, reason: how);
        c.setSpan(null);
        expect(c.chosen.value, chosen, reason: how);
      }
      addTearDown(controller.dispose);
    });

    test('a time chosen before it opened stays when it closes', () async {
      final c = await ready();
      c.seek(w.nowMs + w.hourMs);
      c.setSpan(trip);
      expect(c.chosen.value, trip.from);
      c.setSpan(null);
      expect(c.chosen.value, trip.from);
    });

    test('Now clears it: a later time by hand stays', () async {
      final c = await ready();
      c.setSpan(trip);
      c.now();
      c.seek(trip.from + w.hourMs);
      c.setSpan(null);
      expect(c.chosen.value, trip.from + w.hourMs);
    });

    test('may not move: the range changes, the time does not', () async {
      final c = await ready();
      c.setSpan(trip, mayMove: false);
      expect(c.first, trip.from);
      expect(c.time.isNow, isTrue);
      await c.refresh();
      c.setSpan(trip);
      await c.refresh();
      expect(api.chartTimeSets, isEmpty);
      // Closing during an alarm still gives the app's own move back.
      c.setSpan((from: at(31), to: at(31, 12)));
      c.setSpan(null, mayMove: false);
      expect(c.time.isNow, isTrue);
      // But not a time the person chose.
      c.setSpan(trip);
      c.seek(trip.from + w.hourMs);
      c.setSpan(null, mayMove: false);
      expect(c.chosen.value, trip.from + w.hourMs);
    });

    test('off the page the app\'s move is taken back, and owed', () async {
      final c = await ready();
      c.setSpan(trip);
      c.setBarOnPage(false);
      expect(c.time.isNow, isTrue);
      await c.refresh();
      expect(c.time.isNow, isTrue);
      c.setBarOnPage(true);
      expect(c.chosen.value, trip.from);
      // And it is still the app's.
      c.setSpan(null);
      expect(c.time.isNow, isTrue);
    });

    test('a range given while the bar is away waits for it', () async {
      final c = await ready();
      c.setBarOnPage(false);
      c.setSpan(trip);
      await c.refresh();
      expect(api.chartTimeSets, isEmpty);
      c.setBarOnPage(true);
      expect(c.chosen.value, trip.from);
    });

    test('a time moved by hand stays when the bar goes', () async {
      final c = await ready();
      c.setSpan(trip);
      c.seek(trip.from + w.hourMs);
      c.setBarOnPage(false);
      c.setBarOnPage(true);
      expect(c.chosen.value, trip.from + w.hourMs);
    });

    test('after an alarm the bar coming and going moves nothing', () async {
      final c = await ready();
      c.setSpan(trip);
      c.setSpan(trip, mayMove: false);
      // The alarm's strip takes the bar: now is the safe one.
      c.setBarOnPage(false);
      expect(c.time.isNow, isTrue);
      c.setSpan(trip);
      c.setBarOnPage(true);
      expect(c.time.isNow, isTrue);
      // Nor a range that came while it could not move.
      c.setBarOnPage(false);
      c.setSpan((from: at(31), to: at(31, 12)), mayMove: false);
      c.setBarOnPage(true);
      expect(c.time.isNow, isTrue);
    });

    test('nothing on yet: it moves when the drawing arrives, once', () async {
      api.fieldLayerList = [w.windLayer(on: false)];
      final c = await ready();
      c.setSpan(trip);
      expect(api.chartTimeSets, isEmpty);
      api.fieldLayerList = [w.windLayer()];
      await c.refresh();
      expect(c.chosen.value, trip.from);
      c.now();
      await settled();
      await c.refresh();
      expect(c.time.isNow, isTrue);
      // And closing after a late move still goes back.
      c.setSpan(null);
      expect(c.time.isNow, isTrue);
    });

    test('nothing on yet, then an alarm: it never moves', () async {
      api.fieldLayerList = [w.windLayer(on: false)];
      final c = await ready();
      c.setSpan(trip);
      c.setSpan(trip, mayMove: false);
      api.fieldLayerList = [w.windLayer()];
      await c.refresh();
      expect(api.chartTimeSets, isEmpty);
    });

    test('a range closed before anything was on is not owed', () async {
      api.fieldLayerList = [w.windLayer(on: false)];
      final c = await ready();
      c.setSpan(trip);
      c.setSpan(null);
      api.fieldLayerList = [w.windLayer()];
      await c.refresh();
      expect(api.chartTimeSets, isEmpty);
    });

    test('steps: by the length, with both ends', () async {
      final c = await ready();
      // One hour: 5 minutes, and the ends off the clock's steps.
      final hour = (from: at(30, 6, 2), to: at(30, 7, 2));
      c.setSpan(hour);
      expect(c.steps, [
        hour.from,
        for (var m = 5; m <= 60; m += 5) at(30, 6, m),
        hour.to,
      ]);
      // Twenty days: 12 h.
      final long = (from: at(30, 6), to: at(50, 6));
      c.setSpan(long);
      expect(c.steps.first, long.from);
      expect(c.steps[1], at(30, 12));
      expect(c.steps[2] - c.steps[1], 12 * w.hourMs);
      expect(c.steps.last, long.to);
      expect(c.steps.length, lessThanOrEqualTo(62));
      // A range of years still has few steps.
      c.setSpan((from: 0, to: DateTime.utc(9999).millisecondsSinceEpoch));
      expect(c.steps.length, lessThanOrEqualTo(62));
    });

    test('Previous and Next go to the clock steps', () async {
      final c = await ready();
      c.setSpan((from: at(30, 6, 2), to: at(30, 7, 2)));
      expect(c.previousStep, isNull);
      c.next();
      expect(c.chosen.value, at(30, 6, 5));
      c.previous();
      expect(c.chosen.value, at(30, 6, 2));
      // From outside the range, into it.
      c.now();
      expect(c.previousStep, isNull);
      expect(c.nextStep, at(30, 6, 2));
    });

    test('steps are whole in a zone of half hours', () async {
      const units = PanelUnits(deviceOffset: _india);
      final c = await ready(units: units);
      c.setSpan(trip);
      // Whole hours there are half hours here.
      expect(c.steps[1], at(30, 6, 30));
      expect(c.steps[2], at(30, 7, 30));
      expect((c.steps.first, c.steps.last), (trip.from, trip.to));
    });

    test('steps stay whole across a change of the clocks', () async {
      // +01:00 until Wed 01:00 UTC, then +00:00: an hour comes twice.
      final units = PanelUnits(
        deviceOffset: (t) => t.millisecondsSinceEpoch < at(30, 1)
            ? const Duration(hours: 1)
            : Duration.zero,
      );
      final c = await ready(units: units);
      c.setSpan((from: at(29, 23), to: at(30, 3)));
      expect(c.steps, [
        for (var m = 0; m <= 240; m += 5) at(29, 23) + m * 60000,
      ]);
    });

    testWidgets('Play goes a step every 0.3 s and ends at the end', (
      tester,
    ) async {
      final c = make();
      addTearDown(c.dispose);
      await c.refresh();
      final range = (from: at(30, 6), to: at(30, 7));
      c.setSpan(range);
      c.now();
      // From outside: from the start.
      c.togglePlay();
      expect(c.chosen.value, range.from);
      await tester.pump(const Duration(milliseconds: 299));
      expect(c.chosen.value, range.from);
      await tester.pump(const Duration(milliseconds: 1));
      expect(c.chosen.value, at(30, 6, 5));
      await tester.pump(const Duration(seconds: 5));
      expect(c.playing, isFalse);
      expect(c.chosen.value, range.to);
      // From the end: from the start again.
      c.togglePlay();
      expect(c.chosen.value, range.from);
      // The range changes: it stops.
      c.setSpan(trip);
      expect(c.playing, isFalse);
      final sets = api.chartTimeSets.length;
      await tester.pump(const Duration(seconds: 2));
      expect(api.chartTimeSets.length, sets);
    });

    testWidgets('a drag sets the time at most every 100 ms, with no reread', (
      tester,
    ) async {
      final c = make();
      addTearDown(c.dispose);
      await c.refresh();
      c.setSpan(trip);
      await tester.pump();
      final reads = api.fieldLayersCalls;
      final sets = api.chartTimeSets.length;
      c.drag(at(30, 7));
      expect(c.chosen.value, at(30, 7));
      c.drag(at(30, 8));
      c.drag(at(30, 9));
      expect(api.chartTimeSets.length, sets + 1);
      await tester.pump(const Duration(milliseconds: 100));
      // Where the finger is now, also if it rests.
      expect(api.chartTimeSets.length, sets + 2);
      expect(c.chosen.value, at(30, 9));
      await tester.pump(const Duration(seconds: 1));
      expect(api.chartTimeSets.length, sets + 2);
      expect(api.fieldLayersCalls, reads);
      c.seek(at(30, 10));
      await tester.pump();
      expect(api.fieldLayersCalls, greaterThan(reads));
    });

    testWidgets('a cancelled drag puts the time back', (tester) async {
      final c = make();
      addTearDown(c.dispose);
      await c.refresh();
      c.setSpan(trip);
      c.drag(at(30, 9));
      c.drag(at(30, 10));
      c.cancelDrag();
      await tester.pump(const Duration(seconds: 1));
      expect(c.chosen.value, trip.from);
      // It was the app's time before, and still is.
      c.setSpan(null);
      expect(c.time.isNow, isTrue);
      // From now, back to now.
      c.drag(w.nowMs + w.hourMs);
      c.cancelDrag();
      expect(c.time.isNow, isTrue);
    });

    test('the data ends at the last step of the shown forecasts', () async {
      api.fieldLayerList = [
        w.windLayer(hours: 10),
        w.windLayer(id: 'b', hours: 20),
        w.windLayer(id: 'c', hours: 90, on: false),
      ];
      final c = await ready();
      expect(c.dataEnd, w.runMs + 20 * w.hourMs);
      api.fieldLayerList = [w.windLayer(on: false)];
      await c.refresh();
      expect(c.dataEnd, isNull);
    });

    test('a time not now has its date, in UTC too', () async {
      const utc = PanelUnits(zone: TideTimeZone.utc);
      expect(
        chartTimeText(ChartTimeDto(utcMs: at(30, 2), isNow: false), w.units),
        'Showing Wed 30 Dec 02:00, not now',
      );
      expect(
        chartTimeText(ChartTimeDto(utcMs: at(30, 2), isNow: false), utc),
        'Showing Wed 30 Dec 02:00 UTC, not now',
      );
      expect(
        chartTimeText(ChartTimeDto(utcMs: w.nowMs, isNow: true), utc),
        'Tue 14:00 UTC  now',
      );
    });

    test('ticks: at most 12, on the clock', () {
      List<String> names(int from, int to) => [
        for (final (_, name, _) in rangeTicks(from, to, w.units)) name,
      ];
      expect(names(at(30, 6, 2), at(30, 7, 2)), [
        '06:15',
        '06:30',
        '06:45',
        '07:00',
      ]);
      expect(names(at(30, 22), at(31, 2)), [
        '22:00',
        '23:00',
        'Thu',
        '01:00',
        '02:00',
      ]);
      // Two days: every 6 h.
      expect(names(trip.from, trip.to), [
        '06:00',
        '12:00',
        '18:00',
        'Thu',
        '06:00',
        '12:00',
        '18:00',
        'Fri',
        '06:00',
      ]);
      // Too long for 12 day ticks: day ticks as the whole forecast has.
      expect([
        for (final (ms, n, _) in rangeTicks(at(30), at(50), w.units)) (ms, n),
      ], dayTicks(at(30), at(50), w.units));
      expect(
        rangeTicks(
          trip.from,
          trip.to,
          const PanelUnits(deviceOffset: _india),
        ).first.$1,
        at(30, 6, 30),
      );
    });

    final slider = find.descendant(
      of: find.byKey(const Key('timeSlider')),
      matching: find.byType(CustomPaint),
    );

    double knob(Variant v) =>
        DhruvaSizes.forDensity(v.density).timeBarButton * 0.2;

    Future<void> pumpRange(
      WidgetTester tester,
      Variant v, {
      Size view = phone,
    }) async {
      addTearDown(controller.dispose);
      await controller.refresh();
      await pumpPage(
        tester,
        v,
        Scaffold(
          body: Align(
            alignment: Alignment.bottomCenter,
            child: TimeBar(controller: controller, units: w.units),
          ),
        ),
        view: view,
      );
    }

    eachVariant('says not now at the start; no knob once Now is pressed', (
      tester,
      v,
    ) async {
      await pumpRange(tester, v);
      controller.setSpan(trip);
      await tester.pump();
      expect(find.text('Showing Wed 30 Dec 06:00, not now'), findsOneWidget);
      expect(slider, paints..circle(x: 0, radius: knob(v)));
      expectFloor(tester, v.floor, v.name);
      await expectNoWhite(tester, v);
      await tester.tap(find.byKey(const Key('timeBarNow')));
      await tester.pump();
      expect(find.text('Tue 14:00  now'), findsOneWidget);
      expect(slider, isNot(paints..circle(radius: knob(v))));
    });

    eachVariant('the chart follows the knob', (tester, v) async {
      await pumpRange(tester, v);
      controller.setSpan(trip);
      await tester.pump();
      final rect = tester.getRect(find.byKey(const Key('timeSlider')));
      final g = await tester.startGesture(rect.center);
      await g.moveBy(Offset(rect.width / 8, 0));
      await g.moveBy(Offset(rect.width / 8, 0));
      await tester.pump(const Duration(milliseconds: 100));
      // Three quarters along, and the finger is still down.
      expect(
        api.chartTimeMs!,
        closeTo(trip.from + 36 * w.hourMs, w.hourMs / 2),
      );
      await g.moveBy(Offset(-rect.width, 0));
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.chartTimeMs, trip.from);
      await g.up();
      await tester.pump();
      expect(api.chartTimeMs, trip.from);
    });

    eachVariant('the left end has a knob, also off the whole minute', (
      tester,
      v,
    ) async {
      await pumpRange(tester, v);
      final range = (from: trip.from + 30000, to: trip.to);
      controller.setSpan(range);
      await tester.pump();
      final rect = tester.getRect(find.byKey(const Key('timeSlider')));
      await tester.tapAt(rect.centerLeft);
      await tester.pump();
      expect(api.chartTimeMs, range.from);
      expect(slider, paints..circle(x: 0, radius: knob(v)));
    });

    eachVariant('a cancelled drag on the slider changes nothing', (
      tester,
      v,
    ) async {
      await pumpRange(tester, v);
      controller.setSpan(trip);
      await tester.pump();
      final rect = tester.getRect(find.byKey(const Key('timeSlider')));
      final g = await tester.startGesture(rect.center);
      await g.moveBy(Offset(rect.width / 8, 0));
      await g.moveBy(Offset(rect.width / 8, 0));
      await tester.pump();
      await g.cancel();
      await tester.pump(const Duration(milliseconds: 200));
      expect(api.chartTimeMs, trip.from);
      expect(slider, paints..circle(x: 0, radius: knob(v)));
    });

    eachVariant('the drag goes on when a line appears above the slider', (
      tester,
      v,
    ) async {
      api.fieldGapsAt = (t) => t > trip.from + 24 * w.hourMs
          ? [
              FieldGapDto(
                plugin: 'org.example.buoys',
                pluginName: 'Buoys',
                quantities: const [],
                before: false,
                edgeMs: trip.from + 24 * w.hourMs,
              ),
            ]
          : const [];
      controller.dispose();
      controller = ChartTimeController(
        api: api,
        nowMs: () => w.nowMs,
        place: () => const LatLonDto(lat: 18.9, lon: 72.8),
      );
      await pumpRange(tester, v);
      controller.setSpan(trip);
      await tester.pump();
      final rect = tester.getRect(find.byKey(const Key('timeSlider')));
      final g = await tester.startGesture(rect.centerLeft);
      await g.moveBy(Offset(rect.width / 2, 0));
      await g.moveBy(Offset(rect.width / 4, 0));
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.textContaining('data after Thu 31 Dec'), findsOneWidget);
      await g.moveBy(Offset(-rect.width, 0));
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.chartTimeMs, trip.from);
      await g.up();
    });

    eachVariant('a bar taken away mid-drag sets nothing more', (
      tester,
      v,
    ) async {
      await pumpRange(tester, v);
      controller.setSpan(trip);
      await tester.pump();
      final rect = tester.getRect(find.byKey(const Key('timeSlider')));
      final g = await tester.startGesture(rect.centerLeft);
      await g.moveBy(Offset(rect.width / 2, 0));
      await g.moveBy(Offset(rect.width / 4, 0));
      final sets = api.chartTimeSets.length;
      await pumpPage(tester, v, const Scaffold());
      await tester.pump(const Duration(milliseconds: 200));
      expect(api.chartTimeSets.length, sets);
      await g.up();
    });

    /// The dots of the slider's line.
    final dots = paints..something((method, _) => method == #drawPoints);

    eachVariant('the line is dotted after the shown forecast ends', (
      tester,
      v,
    ) async {
      // Ends Wed 06:00 + 24 h: half way along the range.
      api.fieldLayerList = [w.windLayer(hours: 48)];
      await pumpRange(tester, v);
      controller.setSpan(trip);
      await tester.pump();
      final half = tester.getSize(slider).width / 2;
      // Solid to the middle, dots only after it.
      expect(
        slider,
        paints
          ..something(
            (method, args) =>
                method == #drawLine &&
                ((args[1] as Offset).dx - half).abs() < 1,
          )
          ..something(
            (method, args) =>
                method == #drawPoints &&
                (args[1] as List<Offset>).every((o) => o.dx > half),
          ),
      );
      // Data to the end: none.
      api.fieldLayerList = [w.windLayer()];
      await controller.refresh();
      await tester.pump();
      expect(slider, isNot(dots));
    });

    eachVariant('no dots where no forecast is shown', (tester, v) async {
      api.fieldLayerList = [w.windLayer(on: false)];
      api.pluginLayerList = [
        const PluginLayerInfoDto(
          plugin: 'org.example.buoys',
          layer: 'l',
          name: 'Buoys',
          on_: true,
          opacity: 1,
          stopped: false,
          timed: true,
          timeState: 0,
        ),
      ];
      api.pluginTimed[('org.example.buoys', 'l')] = [];
      await pumpRange(tester, v);
      controller.setSpan(trip);
      await tester.pump();
      expect(find.byKey(const Key('timeSlider')), findsOneWidget);
      expect(slider, isNot(dots));
    });

    for (final width in [320.0, 411.0]) {
      eachVariant('the names never touch at ${width.toInt()} wide', (
        tester,
        v,
      ) async {
        api.fieldLayerList = [w.windLayer(hours: 600)];
        await pumpRange(tester, v, view: Size(width, 700));
        for (final range in [
          (from: at(30, 6, 2), to: at(30, 7, 2)),
          (from: at(30, 20), to: at(31, 7)),
          trip,
          (from: at(30, 6), to: at(50, 6)),
        ]) {
          controller.setSpan(range);
          await tester.pump();
          final paint = tester.widget<CustomPaint>(slider);
          final canvas = TestRecordingCanvas();
          paint.painter!.paint(canvas, tester.getSize(slider));
          final names = [
            for (final call in canvas.invocations)
              if (call.invocation.memberName == #drawParagraph)
                (
                  (call.invocation.positionalArguments[1] as Offset).dx,
                  (call.invocation.positionalArguments[0] as Paragraph)
                      .longestLine,
                ),
          ]..sort((a, b) => a.$1.compareTo(b.$1));
          expect(names, isNotEmpty);
          for (var i = 1; i < names.length; i++) {
            expect(
              names[i].$1,
              greaterThan(names[i - 1].$1 + names[i - 1].$2),
              reason: '$range $names',
            );
          }
          expect(names.last.$1 + names.last.$2, lessThanOrEqualTo(width));
        }
      });
    }

    test('day names win over hour names', () {
      // Midnight between two hours that would both touch it.
      expect(labelsByRank([(0, 40), (30, 30), (55, 40)], [2, 0, 2], 4), [1]);
      expect(labelsByRank([(0, 20), (30, 30), (70, 20)], [2, 0, 1], 4), [
        0,
        1,
        2,
      ]);
    });
  });

  testWidgets('a new forecast shows at once, with its own steps', (
    tester,
  ) async {
    addTearDown(controller.dispose);
    tester.view.physicalSize = const Size(500, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    api.fieldLayerList = const [];
    await tester.pumpWidget(DhruvaApp(api: api, initialSize: UiSize.compact));
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.byKey(const Key('timeSlider')), findsNothing);
    api.fieldLayerList = [w.windLayer()];
    api.emitFieldsChanged();
    // Two frames, no time: not the one-minute refresh.
    await tester.pump();
    await tester.pump();
    expect(find.byKey(const Key('timeSlider')), findsOneWidget);
  });

  group('while a route is drawn', () {
    for (final density in UiDensity.values) {
      for (final size in const [
        Size(500, 900),
        Size(1000, 600),
        Size(640, 360),
      ]) {
        testWidgets('edit_hides_the_bar_and_stops_play '
            '[${density.name} ${size.width.toInt()}x${size.height.toInt()}]', (
          tester,
        ) async {
          tester.view.physicalSize = size;
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            DhruvaApp(
              api: api,
              initialSize: density == UiDensity.compact
                  ? UiSize.compact
                  : UiSize.comfortable,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          // Not now, and playing.
          await tester.tap(find.byKey(const Key('timeBarNext')));
          await tester.pump();
          await tester.tap(find.byKey(const Key('timeBarPlay')));
          await tester.pump(const Duration(milliseconds: 500));
          expect(find.byIcon(Icons.pause), findsOneWidget);
          final menu = find.byKey(const Key('menuButton')).hitTestable();
          if (menu.evaluate().isNotEmpty) {
            await tester.tap(menu);
            await tester.pumpAndSettle();
          }
          await newRouteFromMenu(tester);
          expect(find.byKey(const Key('doneButton')), findsOneWidget);
          // Play stopped: the time does not move on.
          final at = api.chartTimeMs;
          await tester.pump(const Duration(seconds: 2));
          expect(api.chartTimeMs, at);
          expect(find.byIcon(Icons.pause), findsNothing);
          // The bar is away; the edit bar says not now, and is whole on
          // the screen.
          expect(find.byKey(const Key('timeBar')), findsNothing);
          expect(find.textContaining('not now'), findsOneWidget);
          final screen = Offset.zero & size;
          for (final k in const ['doneButton', 'cancelEditButton']) {
            final r = tester.getRect(find.byKey(Key(k)));
            expect(screen.contains(r.topLeft), isTrue, reason: '$k $r');
            expect(
              screen.contains(r.bottomRight - const Offset(0.1, 0.1)),
              isTrue,
              reason: '$k $r',
            );
          }
        });
      }
    }
  });

  group('on the chart page', () {
    const mob = MobStateDto(
      active: true,
      marks: [
        MobMarkDto(
          id: 'a',
          number: 1,
          pressedAtMs: 1,
          pos: LatLonDto(lat: 15, lon: 73.8),
          placedByHand: false,
          movedByHand: false,
          simulated: false,
        ),
      ],
      targetId: 'a',
      guidance: MobGuidanceDto(
        distanceNm: 0.3,
        bearingDeg: 200,
        bearingMagDeg: 204,
        boat: LatLonDto(lat: 15.1, lon: 73.8),
      ),
      causes: [MobCauseDto(kind: MobCauseKind.press, acknowledged: false)],
      sounding: true,
      elapsedS: 65,
      tickSeq: 1,
      restored: false,
      simulatorNote: false,
    );
    final strips = [
      for (final density in UiDensity.values)
        for (final beside in [false, true]) (density, beside),
    ];
    for (final (density, beside) in strips) {
      testWidgets('time_bar_never_covers_safety_strips '
          '[${density.name} ${beside ? 'landscape' : 'portrait'}]', (
        tester,
      ) async {
        final gps = ValueNotifier<GpsOff?>(null);
        addTearDown(gps.dispose);
        final player = FakeAlarmPlayer();
        api.boat = true;
        api.fix = const PositionFixDto(
          pos: LatLonDto(lat: 15, lon: 73.8),
          sogKn: 0,
          accuracyM: 5,
          timeMs: 1766000000000,
          source: FixSourceDto.device,
        );
        api.simulating.value = true;
        api.s52RestoreErrorText = 'Saved depths could not be read.';
        // No forecast on yet: the bar is not there.
        api.fieldLayerList = [w.windLayer(on: false)];
        tester.view.physicalSize = const Size(800, 1400);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          DhruvaApp(
            api: api,
            gpsOff: gps,
            alarmService: FakeAlarmService(),
            alarmPlayer: player,
            initialInstrumentsFolded: false,
            initialSize: density == UiDensity.compact
                ? UiSize.compact
                : UiSize.comfortable,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        // Arm, drag, fail the stop three times, close anyway: the anchor
        // strip and "sound may be on" show.
        await tester.tap(find.byKey(const Key('menuButton')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('menuPlace_anchor')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('dropAnchorButton')));
        await tester.pumpAndSettle();
        api.emitAnchor(
          const AnchorStateDto(
            kind: AnchorStateKind.dragging,
            isAlarm: true,
            distanceM: 87,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        player.failStop = StateError('player hung');
        for (var i = 0; i < 3; i++) {
          await tester.tap(find.byKey(const Key('stopAlarmButton')));
          await tester.pumpAndSettle();
        }
        await tester.tap(find.byKey(const Key('closeAlarmButton')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('backButton')));
        await tester.pumpAndSettle();
        api.emitAnchor(
          const AnchorStateDto(
            kind: AnchorStateKind.watching,
            isAlarm: false,
            distanceM: 0,
            bearingDeg: 0,
          ),
        );
        player.failStop = null;
        gps.value = GpsOff.locationOff;
        api.setDataStoreError(
          const DataStoreErrorDto(
            message: 'Marks, routes and tracks could not be opened.',
            canStartNew: true,
            cause: DataStoreCauseDto.damaged,
          ),
        );
        // A MOB: its screen first, then the chart with its strip.
        api.emitMob(mob);
        await tester.pump(const Duration(milliseconds: 100));
        await tester.tap(find.byKey(const Key('mobSilenceButton')));
        await tester.pump(const Duration(milliseconds: 100));
        await tester.tap(find.byKey(const Key('mobChartButton')));
        tester.view.physicalSize = beside
            ? const Size(1300, 800)
            : const Size(700, 1300);
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('timeBar')), findsNothing);

        final safety = <Finder>[
          find.text('SIMULATOR — not real GPS').first,
          find.byKey(const Key('gpsOffBanner')),
          find.byKey(const Key('s52RestoreStrip')),
          find.byKey(const Key('dataStoreStrip')),
          find.byKey(const Key('soundMayBeOnStrip')),
          find.byKey(const Key('mobStrip')),
          find.byType(AnchorStrip),
        ];
        for (final f in safety) {
          expect(f, findsOneWidget);
        }
        final before = [for (final f in safety) tester.getRect(f)];

        void check(String when, List<Finder> all, List<Rect> was) {
          final bar = tester.getRect(find.byKey(const Key('timeBar')));
          final instruments = tester.getRect(find.byType(InstrumentStrip));
          for (var i = 0; i < all.length; i++) {
            expect(all[i], findsOneWidget, reason: '$when $i');
            final now = tester.getRect(all[i]);
            expect(
              now.top,
              closeTo(was[i].top, 0.5),
              reason: '$when: moved $i',
            );
            expect(
              now.overlaps(bar),
              isFalse,
              reason: '$when: strip $i $now under the bar $bar',
            );
          }
          // Above the instrument strip, not over it.
          expect(bar.bottom, lessThanOrEqualTo(instruments.top + 0.5));
          expect(bar.height, greaterThan(0));
        }

        // A forecast is switched on: the engine says a plugin changed.
        api.fieldLayerList = [w.windLayer()];
        api.emitPluginEvent(
          const PluginEventDto(
            kind: PluginEventKind.stateChanged,
            extensions: [],
            names: [],
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        await tester.pumpAndSettle();
        check('forecast on', safety, before);

        // The engine's events end: the monitor-lost strip joins them.
        unawaited(api.close());
        await tester.pump(const Duration(milliseconds: 100));
        await tester.pumpAndSettle();
        final monitor = find.byKey(const Key('monitorLost'));
        expect(monitor, findsOneWidget);
        final all = [...safety, monitor];
        final bar = tester.getRect(find.byKey(const Key('timeBar')));
        for (final f in all) {
          expect(
            tester.getRect(f).overlaps(bar),
            isFalse,
            reason: 'monitor lost: $f under the bar',
          );
        }
      });
    }
  });

  group('folding', () {
    var folded = true;

    Future<void> pumpFold(
      WidgetTester tester,
      Variant v, {
      bool start = true,
      TimeBarPart part = TimeBarPart.all,
      double scale = 1,
    }) async {
      folded = start;
      addTearDown(controller.dispose);
      await controller.refresh();
      tester.platformDispatcher.textScaleFactorTestValue = scale;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      await pumpPage(
        tester,
        v,
        Scaffold(
          body: Align(
            alignment: Alignment.bottomCenter,
            child: StatefulBuilder(
              builder: (context, setState) => TimeBar(
                controller: controller,
                units: w.units,
                folded: folded,
                onFold: (v) => setState(() => folded = v),
                part: part,
              ),
            ),
          ),
        ),
        view: const Size(360, 700),
      );
    }

    final bar = find.byKey(const Key('timeBar'));
    final fold = find.byKey(const Key('timeBarFold'));
    final slider = find.byKey(const Key('timeSlider'));
    final text = find.byKey(const Key('timeBarText'));
    final now = find.byKey(const Key('timeBarNow'));
    final later = DateTime.utc(2026, 12, 30, 2).millisecondsSinceEpoch;

    eachVariant('folded shows the time on one line and no slider', (
      tester,
      v,
    ) async {
      await pumpFold(tester, v);
      expect(find.text('Tue 14:00  now'), findsOneWidget);
      expect(slider, findsNothing);
      for (final k in ['timeBarPrevious', 'timeBarNext', 'timeBarPlay']) {
        expect(find.byKey(Key(k)), findsNothing);
      }
      final line = tester.getSize(fold);
      expect(line.width, greaterThanOrEqualTo(360 - 2 * 16));
      expect(line.height, greaterThanOrEqualTo(v.floor));
      expect(tester.getSize(bar).height, line.height);
      await expectNoWhite(tester, v);
    });

    eachVariant('a tap opens the slider and a tap folds it', (tester, v) async {
      final semantics = tester.ensureSemantics();
      await pumpFold(tester, v);
      expect(find.byTooltip('Change time'), findsOneWidget);
      expect(
        tester.getSemantics(fold),
        isSemantics(isButton: true, hasExpandedState: true, isExpanded: false),
      );
      await tester.tap(fold);
      await tester.pump();
      expect(folded, isFalse);
      expect(slider, findsOneWidget);
      expect(find.byTooltip('Hide slider'), findsOneWidget);
      expect(
        tester.getSemantics(fold),
        isSemantics(hasExpandedState: true, isExpanded: true),
      );
      await tester.tap(fold);
      await tester.pump();
      expect(slider, findsNothing);
      semantics.dispose();
    });

    eachVariant('folded, another time shows with Now beside it', (
      tester,
      v,
    ) async {
      await pumpFold(tester, v);
      controller.seek(later);
      await tester.pump();
      expect(find.text('Showing Wed 30 Dec 02:00, not now'), findsOneWidget);
      final theme = Theme.of(tester.element(text));
      expect(
        tester.widget<Text>(text).style!.color,
        theme.extension<DhruvaColors>()!.warning,
      );
      final size = tester.getSize(now);
      expect(size.width, greaterThanOrEqualTo(v.floor));
      expect(size.height, greaterThanOrEqualTo(v.floor));
      expect(tester.getRect(now).overlaps(tester.getRect(fold)), isFalse);
      await tester.tap(now);
      await tester.pump();
      expect(api.chartTimeSets.last, isNull);
      expect(find.text('Tue 14:00  now'), findsOneWidget);
      expect(folded, isTrue);
      expect(slider, findsNothing);
    });

    eachVariant('the lines for ended data show while folded', (
      tester,
      v,
    ) async {
      api.fieldGapsAt = (_) => [
        FieldGapDto(
          plugin: 'org.example.buoys',
          pluginName: 'Buoys',
          quantities: const [FieldQuantityDto.wind],
          before: false,
          edgeMs: w.nowMs,
        ),
      ];
      controller.dispose();
      controller = ChartTimeController(
        api: api,
        nowMs: () => w.nowMs,
        place: () => const LatLonDto(lat: 18.9, lon: 72.8),
      );
      await pumpFold(tester, v);
      expect(
        find.byKey(const Key('fieldGap_org.example.buoys')),
        findsOneWidget,
      );
      expect(find.textContaining('no wind data after'), findsOneWidget);
    });

    eachVariant('nothing is cut at 200 % text', (tester, v) async {
      await pumpFold(tester, v, scale: 2);
      controller.seek(later);
      await tester.pump();
      for (final open in [false, true]) {
        expect(tester.takeException(), isNull);
        for (final f in [text, find.byKey(const Key('timeBarOffset')), now]) {
          final r = tester.getRect(f);
          expect(r.left, greaterThanOrEqualTo(0), reason: '$f');
          expect(r.right, lessThanOrEqualTo(360), reason: '$f');
        }
        expect(
          tester.renderObject<RenderParagraph>(text).didExceedMaxLines,
          isFalse,
        );
        if (!open) {
          await tester.tap(fold);
          await tester.pump();
        }
      }
    });

    eachVariant('the line part has no slider, even when open', (
      tester,
      v,
    ) async {
      await pumpFold(tester, v, start: false, part: TimeBarPart.line);
      expect(text, findsOneWidget);
      expect(fold, findsOneWidget);
      expect(slider, findsNothing);
    });

    eachVariant('the slider part is the slider row alone', (tester, v) async {
      await pumpFold(tester, v, start: false, part: TimeBarPart.slider);
      expect(slider, findsOneWidget);
      expect(find.byKey(const Key('timeBarPlay')), findsOneWidget);
      expect(text, findsNothing);
      expect(fold, findsNothing);
      await pumpPage(
        tester,
        v,
        Scaffold(
          body: TimeBar(
            controller: controller,
            units: w.units,
            folded: true,
            onFold: (_) {},
            part: TimeBarPart.slider,
          ),
        ),
      );
      expect(slider, findsNothing);
    });

    eachVariant('without onFold it is as before', (tester, v) async {
      addTearDown(controller.dispose);
      await controller.refresh();
      await pumpPage(
        tester,
        v,
        Scaffold(
          body: TimeBar(controller: controller, units: w.units, folded: true),
        ),
      );
      expect(slider, findsOneWidget);
      expect(fold, findsNothing);
    });
  });

  group('where the data ends (#228)', () {
    const buoys = 'org.example.buoys';
    final friNoon = DateTime.utc(2027, 1, 1, 12).millisecondsSinceEpoch;

    FieldGapDto gap({
      List<FieldQuantityDto> quantities = const [],
      bool before = false,
      int? edge,
    }) => FieldGapDto(
      plugin: buoys,
      pluginName: 'Buoys',
      quantities: quantities,
      edgeMs: edge ?? friNoon,
      before: before,
    );

    final line = find.byKey(const Key('fieldGap_$buoys'));
    final arrow = find.descendant(
      of: line,
      matching: find.byIcon(Icons.chevron_right),
    );

    Future<void> pumpChart(
      WidgetTester tester,
      Variant v, {
      Size size = const Size(500, 900),
    }) async {
      addTearDown(controller.dispose);
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        DhruvaApp(
          api: api,
          initialMode: v.mode,
          initialSize: v.density == UiDensity.compact
              ? UiSize.compact
              : UiSize.comfortable,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 100));
    }

    eachVariant('five days on, the chart says the data has ended', (
      tester,
      v,
    ) async {
      api.fieldGapsAt = (_) => [gap()];
      await pumpChart(tester, v);
      expect(line, findsOneWidget);
      expect(find.text('Buoys: no data after Fri 1 Jan 12:00'), findsOneWidget);
      final text = tester.widget<Text>(
        find.text('Buoys: no data after Fri 1 Jan 12:00'),
      );
      final theme = Theme.of(tester.element(line));
      expect(text.style!.color, theme.extension<DhruvaColors>()!.warning);
      expect(
        find.descendant(of: line, matching: find.byIcon(Icons.warning_amber)),
        findsOneWidget,
      );
      // No panel to open: no arrow.
      expect(arrow, findsNothing);
      // At the top of the time bar, inside it.
      final bar = tester.getRect(find.byKey(const Key('timeBar')));
      expect(tester.getRect(line).top, closeTo(bar.top, 1));
    });

    eachVariant('it names the quantity, or says before', (tester, v) async {
      api.fieldGapsAt = (_) => [
        gap(quantities: [FieldQuantityDto.wind]),
      ];
      await pumpChart(tester, v);
      expect(
        find.text('Buoys: no wind data after Fri 1 Jan 12:00'),
        findsOneWidget,
      );
      api.fieldGapsAt = (_) => [gap(before: true)];
      api.emitFieldsChanged();
      await tester.pumpAndSettle();
      expect(
        find.text('Buoys: no data before Fri 1 Jan 12:00'),
        findsOneWidget,
      );
    });

    eachVariant('the line comes by itself when the last step passes', (
      tester,
      v,
    ) async {
      var over = false;
      api.fieldGapsAt = (_) => over ? [gap()] : const [];
      await pumpChart(tester, v);
      expect(line, findsNothing);
      over = true;
      await tester.pump(const Duration(minutes: 1));
      await tester.pump();
      expect(line, findsOneWidget);
    });

    eachVariant('it stays in a route edit and on a low chart', (
      tester,
      v,
    ) async {
      api.fieldGapsAt = (_) => [gap()];
      await pumpChart(tester, v, size: const Size(500, 560));
      expect(line, findsOneWidget);
      final menu = find.byKey(const Key('menuButton')).hitTestable();
      await tester.tap(menu);
      await tester.pumpAndSettle();
      await newRouteFromMenu(tester);
      expect(find.byKey(const Key('doneButton')), findsOneWidget);
      expect(line, findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    eachVariant("the line opens the plugin's panel", (tester, v) async {
      api.fieldGapsAt = (_) => [gap()];
      api.pluginPanelList = [
        const PluginPanelInfoDto(
          menu: true,
          plugin: buoys,
          panel: 'main',
          title: '',
        ),
      ];
      await pumpChart(tester, v);
      expect(tester.getSize(line).height, greaterThanOrEqualTo(v.floor));
      expect(arrow, findsOneWidget);
      await tester.tap(line);
      await tester.pumpAndSettle();
      expect(_pluginPanel, findsOneWidget);
    });

    eachVariant('with data there is no line', (tester, v) async {
      await pumpChart(tester, v);
      expect(find.byKey(const Key('timeBar')), findsOneWidget);
      expect(line, findsNothing);
    });
  });

  group('the chart with a route open', () {
    const route = (ringsId, 'main');
    const other = 'org.example.other';
    const hit = PanelPickDto(
      plugin: ringsId,
      panel: 'main',
      node: 'list',
      row: 'b',
    );
    // The picked route, the one tapped, and a time on each.
    final trip = (from: w.nowMs + 24 * w.hourMs, to: w.nowMs + 48 * w.hourMs);
    final later = (from: w.nowMs + 50 * w.hourMs, to: w.nowMs + 60 * w.hourMs);
    final onTrip = w.nowMs + 30 * w.hourMs;
    final onLater = w.nowMs + 55 * w.hourMs;

    UiNodeDto tree(({int from, int to})? span, {bool area = false}) =>
        UiNodeDto(
          id: 'root',
          kind: UiKindDto.column,
          children: [if (area) _leaf('a', UiKindDto.area, 'Routing area')],
          facts: const [],
          columns: const [],
          rows: const [],
          options: const [],
          cells: const [],
          hints: [
            if (span != null) ...[
              UiHintDto(name: 'time-from', value: '${span.from}'),
              UiHintDto(name: 'time-to', value: '${span.to}'),
            ],
          ],
          pickRows: const [],
        );

    setUp(() async {
      await installInto(api, offerOf());
      await installInto(
        api,
        offerOf(
          token: 2,
          manifest: manifestOf(id: other, name: 'Other'),
        ),
      );
      api.pluginPanelList = const [
        PluginPanelInfoDto(
          menu: true,
          plugin: ringsId,
          panel: 'main',
          title: 'Trips',
        ),
        PluginPanelInfoDto(
          menu: true,
          plugin: other,
          panel: 'main',
          title: 'Else',
        ),
      ];
      api.panels[route] = tree(trip);
      api.panels[(other, 'main')] = tree(null);
    });

    const phoneSize = Size(500, 900);
    const laptopSize = Size(1400, 800);

    Future<void> settle(WidgetTester tester) async {
      // Not pumpAndSettle: the alarm and MOB screens keep moving.
      for (var i = 0; i < 8; i++) {
        await tester.pump(const Duration(milliseconds: 100));
      }
    }

    /// A MOB press, and from its screen back to the chart.
    Future<void> mob(WidgetTester tester) async {
      api.markMob();
      await settle(tester);
      // The screen offers the chart once the alarm is silenced.
      api.silenceMob();
      await settle(tester);
      final chart = find.byKey(const Key('mobChartButton'));
      if (chart.evaluate().isNotEmpty) {
        await tester.tap(chart);
        await settle(tester);
      }
    }

    Future<void> start(
      WidgetTester tester,
      Variant v,
      Size size, {
      ValueNotifier<GpsOff?>? gps,
    }) async {
      // The bar's own controller is not used here.
      controller.dispose();
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        DhruvaApp(
          api: api,
          gpsOff: gps,
          alarmService: FakeAlarmService(),
          alarmPlayer: FakeAlarmPlayer(),
          initialSize: v.density == UiDensity.compact
              ? UiSize.compact
              : UiSize.comfortable,
        ),
      );
      await settle(tester);
    }

    /// The plugin opens its own panel in the place of the open one.
    Future<void> swapTo(WidgetTester tester, String plugin) async {
      api.emitPluginEvent(
        PluginEventDto(
          kind: PluginEventKind.openPanel,
          plugin: plugin,
          panel: 'main',
          extensions: const [],
          names: const [],
        ),
      );
      await settle(tester);
    }

    Future<void> open(WidgetTester tester, [String plugin = ringsId]) async {
      final button = find.byKey(const Key('menuButton')).hitTestable();
      if (button.evaluate().isNotEmpty) {
        await tester.tap(button);
        await settle(tester);
      }
      final row = find.byKey(Key('menuExtra_$plugin/main'));
      await tester.ensureVisible(row);
      await settle(tester);
      await tester.tap(row);
      await settle(tester);
    }

    Future<void> close(WidgetTester tester) async {
      await tester.tap(find.byKey(const Key('pluginPanelClose')));
      await settle(tester);
    }

    Future<void> press(WidgetTester tester, String key) async {
      await tester.tap(find.byKey(Key(key)));
      await settle(tester);
    }

    MapCamera camera(WidgetTester tester) => tester
        .widget<FlutterMap>(find.byType(FlutterMap))
        .mapController!
        .camera;

    /// A tap on the chart, clear of a panel over its lower half.
    Future<void> tap(WidgetTester tester) async {
      final map = tester.getRect(find.byType(FlutterMap));
      await tester.tapAt(Offset(map.center.dx, map.top + 200));
      await settle(tester);
    }

    /// The chart's own tap, for when a screen covers it.
    Future<void> tapUnder(WidgetTester tester) async {
      tester.widget<FlutterMap>(find.byType(FlutterMap)).options.onTap!(
        const TapPosition(Offset.zero, Offset.zero),
        camera(tester).center,
      );
      await settle(tester);
    }

    void layer() => api.emitPluginEvent(
      const PluginEventDto(
        kind: PluginEventKind.layerChanged,
        plugin: ringsId,
        layer: 'routes',
        extensions: [],
        names: [],
      ),
    );

    void panel(({int from, int to})? span, {bool area = false}) {
      api.panels[route] = tree(span, area: area);
      api.emitPluginEvent(
        const PluginEventDto(
          kind: PluginEventKind.panelChanged,
          plugin: ringsId,
          panel: 'main',
          extensions: [],
          names: [],
        ),
      );
    }

    Future<void> wait(WidgetTester tester, [int ms = 1500]) async {
      for (var t = 0; t < ms; t += 100) {
        await tester.pump(const Duration(milliseconds: 100));
      }
    }

    String barText(WidgetTester tester) =>
        tester.widget<Text>(find.byKey(const Key('timeBarText'))).data!;

    for (final v in const [
      Variant(UiDensity.compact, true, ColourModeDto.day),
      Variant(UiDensity.comfortable, false, ColourModeDto.day),
    ]) {
      for (final size in [phoneSize, laptopSize]) {
        final where = size == phoneSize ? 'phone' : 'laptop';
        // What an alarm leaves: a phone's panel closes, which gives back the
        // app's own move; a laptop's stays open, and the time with it.
        int? closedAt() => size == phoneSize ? null : trip.from;

        void both(String name, Future<void> Function(WidgetTester) body) {
          testWidgets('$name [${v.name}_$where]', (tester) async {
            if (v.linux) {
              debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            }
            try {
              await body(tester);
            } finally {
              debugDefaultTargetPlatformOverride = null;
            }
          });
        }

        both('opening goes to its start, closing back to now', (tester) async {
          await start(tester, v, size);
          expect(api.chartTimeMs, isNull);
          await open(tester);
          expect(api.chartTimeMs, trip.from);
          expect(barText(tester), endsWith(', not now'));
          await close(tester);
          expect(api.chartTimeMs, isNull);
          expect(barText(tester), endsWith('now'));
          expect(barText(tester), isNot(contains('not now')));
        });

        both('a time the person chose stays on closing', (tester) async {
          await start(tester, v, size);
          await open(tester);
          await press(tester, 'timeBarNext');
          final chosen = api.chartTimeMs!;
          expect(chosen, greaterThan(trip.from));
          await close(tester);
          expect(api.chartTimeMs, chosen);
        });

        both('another plugin\'s panel has the whole forecast', (tester) async {
          await start(tester, v, size);
          await open(tester, other);
          expect(api.chartTimeMs, isNull);
          await swapTo(tester, ringsId);
          expect(find.text('Trips'), findsOneWidget);
          expect(api.chartTimeMs, trip.from);
          await swapTo(tester, other);
          expect(find.text('Else'), findsOneWidget);
          expect(api.chartTimeMs, isNull);
        });

        both('another picked route moves to its start', (tester) async {
          await start(tester, v, size);
          await open(tester);
          panel(later);
          await settle(tester);
          expect(api.chartTimeMs, later.from);
        });

        both('the plugin stopping ends the range', (tester) async {
          await start(tester, v, size);
          await open(tester);
          // As the engine: a stopped plugin's panel has no time.
          api.panels.remove(route);
          api.setPluginState(ringsId, PluginStateDto.stopped);
          await settle(tester);
          expect(api.chartTimeMs, isNull);
        });

        both('a tap on the picked route moves the time', (tester) async {
          await start(tester, v, size);
          await open(tester);
          api.timeNear = onTrip;
          api.panelPick = hit;
          await tap(tester);
          expect(api.chartTimeMs, onTrip);
          final (plugin, name, _, zoom, radius) = api.timeNearAsks.single;
          expect((plugin, name), route);
          expect(zoom, camera(tester).zoom);
          expect(
            radius,
            DhruvaSizes.of(tester.element(find.byType(FlutterMap))).pickRadius,
          );
          // That was the whole tap.
          expect(api.panelPickTaps, isEmpty);
          expect(api.uiActions, isEmpty);
          // A time the person chose.
          await close(tester);
          expect(api.chartTimeMs, onTrip);
        });

        both('a tap away from any route moves nothing', (tester) async {
          await start(tester, v, size);
          await open(tester);
          await tap(tester);
          await wait(tester, 4000);
          expect(api.chartTimeMs, trip.from);
          expect(api.timeNearAsks, hasLength(1));
          expect(api.panelPickTaps, hasLength(1));
        });

        both('a tap on another route picks it, then moves the time', (
          tester,
        ) async {
          await start(tester, v, size);
          await open(tester);
          api.panelPick = hit;
          await tap(tester);
          expect(api.uiActions.single.action.kind, UiActionKind.pickRow);
          final first = api.timeNearAsks.single;
          panel(later);
          await settle(tester);
          expect(api.chartTimeMs, later.from);
          // The layer is held back: nothing to ask yet. (All within 3 s.)
          await wait(tester, 100);
          expect(api.timeNearAsks, hasLength(1));
          // Another layer of the plugin first: not there yet.
          layer();
          await tester.pump();
          expect(api.timeNearAsks, hasLength(2));
          expect(api.chartTimeMs, later.from);
          await wait(tester, 1000);
          api.timeNear = onLater;
          layer();
          await tester.pump();
          expect(api.timeNearAsks, hasLength(3));
          // The same place, at the zoom it was tapped at.
          expect(api.timeNearAsks.last.$3, first.$3);
          expect(api.timeNearAsks.last.$4, first.$4);
          expect(api.chartTimeMs, onLater);
          // Nothing after the answer.
          layer();
          await wait(tester);
          expect(api.timeNearAsks, hasLength(3));
        });

        both('a redraw before the panel is open is not lost', (tester) async {
          await start(tester, v, size);
          final sent = Completer<void>();
          api.pluginUiGate = sent.future;
          api.panelPick = hit;
          await tap(tester);
          api.timeNear = onTrip;
          layer();
          panel(trip);
          await settle(tester);
          sent.complete();
          await settle(tester);
          expect(find.text('Trips'), findsOneWidget);
          expect(api.chartTimeMs, onTrip);
        });

        both('a pick that redraws nothing is given up', (tester) async {
          await start(tester, v, size);
          await open(tester);
          api.panelPick = hit;
          await tap(tester);
          api.timeNear = onTrip;
          await wait(tester, 4000);
          layer();
          panel(trip);
          await wait(tester);
          expect(api.timeNearAsks, hasLength(1));
          expect(api.chartTimeMs, trip.from);
        });

        both('a tap that opens the panel moves the time too', (tester) async {
          await start(tester, v, size);
          api.panelPick = hit;
          await tap(tester);
          expect(api.timeNearAsks, isEmpty);
          expect(find.text('Trips'), findsOneWidget);
          api.timeNear = onTrip;
          layer();
          panel(trip);
          await wait(tester);
          expect(api.chartTimeMs, onTrip);
        });

        both('a time moved while waiting calls the tap off', (tester) async {
          await start(tester, v, size);
          await open(tester);
          api.panelPick = hit;
          await tap(tester);
          await press(tester, 'timeBarNow');
          api.timeNear = onTrip;
          layer();
          panel(trip);
          await wait(tester);
          expect(api.timeNearAsks, hasLength(1));
          expect(api.chartTimeMs, isNull);
        });

        both('another tap calls the first off', (tester) async {
          await start(tester, v, size);
          await open(tester);
          api.panelPick = hit;
          await tap(tester);
          api.panelPick = null;
          await tap(tester);
          api.timeNear = onTrip;
          layer();
          panel(trip);
          await wait(tester);
          expect(api.timeNearAsks, hasLength(2));
          expect(api.chartTimeMs, trip.from);
        });

        both('closing the panel calls the tap off', (tester) async {
          await start(tester, v, size);
          await open(tester);
          api.panelPick = hit;
          await tap(tester);
          await close(tester);
          api.timeNear = onTrip;
          layer();
          panel(trip);
          await wait(tester);
          expect(api.timeNearAsks, hasLength(1));
          expect(api.chartTimeMs, isNull);
        });

        both('a tap during man overboard moves nothing', (tester) async {
          await start(tester, v, size);
          await open(tester);
          api.timeNear = onTrip;
          api.markMob();
          await settle(tester);
          await tapUnder(tester);
          expect(api.timeNearAsks, isEmpty);
          expect(api.chartTimeMs, null);
        });

        both('a time chosen by hand stays through an anchor alarm', (
          tester,
        ) async {
          api.boat = true;
          api.config = const AnchorConfigDto(
            anchor: LatLonDto(lat: 15.4, lon: 73.8),
            radiusM: 40,
          );
          await start(tester, v, size);
          await open(tester);
          await press(tester, 'timeBarNext');
          final chosen = api.chartTimeMs!;
          api.emitAnchor(
            const AnchorStateDto(
              kind: AnchorStateKind.dragging,
              isAlarm: true,
              distanceM: 87,
            ),
          );
          await settle(tester);
          expect(api.chartTimeMs, chosen);
        });

        both('during an anchor alarm nothing moves the time', (tester) async {
          api.boat = true;
          api.config = const AnchorConfigDto(
            anchor: LatLonDto(lat: 15.4, lon: 73.8),
            radiusM: 40,
          );
          await start(tester, v, size);
          await open(tester);
          api.timeNear = onTrip;
          api.emitAnchor(
            const AnchorStateDto(
              kind: AnchorStateKind.dragging,
              isAlarm: true,
              distanceM: 87,
            ),
          );
          await settle(tester);
          await tapUnder(tester);
          panel(later);
          await settle(tester);
          expect(api.timeNearAsks, isEmpty);
          expect(api.chartTimeMs, closedAt());
        });

        both('a failed question leaves the tap to the rest', (tester) async {
          await start(tester, v, size);
          await open(tester);
          api.timeNearError = StateError('no answer');
          api.panelPick = hit;
          await tap(tester);
          expect(api.uiActions.single.action.kind, UiActionKind.pickRow);
          expect(api.chartTimeMs, trip.from);
          expect(tester.takeException(), isNull);
        });

        both('man overboard brings the time to now, and no range moves it', (
          tester,
        ) async {
          await start(tester, v, size);
          await open(tester);
          await mob(tester);
          expect(api.chartTimeMs, isNull);
          panel(later);
          await settle(tester);
          expect(api.chartTimeMs, isNull);
        });

        both('man overboard brings a time chosen by hand to now', (
          tester,
        ) async {
          await start(tester, v, size);
          await open(tester);
          await press(tester, 'timeBarNext');
          expect(api.chartTimeMs, isNotNull);
          await mob(tester);
          expect(api.chartTimeMs, isNull);
          expect(barText(tester), isNot(contains('not now')));
        });

        both('a time chosen during man overboard stays until the next press', (
          tester,
        ) async {
          await start(tester, v, size);
          await open(tester);
          await mob(tester);
          await press(tester, 'timeBarNext');
          final chosen = api.chartTimeMs!;
          // The search goes on: a tick, silence, a moved mark.
          final state = api.mob;
          api.emitMob(
            MobStateDto(
              active: true,
              marks: state.marks,
              targetId: state.targetId,
              causes: state.causes,
              sounding: state.sounding,
              elapsedS: state.elapsedS + 60,
              tickSeq: state.tickSeq + 60,
              restored: state.restored,
              simulatorNote: state.simulatorNote,
            ),
          );
          await settle(tester);
          api.silenceMob();
          await settle(tester);
          api.moveMobMark(
            state.marks.single.id,
            const LatLonDto(lat: 18.93, lon: 72.84),
          );
          await settle(tester);
          expect(api.chartTimeMs, chosen);
          await mob(tester);
          expect(api.chartTimeMs, isNull);
        });

        both('ending man overboard leaves the time', (tester) async {
          await start(tester, v, size);
          await mob(tester);
          await press(tester, 'timeBarNext');
          final chosen = api.chartTimeMs!;
          await api.clearMob(0);
          await settle(tester);
          expect(api.mob.active, isFalse);
          expect(api.chartTimeMs, chosen);
        });

        both('a page built during man overboard leaves the time', (
          tester,
        ) async {
          api.markMob();
          final chosen = w.nowMs + 3 * w.hourMs;
          api.setChartTime(chosen);
          await start(tester, v, size);
          await settle(tester);
          expect(api.chartTimeMs, chosen);
        });

        both('man overboard stops Play', (tester) async {
          await start(tester, v, size);
          await open(tester);
          await tester.tap(find.byKey(const Key('timeBarPlay')));
          await tester.pump(const Duration(milliseconds: 400));
          await mob(tester);
          await wait(tester);
          expect(api.chartTimeMs, isNull);
          expect(find.byIcon(Icons.pause), findsNothing);
        });

        both('man overboard ends a drag on the slider', (tester) async {
          await start(tester, v, size);
          await open(tester);
          final slider = tester.getRect(find.byKey(const Key('timeSlider')));
          final finger = await tester.startGesture(
            slider.centerLeft + const Offset(20, 0),
          );
          await finger.moveBy(const Offset(40, 0));
          await finger.moveBy(const Offset(40, 0));
          await settle(tester);
          expect(api.chartTimeMs, isNotNull);
          api.markMob();
          await tester.pump();
          expect(api.chartTimeMs, isNull);
          // The finger is still down, and moves, and lifts.
          await finger.moveBy(const Offset(40, 0));
          await settle(tester);
          await finger.up();
          await settle(tester);
          expect(api.chartTimeMs, isNull);
        });

        both('man overboard drops a move that was still to come', (
          tester,
        ) async {
          // Nothing moves with time yet: the range waits for its move.
          api.fieldLayerList = [w.windLayer(on: false)];
          await start(tester, v, size);
          await open(tester);
          expect(api.chartTimeMs, isNull);
          api.markMob();
          await settle(tester);
          api.fieldLayerList = [w.windLayer()];
          api.emitFieldsChanged();
          await settle(tester);
          expect(find.byKey(const Key('timeBar')), findsOneWidget);
          expect(api.chartTimeMs, isNull);
        });

        both('man overboard while waiting calls the tap off', (tester) async {
          await start(tester, v, size);
          await open(tester);
          api.panelPick = hit;
          await tap(tester);
          api.markMob();
          await settle(tester);
          api.timeNear = onTrip;
          layer();
          panel(trip);
          await wait(tester);
          expect(api.timeNearAsks, hasLength(1));
          expect(api.chartTimeMs, isNull);
        });

        both('a box drawn for the panel keeps the time', (tester) async {
          api.panels[route] = tree(trip, area: true);
          await start(tester, v, size);
          await open(tester);
          // Back at now: a range read as new would move it again.
          await press(tester, 'timeBarNow');
          api.chartTimeSets.clear();
          await press(tester, 'areaDraw_a');
          await press(tester, 'areaDoneButton');
          expect(api.chartTimeSets, isEmpty);
          expect(api.chartTimeMs, isNull);
        });
      }

      for (final side in const [Size(640, 360), Size(914, 411)]) {
        final on = '[${v.name}_${side.width.toInt()}]';
        void onItsSide(
          String name,
          Future<void> Function(WidgetTester, ValueNotifier<GpsOff?>) body,
        ) {
          testWidgets('$name $on', (tester) async {
            if (v.linux) {
              debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            }
            final gps = ValueNotifier<GpsOff?>(null);
            addTearDown(gps.dispose);
            try {
              await start(tester, v, side, gps: gps);
              await body(tester, gps);
              expect(tester.takeException(), isNull);
            } finally {
              debugDefaultTargetPlatformOverride = null;
            }
          });
        }

        /// The bar says the chart is not at now, or the chart is at now.
        void neverUnsaid(WidgetTester tester) {
          final text = find.byKey(const Key('timeBarText'));
          if (text.evaluate().isEmpty) {
            expect(api.chartTimeMs, isNull);
          } else if (api.chartTimeMs != null) {
            expect(barText(tester), endsWith(', not now'));
          }
        }

        Future<void> strip(
          WidgetTester tester,
          ValueNotifier<GpsOff?> gps,
          GpsOff? off,
        ) async {
          gps.value = off;
          await settle(tester);
        }

        for (final first in [true, false]) {
          onItsSide('the time moves only with a bar, strip first: $first', (
            tester,
            gps,
          ) async {
            if (first) await strip(tester, gps, GpsOff.locationOff);
            await open(tester);
            if (!first) await strip(tester, gps, GpsOff.locationOff);
            expect(find.byKey(const Key('gpsOffBanner')), findsOneWidget);
            neverUnsaid(tester);
            // Where there is no bar, the next look must not bring it back.
            api.emitFieldsChanged();
            await settle(tester);
            neverUnsaid(tester);
            await strip(tester, gps, null);
            expect(api.chartTimeMs, trip.from);
            expect(barText(tester), endsWith(', not now'));
          });
        }

        onItsSide('a strip that leaves the bar leaves the time', (
          tester,
          gps,
        ) async {
          await open(tester);
          api.chartTimeSets.clear();
          await strip(tester, gps, GpsOff.locationOff);
          // Only where the bar stayed; where it went, the tests above.
          if (find.byKey(const Key('timeBarText')).evaluate().isNotEmpty) {
            expect(api.chartTimeSets, isEmpty);
          }
          Future<void> fix() async {
            api.emitFix(
              const PositionFixDto(
                pos: LatLonDto(lat: 18.92, lon: 72.83),
                timeMs: 0,
                source: FixSourceDto.simulator,
              ),
            );
            await settle(tester);
          }

          // The layout may settle at its next build; the time goes with it
          // and then stays: no going to and fro.
          await fix();
          neverUnsaid(tester);
          api.chartTimeSets.clear();
          for (var i = 0; i < 3; i++) {
            await fix();
            neverUnsaid(tester);
          }
          expect(api.chartTimeSets, isEmpty);
        });

        onItsSide('turned upright it goes to the route', (tester, gps) async {
          await strip(tester, gps, GpsOff.locationOff);
          await open(tester);
          tester.view.physicalSize = Size(side.height, side.width);
          await settle(tester);
          expect(api.chartTimeMs, trip.from);
          expect(barText(tester), endsWith(', not now'));
        });

        onItsSide('a time chosen by hand stays', (tester, gps) async {
          await open(tester);
          await press(tester, 'timeBarNext');
          final chosen = api.chartTimeMs!;
          await strip(tester, gps, GpsOff.locationOff);
          expect(api.chartTimeMs, chosen);
          await strip(tester, gps, null);
          expect(api.chartTimeMs, chosen);
        });

        onItsSide('man overboard leaves no move to come', (tester, gps) async {
          await strip(tester, gps, GpsOff.locationOff);
          await open(tester);
          api.markMob();
          await settle(tester);
          await strip(tester, gps, null);
          tester.view.physicalSize = Size(side.height, side.width);
          await settle(tester);
          expect(api.chartTimeMs, isNull);
        });
      }

      testWidgets('a tap with no bar is the chart\'s tap [${v.name}]', (
        tester,
      ) async {
        if (v.linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        final gps = ValueNotifier<GpsOff?>(GpsOff.locationOff);
        addTearDown(gps.dispose);
        try {
          await start(tester, v, const Size(640, 360), gps: gps);
          await open(tester);
          expect(find.byKey(const Key('timeBarText')), findsNothing);
          api.timeNear = onTrip;
          api.panelPick = hit;
          await tapUnder(tester);
          expect(api.timeNearAsks, isEmpty);
          expect(api.uiActions.single.action.kind, UiActionKind.pickRow);
          // The wait after the pick neither.
          layer();
          panel(trip);
          await settle(tester);
          expect(api.timeNearAsks, isEmpty);
          expect(api.chartTimeMs, isNull);
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      });

      testWidgets('a window turned narrow or wide keeps the time '
          '[${v.name}]', (tester) async {
        if (v.linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        try {
          await start(tester, v, laptopSize);
          await open(tester);
          api.chartTimeSets.clear();
          for (final size in [phoneSize, laptopSize]) {
            tester.view.physicalSize = size;
            await settle(tester);
            expect(find.text('Trips'), findsOneWidget);
            expect(api.chartTimeSets, isEmpty);
            expect(api.chartTimeMs, trip.from);
          }
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      });
    }
  });
}

UiNodeDto _leaf(String id, UiKindDto kind, String label) => UiNodeDto(
  id: id,
  kind: kind,
  children: const [],
  label: label,
  facts: const [],
  columns: const [],
  rows: const [],
  options: const [],
  cells: const [],
  hints: const [],
  pickRows: const [],
);
