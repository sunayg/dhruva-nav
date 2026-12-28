// SPDX-License-Identifier: GPL-3.0-or-later

// The time bar (weather plan, Task B5): it shows while a forecast is on,
// says when the chart is not at now, plays an hour every half second, never
// covers a safety strip, and works in both UI sizes and in Night.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_screen.dart' show AnchorStrip;
import 'package:dhruva/plugins/time_bar.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/instrument_strip.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import '../fakes/fake_engine_api.dart';
import '../plugin_ui_support.dart';
import 'weather_support.dart' as w;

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

  group('on the chart page', () {
    final strips = [
      for (final density in UiDensity.values)
        for (final beside in [false, true]) (density, beside),
    ];
    for (final (density, beside) in strips) {
      testWidgets('time_bar_never_covers_safety_strips '
          '[${density.name} ${beside ? 'landscape' : 'portrait'}]', (
        tester,
      ) async {
        final gps = ValueNotifier<String?>(null);
        addTearDown(gps.dispose);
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
            initialInstrumentsFolded: false,
            initialSize: density == UiDensity.compact
                ? UiSize.compact
                : UiSize.comfortable,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        await tester.tap(find.byKey(const Key('menuButton')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('menuAnchor')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('dropAnchorButton')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('backButton')));
        await tester.pumpAndSettle();
        gps.value = 'Location is off';
        api.setDataStoreError(
          const DataStoreErrorDto(
            message: 'Marks, routes and tracks could not be opened.',
            canStartNew: true,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        tester.view.physicalSize = beside
            ? const Size(1300, 800)
            : const Size(700, 1300);
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('timeBar')), findsNothing);

        final safety = <Finder>[
          find.text('SIMULATOR — not real GPS'),
          find.byKey(const Key('gpsOffBanner')),
          find.byKey(const Key('s52RestoreStrip')),
          find.byKey(const Key('dataStoreStrip')),
          find.byType(AnchorStrip),
        ];
        for (final f in safety) {
          expect(f, findsOneWidget);
        }
        final before = [for (final f in safety) tester.getRect(f)];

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
        final bar = tester.getRect(find.byKey(const Key('timeBar')));
        final instruments = tester.getRect(find.byType(InstrumentStrip));

        for (var i = 0; i < safety.length; i++) {
          expect(safety[i], findsOneWidget, reason: '$i');
          final now = tester.getRect(safety[i]);
          expect(now.top, closeTo(before[i].top, 0.5), reason: 'moved $i');
          expect(
            now.overlaps(bar),
            isFalse,
            reason: 'strip $i $now under the bar $bar',
          );
        }
        // Above the instrument strip, not over it.
        expect(bar.bottom, lessThanOrEqualTo(instruments.top + 0.5));
        expect(bar.height, greaterThan(0));
      });
    }
  });
}
