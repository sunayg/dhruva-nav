// SPDX-License-Identifier: GPL-3.0-or-later

// The silenced MOB screen on a phone: Clear MOB and Chart are pinned at the
// foot, the figures come before the drawing, and more below is said.

import 'dart:io';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_watch.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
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

MobMarkDto _mark(int n, {bool pos = true}) => MobMarkDto(
  id: 'm$n',
  number: n,
  pressedAtMs: 1766000000000,
  pos: pos ? _markPos : null,
  lastKnown: pos ? null : _markPos,
  lastKnownAgeS: pos ? null : 60,
  placedByHand: false,
  movedByHand: false,
  simulated: false,
);

MobStateDto _state({
  List<MobMarkDto>? marks,
  List<MobCauseDto> causes = const [],
  bool sounding = false,
  int tick = 1,
  double distanceNm = 0.42,
}) {
  final ms = marks ?? [_mark(1)];
  return MobStateDto(
    active: true,
    marks: ms,
    targetId: ms.last.id,
    guidance: ms.last.pos == null
        ? null
        : MobGuidanceDto(
            distanceNm: distanceNm,
            bearingDeg: 247,
            bearingMagDeg: 251,
            boat: _boat,
            cogDeg: 90,
            sogKn: 4,
          ),
    causes: causes,
    sounding: sounding,
    elapsedS: 124 + tick,
    tickSeq: tick,
    restored: false,
    simulatorNote: false,
  );
}

const _lostSeen = MobCauseDto(kind: MobCauseKind.gpsLost, acknowledged: true);
const _lostNew = MobCauseDto(kind: MobCauseKind.gpsLost, acknowledged: false);

/// A screen and the system bars around it.
class _View {
  const _View(this.name, this.size, this.pad, this.text);

  final String name;
  final Size size;
  final EdgeInsets pad;
  final double text;

  bool get side => size.width > size.height;
}

const _upPad = EdgeInsets.only(top: 48, bottom: 24);
const _sidePad = EdgeInsets.only(left: 48, top: 24, bottom: 24);
const _views = [
  _View('up', Size(411, 914), _upPad, 1),
  _View('up_200', Size(411, 914), _upPad, 2),
  _View('small_up_200', Size(360, 640), EdgeInsets.only(top: 24), 2),
  _View('side', Size(914, 411), _sidePad, 1),
  _View('side_200', Size(914, 411), _sidePad, 2),
  _View('short_side', Size(640, 360), _sidePad, 1),
  _View('short_side_200', Size(640, 360), _sidePad, 2),
];

Matcher containsRect(Rect r) => predicate<Rect>(
  (outer) => outer.contains(r.topLeft) && outer.contains(r.bottomRight),
  'contains $r',
);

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
  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());
  setUpAll(_loadRoboto);

  final screen = find.byKey(const Key('mobScreen'));
  final body = find.byKey(const Key('mobBody'));
  final silence = find.byKey(const Key('mobSilenceButton'));
  final chart = find.byKey(const Key('mobChartButton'));
  final clear = find.byKey(const Key('mobClearButton'));
  final place = find.byKey(const Key('mobPlaceButton'));
  final arrow = find.byKey(const Key('mobArrow'));
  final direction = find.byKey(const Key('mobDirection'));
  final cue = find.byKey(const Key('moreBelowCue'));
  final mobButton = find.descendant(
    of: screen,
    matching: find.byKey(const Key('mobButton')),
  );
  Finder onScreen(Pattern t) =>
      find.descendant(of: screen, matching: find.textContaining(t));

  for (final (run, ui, linux) in [
    ('comfortable', UiSize.comfortable, false),
    ('compact', UiSize.compact, false),
    ('linux', UiSize.auto, true),
  ]) {
    Future<void> app(WidgetTester tester, _View v) async {
      if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      tester.view.physicalSize = v.size;
      tester.view.devicePixelRatio = 1;
      tester.view.padding = FakeViewPadding(
        left: v.pad.left,
        top: v.pad.top,
        bottom: v.pad.bottom,
      );
      addTearDown(tester.view.reset);
      tester.platformDispatcher.textScaleFactorTestValue = v.text;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      await tester.pumpWidget(
        DhruvaApp(
          initialChartView: testView,
          api: api,
          gpxFiles: FakeGpxFiles(),
          alarmService: FakeAlarmService(),
          alarmPlayer: FakeAlarmPlayer(),
          initialSize: ui,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
    }

    // debugDefaultTargetPlatformOverride must be unset before the test ends.
    void check(String what, Future<void> Function(WidgetTester) test) =>
        testWidgets('${what}_$run', (tester) async {
          try {
            await test(tester);
          } finally {
            debugDefaultTargetPlatformOverride = null;
          }
        });

    Future<void> show(WidgetTester tester, MobStateDto s) async {
      api.emitMob(s);
      await tester.pump(const Duration(milliseconds: 100));
      // The cue comes a frame after the layout.
      await tester.pump(const Duration(milliseconds: 100));
    }

    /// Clear and Chart whole, inside the system bars, apart from each other
    /// and from MOB, and big enough.
    void expectFoot(WidgetTester tester, _View v) {
      expect(tester.takeException(), isNull);
      final area = v.pad.deflateRect(Offset.zero & v.size);
      final sizes = DhruvaSizes.of(tester.element(screen));
      final c = tester.getRect(clear);
      final s = tester.getRect(chart);
      final m = tester.getRect(mobButton);
      final hold = tester.getRect(onScreen('Hold 1 s'));
      for (final r in [c, s, hold]) {
        expect(area.expandToInclude(r), area, reason: '$r outside $area');
        expect(r.overlaps(m), isFalse, reason: '$r on MOB $m');
      }
      expect(c.overlaps(s), isFalse);
      expect(hold.overlaps(c) || hold.overlaps(s), isFalse, reason: '$hold');
      expect(c.height, sizes.alarmButton);
      expect(s.height, sizes.alarmButton);
      expect(c.width, greaterThanOrEqualTo(sizes.tapFloor));
      expect(c.width, closeTo(s.width, 0.5));
      // Side by side, upright or not, with the hint over Clear.
      expect(c.top, s.top);
      expect(s.left - c.right, greaterThanOrEqualTo(sizes.gapLarge - 0.01));
      expect(hold.bottom, lessThanOrEqualTo(c.top + 0.01));
      expect(hold.center.dx, closeTo(c.center.dx, 1));
      // Pinned: not part of what scrolls.
      expect(find.descendant(of: body, matching: clear), findsNothing);
    }

    void expectInBody(WidgetTester tester, Finder f) {
      final window = tester.getRect(body);
      final r = tester.getRect(f);
      expect(
        window.inflate(0.5).expandToInclude(r),
        window.inflate(0.5),
        reason: '$f $r is not wholly in $window',
      );
    }

    final figures = [
      onScreen('247°T'),
      onScreen('0.42 nm'),
      onScreen('02:07'),
      onScreen('072°49.800′ E'),
    ];

    for (final at in [false, true]) {
      for (final v in _views.where((v) => v.side && v.text == 2)) {
        check(
          'words_are_whole_over_the_cue_${v.name}_${at ? 'at_mark' : 'away'}',
          (tester) async {
            await app(tester, v);
            await show(tester, _state(tick: 3, distanceNm: at ? 0 : 0.42));
            expect(cue, findsOneWidget);
            expect(
              tester.getRect(direction).bottom,
              lessThanOrEqualTo(tester.getRect(cue).top + 0.5),
            );
            expect(tester.takeException(), isNull);
          },
        );
      }
    }

    check('system_back_closes_the_clear_question', (tester) async {
      await app(tester, _views.first);
      await show(tester, _state(tick: 3));
      final g = await tester.startGesture(tester.getCenter(clear));
      await tester.pump(mobHoldDuration);
      await g.up();
      await tester.pumpAndSettle();
      expect(find.byType(AlertDialog), findsOneWidget);
      expect(await tester.binding.handlePopRoute(), isTrue);
      await tester.pumpAndSettle();
      expect(find.byType(AlertDialog), findsNothing);
      expect(screen, findsOneWidget);
      expect(api.mobCalls, isEmpty);
    });

    for (final v in _views) {
      check('clear_and_chart_are_pinned_${v.name}', (tester) async {
        await app(tester, v);
        await show(tester, _state(tick: 3));
        expectFoot(tester, v);
        await tester.tap(clear);
        await tester.pump(const Duration(milliseconds: 100));
        expect(find.byType(AlertDialog), findsNothing);
        final g = await tester.startGesture(tester.getCenter(clear));
        await tester.pump(mobHoldDuration);
        await g.up();
        await tester.pumpAndSettle();
        expect(find.byType(AlertDialog), findsOneWidget);
        expect(api.mobCalls, isEmpty);
      });

      check('with_gps_lost_and_the_simulator_${v.name}', (tester) async {
        await app(tester, v);
        api.setSimulator(
          const SimConfigDto(start: _boat, sogKn: 6, cogDeg: 250),
        );
        await show(tester, _state(causes: [_lostSeen]));
        expect(onScreen('GPS LOST'), findsOneWidget);
        expect(onScreen('SIMULATOR'), findsOneWidget);
        expectFoot(tester, v);
      });

      check('place_mark_is_above_clear_and_chart_${v.name}', (tester) async {
        await app(tester, v);
        await show(tester, _state(marks: [_mark(1, pos: false)]));
        expectFoot(tester, v);
        expect(
          tester.getRect(place).bottom,
          lessThan(tester.getRect(clear).top),
        );
        // Never scrolled out of sight altogether.
        expect(place.hitTestable(), findsOneWidget, reason: v.name);
        if (v.text == 1) {
          final area = v.pad.deflateRect(Offset.zero & v.size);
          final r = tester.getRect(place);
          expect(area.expandToInclude(r), area);
          final m = tester.getRect(mobButton);
          expect(r.overlaps(m), isFalse, reason: '$r cut off under MOB $m');
        }
      });
    }

    for (final v in _views.where((v) => v.side)) {
      for (final sim in [false, true]) {
        for (final placing in [false, true]) {
          final what = '${placing ? 'place' : 'plain'}${sim ? '_sim' : ''}';
          check('on_its_side_every_button_is_whole_${what}_${v.name}', (
            tester,
          ) async {
            await app(tester, v);
            if (sim) {
              api.setSimulator(
                const SimConfigDto(start: _boat, sogKn: 6, cogDeg: 250),
              );
            }
            await show(
              tester,
              _state(
                marks: placing ? [_mark(1, pos: false)] : null,
                causes: const [_lostSeen],
              ),
            );
            expectFoot(tester, v);
            final sizes = DhruvaSizes.of(tester.element(screen));
            final m = tester.getRect(mobButton);
            expect(m.height, sizes.mobButton);
            final buttons = [clear, chart, if (placing) place];
            expect(placing ? place : clear, findsOneWidget);
            for (final f in buttons) {
              final r = tester.getRect(f);
              expect(
                r.inflate(sizes.gapSmall - 0.01).overlaps(m),
                isFalse,
                reason: '$r is too near MOB $m',
              );
              // Nothing is scrolled: not one button can be moved.
              final column = tester.state<ScrollableState>(
                find.ancestor(of: f, matching: find.byType(Scrollable)).first,
              );
              expect(column.position.maxScrollExtent, 0, reason: '$f');
            }
            if (placing) {
              final p = tester.getRect(place);
              expect(p.left, tester.getRect(clear).left);
              expect(p.right, closeTo(tester.getRect(chart).right, 0.5));
            }
            // Labels are never drawn under 14 px.
            for (final t in ['Chart', 'Clear MOB']) {
              final text = find.descendant(of: screen, matching: find.text(t));
              final box = tester.renderObject<RenderBox>(text);
              final drawn = tester.getRect(text).height / box.size.height;
              final font = tester.widget<RichText>(
                find.descendant(of: text, matching: find.byType(RichText)),
              );
              expect(
                drawn * font.textScaler.scale(font.text.style!.fontSize!),
                greaterThanOrEqualTo(14),
                reason: t,
              );
              expect(
                tester.getRect(t == 'Chart' ? chart : clear).inflate(0.5),
                containsRect(tester.getRect(text)),
              );
            }
          });
        }
      }
    }

    for (final v in _views.where((v) => v.side && v.text == 1)) {
      check('on_its_side_all_four_figures_are_in_view_${v.name}', (
        tester,
      ) async {
        await app(tester, v);
        await show(tester, _state(tick: 3));
        for (final f in figures) {
          expectInBody(tester, f);
        }
        expectInBody(tester, direction);
        expect(cue, findsNothing);
      });
    }

    check('a_wide_side_screen_has_the_drawing_beside_the_figures', (
      tester,
    ) async {
      await app(tester, _views[3]);
      await show(tester, _state(tick: 3));
      expectInBody(tester, arrow);
      expect(
        tester.getRect(arrow).right,
        lessThan(tester.getRect(onScreen('247°T')).left),
      );
    });

    check('the_drawing_goes_before_a_figure_does', (tester) async {
      await app(tester, _views[5]);
      await show(tester, _state(tick: 3));
      expect(arrow, findsNothing);
      expect(direction, findsOneWidget);
    });

    check('a_small_upright_phone_keeps_the_drawing', (tester) async {
      const v = _View('small_up', Size(360, 640), EdgeInsets.only(top: 24), 1);
      await app(tester, v);
      await show(tester, _state(tick: 3));
      expectInBody(tester, arrow);
      expectInBody(tester, onScreen('0.42 nm'));
    });

    check('an_upright_phone_keeps_the_drawing', (tester) async {
      await app(tester, _views[0]);
      await show(tester, _state(tick: 3));
      expectInBody(tester, arrow);
      for (final f in figures) {
        expectInBody(tester, f);
      }
    });

    for (final v in [_views[1], _views[2], _views[4], _views[6]]) {
      check('huge_text_says_there_is_more_below_${v.name}', (tester) async {
        await app(tester, v);
        await show(tester, _state(tick: 3));
        expect(cue, findsOneWidget);
        for (final t in ['247°T', '0.42 nm', '02:07']) {
          final size = tester.widget<Text>(onScreen(t)).style!.fontSize!;
          expect(size, greaterThanOrEqualTo(40));
        }
        final position = tester
            .state<ScrollableState>(
              find.descendant(of: body, matching: find.byType(Scrollable)),
            )
            .position;
        for (var i = 0; i < 5; i++) {
          position.jumpTo(position.maxScrollExtent);
          await tester.pump(const Duration(milliseconds: 100));
        }
        expect(cue, findsNothing);
        expectFoot(tester, v);
      });
    }

    check('clear_mob_takes_two_lines_when_that_is_larger', (tester) async {
      await app(tester, _views[6]);
      await show(tester, _state());
      final label = find.descendant(
        of: screen,
        matching: find.text('Clear MOB'),
      );
      final size = tester.renderObject<RenderBox>(label).size;
      expect(size.height, greaterThan(size.width * 0.6), reason: '$size');
    });

    check('a_hold_on_clear_outlives_a_notice', (tester) async {
      await app(tester, _views[0]);
      await show(tester, _state());
      final g = await tester.startGesture(tester.getCenter(clear));
      await tester.pump(const Duration(milliseconds: 500));
      api.emitMob(_state(causes: [_lostSeen], tick: 2));
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 500));
      await g.up();
      await tester.pumpAndSettle();
      expect(find.byType(AlertDialog), findsOneWidget);
    });

    for (final v in [_views[0], _views[3]]) {
      check('the_alarm_coming_back_drops_a_hold_on_clear_${v.name}', (
        tester,
      ) async {
        await app(tester, v);
        await show(tester, _state());
        final g = await tester.startGesture(tester.getCenter(clear));
        await tester.pump(const Duration(milliseconds: 500));
        api.emitMob(_state(causes: [_lostNew], sounding: true, tick: 2));
        await tester.pump(const Duration(milliseconds: 100));
        expect(clear, findsNothing);
        expect(chart, findsNothing);
        expect(silence, findsOneWidget);
        await tester.pump(const Duration(seconds: 1));
        await g.up();
        await tester.pumpAndSettle();
        expect(find.byType(AlertDialog), findsNothing);
        expect(api.mobCalls, isEmpty);
      });
    }

    check('two_marks_keep_the_chooser_at_the_top', (tester) async {
      await app(tester, _views[0]);
      await show(tester, _state(marks: [_mark(1), _mark(2)]));
      expect(
        tester.getRect(onScreen('Target: MOB 2')).bottom,
        lessThan(tester.getRect(direction).top),
      );
      expectFoot(tester, _views[0]);
    });

    check('a_large_window_keeps_clear_where_it_was', (tester) async {
      const v = _View('laptop', Size(1280, 800), EdgeInsets.zero, 1);
      await app(tester, v);
      await show(tester, _state());
      expect(find.descendant(of: body, matching: clear), findsOneWidget);
      expect(find.descendant(of: body, matching: chart), findsNothing);
      expect(tester.getRect(clear).bottom, lessThan(tester.getRect(chart).top));
      expect(tester.getSize(clear).height, lessThan(56));
    });
  }
}
