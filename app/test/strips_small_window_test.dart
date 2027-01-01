// SPDX-License-Identifier: GPL-3.0-or-later

// Issue #59: on a small window (400 x 500, 360 x 640, 640 x 360) every
// safety strip, at its tallest and with several up at once, is whole when
// scrolled to, with its buttons at full size and not under the "More below"
// cue. The MOB strip stays pinned above them.

import 'dart:io';
import 'dart:math' as math;

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_screen.dart' show AnchorStrip;
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

const _broken = DataStoreErrorDto(
  message:
      'Marks, routes and tracks could not be opened: file is not a database. '
      'The file has not been changed.',
  canStartNew: true,
  cause: DataStoreCauseDto.damaged,
);

/// [_activeMob] after Silence and Chart, still sounding: the strip's tallest.
final _stillSoundingMob = MobStateDto(
  active: _activeMob.active,
  marks: _activeMob.marks,
  targetId: _activeMob.targetId,
  guidance: _activeMob.guidance,
  causes: [MobCauseDto(kind: MobCauseKind.press, acknowledged: true)],
  sounding: true,
  elapsedS: _activeMob.elapsedS,
  tickSeq: _activeMob.tickSeq + 1,
  restored: _activeMob.restored,
  simulatorNote: _activeMob.simulatorNote,
);

const _activeMob = MobStateDto(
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

/// Which strips to bring up.
enum _Set { armed, restored }

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  for (final set in _Set.values) {
    for (final density in UiDensity.values) {
      for (final linux in [false, true]) {
        for (final scale in const [1.0, 1.3]) {
          for (final view in const [
            Size(400, 500),
            Size(360, 640),
            Size(640, 360),
          ]) {
            testWidgets('strips_whole_${set.name}_${density.name}'
                '${linux ? '_as_linux' : ''}_x$scale'
                '_${view.width.toInt()}x'
                '${view.height.toInt()}', (tester) async {
              tester.platformDispatcher.textScaleFactorTestValue = scale;
              addTearDown(tester.platformDispatcher.clearAllTestValues);
              if (linux) {
                debugDefaultTargetPlatformOverride = TargetPlatform.linux;
                addTearDown(() => debugDefaultTargetPlatformOverride = null);
              }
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
              if (set == _Set.restored) {
                // Following a route adds cells to the instruments.
                api.follow = const FollowStatusDto(
                  nextIndex: 1,
                  nextName: 'WP2',
                  dtwNm: 1.5,
                  btwDeg: 90,
                  xteNm: 0.1,
                  finished: false,
                );
                api.restoreError =
                    'The saved anchor could not be read: the file is damaged.';
                // And the follow line, with the route's name and Stop.
                _follow(api);
              }
              tester.view.physicalSize = const Size(800, 1200);
              tester.view.devicePixelRatio = 1;
              addTearDown(tester.view.reset);
              await tester.pumpWidget(
                DhruvaApp(
                  api: api,
                  gpsOff: gps,
                  alarmService: FakeAlarmService(),
                  alarmPlayer: player,
                  initialInstrumentsFolded: false,
                  initialBearings: BearingMode.both,
                  initialSize: density == UiDensity.compact
                      ? UiSize.compact
                      : UiSize.comfortable,
                ),
              );
              await tester.pump(const Duration(milliseconds: 100));
              if (set == _Set.armed) {
                api.boat = true;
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
              }
              // The MOB's own stop works: only the anchor's sound may be on.
              player.failStop = null;
              gps.value = GpsOff.locationOff;
              api.setDataStoreError(_broken);
              api.emitMob(_activeMob);
              await tester.pump(const Duration(milliseconds: 100));
              // The alarm sounds: Silence first, then Chart.
              await tester.tap(find.byKey(const Key('mobSilenceButton')));
              await tester.pump(const Duration(milliseconds: 100));
              await tester.tap(find.byKey(const Key('mobChartButton')));
              // The strips are worst-case with the MOB still sounding: the
              // engine says so again, with the cause already seen, so the
              // screen stays shrunk.
              api.emitMob(_stillSoundingMob);
              await tester.pump(const Duration(milliseconds: 100));
              tester.view.physicalSize = view;
              if (!linux && view.width < view.height) {
                // Android's status bar and 3-button navigation bar.
                tester.view.padding = const FakeViewPadding(
                  top: 24,
                  bottom: 48,
                );
                tester.view.viewPadding = const FakeViewPadding(
                  top: 24,
                  bottom: 48,
                );
              }
              await tester.pumpAndSettle();
              await tester.pump();
              expect(tester.takeException(), isNull);

              final beside = view.width > view.height;
              final column = find.byKey(
                Key(beside ? 'sideStrips' : 'topStrips'),
              );
              expect(column, findsOneWidget);
              final port = tester.getRect(column);
              expect(port.bottom, lessThanOrEqualTo(view.height + 0.5));

              final strips = <Finder>[
                find.byKey(const Key('gpsOffBanner')),
                find.byKey(const Key('s52RestoreStrip')),
                find.byKey(const Key('dataStoreStrip')),
                if (set == _Set.armed) ...[
                  find.byKey(const Key('soundMayBeOnStrip')),
                  find.byType(AnchorStrip),
                ] else
                  find.byKey(const Key('restoreErrorBanner')),
              ];
              final buttons = <Finder>[
                find.byKey(const Key('dataStoreStartNew')),
                if (set == _Set.armed)
                  find.byKey(const Key('soundMayBeOnStopButton'))
                else
                  find.byKey(const Key('dismissRestoreError')),
              ];
              for (final f in [...strips, ...buttons]) {
                expect(f, findsOneWidget);
              }
              final mob = find.byKey(const Key('mobStrip'));

              /// The top of the strips' own cue, if shown (the instruments and
              /// the MOB strip have their own).
              double? cueTop() {
                for (final c
                    in find.byKey(const Key('moreBelowCue')).evaluate()) {
                  final r = tester.getRect(find.byWidget(c.widget));
                  final across = r.left < port.right && r.right > port.left;
                  if (across &&
                      r.top >= port.top - 0.5 &&
                      r.bottom <= port.bottom + 0.5) {
                    return r.top;
                  }
                }
                return null;
              }

              final floor = density == UiDensity.comfortable ? 48.0 : 40.0;

              // Each strip, scrolled to the top of the port, is whole and
              // clear of the cue, unless it is taller than that room: then
              // it starts at the top and is read by scrolling.
              for (final f in strips) {
                await Scrollable.ensureVisible(
                  tester.element(f),
                  alignment: 0,
                  duration: Duration.zero,
                );
                await tester.pumpAndSettle();
                final r = tester.getRect(f);
                final limit = cueTop() ?? port.bottom;
                final fits = r.height <= limit - port.top + 0.5;
                if (fits) {
                  expect(
                    r.top,
                    greaterThanOrEqualTo(port.top - 0.5),
                    reason: '$f',
                  );
                  expect(
                    r.bottom,
                    lessThanOrEqualTo(limit + 0.5),
                    reason: '$f',
                  );
                } else {
                  expect(r.top, closeTo(port.top, 0.5), reason: '$f');
                }
              }

              // Each button is at full size, whole, in the port, and
              // tappable (not under the cue).
              for (final b in buttons) {
                await Scrollable.ensureVisible(
                  tester.element(b),
                  alignment: 0.3,
                  duration: Duration.zero,
                );
                await tester.pumpAndSettle();
                final r = tester.getRect(b);
                expect(r.height, greaterThanOrEqualTo(floor));
                expect(r.width, greaterThanOrEqualTo(floor));
                expect(
                  r.top,
                  greaterThanOrEqualTo(port.top - 0.5),
                  reason: '$b',
                );
                expect(
                  r.bottom,
                  lessThanOrEqualTo(port.bottom + 0.5),
                  reason: '$b',
                );
                expect(b.hitTestable(), findsOneWidget, reason: '$b');
              }

              // The instruments' SOG and COG (true and magnetic) are whole and
              // not covered, or else the strips took the room they need to
              // be whole: the strips win, never the other way round.
              final screen = Offset.zero & view;
              final inset = !linux && !beside ? 48.0 : 0.0;
              var instWhole = true;
              for (final k in ['sogValue', 'cogValue', 'cogValueMag']) {
                final f = find.byKey(Key(k));
                if (density == UiDensity.compact && k == 'cogValueMag') {
                  continue;
                }
                expect(f, findsOneWidget, reason: k);
                final r = tester.getRect(f);
                if (!screen.contains(r.topLeft) ||
                    r.bottom > view.height - inset + 0.5 ||
                    f.hitTestable().evaluate().isEmpty ||
                    r.top < (beside ? 0 : port.bottom) - 0.5) {
                  instWhole = false;
                }
              }
              var tallest = 0.0;
              for (final f in strips) {
                tallest = math.max(tallest, tester.getRect(f).height);
              }
              expect(
                instWhole || port.height <= tallest + 0.5,
                isTrue,
                reason:
                    'instruments cut (strips area ${port.height}, tallest strip '
                    '$tallest)',
              );

              // The MOB strip is pinned: whole, and not in the scroll area.
              final m = tester.getRect(mob);
              expect(m.top, greaterThanOrEqualTo(0));
              expect(m.bottom, lessThanOrEqualTo(view.height + 0.5));
              if (!beside) expect(m.bottom, lessThanOrEqualTo(port.top + 0.5));
              expect(tester.takeException(), isNull);
            });
          }
        }
      }
    }
  }

  testWidgets('turning the phone keeps the chart page\'s state', (
    tester,
  ) async {
    api.boat = true;
    api.setDataStoreError(_broken);
    tester.view.physicalSize = const Size(400, 500);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
        initialInstrumentsFolded: false,
      ),
    );
    await tester.pumpAndSettle();
    ScaffoldState page() => tester.state<ScaffoldState>(
      find
          .ancestor(
            of: find.byKey(const Key('menuButton')),
            matching: find.byType(Scaffold),
          )
          .first,
    );
    final before = page();
    tester.view.physicalSize = const Size(640, 360);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('sideStrips')), findsOneWidget);
    expect(identical(page(), before), isTrue);
    tester.view.physicalSize = const Size(400, 500);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('topStrips')), findsOneWidget);
    expect(identical(page(), before), isTrue);
  });

  // The follow line with several safety strips: SOG and COG whole (or, on a
  // screen they do not fit, the strips win, as without the line), Stop
  // reached by scrolling at most.
  for (final density in UiDensity.values) {
    for (final linux in [false, true]) {
      for (final view in const [Size(360, 640), Size(640, 360)]) {
        testWidgets('follow_line_under_three_strips_${density.name}'
            '${linux ? '_as_linux' : ''}_${view.width.toInt()}x'
            '${view.height.toInt()}', (tester) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            addTearDown(() => debugDefaultTargetPlatformOverride = null);
          }
          final gps = ValueNotifier<GpsOff?>(GpsOff.locationOff);
          addTearDown(gps.dispose);
          api.s52RestoreErrorText = 'Saved depths could not be read.';
          api.restoreError = 'The saved anchor could not be read.';
          _follow(api);
          tester.view.physicalSize = view;
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            DhruvaApp(
              api: api,
              gpsOff: gps,
              alarmService: FakeAlarmService(),
              alarmPlayer: FakeAlarmPlayer(),
              initialInstrumentsFolded: false,
              initialSize: density == UiDensity.compact
                  ? UiSize.compact
                  : UiSize.comfortable,
            ),
          );
          await tester.pumpAndSettle();
          expect(tester.takeException(), isNull);
          final beside = view.width > view.height;
          // Following on its side, the strips are across the chart's part.
          final port = tester.getRect(find.byKey(const Key('topStrips')));
          var tallest = 0.0;
          for (final f in [
            find.byKey(const Key('gpsOffBanner')),
            find.byKey(const Key('s52RestoreStrip')),
            find.byKey(const Key('restoreErrorBanner')),
          ]) {
            tallest = math.max(tallest, tester.getRect(f).height);
          }
          var whole = true;
          for (final k in ['sogValue', 'cogValue']) {
            final f = find.byKey(Key(k));
            if (tester.getRect(f).bottom > view.height + 0.5 ||
                f.hitTestable().evaluate().isEmpty) {
              whole = false;
            }
          }
          if (beside) {
            expect(whole || port.height <= tallest + 0.5, isTrue);
          } else {
            expect(whole, isTrue);
          }
          final stop = find.byKey(const Key('followStop'));
          await tester.ensureVisible(stop);
          await tester.pumpAndSettle();
          expect(stop.hitTestable(), findsOneWidget);
          expect(tester.takeException(), isNull);
        });
      }

      // With room for both, the line does not take the MOB button's.
      testWidgets('follow_line_leaves_mob_its_room_${density.name}'
          '${linux ? '_as_linux' : ''}', (tester) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        final gps = ValueNotifier<GpsOff?>(GpsOff.locationOff);
        addTearDown(gps.dispose);
        _follow(api);
        api.follow = const FollowStatusDto(
          nextIndex: 1,
          nextName: 'WP2',
          dtwNm: 1.5,
          btwDeg: 90,
          xteNm: 0.1,
          finished: false,
        );
        tester.view.physicalSize = const Size(360, 640);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          DhruvaApp(
            api: api,
            gpsOff: gps,
            initialInstrumentsFolded: false,
            initialBearings: BearingMode.both,
            initialSize: density == UiDensity.compact
                ? UiSize.compact
                : UiSize.comfortable,
          ),
        );
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('followStop')), findsOneWidget);
        expect(
          find.byKey(const Key('mobButton')).hitTestable(),
          findsOneWidget,
        );
        expect(tester.takeException(), isNull);
      });
    }
  }

  group('small phone', () {
    // The real font: the heights are what is tested.
    setUpAll(loadRoboto);

    // Three strips on a small phone and no follow status: the follow line
    // gives way, so the MOB button has the room it has with no route.
    for (final density in UiDensity.values) {
      for (final linux in [false, true]) {
        for (final scale in const [1.0, 1.3]) {
          for (final height in const [520.0, 560.0, 600.0]) {
            testWidgets('follow_line_gives_way_to_mob_${density.name}'
                '${linux ? '_as_linux' : ''}_x${scale}_360x${height.toInt()}', (
              tester,
            ) async {
              tester.platformDispatcher.textScaleFactorTestValue = scale;
              addTearDown(tester.platformDispatcher.clearAllTestValues);
              if (linux) {
                debugDefaultTargetPlatformOverride = TargetPlatform.linux;
                addTearDown(() => debugDefaultTargetPlatformOverride = null);
              }
              final gps = ValueNotifier<GpsOff?>(GpsOff.locationOff);
              addTearDown(gps.dispose);
              tester.view.physicalSize = Size(360, height);
              tester.view.devicePixelRatio = 1;
              addTearDown(tester.view.reset);
              final mob = find.byKey(const Key('mobButton'));

              Future<(Size?, bool)> run({required bool following}) async {
                api = FakeEngineApi();
                addTearDown(api.close);
                api.s52RestoreErrorText = 'Saved depths could not be read.';
                api.restoreError = 'The saved anchor could not be read.';
                if (following) _follow(api);
                await tester.pumpWidget(
                  DhruvaApp(
                    key: ValueKey(following),
                    api: api,
                    gpsOff: gps,
                    alarmService: FakeAlarmService(),
                    alarmPlayer: FakeAlarmPlayer(),
                    initialInstrumentsFolded: false,
                    initialSize: density == UiDensity.compact
                        ? UiSize.compact
                        : UiSize.comfortable,
                  ),
                );
                await tester.pumpAndSettle();
                await tester.pump();
                await tester.pumpAndSettle();
                expect(tester.takeException(), isNull);
                return (
                  mob.evaluate().isEmpty ? null : tester.getSize(mob),
                  mob.hitTestable().evaluate().isNotEmpty,
                );
              }

              final without = await run(following: false);
              expect(await run(following: true), without);
              // What is in view first is SOG and COG, whole.
              for (final k in ['sogValue', 'cogValue']) {
                final f = find.byKey(Key(k));
                expect(
                  tester.getRect(f).bottom,
                  lessThanOrEqualTo(height + 0.5),
                  reason: k,
                );
                expect(f.hitTestable(), findsOneWidget, reason: k);
              }
              // The line is still reached by scrolling.
              final stop = find.byKey(const Key('followStop'));
              await tester.ensureVisible(stop);
              await tester.pumpAndSettle();
              expect(stop.hitTestable(), findsOneWidget);
            });
          }
        }
      }
    }
  });
}

/// A followed route of two points.
void _follow(FakeEngineApi api) {
  api.routes['r1'] = const RouteDto(
    id: 'r1',
    name: 'Harbour',
    points: [
      WaypointDto(id: 'a', name: 'WP1', pos: LatLonDto(lat: 15, lon: 73.8)),
      WaypointDto(id: 'b', name: 'WP2', pos: LatLonDto(lat: 15.1, lon: 73.8)),
    ],
  );
  api.activeId = 'r1';
  api.activeNext = 1;
}
