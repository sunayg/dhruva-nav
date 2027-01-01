// SPDX-License-Identifier: GPL-3.0-or-later

// The time bar (weather plan, Task B5): it shows while a forecast is on,
// says when the chart is not at now, plays an hour every half second, never
// covers a safety strip, and works in both UI sizes and in Night.

import 'dart:async';

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/wide.dart';
import 'package:dhruva/map/chart_screen.dart' show AnchorStrip;
import 'package:dhruva/plugins/time_bar.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/instrument_strip.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:flutter/rendering.dart';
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
      expect(find.text('Showing Mon 14:00, not now'), findsOneWidget);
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
        find.text('Showing Wed 02:00, not now'),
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
        expect(find.text('Showing Wed 02:00, not now'), findsOneWidget);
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
      // A drag commits where the finger lets go, not on the way.
      final before = api.chartTimeSets.length;
      final g = await tester.startGesture(rect.center);
      await g.moveBy(Offset(rect.width / 8, 0));
      await g.moveBy(Offset(rect.width / 8, 0));
      await tester.pump();
      expect(api.chartTimeSets.length, before);
      await g.up();
      await tester.pump();
      expect(api.chartTimeSets.length, before + 1);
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
      expect(find.text('Showing Wed 02:00, not now'), findsOneWidget);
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
      expect(find.text('Buoys: no data after Fri 12:00'), findsOneWidget);
      final text = tester.widget<Text>(
        find.text('Buoys: no data after Fri 12:00'),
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
      expect(find.text('Buoys: no wind data after Fri 12:00'), findsOneWidget);
      api.fieldGapsAt = (_) => [gap(before: true)];
      api.emitFieldsChanged();
      await tester.pumpAndSettle();
      expect(find.text('Buoys: no data before Fri 12:00'), findsOneWidget);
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
}
