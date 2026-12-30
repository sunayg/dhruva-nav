// SPDX-License-Identifier: GPL-3.0-or-later

// The MOB screen's alarm block (#164): the cause, one line on what it
// means, and Silence, pinned at the foot while the alarm sounds; the
// guidance screen with Chart once it is silenced.

import 'dart:io';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_screen.dart';
import 'package:dhruva/mob/mob_text.dart';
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

/// The ways the app runs: both sizes, and Linux with Auto (Compact).
enum _Run { comfortable, compact, linux }

const _boat = LatLonDto(lat: 18.9, lon: 72.8);
const _markPos = LatLonDto(lat: 18.92, lon: 72.83);

MobMarkDto _mark(int n, {LatLonDto? pos = _markPos}) => MobMarkDto(
  id: 'm$n',
  number: n,
  pressedAtMs: 1766000000000 + n,
  pos: pos,
  placedByHand: false,
  movedByHand: false,
  simulated: false,
);

const _guidance = MobGuidanceDto(
  distanceNm: 0.42,
  bearingDeg: 247,
  bearingMagDeg: 251,
  boat: _boat,
  cogDeg: 90,
  sogKn: 4,
);

MobCauseDto _cause(MobCauseKind k, {bool ack = false, double? accuracyM}) =>
    MobCauseDto(kind: k, acknowledged: ack, accuracyM: accuracyM);

MobStateDto _state({
  List<MobMarkDto>? marks,
  List<MobCauseDto>? causes,
  bool sounding = true,
}) {
  final ms = marks ?? [_mark(1)];
  return MobStateDto(
    active: true,
    marks: ms,
    targetId: ms.last.id,
    guidance: _guidance,
    causes: causes ?? [_cause(MobCauseKind.press)],
    sounding: sounding,
    elapsedS: 125,
    tickSeq: 1,
    restored: false,
    simulatorNote: false,
  );
}

/// One way for the alarm to sound: how to raise it, and the words.
class _Case {
  const _Case(this.name, this.state, this.title, this.line);
  final String name;

  /// Null: the monitor is lost (the engine stops sending events).
  final MobStateDto? state;
  final String title;
  final String line;
}

final _cases = <_Case>[
  _Case('press', _state(), 'MOB MARKED', 'Keep pointing at them.'),
  _Case(
    'second mark',
    _state(marks: [_mark(1), _mark(2)]),
    'MOB 2 MARKED',
    'The arrow now points to MOB 2.',
  ),
  _Case(
    'GPS lost',
    _state(causes: [_cause(MobCauseKind.gpsLost)]),
    'GPS LOST',
    'Arrow and numbers are from the last fix.',
  ),
  _Case(
    'poor accuracy',
    _state(causes: [_cause(MobCauseKind.poorAccuracy, accuracyM: 85)]),
    'GPS POOR',
    'Numbers may be off by about 85 m.',
  ),
  _Case(
    'saved MOB lost',
    _state(causes: [_cause(MobCauseKind.stateLost)]),
    'SAVED MOB LOST',
    'Mark again if still needed.',
  ),
  const _Case('monitor lost', null, 'MOB NOT MONITORED', 'Restart Dhruva.'),
];

bool _isWhite(Color c) => c.a > 0 && c.r > 0.5 && c.g > 0.5 && c.b > 0.5;

/// Every colour drawn by the widgets under [root].
List<Color> _coloursUnder(Element root) {
  final found = <Color>[];
  void walk(Element e) {
    final w = e.widget;
    if (w is Material) found.add(w.color ?? const Color(0x00000000));
    if (w is DecoratedBox && w.decoration is BoxDecoration) {
      final d = w.decoration as BoxDecoration;
      if (d.color != null) found.add(d.color!);
      final b = d.border;
      if (b is Border) {
        found.addAll([b.top.color, b.bottom.color, b.left.color]);
      }
    }
    if (w is RichText) {
      final c = w.text.style?.color;
      if (c != null) found.add(c);
    }
    if (w is Icon) found.add(w.color ?? IconTheme.of(e).color!);
    if (w is CustomPaint) {
      final p = w.painter;
      if (p is MobArrowPainter) found.addAll([p.color, p.outline]);
    }
    if (w is ButtonStyleButton) {
      final bg = w.style?.backgroundColor?.resolve({});
      final fg = w.style?.foregroundColor?.resolve({});
      final side = w.style?.side?.resolve({});
      if (bg != null) found.add(bg);
      if (fg != null) found.add(fg);
      if (side != null) found.add(side.color);
    }
    e.visitChildren(walk);
  }

  walk(root);
  return found;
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
  late FakeAlarmPlayer player;

  setUp(() {
    api = FakeEngineApi();
    player = FakeAlarmPlayer();
  });
  tearDown(() => api.close());

  Future<void> pumpApp(
    WidgetTester tester,
    _Run run, {
    ColourModeDto mode = ColourModeDto.day,
    Size view = const Size(800, 1200),
    BearingMode bearings = BearingMode.trueOnly,
  }) async {
    if (run == _Run.linux) {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
    }
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        gpxFiles: FakeGpxFiles(),
        alarmService: FakeAlarmService(),
        alarmPlayer: player,
        initialMode: mode,
        initialBearings: bearings,
        initialSize: switch (run) {
          _Run.comfortable => UiSize.comfortable,
          _Run.compact => UiSize.compact,
          _Run.linux => UiSize.auto,
        },
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  /// Raise [c]: from the engine, or by letting the monitor go quiet.
  Future<void> raise(WidgetTester tester, _Case c) async {
    if (c.state case final s?) {
      api.emitMob(s);
      await tester.pump(const Duration(milliseconds: 100));
      return;
    }
    api.emitMob(_state(sounding: false));
    await tester.pump(const Duration(milliseconds: 100));
    // No event for longer than the limit: the monitor is lost.
    await tester.pump(mobSilenceLimit + const Duration(seconds: 1));
  }

  final screen = find.byKey(const Key('mobScreen'));
  final block = find.byKey(const Key('mobAlarmBlock'));
  final causeTitle = find.byKey(const Key('mobAlarmCause'));
  final silence = find.byKey(const Key('mobSilenceButton'));
  final chart = find.byKey(const Key('mobChartButton'));
  final clear = find.byKey(const Key('mobClearButton'));
  final mobBtnF = find.descendant(
    of: screen,
    matching: find.byKey(const Key('mobButton')),
  );
  final drift = find.text('Allow for drift');

  for (final run in _Run.values) {
    for (final mode in ColourModeDto.values) {
      group('alarm block (${run.name}, ${mode.name})', () {
        Future<void> app(WidgetTester tester) =>
            pumpApp(tester, run, mode: mode);

        for (final c in _cases) {
          testWidgets('sounding_${c.name}_shows_block_and_only_silence', (
            tester,
          ) async {
            await app(tester);
            await raise(tester, c);
            expect(screen, findsOneWidget);
            expect(block, findsOneWidget);
            expect(
              tester.widget<Text>(causeTitle).data,
              c.title,
              reason: 'the cause title',
            );
            expect(
              find.descendant(of: block, matching: find.text(c.line)),
              findsOneWidget,
            );
            // The header never carries the cause.
            expect(find.text('MAN OVERBOARD'), findsOneWidget);
            // Silence: inside the block, 56 high, the block's full width.
            expect(
              find.descendant(of: block, matching: silence),
              findsOneWidget,
            );
            final sizes = DhruvaSizes.of(tester.element(screen));
            final b = tester.getRect(block);
            final s = tester.getRect(silence);
            expect(s.height, 56);
            final inner = b.width - 2 * (sizes.noteBorder + sizes.gap);
            expect(s.width, closeTo(inner, 0.5));
            // Nothing else to tap while it sounds.
            expect(chart, findsNothing);
            expect(clear, findsNothing);
            expect(drift, findsNothing);
            // Bearing and distance, the label above its number.
            expect(find.text('Bearing'), findsOneWidget);
            expect(find.text('Distance'), findsOneWidget);
            final bearing = tester.widget<Text>(find.text('247°T'));
            expect(bearing.style!.fontSize, greaterThanOrEqualTo(40));
            expect(
              tester.getBottomLeft(find.text('Bearing')).dy,
              lessThanOrEqualTo(tester.getTopLeft(find.text('247°T')).dy),
            );
            expect(
              tester.getTopLeft(find.text('Bearing')).dx,
              tester.getTopLeft(find.text('247°T')).dx,
            );
            expect(tester.takeException(), isNull);
          });
        }

        testWidgets('silence_removes_the_block_and_shows_chart', (
          tester,
        ) async {
          await app(tester);
          await raise(
            tester,
            _Case(
              'GPS lost',
              _state(causes: [_cause(MobCauseKind.gpsLost)]),
              '',
              '',
            ),
          );
          expect(block, findsOneWidget);
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          expect(block, findsNothing);
          expect(silence, findsNothing);
          expect(chart, findsOneWidget);
          expect(tester.getSize(chart).height, 56);
          // The GPS-lost notice stays after Silence.
          expect(
            find.text('GPS LOST — numbers are from the last fix'),
            findsOneWidget,
          );
          // The guidance screen: time, drift line, Clear.
          expect(find.text('Time'), findsOneWidget);
          expect(drift, findsOneWidget);
          await tester.scrollUntilVisible(
            clear,
            200,
            scrollable: find
                .descendant(of: screen, matching: find.byType(Scrollable))
                .first,
          );
          expect(clear, findsOneWidget);
          // Chart is outlined: the screen's own colour, the text colour as border.
          final colors = Theme.of(tester.element(screen))
              .extension<DhruvaColors>()!;
          final style = tester.widget<FilledButton>(chart).style!;
          expect(style.backgroundColor!.resolve({}), colors.alarmBackground);
          expect(style.foregroundColor!.resolve({}), colors.alarmText);
          expect(style.side!.resolve({})!.color, colors.alarmText);
        });

        testWidgets('silence_is_filled_chart_is_outlined', (tester) async {
          await app(tester);
          await raise(tester, _cases.first);
          final colors = Theme.of(tester.element(screen))
              .extension<DhruvaColors>()!;
          final style = tester.widget<FilledButton>(silence).style!;
          expect(
            style.backgroundColor!.resolve({}),
            colors.alarmSilenceBackground,
          );
          expect(style.foregroundColor!.resolve({}), colors.alarmSilenceText);
          // It is not the screen's own colour: it stands out.
          expect(
            style.backgroundColor!.resolve({}),
            isNot(colors.alarmBackground),
          );
          // The block's border is the text colour.
          final box = tester.widget<Container>(block);
          final deco = box.decoration as BoxDecoration;
          expect((deco.border as Border).top.color, colors.alarmText);
        });

        testWidgets('a_new_cause_after_silence_brings_the_block_back', (
          tester,
        ) async {
          await app(tester);
          await raise(tester, _cases.first);
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          expect(block, findsNothing);
          await tester.tap(chart);
          await tester.pump(const Duration(milliseconds: 100));
          expect(screen, findsNothing);
          // GPS goes: a new unacknowledged cause.
          api.emitMob(
            _state(
              causes: [
                _cause(MobCauseKind.press, ack: true),
                _cause(MobCauseKind.gpsLost),
              ],
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          expect(screen, findsOneWidget);
          expect(block, findsOneWidget);
          expect(tester.widget<Text>(causeTitle).data, 'GPS LOST');
          expect(chart, findsNothing);
        });

        testWidgets('a_second_mark_with_gps_lost_keeps_the_gps_notice', (
          tester,
        ) async {
          await app(tester);
          // GPS lost and silenced, then MOB 2 pressed with no position yet.
          api.emitMob(
            MobStateDto(
              active: true,
              marks: [_mark(1), _mark(2, pos: null)],
              targetId: 'm2',
              causes: [_cause(MobCauseKind.gpsLost, ack: true)],
              sounding: true,
              elapsedS: 5,
              tickSeq: 1,
              restored: false,
              simulatorNote: false,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          expect(tester.widget<Text>(causeTitle).data, 'MOB 2, NO POSITION');
          expect(find.text(mobGpsLostText), findsOneWidget);
          expect(
            find.text('No position yet. Looking for GPS.'),
            findsOneWidget,
          );
          expect(silence, findsOneWidget);
          expect(tester.takeException(), isNull);
        });

        testWidgets('monitor_lost_with_poor_accuracy_shows_the_accuracy', (
          tester,
        ) async {
          await app(tester);
          api.emitMob(
            _state(
              causes: [_cause(MobCauseKind.poorAccuracy, ack: true)],
              sounding: false,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          await tester.pump(mobSilenceLimit + const Duration(seconds: 1));
          expect(tester.widget<Text>(causeTitle).data, 'MOB NOT MONITORED');
          expect(find.text(mobPoorAccuracyText), findsOneWidget);
          // The block names the cause: the notice is not said twice.
          expect(find.text(mobMonitorLostText), findsNothing);
        });

        testWidgets('a_cause_the_block_names_is_not_repeated', (tester) async {
          await app(tester);
          await raise(tester, _cases[2]); // GPS lost
          expect(tester.widget<Text>(causeTitle).data, 'GPS LOST');
          expect(find.text(mobGpsLostText), findsNothing);
        });

        testWidgets('a_failed_stop_keeps_silence_until_it_works', (
          tester,
        ) async {
          await app(tester);
          await raise(tester, _cases.first);
          player.failStop = StateError('player hung');
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          expect(tester.widget<Text>(causeTitle).data, 'ALARM MAY STILL BE ON');
          expect(
            find.descendant(
              of: block,
              matching: find.text('Tap Silence to try again.'),
            ),
            findsOneWidget,
          );
          expect(silence, findsOneWidget);
          expect(chart, findsNothing);
          expect(
            find.text('Sound may still be on — tap Silence again.'),
            findsOneWidget,
          );
          expect(find.textContaining('player hung'), findsNothing);
          // The stop works now: the silenced screen, with Chart.
          player.failStop = null;
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          expect(block, findsNothing);
          expect(chart, findsOneWidget);
          expect(
            find.text('Sound may still be on — tap Silence again.'),
            findsNothing,
          );
        });

        testWidgets('a_failed_silence_shows_the_error_and_keeps_the_block', (
          tester,
        ) async {
          await app(tester);
          await raise(tester, _cases.first);
          api.silenceMobError = StateError('engine gone');
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          expect(block, findsOneWidget);
          expect(silence, findsOneWidget);
          expect(chart, findsNothing);
          expect(find.textContaining('Could not silence MOB'), findsOneWidget);
          // Try again: it works, and the error goes.
          api.silenceMobError = null;
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          expect(block, findsNothing);
          expect(find.textContaining('Could not silence MOB'), findsNothing);
        });

        testWidgets('the_mob_button_is_top_right_and_silence_is_low', (
          tester,
        ) async {
          final view = run == _Run.comfortable
              ? const Size(360, 640)
              : const Size(800, 1200);
          await pumpApp(tester, run, mode: mode, view: view);
          await raise(tester, _cases.first);
          final mobBtn = tester.getRect(mobBtnF);
          expect(mobBtn.top, lessThan(view.height / 4));
          expect(mobBtn.center.dx, greaterThan(view.width / 2));
          expect(tester.getRect(silence).top, greaterThan(view.height / 2));
          // And the same once it is silenced.
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          final after = tester.getRect(mobBtnF);
          expect(after.center.dx, greaterThan(view.width / 2));
          expect(tester.getRect(chart).top, greaterThan(view.height / 2));
        });
      });
    }

    group('alarm block fits (${run.name})', () {
      setUpAll(_loadRoboto);

      void fit(String name, Size view, _Run needs) {
        if (needs != run) return;
        for (final c in _cases) {
          testWidgets('${name}_sounding_${c.name}_fits_without_scrolling', (
            tester,
          ) async {
            await pumpApp(tester, run, view: view);
            await raise(tester, c);
            final all = Offset.zero & view;
            for (final f in [
              block,
              silence,
              find.text('Bearing'),
              find.text('247°T'),
              find.text('Distance'),
              find.text('0.42 nm'),
              find.byKey(const Key('mobArrow')),
              mobBtnF,
            ]) {
              expect(f, findsOneWidget);
              final r = tester.getRect(f);
              expect(all.contains(r.topLeft), isTrue, reason: '$f $r');
              expect(
                r.right <= view.width + 0.01 && r.bottom <= view.height + 0.01,
                isTrue,
                reason: '$f $r in $view',
              );
            }
            // At rest, with nothing scrolled, the guidance is wholly in the
            // body's window: not only on the screen, but not cut off or
            // under the block. (The time and position below may scroll.)
            final body = find.byKey(const Key('mobBody'));
            final window = tester.getRect(body);
            for (final f in [
              find.byKey(const Key('mobArrow')),
              find.text('Bearing'),
              find.text('247°T'),
              find.text('Distance'),
              find.text('0.42 nm'),
            ]) {
              final r = tester.getRect(f);
              expect(
                r.top >= window.top - 0.01 && r.bottom <= window.bottom + 0.01,
                isTrue,
                reason: '$f $r is not wholly in the body $window',
              );
            }
            expect(tester.takeException(), isNull);
          });
        }
      }

      fit('phone', const Size(360, 640), _Run.comfortable);
      fit('laptop', const Size(640, 360), _Run.linux);

      if (run == _Run.comfortable) {
        testWidgets('phone_silenced_shows_bearing_and_distance_with_notice', (
          tester,
        ) async {
          const view = Size(360, 640);
          await pumpApp(tester, run, view: view);
          api.emitMob(_state(causes: [_cause(MobCauseKind.gpsLost)]));
          await tester.pump(const Duration(milliseconds: 100));
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          expect(
            find.text('GPS LOST — numbers are from the last fix'),
            findsOneWidget,
          );
          final all = Offset.zero & view;
          for (final t in ['247°T', '0.42 nm']) {
            final r = tester.getRect(find.text(t));
            expect(all.contains(r.topLeft), isTrue, reason: t);
            expect(r.bottom <= view.height, isTrue, reason: '$t $r');
          }
          // The pinned Chart does not cover them.
          expect(
            tester.getRect(find.text('0.42 nm')).bottom,
            lessThanOrEqualTo(tester.getRect(chart).top),
          );
        });
      }

      if (run == _Run.linux) {
        testWidgets('laptop_silenced_two_columns_chart_at_the_right', (
          tester,
        ) async {
          const view = Size(640, 360);
          await pumpApp(tester, run, view: view);
          api.emitMob(_state());
          await tester.pump(const Duration(milliseconds: 100));
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          final c = tester.getRect(chart);
          expect(c.height, 56);
          expect(c.left, greaterThan(view.width / 2));
          expect(c.bottom, lessThanOrEqualTo(view.height));
          expect(tester.getRect(find.text('247°T')).right, lessThan(c.left));
        });
      }
    });
  }

  for (final run in _Run.values) {
    group('alarm block, small window (${run.name})', () {
      testWidgets('a_window_too_short_scrolls_and_the_block_stays', (
        tester,
      ) async {
        // 300 px high: the body cannot all fit, but nothing overflows and
        // Silence is always in reach.
        const view = Size(400, 300);
        await pumpApp(tester, run, view: view);
        api.emitMob(_state(causes: [_cause(MobCauseKind.gpsLost)]));
        await tester.pump(const Duration(milliseconds: 100));
        expect(tester.takeException(), isNull);
        expect(block, findsOneWidget);
        expect(tester.getRect(silence).bottom, lessThanOrEqualTo(view.height));
        expect(tester.getRect(silence).height, 56);
      });
    });
  }

  for (final run in _Run.values) {
    group('alarm block, night has no white (${run.name})', () {
      testWidgets('no_white_while_sounding_or_silenced', (tester) async {
        await pumpApp(tester, run, mode: ColourModeDto.night);
        for (final c in _cases) {
          await raise(tester, c);
          for (final col in _coloursUnder(tester.element(screen))) {
            expect(_isWhite(col), isFalse, reason: '${c.name}: $col');
          }
          // Silenced: the Silence button is red-on-black the other way.
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          for (final col in _coloursUnder(tester.element(screen))) {
            expect(_isWhite(col), isFalse, reason: '${c.name} silenced: $col');
          }
          // Back to nothing for the next case.
          api.emitMob(
            const MobStateDto(
              active: false,
              marks: [],
              causes: [],
              sounding: false,
              elapsedS: 0,
              tickSeq: 9,
              restored: false,
              simulatorNote: false,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
        }
      });
    });
  }
}
