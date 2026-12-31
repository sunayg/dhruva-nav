// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:io';
import 'dart:math' as math;

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/anchor/alarm_service.dart' show alarmLimitationShort;
import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/wide.dart';
import 'package:dhruva/map/chart_screen.dart';
import 'package:dhruva/mob/mob_button.dart';
import 'package:dhruva/mob/mob_screen.dart';
import 'package:dhruva/mob/mob_text.dart';
import 'package:dhruva/mob/mob_watch.dart';
import 'package:dhruva/widgets/position_text.dart';
import 'package:dhruva/widgets/side_strips.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tides/tide_layer.dart';
import 'package:dhruva/tides/tide_panel.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    as frb;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';
import 'helpers/strips_beside.dart';

import 'package:dhruva_fakes/fake_gpx_files.dart';

/// The ways the app runs: both sizes, and Linux with Auto (Compact).
enum _Run { comfortable, compact, linux }

const _boat = LatLonDto(lat: 18.9, lon: 72.8);
const _markPos = LatLonDto(lat: 18.92, lon: 72.83);

/// Far enough from the boat that its icon does not cover the mark.
const _farMark = LatLonDto(lat: 19.2, lon: 72.8);

MobMarkDto _mark(
  int n, {
  LatLonDto? pos = _markPos,
  int? filledLateS,
  bool simulated = false,
  bool placedByHand = false,
  bool movedByHand = false,
  LatLonDto? lastKnown,
  int? lastKnownAgeS,
  int pressedAtMs = 1766000000000,
}) => MobMarkDto(
  id: 'm$n',
  number: n,
  pressedAtMs: pressedAtMs,
  pos: pos,
  filledLateS: filledLateS,
  placedByHand: placedByHand,
  movedByHand: movedByHand,
  simulated: simulated,
  lastKnown: lastKnown,
  lastKnownAgeS: lastKnownAgeS,
);

MobGuidanceDto _guidance({
  double distanceNm = 0.42,
  double bearingDeg = 247,
  double? bearingMagDeg = 251,
  double? cogDeg = 90,
  double? sogKn = 4,
}) => MobGuidanceDto(
  distanceNm: distanceNm,
  bearingDeg: bearingDeg,
  bearingMagDeg: bearingMagDeg,
  boat: _boat,
  cogDeg: cogDeg,
  sogKn: sogKn,
);

const _press = MobCauseDto(kind: MobCauseKind.press, acknowledged: false);

MobStateDto _state({
  List<MobMarkDto>? marks,
  String? targetId,
  MobGuidanceDto? guidance,
  bool noGuidance = false,
  List<MobCauseDto> causes = const [_press],
  bool sounding = true,
  int elapsedS = 125,
  int tickSeq = 1,
  String? saveError,
  bool restored = false,
  bool simulatorNote = false,
  String? suspendedRoute,
}) {
  final ms = marks ?? [_mark(1)];
  return MobStateDto(
    active: true,
    marks: ms,
    targetId: targetId ?? ms.lastOrNull?.id,
    guidance: noGuidance ? null : (guidance ?? _guidance()),
    causes: causes,
    sounding: sounding,
    elapsedS: elapsedS,
    tickSeq: tickSeq,
    saveError: saveError,
    restored: restored,
    simulatorNote: simulatorNote,
    suspendedRoute: suspendedRoute,
  );
}

/// [s] after Silence: every cause seen, nothing sounding. With [sounding]:
/// the engine says it sounds again with no new cause, so the screen stays
/// shrunk (the strip's worst case).
MobStateDto _silenced(MobStateDto s, {bool sounding = false}) => MobStateDto(
  active: s.active,
  marks: s.marks,
  targetId: s.targetId,
  guidance: s.guidance,
  causes: [
    for (final c in s.causes)
      MobCauseDto(
        kind: c.kind,
        acknowledged: true,
        sinceMs: c.sinceMs,
        accuracyM: c.accuracyM,
      ),
  ],
  sounding: sounding,
  elapsedS: s.elapsedS,
  tickSeq: s.tickSeq,
  saveError: s.saveError,
  restored: s.restored,
  simulatorNote: s.simulatorNote,
  suspendedRoute: s.suspendedRoute,
);

Matcher containsRect(Rect r) => predicate<Rect>(
  (outer) => outer.contains(r.topLeft) && outer.contains(r.bottomRight),
  'contains $r',
);

bool _isWhite(Color c) => c.a > 0 && c.r > 0.5 && c.g > 0.5 && c.b > 0.5;

/// Every colour drawn by the widgets under [root] (not the scrim).
List<Color> _coloursUnder(Element root) {
  final found = <Color>[];
  void walk(Element e) {
    final w = e.widget;
    if (w is Material) found.add(w.color ?? const Color(0x00000000));
    if (w is DecoratedBox && w.decoration is BoxDecoration) {
      final d = w.decoration as BoxDecoration;
      if (d.color != null) found.add(d.color!);
      final b = d.border;
      if (b is Border) found.addAll([b.top.color, b.bottom.color]);
    }
    if (w is RichText) {
      final c = w.text.style?.color;
      if (c != null) found.add(c);
    }
    if (w is Icon) found.add(w.color ?? IconTheme.of(e).color!);
    if (w is CustomPaint) {
      final p = w.painter;
      if (p is MobSymbolPainter) found.add(p.color);
      if (p is MobRingPainter) found.addAll([p.color, p.trackColor]);
      if (p is MobArrowPainter) found.addAll([p.color, p.outline]);
      // The pick mode's cross (a private painter with a `color`).
      if (p != null && p.runtimeType.toString() == '_CrossPainter') {
        found.add((p as dynamic).color as Color);
      }
    }
    if (w is PolylineLayer) {
      for (final l in w.polylines) {
        found.add(l.color);
      }
    }
    if (w is ButtonStyleButton) {
      final bg = w.style?.backgroundColor?.resolve({});
      final fg = w.style?.foregroundColor?.resolve({});
      if (bg != null) found.add(bg);
      if (fg != null) found.add(fg);
    }
    e.visitChildren(walk);
  }

  walk(root);
  return found;
}

/// The engine says "inactive" at once; the clear call answers 500 ms later.
class _LateClearApi extends FakeEngineApi {
  @override
  Future<MobClearReportDto> clearMob(int utcOffsetMin) async {
    final report = await super.clearMob(utcOffsetMin);
    await Future<void>.delayed(const Duration(milliseconds: 500));
    return report;
  }
}

/// Load Flutter's own Roboto (the app's font on Android) for the tests that
/// need real text widths.
Future<void> loadRoboto() async {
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
  test('position_text_has_three_decimals_for_a_mark', () {
    expect(
      mobPositionText(const LatLonDto(lat: 12.5761167, lon: -45.0205667)),
      '12°34.567′ N 045°01.234′ W',
    );
    // Rounding up to a whole degree carries.
    expect(formatLat(10.99999999, decimals: 3), '11°00.000′ N');
    // The two-decimal default is unchanged.
    expect(formatLat(18.92), '18°55.20′ N');
    expect(formatLon(72.83), '072°49.80′ E');
    expect(formatLat(60, decimals: 0), '60°00′ N');
    expect(formatLon(-72.83, decimals: 0), '072°50′ W');
  });

  test('arrow_is_null_without_guidance', () {
    expect(mobArrow(null), isNull);
  });

  test('show_screen_does_nothing_without_a_mob', () {
    final mob = MobWatch(
      api: FakeEngineApi(),
      hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
    )..start();
    addTearDown(mob.dispose);
    mob.showScreen();
    expect(mob.showFullScreen, isFalse);
    expect(mob.stripShown, isFalse);
  });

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
    BearingMode bearings = BearingMode.trueOnly,
    bool folded = false,
    Size view = const Size(800, 1200),
    bool asLinux = false,
    ValueListenable<GpsOff?>? gpsOff,
  }) async {
    if (run == _Run.linux || asLinux) {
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
        alarmService: service,
        alarmPlayer: player,
        initialMode: mode,
        initialBearings: bearings,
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

  /// Show a MOB from the engine and let the screen come up.
  Future<void> raise(WidgetTester tester, MobStateDto s) async {
    api.emitMob(s);
    await tester.pump(const Duration(milliseconds: 100));
  }

  final screen = find.byKey(const Key('mobScreen'));
  final strip = find.byKey(const Key('mobStrip'));
  final silence = find.byKey(const Key('mobSilenceButton'));
  final chart = find.byKey(const Key('mobChartButton'));
  final clearHold = find.byKey(const Key('mobClearButton'));

  Finder inScreen(Finder f) => find.descendant(of: screen, matching: f);
  Finder inStrip(Finder f) => find.descendant(of: strip, matching: f);

  /// To the chart, as a crew does: while the alarm sounds, Chart is not
  /// there, so Silence first.
  Future<void> toChart(WidgetTester tester) async {
    if (silence.evaluate().isNotEmpty) {
      await tester.tap(silence);
      await tester.pump(const Duration(milliseconds: 100));
    }
    await tester.tap(chart);
  }

  /// Raise a MOB that is already silenced: the guidance screen, with Clear
  /// and Chart (the alarm block shows only while it sounds).
  Future<void> raiseQuiet(WidgetTester tester, MobStateDto s) =>
      raise(tester, _silenced(s));

  Future<void> holdClear(WidgetTester tester) async {
    final g = await tester.startGesture(tester.getCenter(clearHold));
    await tester.pump(mobHoldDuration);
    await g.up();
    await tester.pump(const Duration(milliseconds: 300));
  }

  double fontSize(WidgetTester tester, Finder f) =>
      tester.widget<Text>(f).style!.fontSize!;

  for (final run in _Run.values) {
    for (final mode in [ColourModeDto.day, ColourModeDto.night]) {
      group('mob screen (${run.name}, ${mode.name})', () {
        Future<void> app(
          WidgetTester tester, {
          BearingMode bearings = BearingMode.trueOnly,
          bool folded = false,
          Size view = const Size(800, 1200),
        }) => pumpApp(
          tester,
          run,
          mode: mode,
          bearings: bearings,
          folded: folded,
          view: view,
        );

        testWidgets('screen_shows_bearing_distance_elapsed_at_least_40px', (
          tester,
        ) async {
          await app(tester);
          expect(screen, findsNothing);
          await raise(tester, _state());
          expect(screen, findsOneWidget);
          expect(find.text('MAN OVERBOARD'), findsOneWidget);
          // While it sounds: bearing, distance and time, no drift line.
          for (final t in ['247°T', '0.42 nm']) {
            expect(find.text(t), findsOneWidget, reason: t);
            expect(
              fontSize(tester, find.text(t)),
              greaterThanOrEqualTo(40),
              reason: t,
            );
          }
          expect(find.text('Bearing'), findsOneWidget);
          expect(find.text('Distance'), findsOneWidget);
          expect(find.text('Time'), findsOneWidget);
          expect(find.text('02:05'), findsOneWidget);
          expect(find.text('Where they went in'), findsOneWidget);
          expect(find.text('Allow for drift'), findsNothing);
          // Silenced: the guidance screen adds the drift line.
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          expect(find.text('Allow for drift'), findsOneWidget);
          expect(find.text('18°55.200′ N\n072°49.800′ E'), findsOneWidget);
          for (final t in ['247°T', '0.42 nm', '02:05']) {
            expect(find.text(t), findsOneWidget, reason: t);
            expect(
              fontSize(tester, find.text(t)),
              greaterThanOrEqualTo(40),
              reason: t,
            );
          }
          // A screen reader says what the numbers are.
          expect(find.text('Bearing'), findsOneWidget);
          expect(find.text('Distance'), findsOneWidget);
          expect(find.text('Time'), findsOneWidget);
        });

        testWidgets('silence_is_56_and_calls_engine_and_screen_stays', (
          tester,
        ) async {
          await app(tester);
          await raise(tester, _state());
          expect(tester.getSize(silence).height, 56);
          expect(clearHold, findsNothing, reason: 'no Clear while it sounds');
          expect(chart, findsNothing, reason: 'no Chart while it sounds');
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          expect(api.mobCalls, ['silenceMob']);
          expect(screen, findsOneWidget, reason: 'silence keeps the screen');
          expect(api.mob.sounding, isFalse);
          expect(silence, findsNothing, reason: 'Silence has done its job');
          // Clear MOB is beside Chart, a gap apart and no bigger than it.
          final s = tester.getRect(chart);
          final c = tester.getRect(clearHold);
          expect(c.height, lessThan(s.height + 1));
          final sizes = DhruvaSizes.of(tester.element(screen));
          expect(
            s.left - c.right,
            greaterThanOrEqualTo(sizes.gapLarge - 0.01),
            reason: '$c vs $s',
          );
          expect(
            c.height,
            greaterThanOrEqualTo(run == _Run.comfortable ? 48 : 40),
          );
        });

        testWidgets('chart_shrinks_to_strip', (tester) async {
          await app(tester);
          await raise(tester, _state());
          expect(strip, findsNothing, reason: 'the screen covers the chart');
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          expect(screen, findsNothing);
          expect(strip, findsOneWidget);
          expect(inStrip(find.text('247°T')), findsOneWidget);
          expect(inStrip(find.text('0.42 nm')), findsOneWidget);
          expect(inStrip(find.text('02:05')), findsOneWidget);
          for (final t in ['247°T', '0.42 nm', '02:05']) {
            expect(
              fontSize(tester, inStrip(find.text(t))),
              greaterThanOrEqualTo(40),
              reason: t,
            );
          }
          // The chart is usable and the MOB button is still there.
          expect(
            find.byKey(const Key('mobButton')).hitTestable(),
            findsOneWidget,
          );
        });

        testWidgets('strip_tap_brings_the_screen_back', (tester) async {
          await app(tester);
          await raise(tester, _state());
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          await tester.tap(strip);
          await tester.pump(const Duration(milliseconds: 100));
          expect(screen, findsOneWidget);
          expect(strip, findsNothing);
        });

        testWidgets('strip_never_hides', (tester) async {
          // A short screen with every other strip up and instruments folded.
          api.boat = true;
          api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
          api.anchor = const AnchorStateDto(
            kind: AnchorStateKind.watching,
            isAlarm: false,
            distanceM: 12,
            bearingDeg: 90,
          );
          // Wide, so the test font (every glyph a square) does not wrap the
          // numbers; short, so every strip competes for the height.
          const view = Size(1600, 460);
          await app(tester, folded: true, view: view);
          api.setSimulator(
            const SimConfigDto(start: _boat, sogKn: 6, cogDeg: 250),
          );
          await raise(tester, _state(saveError: 'disk full'));
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          expect(tester.takeException(), isNull);
          expect(find.text('SIMULATOR — not real GPS'), findsOneWidget);
          expect(find.byKey(const Key('anchorStrip')), findsOneWidget);
          expect(strip, findsOneWidget);
          final rect = tester.getRect(strip);
          expect(rect.top, greaterThanOrEqualTo(0));
          expect(rect.bottom, lessThanOrEqualTo(view.height));
          expect(strip.hitTestable(), findsOneWidget);
          // The MOB button keeps its whole size on the chart.
          final button = tester.getRect(
            find.byKey(const Key('mobButton')).hitTestable(),
          );
          expect(button.height, run == _Run.comfortable ? 64 : 48);
          expect(Offset.zero & view, containsRect(button));
          expect(
            inStrip(find.text('MOB NOT SAVED — will be lost if Dhruva closes')),
            findsOneWidget,
          );
        });

        testWidgets('clear_needs_hold_and_confirm', (tester) async {
          await app(tester);
          await raiseQuiet(tester, _state());
          // A tap and a short hold do nothing.
          await tester.tap(clearHold);
          await tester.pump(const Duration(milliseconds: 100));
          var g = await tester.startGesture(tester.getCenter(clearHold));
          await tester.pump(const Duration(milliseconds: 900));
          await g.up();
          await tester.pump(const Duration(milliseconds: 300));
          expect(find.byType(AlertDialog), findsNothing);
          expect(api.mobCalls, isEmpty);
          // A full hold asks.
          await holdClear(tester);
          expect(find.byType(AlertDialog), findsOneWidget);
          expect(find.text('Clear MOB 1?'), findsOneWidget);
          expect(
            find.text(
              'The alarm and the arrow stop. The place is kept in Marks.',
            ),
            findsOneWidget,
          );
          expect(find.text('Cancel'), findsNothing);
          expect(api.mobCalls, isEmpty);
          // Go back keeps everything.
          await tester.tap(find.text('Go back'));
          await tester.pumpAndSettle();
          expect(api.mobCalls, isEmpty);
          expect(screen, findsOneWidget);
          // Clear clears.
          await holdClear(tester);
          await tester.tap(find.text('Clear'));
          await tester.pumpAndSettle();
          expect(api.mobCalls, ['clearMob']);
          expect(screen, findsNothing);
          expect(api.mob.active, isFalse);
          g = await tester.startGesture(const Offset(1, 1));
          await g.up();
        });

        testWidgets('clear_pending_turns_the_button_off_until_it_answers', (
          tester,
        ) async {
          await app(tester);
          await raiseQuiet(tester, _state());
          final gate = Completer<void>();
          api.clearMobGate = gate;
          await holdClear(tester);
          await tester.tap(find.text('Clear'));
          await tester.pump(const Duration(milliseconds: 100));
          // The engine has not answered: the screen stays, the button says
          // so, and a second hold asks nothing.
          expect(screen, findsOneWidget);
          expect(find.text('Clearing…'), findsOneWidget);
          expect(find.text('Clear MOB'), findsNothing);
          final g = await tester.startGesture(tester.getCenter(clearHold));
          await tester.pump(const Duration(milliseconds: 1200));
          await g.up();
          await tester.pump(const Duration(milliseconds: 300));
          expect(find.byType(AlertDialog), findsNothing);
          expect(api.mobCalls, ['clearMob']);
          // It answers: cleared.
          gate.complete();
          await tester.pumpAndSettle();
          expect(screen, findsNothing);
          expect(api.mobCalls, ['clearMob']);
        });

        testWidgets('clear_failure_keeps_screen_and_shows_error', (
          tester,
        ) async {
          await app(tester);
          await raiseQuiet(tester, _state());
          api.clearMobError = const BridgeError(
            kind: BridgeErrorKind.store,
            message: 'database is locked',
          );
          await holdClear(tester);
          await tester.tap(find.text('Clear'));
          await tester.pumpAndSettle();
          expect(api.mobCalls, ['clearMob']);
          expect(screen, findsOneWidget);
          expect(api.mob.active, isTrue);
          expect(
            inScreen(find.textContaining('database is locked')),
            findsOneWidget,
          );
          // And it can be tried again.
          api.clearMobError = null;
          await holdClear(tester);
          await tester.tap(find.text('Clear'));
          await tester.pumpAndSettle();
          expect(screen, findsNothing);
        });

        testWidgets('clear_offers_route_back', (tester) async {
          await app(tester);
          await raiseQuiet(tester, _state(suspendedRoute: 'Harbour run'));
          await holdClear(tester);
          await tester.tap(find.text('Clear'));
          await tester.pumpAndSettle();
          expect(screen, findsNothing);
          expect(find.text('Resume Harbour run?'), findsOneWidget);
          expect(api.mobCalls, ['clearMob']);
          // Resume is filled, Not now outlined, both as tall. Cleared and
          // silent, the page wears the theme's own colours.
          final yes = find.byKey(const Key('resumeRouteButton'));
          final no = find.byKey(const Key('notNowButton'));
          expect(tester.widget(yes), isA<FilledButton>());
          expect(tester.widget(no), isA<OutlinedButton>());
          expect(tester.getSize(yes).height, tester.getSize(no).height);
          await tester.tap(find.text('Resume'));
          await tester.pumpAndSettle();
          expect(api.mobCalls, ['clearMob', 'resumeSuspendedRoute']);
          expect(find.textContaining('Resume '), findsNothing);
        });

        testWidgets('clear_route_not_now_drops_it', (tester) async {
          await app(tester);
          await raiseQuiet(tester, _state(suspendedRoute: 'Harbour run'));
          await holdClear(tester);
          await tester.tap(find.text('Clear'));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Not now'));
          await tester.pumpAndSettle();
          expect(api.mobCalls, ['clearMob', 'discardSuspendedRoute']);
          expect(find.textContaining('Resume '), findsNothing);
        });

        for (final (track, line) in [
          (MobClearTrackDto.saved, 'Track saved'),
          (MobClearTrackDto.notYet, 'Track not saved yet'),
        ]) {
          testWidgets('clear_says_${track.name}_for_the_track', (tester) async {
            await app(tester);
            await raiseQuiet(tester, _state());
            api.clearMobTrack = track;
            await holdClear(tester);
            await tester.tap(find.text('Clear'));
            await tester.pumpAndSettle();
            expect(screen, findsNothing);
            expect(find.text('MOB cleared'), findsOneWidget);
            expect(find.text(line), findsOneWidget);
            expect(
              tester.getTopLeft(find.text(line)).dy,
              greaterThan(tester.getTopLeft(find.text('MOB cleared')).dy),
            );
            // Nothing to decide: one OK.
            expect(find.textContaining('Resume '), findsNothing);
            await tester.tap(find.byKey(const Key('mobClearedOk')));
            await tester.pumpAndSettle();
            expect(find.text(line), findsNothing);
          });
        }

        // Cleared and silent is an ordinary page; a failure stays red.
        for (final (track, calm) in [
          (MobClearTrackDto.saved, true),
          (MobClearTrackDto.notYet, false),
        ]) {
          testWidgets('cleared_page_colour_${track.name}', (tester) async {
            await app(tester);
            await raiseQuiet(tester, _state());
            api.clearMobTrack = track;
            await holdClear(tester);
            await tester.tap(find.text('Clear'));
            await tester.pumpAndSettle();
            final panel = find.byKey(const Key('mobClearedPanel'));
            final theme = Theme.of(tester.element(panel));
            final ground = tester.widget<Material>(
              find.descendant(of: panel, matching: find.byType(Material)).first,
            );
            expect(
              ground.color,
              calm
                  ? theme.scaffoldBackgroundColor
                  : theme.extension<DhruvaColors>()!.alarmBackground,
            );
            expect(find.text('MOB cleared'), findsOneWidget);
            expect(find.byKey(const Key('mobClearedOk')), findsOneWidget);
          });
        }

        testWidgets('clear_says_nothing_of_a_track_it_did_not_stop', (
          tester,
        ) async {
          await app(tester);
          await raiseQuiet(tester, _state(suspendedRoute: 'Harbour run'));
          await holdClear(tester);
          await tester.tap(find.text('Clear'));
          await tester.pumpAndSettle();
          expect(find.text('MOB cleared'), findsOneWidget);
          expect(find.textContaining('Track '), findsNothing);
        });

        testWidgets('clear_without_a_route_asks_nothing_more', (tester) async {
          await app(tester);
          await raiseQuiet(tester, _state());
          await holdClear(tester);
          await tester.tap(find.text('Clear'));
          await tester.pumpAndSettle();
          expect(find.textContaining('Resume '), findsNothing);
          expect(screen, findsNothing);
        });

        testWidgets('pending_texts', (tester) async {
          await app(tester);
          // Just pressed, no fix yet.
          await raiseQuiet(
            tester,
            _state(
              marks: [_mark(1, pos: null)],
              noGuidance: true,
              elapsedS: 20,
            ),
          );
          const looking = 'No position yet. Looking for GPS.';
          const how = 'Place the mark on the chart so Dhruva can point to it.';
          expect(inScreen(find.text(looking)), findsOneWidget);
          expect(inScreen(find.text(how)), findsOneWidget);
          expect(inScreen(find.text('Position pending')), findsNothing);
          expect(find.byType(MobArrow), findsNothing, reason: 'no stale arrow');
          expect(find.text('247°T'), findsNothing);
          expect(find.text('Bearing'), findsNothing);
          expect(find.text('Distance'), findsNothing);
          expect(find.text('—'), findsNothing);
          // The last known position is shown as such, never as the mark.
          await raiseQuiet(
            tester,
            _state(
              marks: [
                _mark(1, pos: null, lastKnown: _markPos, lastKnownAgeS: 330),
              ],
              noGuidance: true,
              elapsedS: 30,
              tickSeq: 2,
            ),
          );
          expect(
            inScreen(find.text('Last known position, 6 min old')),
            findsOneWidget,
          );
          expect(find.text('18°55.200′ N\n072°49.800′ E'), findsOneWidget);
          expect(find.text('Where they went in'), findsNothing);
          // After 10 minutes the mark is placed by hand.
          await raiseQuiet(
            tester,
            _state(
              marks: [_mark(1, pos: null)],
              noGuidance: true,
              elapsedS: 601,
              tickSeq: 3,
            ),
          );
          expect(inScreen(find.text('No position.')), findsOneWidget);
          expect(inScreen(find.text(how)), findsOneWidget);
          expect(inScreen(find.text(looking)), findsNothing);
          // A fix that came later fills it.
          await raiseQuiet(
            tester,
            _state(marks: [_mark(1, filledLateS: 120)], tickSeq: 4),
          );
          expect(
            inScreen(find.text('Marked 2 min after the press')),
            findsOneWidget,
          );
          expect(find.byType(MobArrow), findsOneWidget);
        });

        testWidgets('boat_position_pending_shows_no_arrow', (tester) async {
          await app(tester);
          await raiseQuiet(tester, _state(noGuidance: true));
          // The mark has a position; it is the boat that has none.
          expect(inScreen(find.text('Waiting for GPS')), findsOneWidget);
          expect(find.text('Position pending'), findsNothing);
          expect(find.byType(MobArrow), findsNothing);
        });

        testWidgets('save_error_text', (tester) async {
          await app(tester);
          await raise(tester, _state(saveError: 'disk full'));
          const text = 'MOB NOT SAVED — will be lost if Dhruva closes';
          expect(inScreen(find.text(text)), findsOneWidget);
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          expect(inStrip(find.text(text)), findsOneWidget);
        });

        testWidgets('state_lost_text', (tester) async {
          api.mobRestoreErrorText = 'the saved MOB is unreadable';
          await app(tester);
          await raise(
            tester,
            _state(
              marks: const [],
              noGuidance: true,
              causes: const [
                MobCauseDto(kind: MobCauseKind.stateLost, acknowledged: false),
              ],
            ),
          );
          const text = 'MOB STATE LOST ON RESTART — mark again if still needed';
          // Sounding: the block names it; the header stays plain.
          expect(
            tester
                .widget<Text>(inScreen(find.byKey(const Key('mobAlarmCause'))))
                .data,
            'SAVED MOB LOST',
          );
          expect(inScreen(find.text('MAN OVERBOARD')), findsOneWidget);
          // Silenced: the whole sentence is on the screen.
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          expect(inScreen(find.text(text)), findsOneWidget);
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          expect(inStrip(find.text(text)), findsOneWidget);
        });

        testWidgets('restored_and_simulator_texts', (tester) async {
          await app(tester);
          await raiseQuiet(
            tester,
            _state(
              restored: true,
              simulatorNote: true,
              marks: [_mark(1, simulated: true)],
            ),
          );
          expect(inScreen(find.text('Restored after restart')), findsOneWidget);
          expect(inScreen(find.text('SIMULATED')), findsOneWidget);
          expect(
            inScreen(find.text('SIMULATOR ON — MOB uses the device GPS')),
            findsOneWidget,
          );
        });

        testWidgets('sounding_keeps_the_pending_restored_and_simulator_notes', (
          tester,
        ) async {
          await app(tester);
          // Just pressed, no fix yet, the alarm sounding.
          await raise(
            tester,
            _state(
              marks: [_mark(1, pos: null)],
              noGuidance: true,
              elapsedS: 20,
            ),
          );
          expect(silence, findsOneWidget);
          expect(
            inScreen(find.text('No position yet. Looking for GPS.')),
            findsOneWidget,
          );
          expect(find.byKey(const Key('mobPlaceButton')), findsNothing);
          expect(find.byType(MobArrow), findsNothing, reason: 'no stale arrow');
          // The mark has a position; the boat has none.
          await raise(tester, _state(noGuidance: true, tickSeq: 2));
          expect(inScreen(find.text('Waiting for GPS')), findsOneWidget);
          expect(find.textContaining('No position'), findsNothing);
          expect(find.byType(MobArrow), findsNothing);
          // Restored after a restart, on a simulator.
          await raise(
            tester,
            _state(
              restored: true,
              simulatorNote: true,
              marks: [_mark(1, simulated: true)],
              tickSeq: 3,
            ),
          );
          expect(inScreen(find.text('Restored after restart')), findsOneWidget);
          expect(inScreen(find.text('SIMULATED')), findsOneWidget);
          expect(
            inScreen(find.text('SIMULATOR ON — MOB uses the device GPS')),
            findsOneWidget,
          );
        });

        testWidgets('placed_by_hand_survives_restart', (tester) async {
          await app(tester);
          // The engine's state after a restart: the flag comes from the
          // saved mark, not from anything the app kept.
          await raiseQuiet(
            tester,
            _state(restored: true, marks: [_mark(1, placedByHand: true)]),
          );
          expect(inScreen(find.text('Placed by hand')), findsOneWidget);
          expect(find.textContaining('after the press'), findsNothing);
        });

        testWidgets('moved_mark_says_moved_not_marked_late', (tester) async {
          await app(tester);
          // Filled by a late fix, then moved by hand: the engine says
          // moved and gives no late-fill time.
          await raiseQuiet(
            tester,
            _state(marks: [_mark(1, movedByHand: true)]),
          );
          expect(inScreen(find.text('Moved by hand')), findsOneWidget);
          expect(find.textContaining('after the press'), findsNothing);
        });

        testWidgets('two_marks_target_switch', (tester) async {
          await app(tester);
          await raiseQuiet(tester, _state(marks: [_mark(1), _mark(2)]));
          expect(find.text('Target: MOB 2'), findsOneWidget);
          await tester.tap(find.byKey(const Key('mobTarget_m1')));
          await tester.pump(const Duration(milliseconds: 100));
          expect(api.mobCalls, ['setMobTarget']);
          expect(api.mob.targetId, 'm1');
          expect(find.text('Target: MOB 1'), findsOneWidget);
          final box = tester.getSize(find.byKey(const Key('mobTarget_m2')));
          expect(
            box.height,
            greaterThanOrEqualTo(run == _Run.comfortable ? 48 : 40),
          );
        });

        testWidgets('one_mark_has_no_chooser', (tester) async {
          await app(tester);
          await raise(tester, _state());
          expect(find.textContaining('Target: MOB'), findsNothing);
        });

        testWidgets('arrow_relative_to_cog_when_moving', (tester) async {
          await app(tester);
          await raise(tester, _state());
          final arrow = tester.widget<MobArrow>(find.byType(MobArrow));
          expect(arrow.angleDeg, closeTo(157, 0.01)); // 247 - 90
          expect(find.text('Your course'), findsOneWidget);
          expect(find.text('North'), findsNothing);
          expect(find.text('Behind, to starboard'), findsOneWidget);
        });

        testWidgets('arrow_north_up_when_slow_or_no_cog', (tester) async {
          await app(tester);
          await raise(
            tester,
            _state(guidance: _guidance(sogKn: 0.4, cogDeg: 90)),
          );
          var arrow = tester.widget<MobArrow>(find.byType(MobArrow));
          expect(arrow.angleDeg, closeTo(247, 0.01));
          expect(find.text('North'), findsOneWidget);
          expect(find.text('To the south-west'), findsOneWidget);
          await raise(
            tester,
            _state(guidance: _guidance(sogKn: 5, cogDeg: null), tickSeq: 2),
          );
          arrow = tester.widget<MobArrow>(find.byType(MobArrow));
          expect(arrow.angleDeg, closeTo(247, 0.01));
          expect(find.text('North'), findsOneWidget);
          // 0.5 kn is moving.
          await raise(
            tester,
            _state(guidance: _guidance(sogKn: 0.5, cogDeg: 300), tickSeq: 3),
          );
          arrow = tester.widget<MobArrow>(find.byType(MobArrow));
          expect(arrow.angleDeg, closeTo(307, 0.01)); // 247 - 300 + 360
          expect(find.text('North'), findsNothing);
          expect(find.text('Ahead, to port'), findsOneWidget);
        });

        testWidgets('magnetic_bearing_shown_when_mode_both', (tester) async {
          await app(tester, bearings: BearingMode.both);
          await raise(tester, _state());
          expect(find.text('247°T'), findsOneWidget);
          expect(find.text('251°M'), findsOneWidget);
          expect(
            fontSize(tester, find.text('251°M')),
            greaterThanOrEqualTo(40),
          );
        });

        testWidgets('magnetic_mode_shows_dash_when_engine_gives_none', (
          tester,
        ) async {
          await app(tester, bearings: BearingMode.magnetic);
          await raise(tester, _state());
          expect(find.text('251°M'), findsOneWidget);
          expect(find.text('247°T'), findsNothing);
          await raise(
            tester,
            _state(guidance: _guidance(bearingMagDeg: null), tickSeq: 2),
          );
          expect(find.text('—°M'), findsOneWidget);
          expect(find.text('247°T'), findsNothing);
        });

        testWidgets('monitor_lost_text_on_screen_and_strip', (tester) async {
          await app(tester);
          await raise(tester, _state());
          await tester.pump(mobSilenceLimit + const Duration(seconds: 1));
          // Sounding: the block names it.
          expect(
            tester
                .widget<Text>(inScreen(find.byKey(const Key('mobAlarmCause'))))
                .data,
            'MOB NOT MONITORED',
          );
          // Silenced: the whole sentence is on the screen.
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          expect(
            inScreen(
              find.text(
                "MOB NOT MONITORED — Dhruva's engine stopped sending updates. Restart Dhruva.",
              ),
            ),
            findsOneWidget,
          );
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          expect(
            inStrip(
              find.text(
                "MOB NOT MONITORED — Dhruva's engine stopped sending updates. Restart Dhruva.",
              ),
            ),
            findsOneWidget,
          );
        });

        testWidgets('sound_error_text_shown', (tester) async {
          player.failPlay = StateError('no audio device');
          await app(tester);
          await raise(tester, _state());
          await tester.pump(const Duration(milliseconds: 100));
          // While it sounds, the screen says the alarm has no sound.
          expect(
            inScreen(find.text('NO ALARM SOUND. Stay on watch.')),
            findsOneWidget,
          );
          expect(find.textContaining('no audio device'), findsNothing);
          // Silence works at the engine, but the player cannot stop: the
          // screen keeps Silence and says so.
          player.failStop = StateError('player hung');
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          expect(silence, findsOneWidget);
          expect(
            inScreen(find.text('Sound may still be on — tap Silence again.')),
            findsOneWidget,
          );
          expect(find.textContaining('player hung'), findsNothing);
          // On the chart, with the strip, a failed stop shows there too.
          player.failStop = null;
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          await tester.tap(chart);
          await tester.pump(const Duration(milliseconds: 100));
          api.emitMob(_silenced(api.mob, sounding: true));
          await tester.pump(const Duration(milliseconds: 100));
          player.failStop = StateError('player hung');
          api.emitMob(_silenced(api.mob));
          await tester.pump(const Duration(milliseconds: 100));
          expect(
            inStrip(find.text('Sound may still be on — tap Silence again.')),
            findsOneWidget,
          );
          expect(find.textContaining('player hung'), findsNothing);
        });

        testWidgets('strip_shows_the_alarm_limitation_once', (tester) async {
          await app(tester);
          await raise(tester, _state());
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          // The test host is not Android, so the text applies.
          expect(alarmLimitationShort, isNotNull);
          expect(inStrip(find.text(alarmLimitationShort!)), findsOneWidget);
        });

        testWidgets('press_error_sits_with_the_strip', (tester) async {
          await app(tester);
          await raise(tester, _state());
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          api.markMobError = StateError('engine gone');
          final g = await tester.startGesture(
            tester.getCenter(find.byKey(const Key('mobButton')).hitTestable()),
          );
          await tester.pump(mobHoldDuration);
          await g.up();
          await tester.pump(const Duration(milliseconds: 100));
          final err = find.byKey(const Key('mobError'));
          expect(err, findsOneWidget);
          expect(strip, findsOneWidget);
          // One capped area holds every MOB line, the error among them.
          expect(find.descendant(of: strip, matching: err), findsOneWidget);
        });

        testWidgets('mob_screen_above_anchor_alarm', (tester) async {
          api.boat = true;
          api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
          api.anchor = const AnchorStateDto(
            kind: AnchorStateKind.watching,
            isAlarm: false,
            distanceM: 5,
            bearingDeg: 0,
          );
          await app(tester);
          api.emitAnchor(
            const AnchorStateDto(
              kind: AnchorStateKind.dragging,
              isAlarm: true,
              distanceM: 87,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          final stop = find.byKey(const Key('stopAlarmButton'));
          expect(stop.hitTestable(), findsOneWidget);
          // Both sounding: MOB is on top.
          await raise(tester, _state());
          expect(screen, findsOneWidget);
          expect(stop.hitTestable(), findsNothing);
          expect(silence.hitTestable(), findsOneWidget);
          // Silence, with the anchor still in alarm, leaves the anchor alarm
          // screen: its Stop shows, and the MOB strip stays.
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          expect(screen, findsNothing);
          expect(stop.hitTestable(), findsOneWidget);
          // The MOB strip is still seen above the anchor alarm screen.
          expect(strip.hitTestable(), findsOneWidget);
          expect(
            tester.getRect(strip).bottom,
            lessThanOrEqualTo(
              tester.getRect(find.byKey(const Key('alarmScreen'))).top + 0.5,
            ),
          );
          // Stop acts on the anchor only.
          await tester.tap(stop);
          await tester.pump(const Duration(milliseconds: 300));
          expect(api.disarms, 1);
          expect(api.mobCalls, ['silenceMob']);
          expect(api.mob.active, isTrue);
        });

        testWidgets('mob_can_be_marked_from_the_anchor_alarm_screen', (
          tester,
        ) async {
          api.boat = true;
          api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
          api.anchor = const AnchorStateDto(
            kind: AnchorStateKind.watching,
            isAlarm: false,
            distanceM: 5,
            bearingDeg: 0,
          );
          await app(tester);
          api.emitAnchor(
            const AnchorStateDto(
              kind: AnchorStateKind.dragging,
              isAlarm: true,
              distanceM: 87,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          final alarm = find.byKey(const Key('alarmScreen'));
          expect(alarm, findsOneWidget);
          final button = find.byKey(const Key('mobButton')).hitTestable();
          expect(button, findsOneWidget, reason: 'the one MOB button');
          expect(button.hitTestable(), findsOneWidget);
          final stop = tester.getRect(find.byKey(const Key('stopAlarmButton')));
          expect(
            tester.getRect(button).overlaps(stop),
            isFalse,
            reason: 'away from Stop',
          );
          // A hold on Stop is a tap on Stop: it stops the anchor alarm and
          // never marks a MOB.
          var g = await tester.startGesture(stop.center);
          await tester.pump(mobHoldDuration * 2);
          await g.up();
          await tester.pump(const Duration(milliseconds: 100));
          expect(api.mobCalls, isEmpty);
          // A hold on the MOB button does.
          g = await tester.startGesture(tester.getCenter(button));
          await tester.pump(mobHoldDuration);
          await g.up();
          await tester.pump(const Duration(milliseconds: 100));
          expect(api.mobCalls, ['markMob']);
          expect(screen, findsOneWidget, reason: 'MOB screen over the alarm');
          expect(api.disarms, 1, reason: 'only the earlier hold on Stop');
        });

        // ---- Fix round 1 ----

        Future<void> openSettings(WidgetTester tester) async {
          await tester.tap(find.byKey(const Key('menuButton')));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Settings'));
          await tester.pumpAndSettle();
        }

        Future<void> holdMob(WidgetTester tester) async {
          final g = await tester.startGesture(
            tester.getCenter(find.byKey(const Key('mobButton')).hitTestable()),
          );
          await tester.pump(mobHoldDuration);
          await g.up();
          await tester.pump(const Duration(milliseconds: 100));
        }

        testWidgets('strip_shows_on_pushed_settings_page', (tester) async {
          await app(tester);
          await raise(tester, _state());
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          await openSettings(tester);
          expect(find.byKey(const Key('backButton')), findsOneWidget);
          expect(strip, findsOneWidget);
          expect(strip.hitTestable(), findsOneWidget);
          expect(inStrip(find.text('247°T')), findsOneWidget);
          expect(tester.getRect(strip).top, lessThan(80));
        });

        testWidgets('hold_mob_from_settings_marks', (tester) async {
          await app(tester);
          await openSettings(tester);
          expect(find.byKey(const Key('backButton')), findsOneWidget);
          expect(
            find.byKey(const Key('mobButton')).hitTestable(),
            findsOneWidget,
          );
          // It is in the page's header, beside the Back button.
          expect(
            find.descendant(
              of: find.byType(Scaffold),
              matching: find.byKey(const Key('mobButton')).hitTestable(),
            ),
            findsWidgets,
          );
          await holdMob(tester);
          expect(api.mobCalls, ['markMob']);
        });

        testWidgets('hold_mob_over_a_modal_sheet_marks', (tester) async {
          await app(tester);
          await tester.tap(find.byKey(const Key('menuButton')));
          await tester.pumpAndSettle();
          expect(find.text('Routes'), findsOneWidget, reason: 'the sheet');
          expect(
            find.byKey(const Key('mobButton')).hitTestable(),
            findsOneWidget,
          );
          await holdMob(tester);
          expect(api.mobCalls, ['markMob']);
        });

        testWidgets('hold_mob_from_tide_panel_marks', (tester) async {
          // Comfortable: the panel is a bottom sheet. Compact (and Linux
          // auto): a side panel beside the chart, with the chart's own
          // button. Either way one button, and it is reachable.
          api.tidePredictionResult = TidePredictionDto(
            info: const TideStationInfoDto(
              id: 'builtin:xtide#7',
              name: 'Test Harbour',
              kind: TideStationKindDto.tide,
              isReference: true,
              lat: 18.9,
              lon: 72.8,
              zone: 'Asia/Kolkata',
              zoneKnown: true,
              sourceName: 'harmonics-test.tcd',
              dataSource: 'XTide harmonics',
            ),
            pointsMs: frb.Int64List.fromList([0, 3600000]),
            values: Float64List.fromList([1, 2]),
            events: const [],
            stationOffsetS: 19800,
            distanceNm: 12.3,
            bearingDeg: 45,
          );
          await app(tester, view: const Size(1200, 900));
          tester
              .widget<TideStationsLayer>(find.byType(TideStationsLayer))
              .onTap('builtin:xtide#7');
          await tester.pump(const Duration(milliseconds: 400));
          await tester.pump(const Duration(milliseconds: 400));
          expect(find.text('Test Harbour'), findsOneWidget, reason: 'panel');
          final button = find.byKey(const Key('mobButton')).hitTestable();
          expect(button, findsOneWidget);
          // No other tap target in the panel touches the button.
          final mobRect = tester.getRect(button);
          for (final type in [
            IconButton,
            FilledButton,
            OutlinedButton,
            TextButton,
          ]) {
            for (final w
                in find
                    .descendant(
                      of: find.byType(TidePanel),
                      matching: find.byType(type),
                    )
                    .evaluate()) {
              final r = tester.getRect(find.byElementPredicate((e) => e == w));
              expect(
                r.overlaps(mobRect),
                isFalse,
                reason: '$type at $r overlaps the MOB button at $mobRect',
              );
            }
          }
          await holdMob(tester);
          expect(api.mobCalls, ['markMob']);
        });

        testWidgets('only_one_mob_button_visible', (tester) async {
          // Visible = a button a finger can reach. The chart's own button
          // stays in the tree under a screen that covers it.
          final button = find.byKey(const Key('mobButton')).hitTestable();
          // Painted = in the tree and not hidden: a button hidden by
          // Visibility, Offstage or zero opacity is not drawn.
          int painted() {
            var n = 0;
            for (final e in find.byKey(const Key('mobButton')).evaluate()) {
              var shown = true;
              e.visitAncestorElements((a) {
                final w = a.widget;
                if (w is Visibility && !w.visible) shown = false;
                if (w is Offstage && w.offstage) shown = false;
                if (w is Opacity && w.opacity == 0) shown = false;
                return shown;
              });
              if (shown) n++;
            }
            return n;
          }

          api.boat = true;
          api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
          api.anchor = const AnchorStateDto(
            kind: AnchorStateKind.watching,
            isAlarm: false,
            distanceM: 5,
            bearingDeg: 0,
          );
          await app(tester);
          expect(button, findsOneWidget, reason: 'chart');
          await tester.tap(find.byKey(const Key('menuButton')));
          await tester.pumpAndSettle();
          expect(button, findsOneWidget, reason: 'sheet');
          expect(painted(), 1, reason: 'sheet: one MOB button is drawn');
          await tester.tap(find.text('Settings'));
          await tester.pumpAndSettle();
          expect(button, findsOneWidget, reason: 'pushed page');
          expect(painted(), 1, reason: 'pushed page: one MOB button is drawn');
          await tester.tap(find.byKey(const Key('backButton')));
          await tester.pumpAndSettle();
          // The Marks page, and the GPX import sheet over it.
          api.gpxPreviewResult = const GpxPreviewDto(
            fileName: 'trip.gpx',
            waypoints: [PreviewItemDto(index: 0, name: 'A', points: 1)],
            routes: [],
            tracks: [],
            problems: [],
          );
          await tester.tap(find.byKey(const Key('menuButton')));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Marks'));
          await tester.pumpAndSettle();
          expect(button, findsOneWidget, reason: 'Marks page');
          await tester.tap(find.byKey(const Key('pageMenu')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('importGpxButton')));
          await tester.pumpAndSettle();
          expect(
            find.byKey(const Key('gpxImportSheet')),
            findsOneWidget,
            reason: 'the import sheet is up',
          );
          expect(button, findsOneWidget, reason: 'GPX import sheet');
          await tester.tap(find.byKey(const Key('cancelImportButton')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('backButton')));
          await tester.pumpAndSettle();
          await raise(tester, _state());
          expect(button, findsOneWidget, reason: 'MOB screen');
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          expect(button, findsOneWidget, reason: 'chart under the strip');
          api.emitAnchor(
            const AnchorStateDto(
              kind: AnchorStateKind.dragging,
              isAlarm: true,
              distanceM: 87,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          expect(
            find.byKey(const Key('alarmScreen')),
            findsOneWidget,
            reason: 'anchor alarm',
          );
          expect(button, findsOneWidget, reason: 'anchor alarm screen');
        });

        // B: a chart point the user picks.

        final pickBar = find.byKey(const Key('pickBar'));
        final pickCross = find.byKey(const Key('pickCrosshair'));
        LatLonDto centre(WidgetTester tester) {
          final c = MapCamera.of(tester.element(find.byType(TileLayer).first))
              .center;
          return LatLonDto(lat: c.latitude, lon: c.longitude);
        }

        void expectMovedTo(WidgetTester tester, LatLonDto at) {
          expect(api.movedMobTo, isNotNull);
          expect(api.movedMobTo!.lat, closeTo(at.lat, 1e-6));
          expect(api.movedMobTo!.lon, closeTo(at.lon, 1e-6));
        }

        testWidgets('place_pending_mark_by_hand', (tester) async {
          await app(tester);
          await raiseQuiet(
            tester,
            _state(
              marks: [_mark(1, pos: null)],
              noGuidance: true,
              elapsedS: 700,
            ),
          );
          await tester.tap(find.byKey(const Key('mobPlaceButton')));
          await tester.pump(const Duration(milliseconds: 100));
          expect(screen, findsNothing, reason: 'the chart is shown to pick');
          expect(pickCross, findsOneWidget);
          expect(pickBar, findsOneWidget);
          final at = centre(tester);
          await tester.tap(find.byKey(const Key('pickPlaceButton')));
          await tester.pumpAndSettle();
          // One tap: no question.
          expect(find.byType(AlertDialog), findsNothing);
          expect(api.mobCalls, contains('moveMobMark'));
          expectMovedTo(tester, at);
          expect(pickCross, findsNothing);
          // A hand-placed mark never says it was marked late.
          expect(inStrip(find.text('Placed by hand')), findsOneWidget);
          expect(find.textContaining('after the press'), findsNothing);
        });

        testWidgets('place_by_hand_from_the_strip', (tester) async {
          await app(tester);
          await raise(
            tester,
            _state(marks: [_mark(1, pos: null)], noGuidance: true),
          );
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          final place = find.byKey(const Key('mobStripPlaceButton'));
          expect(place, findsOneWidget);
          expect(
            tester.getSize(place).height,
            greaterThanOrEqualTo(run == _Run.comfortable ? 48 : 40),
          );
          await tester.tap(place);
          await tester.pump(const Duration(milliseconds: 100));
          expect(pickCross, findsOneWidget);
        });

        testWidgets('place_by_hand_leaves_an_open_dialog_alone', (
          tester,
        ) async {
          await app(tester);
          await raise(tester, _state(marks: [_mark(1, pos: null)]));
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          unawaited(
            showDialog<void>(
              context: tester.element(find.byType(Scaffold).first),
              builder: (_) => const AlertDialog(
                key: Key('someDialog'),
                title: Text('Delete something?'),
              ),
            ),
          );
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('mobStripPlaceButton')));
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('someDialog')), findsOneWidget);
          expect(pickCross, findsNothing);
          expect(
            inStrip(
              find.text('Close the open dialog first, then place the mark'),
            ),
            findsOneWidget,
          );
        });

        testWidgets('place_by_hand_says_so_over_the_anchor_alarm', (
          tester,
        ) async {
          api.boat = true;
          api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
          api.anchor = const AnchorStateDto(
            kind: AnchorStateKind.watching,
            isAlarm: false,
            distanceM: 5,
            bearingDeg: 0,
          );
          await app(tester);
          await raise(tester, _state(marks: [_mark(1, pos: null)]));
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          api.emitAnchor(
            const AnchorStateDto(
              kind: AnchorStateKind.dragging,
              isAlarm: true,
              distanceM: 87,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          await tester.tap(find.byKey(const Key('mobStripPlaceButton')));
          await tester.pump(const Duration(milliseconds: 100));
          expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
          expect(
            inStrip(
              find.text('Stop the anchor alarm first, then place the mark'),
            ),
            findsOneWidget,
          );
        });

        testWidgets('place_by_hand_from_settings_returns_to_the_chart', (
          tester,
        ) async {
          await app(tester);
          await raise(
            tester,
            _state(marks: [_mark(1, pos: null)], noGuidance: true),
          );
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          await openSettings(tester);
          await tester.tap(find.byKey(const Key('mobStripPlaceButton')));
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('backButton')), findsNothing);
          expect(pickCross, findsOneWidget);
        });

        testWidgets('move_drawn_mark_to_picked_point', (tester) async {
          await app(tester);
          api.emitFix(
            const PositionFixDto(
              pos: _boat,
              timeMs: 1,
              source: FixSourceDto.device,
            ),
          );
          await raise(tester, _state(marks: [_mark(1, pos: _farMark)]));
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          await tester.tap(find.byKey(const Key('mobMark_m1')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('mobMoveHere_m1')));
          await tester.pumpAndSettle();
          expect(pickCross, findsOneWidget);
          final at = centre(tester);
          await tester.tap(find.byKey(const Key('pickPlaceButton')));
          await tester.pumpAndSettle();
          expect(api.mobCalls, contains('moveMobMark'));
          expectMovedTo(tester, at);
          expect(api.mob.marks.single.pos!.lat, closeTo(at.lat, 1e-6));
        });

        testWidgets('cancel_pick_changes_nothing', (tester) async {
          await app(tester);
          api.emitFix(
            const PositionFixDto(
              pos: _boat,
              timeMs: 1,
              source: FixSourceDto.device,
            ),
          );
          await raiseQuiet(tester, _state(marks: [_mark(1, pos: _farMark)]));
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          await tester.tap(find.byKey(const Key('mobMark_m1')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('mobMoveHere_m1')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('pickCancelButton')));
          await tester.pumpAndSettle();
          expect(pickCross, findsNothing);
          expect(api.mobCalls, isEmpty);
          // Place, then Undo: the mark is where it was.
          await tester.tap(find.byKey(const Key('mobMark_m1')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('mobMoveHere_m1')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('pickPlaceButton')));
          await tester.pumpAndSettle();
          await tester.tap(find.widgetWithText(TextButton, 'Undo'));
          await tester.pumpAndSettle();
          expect(api.mobCalls, ['moveMobMark', 'undoMobMove']);
          expect(api.mob.marks.single.pos, _farMark);
        });

        testWidgets('move_mark_failure_shows_the_error', (tester) async {
          await app(tester);
          api.emitFix(
            const PositionFixDto(
              pos: _boat,
              timeMs: 1,
              source: FixSourceDto.device,
            ),
          );
          await raise(tester, _state(marks: [_mark(1, pos: _farMark)]));
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          api.moveMobMarkError = const BridgeError(
            kind: BridgeErrorKind.store,
            message: 'database is locked',
          );
          await tester.tap(find.byKey(const Key('mobMark_m1')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('mobMoveHere_m1')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('pickPlaceButton')));
          await tester.pumpAndSettle();
          expect(
            find.textContaining('Could not move the mark: database is locked'),
            findsOneWidget,
          );
        });

        // C.
        testWidgets('clear_label_is_exactly_clear_mob', (tester) async {
          await app(tester);
          await raiseQuiet(tester, _state());
          expect(inScreen(find.text('Clear MOB')), findsOneWidget);
          expect(inScreen(find.textContaining('Hold 1 s')), findsOneWidget);
        });

        // D, E.
        testWidgets('pending_texts_for_second_mark', (tester) async {
          await app(tester);
          final first = _mark(1);
          final second = _mark(
            2,
            pos: null,
            pressedAtMs: first.pressedAtMs + 700 * 1000,
          );
          await raiseQuiet(
            tester,
            _state(
              marks: [first, second],
              targetId: 'm2',
              noGuidance: true,
              elapsedS: 599,
            ),
          );
          expect(
            inScreen(find.text('No position yet. Looking for GPS.')),
            findsOneWidget,
          );
          expect(inScreen(find.text('No position.')), findsNothing);
          await raiseQuiet(
            tester,
            _state(
              marks: [first, second],
              targetId: 'm2',
              noGuidance: true,
              elapsedS: 600,
              tickSeq: 2,
            ),
          );
          expect(inScreen(find.text('No position.')), findsOneWidget);
          expect(
            inScreen(find.text('No position yet. Looking for GPS.')),
            findsNothing,
          );
        });

        testWidgets('last_known_age_is_the_age_now', (tester) async {
          await app(tester);
          await raiseQuiet(
            tester,
            _state(
              marks: [
                _mark(1, pos: null, lastKnown: _markPos, lastKnownAgeS: 360),
              ],
              noGuidance: true,
              elapsedS: 120,
            ),
          );
          expect(
            inScreen(find.text('Last known position, 8 min old')),
            findsOneWidget,
          );
        });

        group('gps lost says one thing', () {
          const old = 'GPS LOST. Old position.';
          const none = 'NO GPS. No position yet.';
          const looking = 'No position yet. Looking for GPS.';
          MobStateDto state(
            MobMarkDto mark, {
            bool sounding = false,
            int elapsedS = 125,
          }) => _state(
            marks: [mark],
            noGuidance: true,
            causes: [
              MobCauseDto(
                kind: MobCauseKind.gpsLost,
                acknowledged: !sounding,
                sinceMs: 1,
              ),
            ],
            sounding: sounding,
            elapsedS: elapsedS,
          );

          testWidgets('with_a_mark_position', (tester) async {
            await app(tester);
            await raiseQuiet(tester, state(_mark(1)));
            expect(inScreen(find.text(old)), findsOneWidget);
            expect(find.text(none), findsNothing);
            await toChart(tester);
            await tester.pump(const Duration(milliseconds: 100));
            expect(inStrip(find.text(old)), findsOneWidget);
            expect(find.text(none), findsNothing);
          });

          testWidgets('with_only_a_last_known_position', (tester) async {
            await app(tester);
            await raiseQuiet(
              tester,
              state(
                _mark(1, pos: null, lastKnown: _markPos, lastKnownAgeS: 60),
              ),
            );
            expect(inScreen(find.text(old)), findsOneWidget);
            expect(inScreen(find.text(looking)), findsOneWidget);
            expect(find.text(none), findsNothing);
            await toChart(tester);
            await tester.pump(const Duration(milliseconds: 100));
            expect(inStrip(find.text(old)), findsOneWidget);
            expect(find.text(none), findsNothing);
          });

          testWidgets('with_neither', (tester) async {
            await app(tester);
            for (final (tick, elapsed) in [(1, 125), (2, 700)]) {
              await raiseQuiet(
                tester,
                state(_mark(1, pos: null), elapsedS: elapsed + tick),
              );
              expect(inScreen(find.text(none)), findsOneWidget);
              expect(find.text(old), findsNothing);
              expect(inScreen(find.text(looking)), findsNothing);
              expect(inScreen(find.text('No position.')), findsNothing);
              expect(
                inScreen(
                  find.text(
                    'Place the mark on the chart so Dhruva can point to it.',
                  ),
                ),
                findsOneWidget,
              );
            }
            await toChart(tester);
            await tester.pump(const Duration(milliseconds: 100));
            expect(inStrip(find.text(none)), findsOneWidget);
            expect(find.text(old), findsNothing);
          });

          testWidgets('with_neither_the_block_says_it_while_sounding', (
            tester,
          ) async {
            await app(tester);
            await raise(tester, state(_mark(1, pos: null), sounding: true));
            expect(
              tester
                  .widget<Text>(
                    inScreen(find.byKey(const Key('mobAlarmCause'))),
                  )
                  .data,
              'GPS LOST',
            );
            expect(
              inScreen(find.text('MOB 1 has no position yet.')),
              findsOneWidget,
            );
            expect(find.text(looking), findsNothing);
            expect(find.text(old), findsNothing);
            expect(find.text(none), findsNothing);
          });

          testWidgets('with_neither_and_gps_off_keeps_the_reason', (
            tester,
          ) async {
            final gpsOff = ValueNotifier<GpsOff?>(GpsOff.locationOff);
            addTearDown(gpsOff.dispose);
            await pumpApp(tester, run, mode: mode, gpsOff: gpsOff);
            await raiseQuiet(tester, state(_mark(1, pos: null)));
            expect(inScreen(find.text(none)), findsOneWidget);
            expect(
              inScreen(
                find.text('No position. Location is off on this device.'),
              ),
              findsOneWidget,
            );
            gpsOff.value = GpsOff.unavailable;
            await tester.pump(const Duration(milliseconds: 100));
            expect(
              inScreen(find.text("No position. Can't get location.")),
              findsOneWidget,
            );
          });
        });

        // F.
        testWidgets('gps_lost_after_silence_shows_notice_and_dims', (
          tester,
        ) async {
          await app(tester);
          await raise(
            tester,
            _state(
              causes: const [
                MobCauseDto(
                  kind: MobCauseKind.gpsLost,
                  acknowledged: false,
                  sinceMs: 1,
                ),
              ],
            ),
          );
          await tester.tap(silence);
          await tester.pump(const Duration(milliseconds: 100));
          expect(api.mob.sounding, isFalse);
          const lost = 'GPS LOST. Old position.';
          expect(inScreen(find.text(lost)), findsOneWidget);
          expect(
            tester.widget<Opacity>(find.byKey(const Key('mobFigures'))).opacity,
            lessThan(1),
          );
          expect(
            tester
                .widget<Opacity>(find.byKey(const Key('mobArrowDim')))
                .opacity,
            lessThan(1),
          );
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          expect(inStrip(find.text(lost)), findsOneWidget);
          expect(
            tester
                .widget<Opacity>(find.byKey(const Key('mobStripFigures')))
                .opacity,
            lessThan(1),
          );
        });

        testWidgets('poor_accuracy_shows_notice_without_dimming', (
          tester,
        ) async {
          await app(tester);
          await raise(
            tester,
            _state(
              causes: const [
                MobCauseDto(
                  kind: MobCauseKind.poorAccuracy,
                  acknowledged: true,
                  accuracyM: 150,
                ),
              ],
              sounding: false,
            ),
          );
          expect(
            inScreen(find.text('POOR GPS ACCURACY — numbers may be wrong')),
            findsOneWidget,
          );
          expect(
            tester.widget<Opacity>(find.byKey(const Key('mobFigures'))).opacity,
            1,
          );
        });

        // J.
        testWidgets('pan_from_the_mob_button_does_not_mark', (tester) async {
          await app(tester);
          final g = await tester.startGesture(
            tester.getCenter(find.byKey(const Key('mobButton')).hitTestable()),
          );
          await g.moveBy(const Offset(60, 0));
          await tester.pump(mobHoldDuration * 2);
          await g.up();
          await tester.pump(const Duration(milliseconds: 100));
          expect(api.mobCalls, isEmpty);
        });

        testWidgets('scroll_from_clear_does_not_ask', (tester) async {
          await app(tester);
          await raiseQuiet(tester, _state());
          final g = await tester.startGesture(tester.getCenter(clearHold));
          await g.moveBy(const Offset(0, -60));
          await tester.pump(mobHoldDuration * 2);
          await g.up();
          await tester.pump(const Duration(milliseconds: 300));
          expect(find.byType(AlertDialog), findsNothing);
        });
        testWidgets('chart_draws_ring_mark_and_line_from_the_boat', (
          tester,
        ) async {
          await app(tester);
          api.emitFix(
            const PositionFixDto(
              pos: _boat,
              timeMs: 1,
              source: FixSourceDto.device,
            ),
          );
          await raise(tester, _state(marks: [_mark(1, pos: _markPos)]));
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          expect(find.byKey(const Key('mobMark_m1')), findsOneWidget);
          expect(find.byKey(const Key('mobRing_m1')), findsOneWidget);
          final line = tester.widget<PolylineLayer>(
            find.byKey(const Key('mobLine')),
          );
          expect(line.polylines, hasLength(1));
          expect(
            line.polylines.first.points.map((p) => (p.latitude, p.longitude)),
            [(_boat.lat, _boat.lon), (_markPos.lat, _markPos.lon)],
          );
          // A pending mark is not drawn, and has no line.
          await raise(
            tester,
            _state(
              marks: [_mark(1, pos: null, lastKnown: _markPos)],
              noGuidance: true,
              tickSeq: 2,
            ),
          );
          expect(find.byKey(const Key('mobMark_m1')), findsNothing);
          expect(find.byKey(const Key('mobLine')), findsNothing);
        });

        if (mode == ColourModeDto.night) {
          testWidgets('night_has_no_white', (tester) async {
            await app(tester, bearings: BearingMode.both);
            api.emitFix(
              const PositionFixDto(
                pos: _boat,
                timeMs: 1,
                source: FixSourceDto.device,
              ),
            );
            await raise(
              tester,
              _state(
                saveError: 'disk full',
                simulatorNote: true,
                restored: true,
                marks: [_mark(1, simulated: true), _mark(2)],
              ),
            );
            final found = <Color>[];
            void collect(Element root) => found.addAll(_coloursUnder(root));

            collect(tester.element(screen));
            expect(found, isNotEmpty);
            expect(found.where(_isWhite), isEmpty, reason: 'screen: $found');
            // Silence is the screen's red-on-black button.
            await toChart(tester);
            await tester.pump(const Duration(milliseconds: 100));
            found.clear();
            collect(tester.element(strip));
            for (final k in ['mobMark_m1', 'mobRing_m1', 'mobLine']) {
              final f = find.byKey(Key(k));
              expect(f, findsOneWidget, reason: k);
              collect(f.evaluate().first);
            }
            expect(found, isNotEmpty);
            expect(found.where(_isWhite), isEmpty, reason: 'strip: $found');
          });

          testWidgets('night_dialog_sheet_and_pick_have_no_white', (
            tester,
          ) async {
            await app(tester);
            api.emitFix(
              const PositionFixDto(
                pos: _boat,
                timeMs: 1,
                source: FixSourceDto.device,
              ),
            );
            await raiseQuiet(tester, _state(marks: [_mark(1, pos: _farMark)]));
            // The Clear confirm dialog.
            await holdClear(tester);
            expect(find.byType(AlertDialog), findsOneWidget);
            var found = _coloursUnder(tester.element(find.byType(AlertDialog)));
            expect(found, isNotEmpty);
            expect(found.where(_isWhite), isEmpty, reason: 'dialog: $found');
            await tester.tap(find.text('Go back'));
            await tester.pumpAndSettle();
            // The mark's sheet.
            await toChart(tester);
            await tester.pump(const Duration(milliseconds: 100));
            await tester.tap(find.byKey(const Key('mobMark_m1')));
            await tester.pumpAndSettle();
            found = _coloursUnder(
              tester.element(find.byKey(const Key('chartPanel'))),
            );
            expect(found, isNotEmpty);
            expect(found.where(_isWhite), isEmpty, reason: 'sheet: $found');
            // The pick mode.
            await tester.tap(find.byKey(const Key('mobMoveHere_m1')));
            await tester.pumpAndSettle();
            expect(find.byKey(const Key('pickBar')), findsOneWidget);
            found = [
              ..._coloursUnder(
                tester.element(find.byKey(const Key('pickBar'))),
              ),
              ..._coloursUnder(
                tester.element(find.byKey(const Key('pickCrosshair'))),
              ),
            ];
            expect(found, isNotEmpty);
            expect(found.where(_isWhite), isEmpty, reason: 'pick: $found');
            // The message with Undo after the pick.
            await tester.tap(find.byKey(const Key('pickPlaceButton')));
            await tester.pumpAndSettle();
            found = _coloursUnder(tester.element(find.byType(SnackBar)));
            expect(found, isNotEmpty);
            expect(found.where(_isWhite), isEmpty, reason: 'move: $found');
          });

          testWidgets('night_cleared_panel_has_no_white', (tester) async {
            await app(tester);
            api.clearMobTrack = MobClearTrackDto.notYet;
            await raiseQuiet(
              tester,
              _state(
                suspendedRoute: 'Harbour run',
                marks: [_mark(1), _mark(2, pos: null)],
                targetId: 'm1',
              ),
            );
            await holdClear(tester);
            await tester.tap(find.text('Clear'));
            await tester.pumpAndSettle();
            final panel = find.byKey(const Key('mobClearedPanel'));
            expect(panel, findsOneWidget);
            expect(find.text('Resume Harbour run?'), findsOneWidget);
            expect(find.text('Track not saved yet'), findsOneWidget);
            final found = _coloursUnder(tester.element(panel));
            expect(found, isNotEmpty);
            expect(found.where(_isWhite), isEmpty, reason: '$found');
          });

          testWidgets('night_anchor_screen_row_and_strip_have_no_white', (
            tester,
          ) async {
            api.boat = true;
            api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
            api.anchor = const AnchorStateDto(
              kind: AnchorStateKind.watching,
              isAlarm: false,
              distanceM: 5,
              bearingDeg: 0,
            );
            await app(tester, bearings: BearingMode.both);
            api.emitAnchor(
              const AnchorStateDto(
                kind: AnchorStateKind.dragging,
                isAlarm: true,
                distanceM: 87,
              ),
            );
            await raise(tester, _state(saveError: 'disk full'));
            // With the anchor alarm up, Silence leaves the MOB screen for it.
            await tester.tap(silence);
            await tester.pump(const Duration(milliseconds: 100));
            expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
            expect(strip, findsOneWidget);
            var found = _coloursUnder(
              tester.element(find.byKey(const Key('alarmScreen'))),
            );
            expect(found, isNotEmpty);
            expect(found.where(_isWhite), isEmpty, reason: 'alarm: $found');
            found = [
              ..._coloursUnder(tester.element(strip)),
              ..._coloursUnder(
                tester.element(
                  find.byKey(const Key('mobButton')).hitTestable(),
                ),
              ),
            ];
            expect(found.where(_isWhite), isEmpty, reason: 'strip: $found');
          });
        }
      });
    }
  }

  // Everything the cleared panel can say at once, on a small phone.
  for (final run in [_Run.comfortable, _Run.compact]) {
    group('cleared panel at 360x640 (${run.name})', () {
      setUpAll(loadRoboto);

      testWidgets('track_skipped_and_route_fit', (tester) async {
        const view = Size(360, 640);
        await pumpApp(tester, run, view: view);
        api.clearMobTrack = MobClearTrackDto.notYet;
        await raiseQuiet(
          tester,
          _state(
            suspendedRoute: 'Harbour run',
            marks: [_mark(1), _mark(2, pos: null)],
            targetId: 'm1',
          ),
        );
        // On a phone Clear MOB can be below the fold of the column.
        await tester.ensureVisible(clearHold);
        await tester.pump();
        await holdClear(tester);
        await tester.tap(find.text('Clear'));
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        for (final f in [
          find.text('MOB cleared'),
          find.text('Track not saved yet'),
          find.text('MOB 2 had no position and was not saved.'),
          find.text('Resume Harbour run?'),
          find.byKey(const Key('resumeRouteButton')),
          find.byKey(const Key('notNowButton')),
        ]) {
          expect(f, findsOneWidget);
          await tester.ensureVisible(f);
          await tester.pump();
          final r = tester.getRect(f);
          expect(r.left, greaterThanOrEqualTo(0), reason: '$f $r');
          expect(r.right, lessThanOrEqualTo(view.width), reason: '$f $r');
          expect(r.bottom, lessThanOrEqualTo(view.height), reason: '$f $r');
        }
      });
    });
  }

  // After Clear MOB: the next man overboard can be marked at once, and an old
  // report never covers a new one.
  for (final run in [_Run.comfortable, _Run.compact]) {
    for (final view in const [Size(360, 640), Size(1280, 800)]) {
      group('after clear (${run.name}, ${view.width.toInt()})', () {
        setUpAll(loadRoboto);

        final panel = find.byKey(const Key('mobClearedPanel'));
        final button = find.byKey(const Key('mobButton'));
        final inPanel = find.descendant(of: panel, matching: button);

        /// Clear a MOB with everything the panel can say, up to the dialog's
        /// answer. Returns where the MOB screen had its button.
        Future<Rect> clear(WidgetTester tester) async {
          api.clearMobTrack = MobClearTrackDto.saved;
          await pumpApp(tester, run, view: view);
          await raiseQuiet(
            tester,
            _state(
              suspendedRoute: 'Harbour run',
              marks: [_mark(1), _mark(2, pos: null)],
              targetId: 'm1',
            ),
          );
          final at = tester.getRect(inScreen(button));
          await tester.ensureVisible(clearHold);
          await tester.pump();
          await holdClear(tester);
          await tester.tap(find.text('Clear'));
          await tester.pump(const Duration(milliseconds: 100));
          await tester.pump(const Duration(milliseconds: 300));
          return at;
        }

        Future<void> pressKey(WidgetTester tester) async {
          await tester.sendKeyEvent(LogicalKeyboardKey.pause);
          await tester.pump(const Duration(milliseconds: 100));
        }

        /// The new MOB, silenced, on to the chart: no old report there.
        Future<void> chartShowsNoReport(WidgetTester tester) async {
          expect(screen, findsOneWidget);
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 300));
          expect(api.mob.active, isTrue);
          expect(strip, findsOneWidget);
          expect(panel, findsNothing);
          expect(find.text('MOB cleared'), findsNothing);
        }

        testWidgets('panel_has_the_mob_button_in_its_place', (tester) async {
          final at = await clear(tester);
          expect(panel, findsOneWidget);
          expect(inPanel, findsOneWidget);
          expect(tester.getRect(inPanel), at);
          expect(inPanel.hitTestable(), findsOneWidget);
          api.mobCalls.clear();
          final g = await tester.startGesture(tester.getCenter(inPanel));
          await tester.pump(mobHoldDuration);
          await g.up();
          await tester.pump(const Duration(milliseconds: 300));
          expect(api.mobCalls, ['markMob']);
          expect(panel, findsNothing);
          await chartShowsNoReport(tester);
        });

        testWidgets('report_does_not_come_back_over_a_new_mob', (tester) async {
          await clear(tester);
          expect(panel, findsOneWidget);
          await pressKey(tester);
          expect(panel, findsNothing);
          await chartShowsNoReport(tester);
        });

        testWidgets('report_after_the_inactive_event_still_shows', (
          tester,
        ) async {
          api = _LateClearApi();
          await clear(tester);
          expect(screen, findsNothing);
          expect(panel, findsNothing, reason: 'not answered yet');
          await tester.pump(const Duration(milliseconds: 600));
          expect(panel, findsOneWidget);
          expect(find.text('Resume Harbour run?'), findsOneWidget);
        });

        testWidgets('report_that_arrives_during_a_new_mob_is_dropped', (
          tester,
        ) async {
          api = _LateClearApi();
          await clear(tester);
          await pressKey(tester);
          await tester.pump(const Duration(milliseconds: 600));
          await chartShowsNoReport(tester);
        });

        testWidgets('panel_fits_at_200_percent_text', (tester) async {
          tester.platformDispatcher.textScaleFactorTestValue = 2;
          addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
          final at = await clear(tester);
          expect(tester.takeException(), isNull);
          expect(panel, findsOneWidget);
          expect(tester.getRect(inPanel), at);
          for (final f in [
            find.text('Track saved'),
            find.text('MOB 2 had no position and was not saved.'),
            find.byKey(const Key('notNowButton')),
          ]) {
            await tester.ensureVisible(f);
            await tester.pump();
            expect(f.hitTestable(), findsOneWidget);
            expect(tester.takeException(), isNull);
          }
          // The button did not scroll away.
          expect(tester.getRect(inPanel), at);
          expect(inPanel.hitTestable(), findsOneWidget);
        });
      });
    }
  }

  // The tap floor of a size: 48 px in Comfortable, 40 px in Compact.
  // G and H: real sizes, nothing hides.
  for (final (label, view, run) in [
    ('phone_comfortable_360x640', const Size(360, 640), _Run.comfortable),
    ('laptop_compact_1280x720', const Size(1280, 720), _Run.compact),
  ]) {
    group('never hides ($label)', () {
      // The test font (Ahem) is a square per letter, about twice as wide as
      // real text: with it a notice takes twice the lines. These tests are
      // about real sizes, so they use the font the app really uses.
      setUpAll(loadRoboto);

      Rect screenRect() => Offset.zero & view;

      void expectOnScreen(WidgetTester tester, Finder f, String what) {
        expect(f, findsOneWidget, reason: what);
        final r = tester.getRect(f);
        expect(screenRect().contains(r.topLeft), isTrue, reason: '$what $r');
        expect(
          r.bottomRight.dx <= view.width + 0.01 &&
              r.bottomRight.dy <= view.height + 0.01,
          isTrue,
          reason: '$what $r',
        );
      }

      testWidgets('never_hides_at_phone_and_laptop_sizes', (tester) async {
        api.boat = true;
        api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
        api.anchor = const AnchorStateDto(
          kind: AnchorStateKind.watching,
          isAlarm: false,
          distanceM: 12,
          bearingDeg: 90,
        );
        player.failPlay = StateError('no audio device');
        await pumpApp(tester, run, bearings: BearingMode.both, view: view);
        api.setSimulator(
          const SimConfigDto(start: _boat, sogKn: 6, cogDeg: 250),
        );
        api.mobRestoreErrorText = 'the saved MOB is unreadable';
        await raise(
          tester,
          _state(
            saveError: 'disk full',
            restored: true,
            simulatorNote: true,
            marks: [
              _mark(1, simulated: true, filledLateS: 120),
              _mark(2, pos: null, lastKnown: _markPos, lastKnownAgeS: 360),
            ],
            targetId: 'm2',
            noGuidance: true,
            causes: const [
              MobCauseDto(kind: MobCauseKind.stateLost, acknowledged: false),
              MobCauseDto(
                kind: MobCauseKind.gpsLost,
                acknowledged: false,
                sinceMs: 1,
              ),
            ],
          ),
        );
        // No tick for a while: the monitor is lost.
        await tester.pump(mobSilenceLimit + const Duration(seconds: 1));
        expect(tester.takeException(), isNull);
        // The screen while it sounds: Silence is 56 and on screen, so is the
        // MOB button, and nothing else is there to tap.
        expectOnScreen(tester, silence, 'silence');
        expect(tester.getSize(silence).height, 56);
        expect(chart, findsNothing);
        expectOnScreen(
          tester,
          find.byKey(const Key('mobButton')).hitTestable(),
          'mob button',
        );
        expect(
          tester
              .getRect(find.byKey(const Key('mobButton')).hitTestable())
              .overlaps(tester.getRect(silence)),
          isFalse,
        );
        // Silenced: Chart is pinned and on screen, a failed press shows.
        await tester.tap(silence);
        await tester.pump(const Duration(milliseconds: 100));
        api.markMobError = StateError('engine gone');
        await tester.sendKeyEvent(LogicalKeyboardKey.pause);
        await tester.pump(const Duration(milliseconds: 100));
        expect(tester.takeException(), isNull);
        expectOnScreen(tester, chart, 'chart button');
        expect(
          tester
              .getRect(find.byKey(const Key('mobButton')).hitTestable())
              .overlaps(tester.getRect(chart)),
          isFalse,
        );
        // The strip.
        await tester.tap(chart);
        await tester.pump(const Duration(milliseconds: 100));
        expect(tester.takeException(), isNull);
        expectOnScreen(tester, strip, 'strip');
        expectOnScreen(
          tester,
          find.byKey(const Key('mobButton')).hitTestable(),
          'mob button',
        );
        expect(find.byKey(const Key('mobError')), findsOneWidget);
        expect(strip.hitTestable(), findsOneWidget);
        // The anchor alarm screen: Stop and the MOB button.
        api.emitAnchor(
          const AnchorStateDto(
            kind: AnchorStateKind.dragging,
            isAlarm: true,
            distanceM: 87,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        expect(tester.takeException(), isNull);
        final stop = find.byKey(const Key('stopAlarmButton'));
        expectOnScreen(tester, stop, 'stop');
        expectOnScreen(
          tester,
          find.byKey(const Key('mobButton')).hitTestable(),
          'mob button',
        );
        expect(
          tester
              .getRect(find.byKey(const Key('mobButton')).hitTestable())
              .overlaps(tester.getRect(stop)),
          isFalse,
        );
        expectOnScreen(tester, strip, 'strip over the alarm screen');
      });

      // ---- Fix round 2 ----

      /// Everything a finger can press, and every instrument number, that
      /// is on screen and not the MOB button (or around it).
      void expectButtonOverlapsNothing(WidgetTester tester, String where) {
        final mobButton = find.byKey(const Key('mobButton')).hitTestable();
        expect(mobButton, findsOneWidget, reason: where);
        final b = tester.getRect(mobButton);
        expect(
          screenRect().contains(b.topLeft) &&
              b.right <= view.width + 0.01 &&
              b.bottom <= view.height + 0.01,
          isTrue,
          reason: '$where: on screen $b',
        );
        final size = DhruvaSizes.of(tester.element(mobButton));
        expect(b.shortestSide, greaterThanOrEqualTo(size.mobButton));
        final targets = find.byWidgetPredicate(
          (w) =>
              w is ButtonStyleButton ||
              w is FloatingActionButton ||
              w is InkResponse ||
              w is Switch ||
              w is Checkbox ||
              w is TextField ||
              w is PopupMenuButton ||
              (w.key is ValueKey<String> &&
                  const {
                    'mobClearButton',
                    'mobSilenceButton',
                    'mobChartButton',
                  }.contains((w.key! as ValueKey<String>).value)) ||
              (w is Text && (w.style?.fontSize ?? 0) >= 40),
        );
        for (final e in targets.evaluate()) {
          // Part of the button itself, or a wrapper around it.
          final mine = find.descendant(
            of: find.byElementPredicate((x) => x == e),
            matching: find.byKey(const Key('mobButton')),
          );
          final inside = find.descendant(
            of: find.byKey(const Key('mobButton')),
            matching: find.byElementPredicate((x) => x == e),
          );
          if (mine.evaluate().isNotEmpty || inside.evaluate().isNotEmpty) {
            continue;
          }
          final box = e.renderObject;
          if (box is! RenderBox || !box.attached || !box.hasSize) continue;
          final r = box.localToGlobal(Offset.zero) & box.size;
          if (!r.overlaps(b)) continue;
          // Under a barrier or a screen: nobody can press it, so the button
          // cannot be in its way. It counts only if some part of it outside
          // the button can be pressed.
          final samples = [
            r.center,
            r.topLeft + const Offset(3, 3),
            r.topRight + const Offset(-3, 3),
            r.bottomLeft + const Offset(3, -3),
            r.bottomRight + const Offset(-3, -3),
          ];
          final usable = samples.any(
            (o) =>
                !b.contains(o) &&
                tester.hitTestOnBinding(o).path.any((h) => h.target == box),
          );
          if (!usable) continue;
          // A full-width wrapper (the strip's own tap area) is not a
          // neighbour: only things the button would sit on top of count.
          if (r.width >= view.width - 1 && r.height >= view.height / 2) {
            continue;
          }
          fail('$where: the MOB button $b covers ${e.widget} at $r');
        }
      }

      testWidgets('mob_button_overlaps_nothing', (tester) async {
        api.boat = true;
        api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
        api.anchor = const AnchorStateDto(
          kind: AnchorStateKind.watching,
          isAlarm: false,
          distanceM: 5,
          bearingDeg: 0,
        );
        await pumpApp(tester, run, view: view, bearings: BearingMode.both);
        api.emitFix(
          const PositionFixDto(
            pos: _boat,
            timeMs: 1,
            source: FixSourceDto.device,
            sogKn: 6.2,
            cogDeg: 45,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        expectButtonOverlapsNothing(tester, 'chart');
        // Folded instruments: the fold button is the one to keep clear.
        if (run == _Run.compact) {
          await tester.tap(find.byKey(const Key('instrumentsFoldButton')));
          await tester.pump(const Duration(milliseconds: 400));
          expectButtonOverlapsNothing(tester, 'chart, folded');
          await tester.tap(find.byKey(const Key('instrumentsFolded')));
          await tester.pump(const Duration(milliseconds: 400));
        }
        // A modal sheet on a narrow window. A wide one has the menu in the
        // sidebar: its MOB is the one to keep clear (the first check above
        // already did), then a sheet from the Charts row.
        if (find.byKey(const Key('menuButton')).evaluate().isNotEmpty) {
          await tester.tap(find.byKey(const Key('menuButton')));
          await tester.pumpAndSettle();
          expectButtonOverlapsNothing(tester, 'menu sheet');
        } else {
          await tester.tap(find.byKey(const Key('menuPlace_charts')));
          await tester.pumpAndSettle();
          expectButtonOverlapsNothing(tester, 'charts sheet in the sidebar');
          // The sheet is in the sidebar now: ‹ closes it.
          await tester.tap(find.byKey(const Key('backButton')));
          await tester.pumpAndSettle();
        }
        // A pushed page.
        await tester.tap(find.text('Settings'));
        await tester.pumpAndSettle();
        expectButtonOverlapsNothing(tester, 'settings page');
        await tester.tap(find.byKey(const Key('backButton')));
        await tester.pumpAndSettle();
        // The MOB screen, with a second mark pending.
        await raise(
          tester,
          _state(marks: [_mark(1), _mark(2, pos: null)], targetId: 'm2'),
        );
        expectButtonOverlapsNothing(tester, 'MOB screen');
        // The anchor alarm screen.
        api.emitAnchor(
          const AnchorStateDto(
            kind: AnchorStateKind.dragging,
            isAlarm: true,
            distanceM: 87,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
        expectButtonOverlapsNothing(tester, 'anchor alarm screen');
      });

      final tapFloor = run == _Run.comfortable ? 48.0 : 40.0;

      /// Every urgent line on, with a failed press, a lost monitor, a sound
      /// error, an unsaved MOB, a lost GPS and a lost saved state.
      Future<void> everyUrgentLine(
        WidgetTester tester,
        Size view, {
        bool pageMayOverflow = false,
        bool asLinux = false,
        ColourModeDto mode = ColourModeDto.day,
      }) async {
        player.failPlay = StateError('no audio device');
        await pumpApp(
          tester,
          run,
          mode: mode,
          bearings: BearingMode.both,
          view: view,
          asLinux: asLinux,
        );
        api.mobRestoreErrorText = 'the saved MOB is unreadable';
        await raise(
          tester,
          _state(
            saveError: 'disk full',
            restored: true,
            simulatorNote: true,
            marks: [
              _mark(1, simulated: true, filledLateS: 120),
              _mark(2, pos: null, lastKnown: _markPos, lastKnownAgeS: 360),
            ],
            targetId: 'm2',
            noGuidance: true,
            causes: const [
              MobCauseDto(kind: MobCauseKind.stateLost, acknowledged: false),
              MobCauseDto(
                kind: MobCauseKind.gpsLost,
                acknowledged: false,
                sinceMs: 1,
              ),
            ],
          ),
        );
        await tester.pump(mobSilenceLimit + const Duration(seconds: 1));
        // Silence, then Chart. The strip is worst-case with the alarm still
        // sounding (no new cause, so the screen stays shrunk), and a press
        // that failed on the chart.
        await tester.tap(silence);
        await tester.pump(const Duration(milliseconds: 100));
        await tester.tap(chart);
        await tester.pump(const Duration(milliseconds: 100));
        api.emitMob(_silenced(api.mob, sounding: true));
        await tester.pump(const Duration(milliseconds: 100));
        api.markMobError = StateError('engine gone');
        await tester.sendKeyEvent(LogicalKeyboardKey.pause);
        await tester.pump(const Duration(milliseconds: 100));
        final overflow = tester.takeException();
        if (!pageMayOverflow) expect(overflow, isNull);
      }

      /// Every urgent line and the numbers are wholly inside the strip and
      /// the screen, the urgent lines above the numbers.
      void expectSafetyLinesVisible(WidgetTester tester, Size view) {
        final box = tester.getRect(strip);
        // MOB 2 has no position: its time, "No position" and Place mark.
        final label = tester.getRect(inStrip(find.text('MOB 2, time')));
        expect(inStrip(find.text('No position')), findsOneWidget);
        expect(inStrip(find.text('—')), findsNothing);
        final figures = tester.getRect(
          find.byKey(const Key('mobStripFigures')),
        );
        final lines = <(String, Finder)>[
          ('press error', find.byKey(const Key('mobError'))),
          (
            'monitor lost',
            inStrip(
              find.text(
                "MOB NOT MONITORED — Dhruva's engine stopped sending updates. Restart Dhruva.",
              ),
            ),
          ),
          ('sound error', inStrip(find.text('NO ALARM SOUND. Stay on watch.'))),
          (
            'not saved',
            inStrip(find.text('MOB NOT SAVED — will be lost if Dhruva closes')),
          ),
          ('gps lost', inStrip(find.text('GPS LOST. Old position.'))),
        ];
        for (final (what, f) in lines) {
          expect(f, findsOneWidget, reason: what);
          final r = tester.getRect(f);
          expect(
            r.top >= box.top - 0.01 && r.bottom <= box.bottom + 0.01,
            isTrue,
            reason: '$what $r is not wholly inside the strip $box',
          );
          expect(r.bottom, lessThanOrEqualTo(label.top + 0.01), reason: what);
        }
        // Nothing urgent, and not the numbers, sits in a scroll area.
        for (final (what, f) in [
          ...lines,
          ('figures', find.byKey(const Key('mobStripFigures'))),
        ]) {
          expect(
            find.ancestor(of: f, matching: find.byType(Scrollable)),
            findsNothing,
            reason: '$what is inside a scroll area',
          );
        }
        // "Place mark" is fixed, whole, pressable, at the floor.
        final place = find.byKey(const Key('mobStripPlaceButton'));
        expect(place, findsOneWidget);
        expect(
          find.ancestor(of: place, matching: find.byType(Scrollable)),
          findsNothing,
        );
        final pr = tester.getRect(place);
        expect(
          pr.top >= box.top - 0.01 && pr.bottom <= box.bottom + 0.01,
          isTrue,
          reason: 'the place button $pr is not wholly inside the strip $box',
        );
        expect(pr.height, greaterThanOrEqualTo(tapFloor));
        // It is in the numbers' own row, or on the next one.
        expect(pr.top, greaterThanOrEqualTo(label.top - 0.01));
        expect(place.hitTestable(), findsOneWidget);
        for (final (what, r) in [('label', label), ('figures', figures)]) {
          expect(
            r.top >= box.top - 0.01 && r.bottom <= box.bottom + 0.01,
            isTrue,
            reason: 'the $what $r is not wholly inside the strip $box',
          );
        }
        expect(
          box.bottom,
          lessThanOrEqualTo(view.height),
          reason: 'the strip $box does not fit the screen $view',
        );
      }

      testWidgets('strip_urgent_lines_come_first_and_stay_visible', (
        tester,
      ) async {
        await everyUrgentLine(tester, view);
        expectSafetyLinesVisible(tester, view);
      });

      testWidgets('strip_safety_lines_and_numbers_fit_at_320x480', (
        tester,
      ) async {
        const small = Size(320, 480);
        // The chart page's own monitor-lost strip needs room too; at this
        // size 320 x 480 is not a supported size with every strip on, so
        // only the MOB strip is checked here (see the design doc).
        await everyUrgentLine(tester, small, pageMayOverflow: true);
        expectSafetyLinesVisible(tester, small);
      });

      /// The anchor watch on, the simulator on and every MOB line on, on a
      /// small screen: each strip is painted whole and inside the screen.
      Future<void> allStripsUp(
        WidgetTester tester,
        Size small, {
        bool asLinux = false,
        ColourModeDto mode = ColourModeDto.day,
      }) async {
        api.boat = true;
        api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
        api.anchor = const AnchorStateDto(
          kind: AnchorStateKind.watching,
          isAlarm: false,
          distanceM: 5,
          bearingDeg: 0,
        );
        await everyUrgentLine(tester, small, asLinux: asLinux, mode: mode);
        api.setSimulator(
          const SimConfigDto(start: _boat, sogKn: 6, cogDeg: 250),
        );
        await tester.pump(const Duration(milliseconds: 100));
      }

      // The smallest supported screen with every strip on is 360 x 640
      // (portrait). Measured in the test font, Comfortable / Compact, in px:
      // MOB strip 273 / 260, SIMULATOR banner 23 / 23, monitor-lost 72 / 72,
      // anchor strip 59 / 59, instrument strip 164 / 81, anchor Stop 56 / 56
      // (its floor). The chart page keeps 28 px (Comfortable) or 124 px
      // (Compact), and the MOB button stays hit-testable.
      for (final asLinux in [false, true]) {
        final where = asLinux ? 'as_linux' : 'as_is';
        testWidgets('every_strip_fits_together_at_360x640_$where', (
          tester,
        ) async {
          const phone = Size(360, 640);
          await allStripsUp(tester, phone, asLinux: asLinux);
          api.emitAnchor(
            const AnchorStateDto(
              kind: AnchorStateKind.dragging,
              isAlarm: true,
              distanceM: 87,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          // The anchor events end too: the monitor-lost strip joins the rest.
          unawaited(api.close());
          await tester.pump(const Duration(milliseconds: 100));
          expect(tester.takeException(), isNull);
          expectSafetyLinesVisible(tester, phone);
          final screenBox = Offset.zero & phone;
          bool inside(Rect r) =>
              screenBox.contains(r.topLeft) &&
              screenBox.contains(r.bottomRight - const Offset(0.1, 0.1));
          // The strips stacked on the chart page, top to bottom.
          final stack = <(String, Rect)>[
            ('mob strip', tester.getRect(strip)),
            ('simulator', tester.getRect(find.byType(SimulatorBanner).first)),
            (
              'monitor lost',
              tester.getRect(
                find
                    .ancestor(
                      of: find.byKey(const Key('monitorLost')),
                      matching: find.byType(Material),
                    )
                    .first,
              ),
            ),
            (
              'anchor strip',
              tester.getRect(find.byKey(const Key('anchorStrip'))),
            ),
          ];
          for (final (what, r) in stack) {
            expect(inside(r), isTrue, reason: '$what $r is off the $phone');
          }
          for (var i = 0; i < stack.length; i++) {
            for (var j = i + 1; j < stack.length; j++) {
              expect(
                stack[i].$2.overlaps(stack[j].$2),
                isFalse,
                reason: '${stack[i].$1} overlaps ${stack[j].$1}',
              );
            }
          }
          // Every tappable strip is at least the floor.
          expect(
            tester.getSize(find.byKey(const Key('anchorStrip'))).height,
            greaterThanOrEqualTo(tapFloor),
          );
          expect(tester.getSize(strip).height, greaterThanOrEqualTo(tapFloor));
          final stop = find.byKey(const Key('stopAlarmButton'));
          expect(stop, findsOneWidget);
          expect(inside(tester.getRect(stop)), isTrue);
          expect(tester.getSize(stop).height, greaterThanOrEqualTo(56));
          expect(stop.hitTestable(), findsOneWidget);
          expect(find.byKey(const Key('monitorLost')), findsOneWidget);
          expect(find.byKey(const Key('anchorStrip')), findsOneWidget);
          // The page's banner and the alarm screen's own: both are there,
          // with their text, whole and on the screen.
          expect(find.byType(SimulatorBanner), findsNWidgets(2));
          expect(find.text('SIMULATOR — not real GPS'), findsNWidgets(2));
          for (final b in find.byType(SimulatorBanner).evaluate()) {
            expect(
              inside(tester.getRect(find.byElementPredicate((x) => x == b))),
              isTrue,
            );
          }
          expect(
            find.byKey(const Key('mobButton')).hitTestable(),
            findsOneWidget,
          );
        });

        // A phone on its side: the strips go in columns at the left of the
        // chart instead of across its top, so the chart keeps its height.
        // The MOB strip's column takes what room there is (see
        // sideMobWidth). With every urgent MOB line at once it needs about
        // 360 px, so 640 x 360 is checked with the lines a lost GPS brings
        // (and the place-by-hand button), and 900 x 360 with all of them.

        /// The anchor watch, the simulator and a MOB with a lost GPS, then
        /// the engine's events end (monitor lost).
        Future<void> landscapeStripsUp(
          WidgetTester tester,
          Size view, {
          bool everyMobLine = false,
          bool monitorLost = true,
          ColourModeDto mode = ColourModeDto.day,
        }) async {
          if (everyMobLine) {
            await allStripsUp(tester, view, asLinux: asLinux, mode: mode);
            if (monitorLost) {
              unawaited(api.close());
              await tester.pump(const Duration(milliseconds: 100));
            }
            // The "More below" cue shows on the frame after layout.
            await tester.pump();
          } else {
            await stripsBesideUp(
              tester,
              api,
              monitorLost: monitorLost,
              pump: () => pumpApp(
                tester,
                run,
                mode: mode,
                view: view,
                asLinux: asLinux,
              ),
            );
          }
        }

        /// Each of [items] is on the screen and never cut: whole in view,
        /// or in a scroll area that reaches all of it, with the "More
        /// below" cue showing while anything is below.
        void expectReachable(
          WidgetTester tester,
          Size view,
          List<(String, Finder)> items,
        ) {
          for (final (what, f) in items) {
            expect(f, findsOneWidget, reason: what);
            final r = tester.getRect(f);
            expect(r.left, greaterThanOrEqualTo(-0.01), reason: '$what $r');
            expect(
              r.right,
              lessThanOrEqualTo(view.width + 0.01),
              reason: '$what $r',
            );
            final scroll = find.ancestor(
              of: f,
              matching: find.byType(Scrollable),
            );
            if (scroll.evaluate().isEmpty) {
              expect(
                r.top >= -0.01 && r.bottom <= view.height + 0.01,
                isTrue,
                reason: '$what $r is off the $view',
              );
              continue;
            }
            final port = tester.getRect(scroll.first);
            final pos = tester.state<ScrollableState>(scroll.first).position;
            expect(
              port.top >= -0.01 && port.bottom <= view.height + 0.01,
              isTrue,
              reason: 'the scroll area $port of $what is off the $view',
            );
            // Every part of it can be scrolled into view.
            expect(
              r.top,
              greaterThanOrEqualTo(port.top - pos.extentBefore - 0.5),
              reason: '$what $r is cut at the top of $port',
            );
            expect(
              r.bottom,
              lessThanOrEqualTo(port.bottom + pos.extentAfter + 0.5),
              reason: '$what $r is cut at the bottom of $port',
            );
            if (r.bottom > port.bottom + 0.5) {
              final cue = find.descendant(
                of: find
                    .ancestor(
                      of: scroll.first,
                      matching: find.byType(ScrollWithCue),
                    )
                    .first,
                matching: find.byKey(const Key('moreBelowCue')),
              );
              expect(
                cue,
                findsOneWidget,
                reason: '$what is below, with no cue',
              );
            }
          }
        }

        /// Beside the pages the MOB numbers and the place button are
        /// pinned: whole, in view and never in a scroll area.
        void expectMobPinned(WidgetTester tester, Size view) {
          final box = tester.getRect(strip);
          for (final k in ['mobStripFigures', 'mobStripPlaceButton']) {
            final f = find.byKey(Key(k));
            if (k == 'mobStripPlaceButton' && f.evaluate().isEmpty) continue;
            expect(f, findsOneWidget, reason: k);
            expect(
              find.ancestor(of: f, matching: find.byType(Scrollable)),
              findsNothing,
              reason: '$k scrolls',
            );
            final r = tester.getRect(f);
            expect(
              r.top >= box.top - 0.01 &&
                  r.bottom <= box.bottom + 0.01 &&
                  r.bottom <= view.height + 0.01,
              isTrue,
              reason: '$k $r is not whole in the strip $box',
            );
          }
        }

        /// The strips are whole, on the screen, apart and left of the
        /// chart. With the monitor lost the anchor alarm screen covers the
        /// chart; without, the chart's strip and MOB button are pressable.
        void expectStripsBeside(
          WidgetTester tester,
          Size view, {
          bool monitorLost = true,
        }) {
          final screenBox = Offset.zero & view;
          bool inside(Rect r) =>
              screenBox.contains(r.topLeft) &&
              screenBox.contains(r.bottomRight - const Offset(0.1, 0.1));
          final chartRect = tester.getRect(find.byType(FlutterMap));
          final strips = <(String, Rect)>[
            ('mob strip', tester.getRect(strip)),
            (
              'simulator',
              tester.getRect(
                find.descendant(
                  of: find.byType(ChartScreen),
                  matching: find.byType(SimulatorBanner),
                ),
              ),
            ),
            if (monitorLost)
              (
                'monitor lost',
                tester.getRect(
                  find
                      .ancestor(
                        of: find.byKey(const Key('monitorLost')),
                        matching: find.byType(Material),
                      )
                      .first,
                ),
              ),
            (
              'anchor strip',
              tester.getRect(find.byKey(const Key('anchorStrip'))),
            ),
          ];
          for (final (what, r) in strips) {
            expect(
              r.right,
              lessThanOrEqualTo(chartRect.left + 0.01),
              reason: '$what $r is not beside the chart $chartRect',
            );
          }
          expectReachable(tester, view, [
            ('mob strip', strip),
            (
              'simulator',
              find.descendant(
                of: find.byType(ChartScreen),
                matching: find.byType(SimulatorBanner),
              ),
            ),
            if (monitorLost)
              (
                'monitor lost',
                find
                    .ancestor(
                      of: find.byKey(const Key('monitorLost')),
                      matching: find.byType(Material),
                    )
                    .first,
              ),
            ('anchor strip', find.byKey(const Key('anchorStrip'))),
          ]);
          // The chart reaches the top: no strip eats its height.
          expect(chartRect.top, lessThanOrEqualTo(0.01));
          expectMobPinned(tester, view);
          final anchor = find.byKey(const Key('anchorStrip'));
          expect(tester.getSize(anchor).height, greaterThanOrEqualTo(tapFloor));
          expect(tester.getSize(strip).height, greaterThanOrEqualTo(tapFloor));
          expect(strip.hitTestable(), findsOneWidget);
          if (!monitorLost) {
            expect(anchor.hitTestable(), findsOneWidget);
            final mobButton = find.byKey(const Key('mobButton'));
            expect(mobButton.hitTestable(), findsOneWidget);
            final r = tester.getRect(mobButton);
            expect(inside(r), isTrue, reason: 'MOB button $r');
            expect(r.left, greaterThanOrEqualTo(chartRect.left));
          }
        }

        for (final view in const [Size(640, 360), Size(900, 360)]) {
          final at = '${view.width.toInt()}x${view.height.toInt()}';
          for (final mode in ColourModeDto.values) {
            testWidgets(
              'strips_go_beside_the_chart_at_${at}_${mode.name}_$where',
              (tester) async {
                await landscapeStripsUp(tester, view, mode: mode);
                expect(tester.takeException(), isNull);
                expectStripsBeside(tester, view);
                // Place by hand is whole and pressable.
                final place = find.byKey(const Key('mobStripPlaceButton'));
                expect(place.hitTestable(), findsOneWidget);
                expect(
                  tester.getSize(place).height,
                  greaterThanOrEqualTo(tapFloor),
                );
              },
            );
          }

          testWidgets('chart_stays_usable_beside_the_strips_at_${at}_$where', (
            tester,
          ) async {
            await landscapeStripsUp(tester, view, monitorLost: false);
            expect(tester.takeException(), isNull);
            expectStripsBeside(tester, view, monitorLost: false);
          });

          testWidgets('anchor_alarm_stop_stays_whole_at_${at}_$where', (
            tester,
          ) async {
            await landscapeStripsUp(
              tester,
              view,
              everyMobLine: view.width >= 900,
              monitorLost: false,
            );
            api.emitAnchor(
              const AnchorStateDto(
                kind: AnchorStateKind.dragging,
                isAlarm: true,
                distanceM: 87,
              ),
            );
            await tester.pump(const Duration(milliseconds: 100));
            expect(tester.takeException(), isNull);
            final stop = find.byKey(const Key('stopAlarmButton'));
            expect(stop, findsOneWidget);
            final r = tester.getRect(stop);
            expect(
              r.left >= 0 &&
                  r.top >= 0 &&
                  r.right <= view.width + 0.01 &&
                  r.bottom <= view.height + 0.01,
              isTrue,
              reason: 'Stop $r is off the $view',
            );
            expect(r.height, greaterThanOrEqualTo(56));
            expect(stop.hitTestable(), findsOneWidget);
            expect(tester.getRect(strip).right, lessThanOrEqualTo(r.left));
            expect(
              find.byKey(const Key('mobButton')).hitTestable(),
              findsOneWidget,
            );
          });
        }

        /// The chart page's rarer strips: a lost device GPS, saved depths
        /// that could not be read, then either a failed anchor restore or
        /// a sound that may still be on (three failed stops and Close
        /// anyway, done on a tall screen where Close is in view), then the
        /// simulator and a MOB with a lost GPS, on [view]. [only] keeps one
        /// of them (with the simulator and the MOB).
        Future<List<String>> problemStripsUp(
          WidgetTester tester,
          Size view, {
          required bool restoreFailed,
          String? only,
          bool withMob = true,
        }) async {
          bool want(String k) => only == null || only == k;
          final gpsOff = ValueNotifier<GpsOff?>(
            want('gpsOffBanner') ? GpsOff.locationOff : null,
          );
          addTearDown(gpsOff.dispose);
          api.boat = true;
          api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
          api.anchor = const AnchorStateDto(
            kind: AnchorStateKind.watching,
            isAlarm: false,
            distanceM: 5,
            bearingDeg: 0,
          );
          final keys = [
            if (want('gpsOffBanner')) 'gpsOffBanner',
            if (want('s52RestoreStrip')) 's52RestoreStrip',
            if (restoreFailed && want('restoreErrorBanner'))
              'restoreErrorBanner',
            if (!restoreFailed && want('soundMayBeOnStrip'))
              'soundMayBeOnStrip',
          ];
          if (keys.contains('restoreErrorBanner')) {
            api.restoreError = 'the saved anchor watch is unreadable';
          }
          if (keys.contains('s52RestoreStrip')) {
            api.s52RestoreErrorText = 'stored S-52 settings are unreadable';
          }
          await pumpApp(
            tester,
            run,
            view: const Size(800, 1200),
            asLinux: asLinux,
            gpsOff: gpsOff,
          );
          if (keys.contains('soundMayBeOnStrip')) {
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
          }
          // The MOB's own stop works: only the anchor's sound may be on.
          player.failStop = null;
          api.setSimulator(
            const SimConfigDto(start: _boat, sogKn: 6, cogDeg: 250),
          );
          if (withMob) {
            await raise(
              tester,
              _state(
                marks: [
                  _mark(2, pos: null, lastKnown: _markPos, lastKnownAgeS: 60),
                ],
                targetId: 'm2',
                noGuidance: true,
                causes: const [
                  MobCauseDto(
                    kind: MobCauseKind.gpsLost,
                    acknowledged: false,
                    sinceMs: 1,
                  ),
                ],
              ),
            );
            await toChart(tester);
          }
          await tester.pump(const Duration(milliseconds: 100));
          tester.view.physicalSize = view;
          await tester.pump(const Duration(milliseconds: 100));
          // The "More below" cue shows on the frame after layout.
          await tester.pump();
          return keys;
        }

        /// The strips named by [keys], the simulator and the MOB strip are
        /// whole, on the screen, apart and left of the chart, which keeps
        /// at least the chart floor; the MOB button is pressable.
        void expectProblemStripsBeside(
          WidgetTester tester,
          Size view,
          List<String> keys, {
          bool withMob = true,
        }) {
          expect(find.byKey(const Key('alarmScreen')), findsNothing);
          final screenBox = Offset.zero & view;
          bool inside(Rect r) =>
              screenBox.contains(r.topLeft) &&
              screenBox.contains(r.bottomRight - const Offset(0.1, 0.1));
          final chartRect = tester.getRect(find.byType(FlutterMap));
          final strips = <(String, Rect)>[
            if (withMob) ('mob strip', tester.getRect(strip)),
            for (final k in keys) (k, tester.getRect(find.byKey(Key(k)))),
            (
              'simulator',
              tester.getRect(
                find.descendant(
                  of: find.byType(ChartScreen),
                  matching: find.byType(SimulatorBanner),
                ),
              ),
            ),
          ];
          for (final (what, r) in strips) {
            expect(
              r.right,
              lessThanOrEqualTo(chartRect.left + 0.01),
              reason: '$what $r is not beside the chart $chartRect',
            );
          }
          expectReachable(tester, view, [
            if (withMob) ('mob strip', strip),
            for (final k in keys) (k, find.byKey(Key(k))),
            (
              'simulator',
              find.descendant(
                of: find.byType(ChartScreen),
                matching: find.byType(SimulatorBanner),
              ),
            ),
          ]);
          if (withMob) expectMobPinned(tester, view);
          final sizes = DhruvaSizes.of(tester.element(find.byType(FlutterMap)));
          expect(chartRect.width, greaterThanOrEqualTo(sizes.sideChartFloor));
          final mobButton = find.byKey(const Key('mobButton'));
          expect(mobButton.hitTestable(), findsOneWidget);
          expect(inside(tester.getRect(mobButton)), isTrue);
        }

        // One of the chart page's rarer strips at a time, with the
        // simulator, with and without a MOB: each is in view, or (where
        // the column is too short) reached by scrolling with the cue.
        for (final view in const [Size(640, 360), Size(900, 360)]) {
          final at = '${view.width.toInt()}x${view.height.toInt()}';
          for (final (only, restoreFailed, withMob) in const [
            ('gpsOffBanner', false, true),
            ('s52RestoreStrip', false, true),
            ('restoreErrorBanner', true, true),
            ('soundMayBeOnStrip', false, true),
            ('restoreErrorBanner', true, false),
            ('soundMayBeOnStrip', false, false),
          ]) {
            final mob = withMob ? 'with_mob' : 'no_mob';
            testWidgets(
              '${only}_fits_beside_the_chart_at_${at}_${mob}_$where',
              (tester) async {
                final keys = await problemStripsUp(
                  tester,
                  view,
                  restoreFailed: restoreFailed,
                  only: only,
                  withMob: withMob,
                );
                expect(keys, [only]);
                expect(tester.takeException(), isNull);
                expectProblemStripsBeside(tester, view, keys, withMob: withMob);
              },
            );
          }
        }

        // All of them at once, with a MOB.
        for (final view in const [Size(640, 360), Size(900, 360)]) {
          final at = '${view.width.toInt()}x${view.height.toInt()}';
          for (final restoreFailed in [false, true]) {
            final story = restoreFailed ? 'restore_failed' : 'sound_may_be_on';
            testWidgets('every_chart_strip_fits_at_${at}_${story}_$where', (
              tester,
            ) async {
              final keys = await problemStripsUp(
                tester,
                view,
                restoreFailed: restoreFailed,
              );
              expect(keys, hasLength(3));
              expect(tester.takeException(), isNull);
              expectProblemStripsBeside(tester, view, keys);
            });
          }
        }

        // The issue's own set: every urgent MOB line, the simulator, the
        // anchor watch and a lost monitor (which sounds the anchor alarm).
        // At 640 x 360 the MOB column is too short for every urgent line:
        // the numbers stay pinned and the rest scrolls, with the cue.
        for (final view in const [Size(640, 360), Size(900, 360)]) {
          final at = '${view.width.toInt()}x${view.height.toInt()}';
          testWidgets('every_mob_line_fits_beside_the_chart_at_${at}_$where', (
            tester,
          ) async {
            await landscapeStripsUp(tester, view, everyMobLine: true);
            expect(tester.takeException(), isNull);
            expectStripsBeside(tester, view);
            // Every urgent MOB line can be reached.
            expectReachable(tester, view, [
              ('press error', find.byKey(const Key('mobError'))),
              for (final t in [
                "MOB NOT MONITORED — Dhruva's engine stopped sending updates. Restart Dhruva.",
                'MOB NOT SAVED — will be lost if Dhruva closes',
                'GPS LOST. Old position.',
              ])
                (t, find.descendant(of: strip, matching: find.text(t))),
              (
                'sound error',
                find.descendant(
                  of: strip,
                  matching: find.text('NO ALARM SOUND. Stay on watch.'),
                ),
              ),
            ]);
            // Where the lines scroll, the numbers stay put: the cue scrolls
            // the lines under them.
            final cue = find.descendant(
              of: strip,
              matching: find.byKey(const Key('moreBelowCue')),
            );
            if (view.width < 900) expect(cue, findsOneWidget);
            if (cue.evaluate().isNotEmpty) {
              final figures = find.byKey(const Key('mobStripFigures'));
              final before = tester.getRect(figures);
              final pos = tester
                  .state<ScrollableState>(
                    find
                        .descendant(
                          of: strip,
                          matching: find.byType(Scrollable),
                        )
                        .first,
                  )
                  .position;
              expect(pos.pixels, 0);
              await tester.tap(cue);
              await tester.pump();
              await tester.pump(const Duration(milliseconds: 300));
              expect(pos.pixels, greaterThan(0));
              expect(tester.getRect(figures), before);
              expectMobPinned(tester, view);
            }
            final stop = find.byKey(const Key('stopAlarmButton'));
            expect(tester.getSize(stop).height, greaterThanOrEqualTo(56));
            expect(stop.hitTestable(), findsOneWidget);
            expect(
              find.byKey(const Key('mobButton')).hitTestable(),
              findsOneWidget,
            );
          });
        }

        // A sheet over the chart leaves the strip column in view.
        for (final view in const [Size(640, 360), Size(900, 360)]) {
          final at = '${view.width.toInt()}x${view.height.toInt()}';
          testWidgets('menu_sheet_leaves_the_strips_in_view_at_${at}_$where', (
            tester,
          ) async {
            await landscapeStripsUp(tester, view, monitorLost: false);
            await tester.tap(find.byKey(const Key('menuButton')));
            await tester.pumpAndSettle();
            final sheet = find.byKey(const Key('sheetBesideStrips'));
            expect(sheet, findsOneWidget);
            final sheetRect = tester.getRect(sheet);
            for (final f in [
              find.byKey(const Key('anchorStrip')),
              find.descendant(
                of: find.byType(ChartScreen),
                matching: find.byType(SimulatorBanner),
              ),
            ]) {
              final r = tester.getRect(f);
              expect(
                r.overlaps(sheetRect),
                isFalse,
                reason: 'the sheet $sheetRect covers $r',
              );
            }
            expect(
              find
                  .descendant(
                    of: sheet,
                    matching: find.byKey(const Key('mobButton')),
                  )
                  .hitTestable(),
              findsOneWidget,
            );
            expect(find.text('Marks').hitTestable(), findsOneWidget);
          });
        }

        // Turning the phone keeps the chart: the map is not rebuilt.
        testWidgets('turning_the_phone_keeps_the_chart_$where', (tester) async {
          await landscapeStripsUp(tester, const Size(360, 640));
          final before = tester.state(find.byType(FlutterMap));
          tester.view.physicalSize = const Size(640, 360);
          await tester.pump(const Duration(milliseconds: 100));
          expect(tester.takeException(), isNull);
          expect(find.byKey(const Key('sideStrips')), findsOneWidget);
          expect(tester.state(find.byType(FlutterMap)), same(before));
          tester.view.physicalSize = const Size(360, 640);
          await tester.pump(const Duration(milliseconds: 100));
          expect(find.byKey(const Key('sideStrips')), findsNothing);
          expect(tester.state(find.byType(FlutterMap)), same(before));
        });

        // The anchor strip is a tap target: compact type never shrinks it.
        for (final size in const [Size(1000, 640), Size(360, 640)]) {
          testWidgets(
            'anchor_strip_keeps_the_tap_floor_${size.width.toInt()}x640_$where',
            (tester) async {
              api.boat = true;
              api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
              api.anchor = const AnchorStateDto(
                kind: AnchorStateKind.watching,
                isAlarm: false,
                distanceM: 12,
                bearingDeg: 90,
              );
              await pumpApp(tester, run, view: size, asLinux: asLinux);
              final anchor = find.byKey(const Key('anchorStrip'));
              expect(anchor, findsOneWidget);
              expect(
                tester.getSize(anchor).height,
                greaterThanOrEqualTo(tapFloor),
              );
            },
          );
        }

        // GPS lost: "Place mark by hand" is whole, pressable and at the floor.
        testWidgets('place_by_hand_keeps_the_floor_at_360x640_$where', (
          tester,
        ) async {
          const phone = Size(360, 640);
          await pumpApp(tester, run, view: phone, asLinux: asLinux);
          await raise(
            tester,
            _state(
              marks: [
                _mark(2, pos: null, lastKnown: _markPos, lastKnownAgeS: 60),
              ],
              targetId: 'm2',
              noGuidance: true,
              causes: const [
                MobCauseDto(
                  kind: MobCauseKind.gpsLost,
                  acknowledged: false,
                  sinceMs: 1,
                ),
              ],
            ),
          );
          await toChart(tester);
          await tester.pump(const Duration(milliseconds: 100));
          final place = find.byKey(const Key('mobStripPlaceButton'));
          expect(place, findsOneWidget);
          final box = tester.getRect(strip);
          final r = tester.getRect(place);
          expect(r.bottom, lessThanOrEqualTo(box.bottom + 0.01));
          expect(r.height, greaterThanOrEqualTo(tapFloor));
          expect(place.hitTestable(), findsOneWidget);
          expect(
            find.ancestor(of: place, matching: find.byType(Scrollable)),
            findsNothing,
          );
        });
      }

      // The floor wins over a desktop's compact density: Comfortable is 48 px
      // on every platform.
      if (run == _Run.comfortable) {
        testWidgets('mob_screen_buttons_keep_48_in_comfortable_as_linux', (
          tester,
        ) async {
          await pumpApp(tester, run, asLinux: true);
          await raiseQuiet(
            tester,
            _state(
              marks: [
                _mark(1),
                _mark(2, pos: null, lastKnown: _markPos, lastKnownAgeS: 60),
              ],
              targetId: 'm2',
              noGuidance: true,
            ),
          );
          final place = find.byKey(const Key('mobPlaceButton'));
          expect(place, findsOneWidget);
          expect(tester.getSize(place).height, greaterThanOrEqualTo(48));
          final targets = find.byWidgetPredicate(
            (w) =>
                w.key is ValueKey &&
                '${(w.key as ValueKey).value}'.startsWith('mobTarget_'),
          );
          expect(targets, findsWidgets);
          for (final t in targets.evaluate()) {
            expect(
              tester.getSize(find.byElementPredicate((e) => e == t)).height,
              greaterThanOrEqualTo(48),
            );
          }
        });
      }

      testWidgets('strip_numbers_stay_visible_at_360x640', (tester) async {
        const phone = Size(360, 640);
        await everyUrgentLine(tester, phone);
        expectSafetyLinesVisible(tester, phone);
      });

      testWidgets('clear_stays_apart_from_chart_when_scrolled_to_the_end', (
        tester,
      ) async {
        await pumpApp(tester, run, view: view, bearings: BearingMode.both);
        // Silenced: Clear and Chart are on the screen (neither shows while
        // it sounds).
        await raiseQuiet(tester, _state(marks: [_mark(1), _mark(2)]));
        final position = tester
            .state<ScrollableState>(
              find.descendant(
                of: find.byKey(const Key('mobBody')),
                matching: find.byType(Scrollable),
              ),
            )
            .position;
        for (var i = 0; i < 5; i++) {
          position.jumpTo(position.maxScrollExtent);
          await tester.pump(const Duration(milliseconds: 100));
        }
        final c = tester.getRect(clearHold);
        final s = tester.getRect(chart);
        final sizes = DhruvaSizes.of(tester.element(screen));
        // A large window keeps Clear in the body, far above Chart. Else
        // they are pinned side by side, or one over the other.
        final large = isLargeWindow(tester.element(screen));
        final apart = math.max(s.top - c.bottom, s.left - c.right);
        expect(
          apart,
          greaterThanOrEqualTo(large ? 48 : sizes.gapLarge - 0.01),
          reason: '$c $s',
        );
      });
    });
  }
}
