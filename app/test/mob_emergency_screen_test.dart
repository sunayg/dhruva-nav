// SPDX-License-Identifier: GPL-3.0-or-later

// The MOB screen and strip of the emergency screens design: what the arrow
// is relative to, "at the mark", no position and why, the clear question,
// and holds that outlive the clock's tick.

import 'dart:io';

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_screen.dart';
import 'package:dhruva/mob/mob_watch.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_gpx_files.dart';

import 'fakes/test_view.dart';

const _boat = LatLonDto(lat: 18.9, lon: 72.8);
const _markPos = LatLonDto(lat: 18.92, lon: 72.83);
const _locationOff = GpsOff.locationOff;
const _lost = MobCauseDto(kind: MobCauseKind.gpsLost, acknowledged: true);
const _poor = MobCauseDto(kind: MobCauseKind.poorAccuracy, acknowledged: true);

MobMarkDto _mark(int n, {bool pos = true}) => MobMarkDto(
  id: 'm$n',
  number: n,
  pressedAtMs: 1766000000000,
  pos: pos ? _markPos : null,
  placedByHand: false,
  movedByHand: false,
  simulated: false,
);

/// A MOB, silenced unless [sounding], [metres] from the mark.
MobStateDto _state({
  List<MobMarkDto>? marks,
  double metres = 800,
  List<MobCauseDto> causes = const [],
  bool sounding = false,
  bool noGuidance = false,
  int tick = 1,
  String? saveError,
}) {
  final ms = marks ?? [_mark(1)];
  return MobStateDto(
    active: true,
    marks: ms,
    targetId: ms.last.id,
    guidance: noGuidance || ms.last.pos == null
        ? null
        : MobGuidanceDto(
            distanceNm: metres / 1852,
            bearingDeg: 247,
            bearingMagDeg: 251,
            boat: _boat,
            cogDeg: 90,
            sogKn: 4,
          ),
    causes: causes,
    sounding: sounding,
    elapsedS: 120 + tick,
    tickSeq: tick,
    restored: false,
    simulatorNote: false,
    saveError: saveError,
  );
}

Future<void> _loadRoboto() async {
  final root = Platform.environment['FLUTTER_ROOT'];
  if (root == null) return;
  final loader = FontLoader('Roboto');
  for (final w in ['Regular', 'Medium', 'Bold', 'Black']) {
    final f = File('$root/bin/cache/artifacts/material_fonts/Roboto-$w.ttf');
    if (f.existsSync()) {
      loader.addFont(Future.value(ByteData.sublistView(f.readAsBytesSync())));
    }
  }
  await loader.load();
}

void main() {
  late FakeEngineApi api;
  late ValueNotifier<GpsOff?> gpsOff;

  setUp(() {
    api = FakeEngineApi();
    gpsOff = ValueNotifier(null);
  });
  tearDown(() {
    api.close();
    gpsOff.dispose();
  });

  final screen = find.byKey(const Key('mobScreen'));
  final strip = find.byKey(const Key('mobStrip'));
  final silence = find.byKey(const Key('mobSilenceButton'));
  final chart = find.byKey(const Key('mobChartButton'));
  final place = find.byKey(const Key('mobPlaceButton'));
  final clear = find.byKey(const Key('mobClearButton'));
  final stripPlace = find.byKey(const Key('mobStripPlaceButton'));
  final redButton = find.byKey(const Key('mobButton')).hitTestable();

  Finder onScreen(String t) =>
      find.descendant(of: screen, matching: find.text(t));
  Finder inStrip(String t) =>
      find.descendant(of: strip, matching: find.text(t));

  Future<void> show(WidgetTester tester, MobStateDto s) async {
    api.emitMob(s);
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> toChart(WidgetTester tester) async {
    await tester.ensureVisible(chart);
    await tester.tap(chart);
    await tester.pump(const Duration(milliseconds: 100));
  }

  for (final (name, ui, linux) in [
    ('comfortable', UiSize.comfortable, false),
    ('compact', UiSize.compact, false),
    ('linux', UiSize.auto, true),
  ]) {
    Future<void> app(
      WidgetTester tester, {
      Size view = const Size(412, 915),
      ColourModeDto mode = ColourModeDto.day,
      BearingMode bearings = BearingMode.trueOnly,
      double textScale = 1,
    }) async {
      if (linux) {
        debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        addTearDown(() => debugDefaultTargetPlatformOverride = null);
      }
      tester.view.physicalSize = view;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      tester.platformDispatcher.textScaleFactorTestValue = textScale;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      await tester.pumpWidget(
        DhruvaApp(
          initialChartView: testView,
          api: api,
          gpxFiles: FakeGpxFiles(),
          alarmService: FakeAlarmService(),
          alarmPlayer: FakeAlarmPlayer(),
          initialMode: mode,
          initialBearings: bearings,
          initialSize: ui,
          gpsOff: gpsOff,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
    }

    // debugDefaultTargetPlatformOverride must be unset before the test ends.
    void check(String what, Future<void> Function(WidgetTester) body) =>
        testWidgets('${what}_$name', (tester) async {
          await body(tester);
          debugDefaultTargetPlatformOverride = null;
        });

    check('at_the_mark_there_is_no_arrow_and_no_bearing', (tester) async {
      await app(tester);
      await show(tester, _state(metres: 6));
      expect(find.byType(MobArrow), findsNothing);
      expect(find.byKey(const Key('mobAtMark')), findsOneWidget);
      expect(onScreen('You are at the mark'), findsOneWidget);
      expect(onScreen('—'), findsOneWidget);
      expect(onScreen('247°T'), findsNothing);
      expect(onScreen('6 m'), findsOneWidget);
      await toChart(tester);
      expect(inStrip('—'), findsOneWidget);
      expect(inStrip('6 m'), findsOneWidget);
      // With location off the strip's numbers are not live either.
      gpsOff.value = _locationOff;
      await tester.pump(const Duration(milliseconds: 100));
      expect(inStrip('—'), findsNothing);
      expect(inStrip('247°T'), findsOneWidget);
    });

    check('a_placed_mark_with_location_off_says_why_no_bearing', (
      tester,
    ) async {
      await app(tester);
      gpsOff.value = _locationOff;
      await show(tester, _state(noGuidance: true));
      expect(onScreen('Location is off on this device.'), findsOneWidget);
      expect(onScreen('Waiting for GPS'), findsNothing);
      gpsOff.value = null;
      await tester.pump(const Duration(milliseconds: 100));
      expect(onScreen('Waiting for GPS'), findsOneWidget);
    });

    check('the_target_is_chosen_above_the_arrow', (tester) async {
      await app(tester);
      await show(tester, _state(marks: [_mark(1), _mark(2)]));
      final target = onScreen('Target: MOB 2');
      expect(target, findsOneWidget);
      expect(
        tester.getBottomLeft(target).dy,
        lessThan(tester.getTopLeft(find.byType(MobArrow)).dy),
      );
      await show(
        tester,
        _state(marks: [_mark(1), _mark(2)], sounding: true, tick: 2),
      );
      expect(target, findsNothing);
    });

    check('never_at_the_mark_by_doubtful_numbers', (tester) async {
      await app(tester);
      Future<void> expectArrow(String why) async {
        expect(find.byType(MobArrow), findsOneWidget, reason: why);
        expect(find.byKey(const Key('mobAtMark')), findsNothing, reason: why);
        expect(find.text('You are at the mark'), findsNothing, reason: why);
        expect(onScreen('247°T'), findsOneWidget, reason: why);
      }

      await show(tester, _state(metres: 6, causes: [_lost]));
      await expectArrow('GPS lost');
      expect(
        tester.widget<Opacity>(find.byKey(const Key('mobArrowDim'))).opacity,
        lessThan(1),
      );
      await show(tester, _state(metres: 6, causes: [_poor], tick: 2));
      await expectArrow('poor accuracy');
      await show(tester, _state(metres: 6, tick: 3));
      expect(find.byKey(const Key('mobAtMark')), findsOneWidget);
      gpsOff.value = _locationOff;
      await tester.pump(const Duration(milliseconds: 100));
      await expectArrow('location off');
      gpsOff.value = null;
      await tester.pump(const Duration(milliseconds: 100));
      // The engine goes quiet: the numbers are old.
      await tester.pump(mobSilenceLimit + const Duration(seconds: 1));
      await tester.tap(silence);
      await tester.pump(const Duration(milliseconds: 100));
      await expectArrow('monitor lost');
    });

    check('no_position_says_why_and_offers_place_mark', (tester) async {
      await app(tester);
      final none = [_mark(1, pos: false)];
      await show(tester, _state(marks: none, sounding: true));
      expect(onScreen('MOB 1, NO POSITION'), findsOneWidget);
      expect(onScreen('No position yet. Looking for GPS.'), findsOneWidget);
      expect(place, findsNothing, reason: 'one button while it sounds');
      expect(find.text('Location is off'), findsNothing);
      // Location goes off while the screen is up.
      gpsOff.value = _locationOff;
      await tester.pump(const Duration(milliseconds: 100));
      expect(
        onScreen('No position. Location is off on this device.'),
        findsOneWidget,
      );
      await tester.tap(silence);
      await tester.pump(const Duration(milliseconds: 100));
      expect(onScreen('Bearing'), findsNothing);
      expect(onScreen('Distance'), findsNothing);
      expect(onScreen('—'), findsNothing);
      expect(onScreen('Time'), findsOneWidget);
      expect(tester.getRect(place).bottom, lessThan(tester.getRect(chart).top));
      expect(tester.getSize(place).height, 56);
      await tester.tap(place);
      await tester.pump(const Duration(milliseconds: 100));
      expect(screen, findsNothing);
      // While placing, the strip's button goes but keeps its room.
      expect(stripPlace.hitTestable(), findsNothing);
      expect(inStrip('No position'), findsOneWidget);
      final height = tester.getSize(strip).height;
      await tester.tap(find.byKey(const Key('pickCancelButton')));
      await tester.pump(const Duration(milliseconds: 100));
      expect(stripPlace.hitTestable(), findsOneWidget);
      expect(tester.getSize(strip).height, height);
    });

    check('a_mark_with_no_boat_gps_shows_no_dashes', (tester) async {
      await app(tester);
      await show(tester, _state(noGuidance: true));
      expect(onScreen('Waiting for GPS'), findsOneWidget);
      expect(onScreen('Bearing'), findsNothing);
      expect(onScreen('—'), findsNothing);
      expect(onScreen('Where they went in'), findsOneWidget);
      expect(place, findsNothing);
      await toChart(tester);
      expect(inStrip('No GPS'), findsOneWidget);
      expect(inStrip('No position'), findsNothing);
      expect(inStrip('—'), findsNothing);
    });

    check('the_clear_question_names_what_it_clears', (tester) async {
      await app(tester);
      await show(tester, _state(marks: [_mark(1), _mark(2)]));
      await tester.ensureVisible(clear);
      var g = await tester.startGesture(tester.getCenter(clear));
      await tester.pump(mobHoldDuration);
      await g.up();
      await tester.pumpAndSettle();
      expect(find.text('Clear all MOBs?'), findsOneWidget);
      expect(
        find.text(
          'The alarm and the arrow stop. The places are kept in Marks.',
        ),
        findsOneWidget,
      );
      expect(find.text('Go back'), findsOneWidget);
      await tester.tap(find.text('Go back'));
      await tester.pumpAndSettle();
      expect(api.mobCalls, isEmpty);
    });

    check('a_second_press_under_the_question_asks_again', (tester) async {
      await app(tester);
      await show(tester, _state());
      await tester.ensureVisible(clear);
      final g = await tester.startGesture(tester.getCenter(clear));
      await tester.pump(mobHoldDuration);
      await g.up();
      await tester.pumpAndSettle();
      expect(find.text('Clear MOB 1?'), findsOneWidget);
      // Someone else goes over while the question is up.
      await show(tester, _state(marks: [_mark(1), _mark(2)], tick: 2));
      await tester.tap(find.byKey(const Key('confirmDeleteButton')));
      await tester.pumpAndSettle();
      expect(api.mobCalls, isEmpty, reason: 'MOB 2 was never asked about');
      expect(find.text('Clear all MOBs?'), findsOneWidget);
      await tester.tap(find.byKey(const Key('confirmDeleteButton')));
      await tester.pumpAndSettle();
      expect(api.mobCalls, ['clearMob']);
    });

    check('a_hold_on_clear_outlives_a_tick_that_adds_a_notice', (tester) async {
      await app(tester);
      await show(tester, _state());
      await tester.ensureVisible(clear);
      await tester.pump(const Duration(milliseconds: 100));
      final g = await tester.startGesture(tester.getCenter(clear));
      await tester.pump(const Duration(milliseconds: 500));
      // A notice and a new time above the button.
      api.emitMob(_state(tick: 2, saveError: 'disk full'));
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 500));
      await g.up();
      await tester.pumpAndSettle();
      expect(find.byType(AlertDialog), findsOneWidget);
    });

    check('a_hold_on_the_red_button_outlives_a_tick', (tester) async {
      await app(tester);
      await show(tester, _state());
      final g = await tester.startGesture(tester.getCenter(redButton));
      await tester.pump(const Duration(milliseconds: 500));
      api.emitMob(_state(tick: 2, saveError: 'disk full'));
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 500));
      await g.up();
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.mobCalls, ['markMob']);
    });

    check('a_large_window_puts_the_arrow_beside_the_figures', (tester) async {
      await app(tester, view: const Size(1280, 800));
      await show(tester, _state());
      final arrow = tester.getRect(find.byKey(const Key('mobArrow')));
      final bearing = tester.getRect(onScreen('247°T'));
      expect(arrow.right, lessThan(bearing.left));
      expect(arrow.width, greaterThan(200));
      expect(
        tester.widget<Text>(onScreen('247°T')).style!.fontSize,
        greaterThanOrEqualTo(48),
      );
    });

    group('real widths ($name)', () {
      setUpAll(_loadRoboto);

      check('a_phone_is_one_column', (tester) async {
        await app(tester, view: const Size(360, 640));
        await show(tester, _state());
        expect(
          tester.getRect(find.byKey(const Key('mobArrow'))).bottom,
          lessThan(tester.getRect(onScreen('247°T')).top),
        );
      });

      check('clear_is_beside_chart_with_hold_over_it', (tester) async {
        await app(tester, view: const Size(360, 640));
        await show(tester, _state());
        await tester.ensureVisible(clear);
        await tester.pump(const Duration(milliseconds: 100));
        final button = tester.getRect(clear);
        final hint = tester.getRect(onScreen('Hold 1 s'));
        expect(button.width, lessThan(200));
        expect(hint.bottom, lessThanOrEqualTo(button.top));
        expect(hint.center.dx, closeTo(button.center.dx, 2));
        expect(button.right, lessThan(tester.getRect(chart).left));
      });

      check('the_strip_is_one_row_of_numbers_on_a_phone', (tester) async {
        await app(tester, view: const Size(360, 640));
        await show(tester, _state(metres: 1852 * 0.43));
        await toChart(tester);
        final tops = [
          for (final t in ['MOB 1', 'Distance', 'Time'])
            tester.getTopLeft(inStrip(t)).dy,
        ];
        expect(tops.toSet(), hasLength(1), reason: '$tops');
      });
    });

    group('huge text ($name)', () {
      setUpAll(_loadRoboto);

      for (final view in const [
        Size(360, 640),
        Size(640, 360),
        Size(1280, 800),
      ]) {
        final size = '${view.width.toInt()}x${view.height.toInt()}';
        for (final (what, marks) in [
          ('position', [_mark(1), _mark(2)]),
          ('none', [_mark(1, pos: false)]),
        ]) {
          check('at_200_percent_nothing_overflows_${what}_$size', (
            tester,
          ) async {
            await app(
              tester,
              view: view,
              textScale: 2,
              bearings: BearingMode.both,
            );
            final all = Offset.zero & view;
            void reachable(Finder f, String what) {
              expect(f.hitTestable(), findsOneWidget, reason: what);
              final r = tester.getRect(f);
              expect(
                r.right <= all.right + 0.01 && r.bottom <= all.bottom + 0.01,
                isTrue,
                reason: '$what $r',
              );
            }

            await show(tester, _state(marks: marks, sounding: true));
            expect(tester.takeException(), isNull);
            reachable(redButton, 'red button');
            reachable(silence, 'Silence');
            await tester.tap(silence);
            await tester.pump(const Duration(milliseconds: 100));
            expect(tester.takeException(), isNull);
            reachable(redButton, 'red button');
            reachable(chart, 'Chart');
          });
        }
      }
    });

    check('the_rings_have_no_white_at_night', (tester) async {
      await app(tester, mode: ColourModeDto.night);
      await show(tester, _state(metres: 4));
      final painter = tester
          .widgetList<CustomPaint>(find.byType(CustomPaint))
          .map((p) => p.painter)
          .whereType<MobRingsPainter>()
          .single;
      expect(painter.color.g, lessThan(0.5));
      expect(painter.color.b, lessThan(0.5));
    });
  }
}
