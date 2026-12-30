// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_button.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

/// The ways the app runs: both sizes, and Linux with Auto (Compact).
enum _Run { comfortable, compact, linux }

void main() {
  late FakeEngineApi api;
  late FakeAlarmService service;
  late FakeAlarmPlayer player;

  setUp(() {
    api = FakeEngineApi();
    service = FakeAlarmService();
    player = FakeAlarmPlayer();
  });
  tearDown(() => api.close());

  Future<void> pumpApp(
    WidgetTester tester,
    _Run run, {
    ColourModeDto mode = ColourModeDto.day,
    bool folded = false,
    ValueNotifier<GpsOff?>? gpsOff,
    Size view = const Size(800, 1200),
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
        api: api,
        alarmService: service,
        alarmPlayer: player,
        initialMode: mode,
        initialInstrumentsFolded: folded,
        gpsOff: gpsOff,
        initialSize: switch (run) {
          _Run.comfortable => UiSize.comfortable,
          _Run.compact => UiSize.compact,
          _Run.linux => UiSize.auto,
        },
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  final mobButton = find.byKey(const Key('mobButton'));

  for (final run in _Run.values) {
    group('mob button (${run.name})', () {
      testWidgets('hold_one_second_marks', (tester) async {
        await pumpApp(tester, run);
        final g = await tester.startGesture(tester.getCenter(mobButton));
        await tester.pump(const Duration(milliseconds: 900));
        expect(api.mobCalls, isEmpty);
        await tester.pump(const Duration(milliseconds: 100));
        expect(api.mobCalls, ['markMob']);
        await g.up();
        await tester.pump(const Duration(seconds: 3));
        expect(api.mobCalls, ['markMob'], reason: 'one hold, one mark');
      });

      testWidgets('release_before_one_second_does_nothing', (tester) async {
        await pumpApp(tester, run);
        final g = await tester.startGesture(tester.getCenter(mobButton));
        await tester.pump(const Duration(milliseconds: 900));
        await g.up();
        await tester.pump(const Duration(seconds: 2));
        expect(api.mobCalls, isEmpty);
      });

      testWidgets('cancelled_pointer_does_nothing', (tester) async {
        await pumpApp(tester, run);
        final g = await tester.startGesture(tester.getCenter(mobButton));
        await tester.pump(const Duration(milliseconds: 900));
        await g.cancel();
        await tester.pump(const Duration(seconds: 2));
        expect(api.mobCalls, isEmpty);
      });

      testWidgets('quick_tap_does_nothing', (tester) async {
        await pumpApp(tester, run);
        await tester.tap(mobButton);
        await tester.pump(const Duration(seconds: 2));
        expect(api.mobCalls, isEmpty);
      });

      testWidgets('size_meets_the_floor', (tester) async {
        await pumpApp(tester, run);
        final size = tester.getSize(mobButton);
        final comfortable = run == _Run.comfortable;
        expect(size.width, comfortable ? 64 : 48);
        expect(size.height, comfortable ? 64 : 48);
        expect(size.shortestSide, greaterThanOrEqualTo(comfortable ? 48 : 40));
        expect(
          find.byTooltip('Man overboard: hold 1 s'),
          findsOneWidget,
          reason: 'tooltip text is the brief',
        );
      });

      testWidgets('button_visible_with_instruments_folded_and_banners', (
        tester,
      ) async {
        final gpsOff = ValueNotifier<GpsOff?>(GpsOff.locationOff);
        addTearDown(gpsOff.dispose);
        // A short landscape screen, every banner up, instruments folded.
        const view = Size(900, 360);
        await pumpApp(tester, run, folded: true, gpsOff: gpsOff, view: view);
        api.setSimulator(
          const SimConfigDto(
            start: LatLonDto(lat: 18.92, lon: 72.83),
            sogKn: 6,
            cogDeg: 250,
          ),
        );
        api.mobRestoreErrorText = null;
        await tester.pump(const Duration(milliseconds: 100));
        expect(find.text('SIMULATOR — not real GPS'), findsOneWidget);
        expect(mobButton, findsOneWidget);
        final rect = tester.getRect(mobButton);
        expect(
          const Rect.fromLTWH(0, 0, 900, 360).contains(rect.topLeft),
          isTrue,
        );
        expect(
          const Rect.fromLTWH(0, 0, 900, 360).contains(rect.bottomRight),
          isTrue,
          reason: 'on screen: $rect',
        );
        // Still the first and the whole size.
        final comfortable = run == _Run.comfortable;
        expect(rect.width, comfortable ? 64 : 48);
        // And it works there.
        final g = await tester.startGesture(rect.center);
        await tester.pump(mobHoldDuration);
        await g.up();
        expect(api.mobCalls, ['markMob']);
      });

      testWidgets('mob_button_works_in_route_edit_mode', (tester) async {
        await pumpApp(tester, run);
        await tester.tap(find.byKey(const Key('menuButton')));
        await tester.pumpAndSettle();
        await tester.tap(find.text('New route'));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('doneButton')), findsOneWidget);
        expect(mobButton, findsOneWidget);
        final g = await tester.startGesture(tester.getCenter(mobButton));
        await tester.pump(mobHoldDuration);
        await g.up();
        expect(api.mobCalls, ['markMob']);
      });

      testWidgets('a_fix_arriving_during_a_hold_does_not_cancel_it', (
        tester,
      ) async {
        await pumpApp(tester, run);
        final g = await tester.startGesture(tester.getCenter(mobButton));
        await tester.pump(const Duration(milliseconds: 500));
        api.emitFix(
          PositionFixDto(
            pos: const LatLonDto(lat: 18.92, lon: 72.83),
            timeMs: 1,
            source: FixSourceDto.device,
          ),
        );
        await tester.pump(const Duration(milliseconds: 500));
        expect(api.mobCalls, ['markMob']);
        await g.up();
      });

      testWidgets('a_second_pointer_neither_restarts_nor_cancels_the_hold', (
        tester,
      ) async {
        await pumpApp(tester, run);
        final c = tester.getCenter(mobButton);
        final g1 = await tester.startGesture(c);
        await tester.pump(const Duration(milliseconds: 600));
        // An id far above the ones the test binding hands out itself
        // (it counts up across files, so a fixed id collided in some shards).
        final g2 = await tester.startGesture(c, pointer: 987654);
        await tester.pump(const Duration(milliseconds: 100));
        await g2.up();
        await tester.pump(const Duration(milliseconds: 300));
        expect(api.mobCalls, ['markMob'], reason: 'fired 1 s after the first');
        await g1.up();
        await tester.pump(const Duration(seconds: 2));
        expect(api.mobCalls, ['markMob']);
      });

      testWidgets('ctrl_space_marks_with_text_field_focused', (tester) async {
        await pumpApp(tester, run);
        // What reaches the text field (the field's own key handler).
        final reached = <LogicalKeyboardKey>[];
        final node = FocusNode(
          onKeyEvent: (_, e) {
            if (e is KeyDownEvent) reached.add(e.logicalKey);
            return KeyEventResult.ignored;
          },
        );
        addTearDown(node.dispose);
        final context = tester.element(find.byType(Scaffold).first);
        unawaited(
          showDialog<void>(
            context: context,
            builder: (_) => AlertDialog(
              content: TextField(
                key: const Key('field'),
                autofocus: true,
                focusNode: node,
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        expect(
          FocusManager.instance.primaryFocus?.context
              ?.findAncestorWidgetOfExactType<EditableText>(),
          isNotNull,
          reason: 'the text field has focus',
        );
        // The result is what the platform is told: "handled" means the text
        // input never sees the key, so no space is typed.
        final plainHandled = await tester.sendKeyDownEvent(
          LogicalKeyboardKey.space,
        );
        await tester.sendKeyUpEvent(LogicalKeyboardKey.space);
        expect(api.mobCalls, isEmpty, reason: 'plain space is only a space');
        expect(plainHandled, isFalse, reason: 'plain space is left to type');
        expect(reached, [LogicalKeyboardKey.space]);

        await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
        final ctrlHandled = await tester.sendKeyDownEvent(
          LogicalKeyboardKey.space,
        );
        await tester.sendKeyUpEvent(LogicalKeyboardKey.space);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
        await tester.pump();
        expect(api.mobCalls, ['markMob']);
        expect(ctrlHandled, isTrue, reason: 'used up: no space is typed');
      });

      testWidgets('pause_key_marks', (tester) async {
        await pumpApp(tester, run);
        await tester.sendKeyEvent(LogicalKeyboardKey.pause);
        await tester.pump();
        expect(api.mobCalls, ['markMob']);
      });

      testWidgets('press_failure_still_shows_error_not_crash', (tester) async {
        await pumpApp(tester, run);
        api.markMobError = StateError('engine gone');
        await tester.sendKeyEvent(LogicalKeyboardKey.pause);
        await tester.pump();
        expect(tester.takeException(), isNull);
        expect(api.mobCalls, ['markMob']);
        expect(
          find.descendant(
            of: find.byKey(const Key('mobError')),
            matching: find.text('MOB could not be marked. Press again.'),
          ),
          findsOneWidget,
          reason: 'the failed press is told on the chart',
        );
        // The button still answers afterwards.
        api.markMobError = null;
        final g = await tester.startGesture(tester.getCenter(mobButton));
        await tester.pump(mobHoldDuration);
        await g.up();
        expect(api.mobCalls, ['markMob', 'markMob']);
      });
    });
  }

  group('mob button night', () {
    for (final run in [_Run.comfortable, _Run.compact]) {
      testWidgets('night_button_has_no_white_${run.name}', (tester) async {
        await pumpApp(tester, run, mode: ColourModeDto.night);
        bool white(Color c) =>
            c.a > 0 && c.r > 0.5 && c.g > 0.5 && c.b > 0.5; // not red on black
        final colours = <Color>[];
        void walk(Element e) {
          final w = e.widget;
          if (w is DecoratedBox && w.decoration is BoxDecoration) {
            final c = (w.decoration as BoxDecoration).color;
            if (c != null) colours.add(c);
          }
          if (w is CustomPaint) {
            final p = w.painter;
            if (p is MobSymbolPainter) colours.add(p.color);
            if (p is MobRingPainter) colours.addAll([p.color, p.trackColor]);
          }
          e.visitChildren(walk);
        }

        tester.element(mobButton).visitChildren(walk);
        expect(colours, isNotEmpty);
        expect(colours.where(white), isEmpty, reason: '$colours');
        final g = await tester.startGesture(tester.getCenter(mobButton));
        await tester.pump(const Duration(milliseconds: 500));
        colours.clear();
        tester.element(mobButton).visitChildren(walk);
        expect(colours.where(white), isEmpty, reason: 'while held: $colours');
        await g.up();
        await tester.pump(const Duration(seconds: 1));
      });
    }
  });

  group('mob error night', () {
    for (final run in [_Run.comfortable, _Run.compact]) {
      testWidgets('error_strip_has_no_white_${run.name}', (tester) async {
        await pumpApp(tester, run, mode: ColourModeDto.night);
        api.markMobError = StateError('engine gone');
        await tester.sendKeyEvent(LogicalKeyboardKey.pause);
        await tester.pump();
        final strip = find.byKey(const Key('mobError'));
        expect(strip, findsOneWidget);
        bool white(Color c) => c.a > 0 && c.r > 0.5 && c.g > 0.5 && c.b > 0.5;
        expect(white(tester.widget<Material>(strip).color!), isFalse);
        final text = tester.widget<Text>(
          find.descendant(of: strip, matching: find.byType(Text)),
        );
        expect(white(text.style!.color!), isFalse);
        expect(
          tester.getSize(strip).height,
          greaterThanOrEqualTo(DhruvaSizes.of(tester.element(strip)).bannerMin),
        );
      });
    }
  });

  group('theme', () {
    test('mob_button_sizes', () {
      expect(DhruvaSizes.comfortable.mobButton, 64);
      expect(DhruvaSizes.compact.mobButton, 48);
    });
  });
}
