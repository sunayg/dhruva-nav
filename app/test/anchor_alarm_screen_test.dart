// SPDX-License-Identifier: GPL-3.0-or-later

/// The anchor alarm screen: where the boat is, the screen after Stop, and
/// that it holds together with any value missing, in every size.
library;

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/alarm_screen.dart';
import 'package:dhruva/anchor/anchor_watch.dart'
    show
        AnchorWatch,
        anchorDirection,
        armErrorText,
        monitorLostText,
        notOnThisDeviceText;
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart' show UiDensity;
import 'package:dhruva/theme.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import 'helpers/set_colour_mode.dart';

const _anchor = LatLonDto(lat: 15, lon: 73.8);

PositionFixDto _fix(double lat, {double accuracy = 5}) => PositionFixDto(
  pos: LatLonDto(lat: lat, lon: 73.8),
  sogKn: 0,
  accuracyM: accuracy,
  timeMs: 1766000000000,
  source: FixSourceDto.device,
);

AnchorStateDto _state(
  AnchorStateKind kind, {
  double? m,
  double? deg,
  double? acc,
}) => AnchorStateDto(
  kind: kind,
  isAlarm: kind != AnchorStateKind.watching,
  distanceM: m,
  bearingDeg: deg,
  accuracyM: acc,
);

final _dragging = _state(AnchorStateKind.dragging, m: 63, deg: 48);

/// A canvas on which every call fails.
class _BrokenCanvas implements Canvas {
  @override
  dynamic noSuchMethod(Invocation invocation) => throw StateError('canvas');
}

void main() {
  late FakeEngineApi api;
  late FakeAlarmService service;
  late FakeAlarmPlayer player;

  setUp(() {
    api = FakeEngineApi();
    service = FakeAlarmService();
    player = FakeAlarmPlayer();
    api.boat = true;
    api.fix = _fix(15);
    api.config = const AnchorConfigDto(anchor: _anchor, radiusM: 40);
    api.anchor = const AnchorStateDto(
      kind: AnchorStateKind.watching,
      isAlarm: false,
      distanceM: 5,
      bearingDeg: 0,
    );
  });
  tearDown(() => api.close());

  Finder inScreen(Finder f) =>
      find.descendant(of: find.byKey(const Key('alarmScreen')), matching: f);
  Finder text(String t) => inScreen(find.text(t));
  Finder has(String t) => inScreen(find.textContaining(t));
  final drawing = find.byKey(const Key('anchorDrawing'));
  final stop = find.byKey(const Key('stopAlarmButton'));
  final same = find.byKey(const Key('rearmSameButton'));
  final fresh = find.byKey(const Key('rearmHereButton'));
  final close = find.byKey(const Key('closeAlarmButton'));

  AnchorPicturePainter painter(WidgetTester tester) =>
      tester.widget<CustomPaint>(drawing).painter! as AnchorPicturePainter;

  Future<void> tick(WidgetTester tester) async {
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump();
  }

  Future<void> app(WidgetTester tester, {Size size = const Size(800, 1200)}) {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    return tester
        .pumpWidget(
          DhruvaApp(api: api, alarmService: service, alarmPlayer: player),
        )
        .then((_) => tick(tester));
  }

  Future<void> alarm(WidgetTester tester, AnchorStateDto s) async {
    api.emitAnchor(s);
    await tick(tester);
    expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
  }

  Future<void> stopped(WidgetTester tester, {AnchorStateDto? from}) async {
    await app(tester);
    await alarm(tester, from ?? _dragging);
    await tester.tap(stop);
    await tester.pumpAndSettle();
  }

  /// The alarm screen alone, so that only its own layout is under test
  /// (the chart under the app is not this screen's).
  Future<void> alone(
    WidgetTester tester,
    Size size, {
    UiDensity density = UiDensity.comfortable,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final watch = AnchorWatch(
      api: api,
      hub: AlarmHub(service: service, player: player),
    )..start();
    addTearDown(watch.dispose);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day, density: density),
        home: AlarmOverlay(
          watch: watch,
          api: api,
          mode: ColourModeDto.day,
          onMob: () {},
        ),
      ),
    );
    await tick(tester);
  }

  double sizeOfText(WidgetTester tester, String t) =>
      tester.widget<Text>(text(t)).style!.fontSize!;

  test('direction_words', () {
    for (final (deg, word) in const [
      (0.0, 'north'),
      (22.4, 'north'),
      (22.5, 'north-east'),
      (48.0, 'north-east'),
      (90.0, 'east'),
      (135.0, 'south-east'),
      (180.0, 'south'),
      (225.0, 'south-west'),
      (270.0, 'west'),
      (315.0, 'north-west'),
      (337.4, 'north-west'),
      (337.5, 'north'),
      (359.9, 'north'),
      (360.0, 'north'),
      (-45.0, 'north-west'),
    ]) {
      expect(anchorDirection(deg), word, reason: '$deg');
    }
  });

  group('sounding', () {
    testWidgets('dragging_shows_title_drawing_direction_and_figures', (
      tester,
    ) async {
      await app(tester);
      await alarm(tester, _dragging);
      expect(text('ANCHOR DRAGGING'), findsOneWidget);
      expect(sizeOfText(tester, 'ANCHOR DRAGGING'), 40);
      expect(drawing, findsOneWidget);
      expect(painter(tester).showsBoat, isTrue);
      expect(painter(tester).bearingDeg, 48);
      expect(painter(tester).distanceM, 63);
      expect(painter(tester).limitM, 40);
      expect(painter(tester).dimmed, isFalse);
      expect(text('North'), findsOneWidget);
      expect(text('Boat is north-east of the anchor'), findsOneWidget);
      expect(text('From anchor'), findsOneWidget);
      expect(text('63 m'), findsOneWidget);
      expect(text('Your limit'), findsOneWidget);
      expect(text('40 m'), findsOneWidget);
      expect(stop, findsOneWidget);
      expect(text('Man overboard: hold 1 s'), findsOneWidget);
    });

    testWidgets('dragging_without_a_bearing_draws_no_boat', (tester) async {
      await app(tester);
      await alarm(tester, _state(AnchorStateKind.dragging, m: 63));
      expect(drawing, findsOneWidget);
      expect(painter(tester).showsBoat, isFalse);
      expect(has('of the anchor'), findsNothing);
      expect(text('63 m'), findsOneWidget);
    });

    testWidgets('dragging_without_a_distance_draws_no_boat', (tester) async {
      await app(tester);
      await alarm(tester, _state(AnchorStateKind.dragging, deg: 48));
      expect(painter(tester).showsBoat, isFalse);
      expect(text('From anchor'), findsNothing);
      expect(has('? m'), findsNothing);
      expect(text('Your limit'), findsOneWidget);
    });

    testWidgets('nothing_known_shows_only_the_limit', (tester) async {
      await app(tester);
      await alarm(tester, _state(AnchorStateKind.gpsLost));
      expect(text('GPS LOST'), findsOneWidget);
      expect(text('No position for 30 seconds'), findsOneWidget);
      expect(drawing, findsNothing);
      expect(text('North'), findsNothing);
      expect(text('From anchor'), findsNothing);
      expect(text('Last distance'), findsNothing);
      expect(text('40 m'), findsOneWidget);
    });

    testWidgets('gps_lost_shows_the_last_distance_dimmed', (tester) async {
      await app(tester);
      await alarm(tester, _state(AnchorStateKind.gpsLost, m: 34, deg: 200));
      expect(text('GPS LOST'), findsOneWidget);
      expect(text('Last distance'), findsOneWidget);
      expect(text('From anchor'), findsNothing);
      expect(text('34 m'), findsOneWidget);
      expect(painter(tester).dimmed, isTrue);
      expect(text('Last seen south of the anchor'), findsOneWidget);
      expect(has('Boat is '), findsNothing);
      expect(
        find.ancestor(of: text('34 m'), matching: find.byType(Opacity)),
        findsOneWidget,
      );
      expect(
        find.ancestor(of: text('40 m'), matching: find.byType(Opacity)),
        findsNothing,
      );
    });

    testWidgets('poor_accuracy_says_the_accuracy_and_dims', (tester) async {
      await app(tester);
      await alarm(
        tester,
        _state(AnchorStateKind.poorAccuracy, acc: 45, m: 12, deg: 90),
      );
      expect(text('POOR GPS ACCURACY'), findsOneWidget);
      expect(text('±45 m, too poor to watch the anchor'), findsOneWidget);
      expect(text('Last distance'), findsOneWidget);
      expect(painter(tester).dimmed, isTrue);
    });

    testWidgets('poor_accuracy_without_any_figure', (tester) async {
      await app(tester);
      await alarm(tester, _state(AnchorStateKind.poorAccuracy));
      expect(
        text('accuracy unknown, too poor to watch the anchor'),
        findsOneWidget,
      );
      expect(drawing, findsNothing);
    });

    for (final (name, kind, line) in const [
      ('gps_lost', AnchorStateKind.gpsLost, 'GPS was lost'),
      ('poor_accuracy', AnchorStateKind.poorAccuracy, 'GPS accuracy was poor'),
    ]) {
      testWidgets('outside_after_${name}_is_the_newer_distance_with_no_boat', (
        tester,
      ) async {
        await app(tester);
        // Old values from the engine: none of them may be drawn.
        await alarm(tester, _state(kind, m: 20, deg: 270));
        api.emitFix(_fix(15.001));
        await tick(tester);
        expect(text('OUTSIDE ANCHOR CIRCLE'), findsOneWidget);
        expect(text(line), findsOneWidget);
        expect(text('From anchor'), findsOneWidget);
        expect(text('111 m'), findsOneWidget);
        expect(has('20 m'), findsNothing);
        expect(painter(tester).showsBoat, isFalse);
        expect(painter(tester).dimmed, isFalse);
        expect(has('of the anchor'), findsNothing);
      });
    }

    testWidgets('an_old_position_dims_the_drag_and_a_fix_brings_it_back', (
      tester,
    ) async {
      await app(tester);
      await alarm(tester, _dragging);
      api.emitPositionOld();
      await tick(tester);
      expect(text('Last distance'), findsOneWidget);
      expect(painter(tester).dimmed, isTrue);
      expect(text('Last seen north-east of the anchor'), findsOneWidget);
      api.emitFix(_fix(15.0006));
      await tick(tester);
      expect(text('From anchor'), findsOneWidget);
      expect(painter(tester).dimmed, isFalse);
    });

    testWidgets('back_inside_shows_the_boat_where_it_is_now', (tester) async {
      await app(tester);
      await alarm(tester, _dragging);
      await alarm(tester, _state(AnchorStateKind.watching, m: 10, deg: 180));
      expect(text('ANCHOR DRAGGING'), findsOneWidget);
      expect(has('Now: Watching'), findsOneWidget);
      expect(text('10 m'), findsOneWidget);
      expect(painter(tester).bearingDeg, 180);
      // Then the position grows old: the line gives no number as current.
      api.emitPositionOld();
      await tick(tester);
      expect(has('Now: Watching'), findsNothing);
      expect(text('Now: Waiting for GPS…'), findsOneWidget);
      expect(text('Last distance'), findsOneWidget);
    });

    testWidgets('no_limit_known_still_shows_the_distance', (tester) async {
      api.config = null;
      await app(tester);
      await alarm(tester, _dragging);
      expect(text('Your limit'), findsNothing);
      expect(text('63 m'), findsOneWidget);
      expect(painter(tester).limitM, isNull);
      expect(tester.takeException(), isNull);
    });

    testWidgets('values_that_are_not_numbers_never_break_the_screen', (
      tester,
    ) async {
      await app(tester);
      await alarm(
        tester,
        _state(AnchorStateKind.dragging, m: double.infinity, deg: double.nan),
      );
      expect(tester.takeException(), isNull);
      expect(text('ANCHOR DRAGGING'), findsOneWidget);
      expect(drawing, findsNothing);
      expect(stop.hitTestable(), findsOneWidget);
      await alarm(
        tester,
        _state(AnchorStateKind.poorAccuracy, acc: double.nan, m: double.nan),
      );
      expect(tester.takeException(), isNull);
    });

    test('a_drawing_that_fails_does_not_throw', () {
      const p = AnchorPicturePainter(
        distanceM: 63,
        bearingDeg: 48,
        limitM: 40,
        dimmed: false,
        fg: Color(0xFFFF2020),
        bg: Color(0xFF000000),
        line: 3,
        dashOn: 9,
        dashOff: 6,
      );
      expect(
        () => p.paint(_BrokenCanvas(), const Size(200, 200)),
        returnsNormally,
      );
    });

    testWidgets('not_on_this_device_keeps_its_words', (tester) async {
      await app(tester);
      await alarm(tester, _state(AnchorStateKind.notOnThisDevice));
      expect(text(notOnThisDeviceText), findsOneWidget);
      expect(drawing, findsNothing);
    });

    testWidgets('monitor_lost_keeps_its_words_and_dims', (tester) async {
      await app(tester);
      await api.close();
      await tick(tester);
      expect(text(monitorLostText), findsOneWidget);
      expect(text('Last distance'), findsOneWidget);
      expect(painter(tester).dimmed, isTrue);
    });

    testWidgets('a_hold_on_the_red_button_survives_updates', (tester) async {
      await app(tester);
      await alarm(tester, _dragging);
      final g = await tester.startGesture(
        tester.getCenter(find.byKey(const Key('mobButton')).hitTestable()),
      );
      await tester.pump(mobHoldDuration ~/ 2);
      api.emitAnchor(_state(AnchorStateKind.dragging, m: 70, deg: 100));
      api.emitPositionOld();
      await tester.pump(mobHoldDuration);
      await g.up();
      await tick(tester);
      expect(api.mobCalls, ['markMob']);
    });
  });

  group('after stop', () {
    testWidgets('page_colours_red_border_two_rows_and_leave_off', (
      tester,
    ) async {
      await stopped(tester);
      final screen = find.byKey(const Key('alarmScreen'));
      final theme = Theme.of(tester.element(screen));
      expect(
        tester.widget<Material>(screen).color,
        theme.scaffoldBackgroundColor,
      );
      expect(text('Anchor watch is off'), findsOneWidget);
      expect(sizeOfText(tester, 'Anchor watch is off'), 40);
      expect(
        text('Nothing will wake you until you start it again.'),
        findsOneWidget,
      );
      expect(text('Anchor has not moved'), findsOneWidget);
      expect(text('Watch the old place again, 40 m limit.'), findsOneWidget);
      expect(
        find.descendant(of: same, matching: find.text('Same spot')),
        findsOneWidget,
      );
      expect(text('You have anchored again'), findsOneWidget);
      expect(
        text('Watch from where the boat is now, 40 m limit.'),
        findsOneWidget,
      );
      expect(
        find.descendant(of: fresh, matching: find.text('New spot')),
        findsOneWidget,
      );
      expect(
        find.descendant(of: close, matching: find.text('Leave off')),
        findsOneWidget,
      );
      expect(stop, findsNothing);
      expect(drawing, findsNothing);
      await tester.tap(close);
      await tester.pumpAndSettle();
      expect(screen, findsNothing);
      expect(api.arms, isEmpty);
    });

    testWidgets('same_spot_says_when_the_boat_is_outside', (tester) async {
      await stopped(tester);
      api.emitFix(_fix(15.001));
      await tick(tester);
      expect(
        text(
          'The boat is 111 m from it, over your 40 m limit, so the alarm '
          'sounds again.',
        ),
        findsOneWidget,
      );
      // An old position says nothing about where the boat is.
      api.emitPositionOld();
      await tick(tester);
      expect(has('111 m'), findsNothing);
      expect(text('Watch the old place again, 40 m limit.'), findsOneWidget);
      // Nor does a poor one.
      api.emitFix(_fix(15.001, accuracy: 100));
      await tick(tester);
      expect(has('111 m'), findsNothing);
      await tester.tap(same);
      await tester.pumpAndSettle();
      expect(api.arms.single, (_anchor, 40.0));
    });

    testWidgets('new_spot_is_off_while_the_position_is_old', (tester) async {
      await stopped(tester);
      bool enabled() => tester.widget<ButtonStyleButton>(fresh).enabled;
      expect(enabled(), isTrue);
      api.emitPositionOld();
      await tick(tester);
      expect(enabled(), isFalse);
      expect(text('Needs a GPS position first.'), findsOneWidget);
      await tester.tap(fresh);
      await tester.pumpAndSettle();
      expect(api.arms, isEmpty);
      api.emitFix(_fix(15));
      await tick(tester);
      expect(enabled(), isTrue);
      expect(text('Needs a GPS position first.'), findsNothing);
    });

    testWidgets('new_spot_is_off_with_no_position_at_all', (tester) async {
      api.fix = null;
      await stopped(tester);
      expect(tester.widget<ButtonStyleButton>(fresh).enabled, isFalse);
      expect(text('Needs a GPS position first.'), findsOneWidget);
    });

    testWidgets('a_refused_arm_shows_its_error_in_view', (tester) async {
      await stopped(tester);
      tester.view.physicalSize = const Size(640, 360);
      await tester.pumpAndSettle();
      const refused = BridgeError(kind: BridgeErrorKind.noFix, message: '');
      api.failArm = refused;
      await tester.ensureVisible(fresh);
      await tester.pumpAndSettle();
      await tester.tap(fresh);
      await tester.pumpAndSettle();
      final error = text(armErrorText(refused));
      expect(error.hitTestable(), findsOneWidget);
      expect(text('Anchor watch is off'), findsOneWidget);
    });

    testWidgets('night_off_page_has_no_white', (tester) async {
      await app(tester);
      await setColourMode(tester, ColourModeDto.night);
      await alarm(tester, _dragging);
      await tester.tap(stop);
      await tester.pumpAndSettle();
      final texts = tester.widgetList<RichText>(
        inScreen(find.byType(RichText)),
      );
      expect(texts, isNotEmpty);
      for (final t in texts) {
        final c = t.text.style!.color!;
        expect(c.g, 0, reason: t.text.toPlainText());
        expect(c.b, 0, reason: t.text.toPlainText());
      }
    });

    testWidgets('failed_stop_stays_red_and_close_says_the_sound_may_be_on', (
      tester,
    ) async {
      await app(tester);
      await alarm(tester, _dragging);
      player.failStop = StateError('player hung');
      await tester.tap(stop);
      await tester.pumpAndSettle();
      expect(text('SOUND MAY STILL BE ON'), findsOneWidget);
      expect(text('Anchor watch is off'), findsNothing);
      expect(stop, findsOneWidget);
      expect(text('The sound may still be on.'), findsNothing);
      for (var i = 0; i < 2; i++) {
        await tester.tap(stop);
        await tester.pumpAndSettle();
      }
      expect(
        find.descendant(of: close, matching: find.text('Close')),
        findsOneWidget,
      );
      expect(
        tester.getRect(text('The sound may still be on.')).bottom,
        lessThanOrEqualTo(tester.getRect(close).top),
      );
      expect(stop, findsOneWidget);
    });

    testWidgets('failed_sound_is_in_view_on_a_short_screen', (tester) async {
      player.failPlay = StateError('no sound device');
      await alone(tester, const Size(640, 360));
      await alarm(tester, _dragging);
      await tester.pumpAndSettle();
      expect(
        has('NO ALARM SOUND. Stay on watch.').hitTestable(),
        findsOneWidget,
      );
      expect(find.textContaining('no sound device'), findsNothing);
    });
  });

  group('every size', () {
    testWidgets('a_short_screen_shows_the_figures_without_scrolling', (
      tester,
    ) async {
      await alone(tester, const Size(900, 360));
      await alarm(tester, _dragging);
      for (final t in ['ANCHOR DRAGGING', '63 m', '40 m']) {
        expect(text(t).hitTestable(), findsOneWidget, reason: t);
        expect(
          tester.getRect(text(t)).bottom,
          lessThanOrEqualTo(tester.getRect(stop).top),
          reason: t,
        );
      }
      expect(inScreen(find.byKey(const Key('moreBelowCue'))), findsNothing);
    });

    for (final size in const [
      Size(360, 640),
      Size(412, 915),
      Size(640, 360),
      Size(1280, 800),
    ]) {
      for (final platform in [TargetPlatform.android, TargetPlatform.linux]) {
        for (final scale in [1.0, 2.0]) {
          testWidgets(
            '${size.width.toInt()}x${size.height.toInt()}_${platform.name}'
            '_text_$scale',
            (tester) async {
              debugDefaultTargetPlatformOverride = platform;
              tester.platformDispatcher.textScaleFactorTestValue = scale;
              addTearDown(
                tester.platformDispatcher.clearTextScaleFactorTestValue,
              );
              try {
                await alone(
                  tester,
                  size,
                  density: platform == TargetPlatform.linux
                      ? UiDensity.compact
                      : UiDensity.comfortable,
                );
                await alarm(tester, _dragging);
                expect(tester.takeException(), isNull);
                expect(stop.hitTestable(), findsOneWidget);
                final mob = find.byKey(const Key('mobButton'));
                expect(mob.hitTestable(), findsOneWidget);
                // The test font is far wider than the real one, so only
                // the roomier windows are held to this.
                if (scale == 1 && size.height >= 800) {
                  // Read without scrolling.
                  for (final t in ['ANCHOR DRAGGING', '63 m', '40 m']) {
                    expect(text(t).hitTestable(), findsOneWidget, reason: t);
                    expect(
                      tester.getRect(text(t)).bottom,
                      lessThanOrEqualTo(tester.getRect(stop).top),
                      reason: t,
                    );
                  }
                }
                await tester.tap(stop);
                await tester.pumpAndSettle();
                expect(tester.takeException(), isNull);
                expect(mob.hitTestable(), findsOneWidget);
                for (final b in [same, fresh, close]) {
                  await tester.ensureVisible(b);
                  await tester.pumpAndSettle();
                  expect(tester.getSize(b).height, greaterThanOrEqualTo(48));
                  // The "More below" bar may lie over the foot of the view.
                  final cue = inScreen(find.byKey(const Key('moreBelowCue')));
                  for (
                    var i = 0;
                    i < 5 &&
                        b.hitTestable().evaluate().isEmpty &&
                        cue.evaluate().isNotEmpty;
                    i++
                  ) {
                    await tester.tap(cue);
                    await tester.pumpAndSettle();
                  }
                  expect(b.hitTestable(), findsOneWidget);
                }
                expect(tester.takeException(), isNull);
              } finally {
                debugDefaultTargetPlatformOverride = null;
              }
            },
          );
        }
      }
    }
  });
}
