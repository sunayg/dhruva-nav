// SPDX-License-Identifier: GPL-3.0-or-later

// Placing a MOB mark by hand: one tap on a panel under the chart, with Undo
// for 10 seconds. The red button stays and works.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_symbol.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/widgets/instrument_strip.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

const _boat = LatLonDto(lat: 18.9, lon: 72.8);
const _lastKnown = LatLonDto(lat: 18.95, lon: 72.85);
const _spot = LatLonDto(lat: 18.8, lon: 72.7);

const _fix = PositionFixDto(pos: _boat, timeMs: 1, source: FixSourceDto.device);

MobMarkDto _mark(int n, {LatLonDto? pos, LatLonDto? lastKnown}) => MobMarkDto(
  id: 'mob-mark-$n',
  number: n,
  pressedAtMs: 1766000000000,
  pos: pos,
  placedByHand: false,
  movedByHand: false,
  simulated: false,
  lastKnown: lastKnown,
  lastKnownAgeS: lastKnown == null ? null : 60,
);

MobStateDto _state(
  List<MobMarkDto> marks, {
  MobGuidanceDto? guidance,
  bool active = true,
}) => MobStateDto(
  active: active,
  marks: marks,
  targetId: marks.isEmpty ? null : marks.first.id,
  guidance: guidance,
  causes: const [],
  sounding: false,
  elapsedS: 700,
  tickSeq: 1,
  restored: false,
  simulatorNote: false,
);

final _mob = find.byKey(const Key('mobButton')).hitTestable();
final _panel = find.byKey(const Key('pickBar'));
final _place = find.byKey(const Key('pickPlaceButton'));
final _cancel = find.byKey(const Key('pickCancelButton'));
final _cross = find.byKey(const Key('pickCrosshair'));
final _undo = find.widgetWithText(TextButton, 'Undo');

Future<void> _settle(WidgetTester tester) async {
  await tester.pump();
  for (var i = 0; i < 8; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi()..boat = true);
  tearDown(() => api.close());

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      for (final size in const [
        Size(360, 640),
        Size(640, 360),
        Size(1280, 800),
      ]) {
        final where =
            '${ui.name}${linux ? '_linux' : ''}_${size.width.toInt()}x'
            '${size.height.toInt()}';

        Future<void> pump(WidgetTester tester) async {
          tester.view.devicePixelRatio = 1;
          tester.view.physicalSize = size;
          addTearDown(tester.view.reset);
          if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          await tester.pumpWidget(
            DhruvaApp(
              api: api,
              initialSize: ui,
              alarmService: FakeAlarmService(),
              alarmPlayer: FakeAlarmPlayer(),
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
        }

        Future<void> raise(WidgetTester tester, MobStateDto s) async {
          api.emitMob(s);
          await _settle(tester);
          final toChart = find.byKey(const Key('mobChartButton'));
          if (toChart.evaluate().isNotEmpty) {
            await tester.tap(toChart);
            await _settle(tester);
          }
        }

        /// Start placing from the MOB strip.
        Future<void> start(WidgetTester tester) async {
          final button = find.byKey(const Key('mobStripPlaceButton'));
          await tester.ensureVisible(button);
          await _settle(tester);
          await tester.tap(button);
          await _settle(tester);
          expect(_panel, findsOneWidget);
        }

        MapCamera camera(WidgetTester tester) =>
            MapCamera.of(tester.element(find.byType(TileLayer).first));

        void expectAt(LatLng c, LatLonDto at) {
          expect(c.latitude, closeTo(at.lat, 1e-6));
          expect(c.longitude, closeTo(at.lon, 1e-6));
        }

        Future<void> hold(WidgetTester tester, {bool ticking = false}) async {
          final g = await tester.startGesture(tester.getCenter(_mob));
          await tester.pump();
          if (ticking) {
            for (var i = 0; i < 12; i++) {
              api.tickMob();
              await tester.pump(const Duration(milliseconds: 100));
            }
          } else {
            await tester.pump(
              mobHoldDuration + const Duration(milliseconds: 100),
            );
          }
          await g.up();
          await _settle(tester);
        }

        /// Raise a MOB with one pending mark, start placing and put the
        /// cross on [_spot].
        Future<void> aim(WidgetTester tester) async {
          await pump(tester);
          await raise(tester, _state([_mark(1, lastKnown: _lastKnown)]));
          await start(tester);
          final map = tester.widget<FlutterMap>(find.byType(FlutterMap));
          map.mapController!.move(LatLng(_spot.lat, _spot.lon), 12);
          await _settle(tester);
        }

        testWidgets('starting_moves_the_chart_$where', (tester) async {
          await pump(tester);
          api.emitFix(_fix);
          await _settle(tester);
          await raise(tester, _state([_mark(1, lastKnown: _lastKnown)]));
          await start(tester);
          expectAt(camera(tester).center, _lastKnown);
          // It stays there: the chart no longer follows the boat.
          api.emitFix(_fix);
          await _settle(tester);
          expectAt(camera(tester).center, _lastKnown);
          await tester.tap(_cancel);
          await _settle(tester);
          expect(_panel, findsNothing);

          // With no last known place: the boat's last.
          await raise(tester, _state([_mark(1)]));
          await start(tester);
          expectAt(camera(tester).center, _boat);
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('the_panel_is_under_the_chart_$where', (tester) async {
          await pump(tester);
          await raise(tester, _state([_mark(1)]));
          final mob = tester.getRect(_mob);
          await start(tester);
          final chart = tester.getRect(find.byType(FlutterMap));
          final panel = tester.getRect(_panel);
          expect(panel.top, greaterThanOrEqualTo(chart.bottom - 0.1));
          expect(panel.bottom, lessThanOrEqualTo(size.height + 0.1));
          expect(find.byType(InstrumentStrip), findsNothing);
          expect(
            find.text('Drag the chart until the cross is where they went in.'),
            findsOneWidget,
          );
          expect(_place.hitTestable(), findsOneWidget);
          expect(_cancel.hitTestable(), findsOneWidget);
          expect(tester.getCenter(_cross).dx, closeTo(chart.center.dx, 0.6));
          expect(tester.getCenter(_cross).dy, closeTo(chart.center.dy, 0.6));
          // The red button keeps its place; the others step aside.
          expect(_mob, findsOneWidget);
          expect(tester.getRect(_mob), mob);
          expect(panel.overlaps(mob), isFalse);
          if (size.width < 1000) {
            for (final k in ['menuButton', 'centreButton', 'groupButton']) {
              expect(find.byKey(Key(k)), findsNothing, reason: k);
            }
          }
          await tester.tap(_cancel);
          await _settle(tester);
          expect(find.byType(InstrumentStrip), findsOneWidget);
          expect(tester.getRect(_mob), mob);
          expect(api.mobCalls, isEmpty);
          expect(tester.takeException(), isNull);
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('a_tap_puts_the_cross_there_$where', (tester) async {
          await aim(tester);
          final chart = tester.getRect(find.byType(FlutterMap));
          final at = chart.center + Offset(-chart.width / 6, chart.height / 6);
          final there = camera(tester).screenOffsetToLatLng(at - chart.topLeft);
          await tester.tapAt(at);
          await _settle(tester);
          expectAt(
            camera(tester).center,
            LatLonDto(lat: there.latitude, lon: there.longitude),
          );
          expect(_panel, findsOneWidget);
          await tester.longPressAt(at);
          await _settle(tester);
          expect(api.waypoints, isEmpty, reason: 'no mark dropped');
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('place_is_one_tap_with_undo_$where', (tester) async {
          await aim(tester);
          await tester.tap(_place);
          await _settle(tester);
          expect(find.byType(AlertDialog), findsNothing);
          expectAt(LatLng(api.movedMobTo!.lat, api.movedMobTo!.lon), _spot);
          expect(_panel, findsNothing);
          expect(find.text('MOB 1 placed'), findsOneWidget);
          expect(_undo.hitTestable(), findsOneWidget);
          final mob = tester.getRect(_mob);
          expect(
            tester.getRect(find.byType(SnackBar)).overlaps(mob) &&
                _surface(tester).overlaps(mob),
            isFalse,
            reason: 'the message covers MOB',
          );

          await tester.tap(_undo);
          await _settle(tester);
          expect(api.mobCalls, contains('undoMobMove'));
          expect(api.mob.marks.single.pos, isNull);
          // Placing goes on, the cross where it was.
          expect(_panel, findsOneWidget);
          expectAt(camera(tester).center, _spot);
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('undo_goes_after_10_seconds_$where', (tester) async {
          await aim(tester);
          await tester.tap(_place);
          await _settle(tester);
          await tester.pump(const Duration(seconds: 8));
          expect(_undo, findsOneWidget);
          await tester.pump(const Duration(seconds: 2));
          await _settle(tester);
          expect(_undo, findsNothing);
          debugDefaultTargetPlatformOverride = null;
        });

        for (final (what, act) in <(String, Future<void> Function())>[
          ('another_press', () async => api.markMob()),
          ('a_clear', () async => api.emitMob(_state([], active: false))),
          ('another_move', () async => api.moveMobMark('mob-mark-1', _boat)),
          (
            'a_clear_and_a_new_press',
            () async {
              await api.clearMob();
              api.emitMob(_state([_mark(1, pos: _spot)]));
              api.emitMob(_state([_mark(2, pos: _spot)]));
            },
          ),
        ]) {
          testWidgets('undo_goes_after_${what}_$where', (tester) async {
            await aim(tester);
            await tester.tap(_place);
            await _settle(tester);
            expect(_undo, findsOneWidget);
            await act();
            await _settle(tester);
            expect(_undo, findsNothing);
            expect(api.mobCalls, isNot(contains('undoMobMove')));
            debugDefaultTargetPlatformOverride = null;
          });
        }

        testWidgets('a_refused_place_says_why_$where', (tester) async {
          await aim(tester);
          api.moveMobMarkError = const BridgeError(
            kind: BridgeErrorKind.store,
            message: 'database is locked',
          );
          await tester.tap(_place);
          await _settle(tester);
          expect(
            find.textContaining('Could not move the mark: database is locked'),
            findsOneWidget,
          );
          expect(_undo, findsNothing);
          expect(_panel, findsOneWidget, reason: 'try again');
          expect(_mob, findsOneWidget);
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('a_refused_undo_says_why_$where', (tester) async {
          await aim(tester);
          await tester.tap(_place);
          await _settle(tester);
          api.undoMobMoveError = const BridgeError(
            kind: BridgeErrorKind.store,
            message: 'database is locked',
          );
          await tester.tap(_undo);
          await _settle(tester);
          expect(
            find.textContaining('Could not undo: database is locked'),
            findsOneWidget,
          );
          expect(_panel, findsNothing);
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('the_red_button_works_while_placing_$where', (
          tester,
        ) async {
          await aim(tester);
          await hold(tester, ticking: true);
          expect(api.mobCalls, contains('markMob'));
          expect(api.mob.marks, hasLength(2));
          expect(_panel, findsNothing);
          expect(_cross, findsNothing);
          expect(api.mobCalls, isNot(contains('moveMobMark')));
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('back_leaves_placing_$where', (tester) async {
          await aim(tester);
          await tester.binding.handlePopRoute();
          await _settle(tester);
          expect(_panel, findsNothing);
          expect(api.mobCalls, isEmpty);
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('old_mob_names_step_aside_$where', (tester) async {
          api.waypoints.addAll(const [
            WaypointDto(
              id: 'old',
              name: 'MOB 1 09:12Z',
              pos: LatLonDto(lat: 18.801, lon: 72.701),
              sym: 'mob',
            ),
            WaypointDto(
              id: 'fuel',
              name: 'Fuel berth',
              pos: LatLonDto(lat: 18.799, lon: 72.699),
              sym: 'fuel',
            ),
          ]);
          await pump(tester);
          await raise(tester, _state([_mark(1, lastKnown: _spot)]));
          final map = tester.widget<FlutterMap>(find.byType(FlutterMap));
          map.mapController!.move(LatLng(_spot.lat, _spot.lon), 14);
          await _settle(tester);
          expect(find.text('MOB 1 09:12Z'), findsOneWidget);
          final glyph = find.descendant(
            of: find.byKey(const Key('mark_old')),
            matching: find.byType(Icon),
          );
          // The pin's place against the chart: the panel resizes the chart.
          Offset pin() =>
              tester.getRect(glyph).topLeft -
              tester.getTopLeft(find.byType(FlutterMap)) -
              map.mapController!.camera.latLngToScreenOffset(
                const LatLng(18.801, 72.701),
              );
          final before = pin();
          await start(tester);
          map.mapController!.move(LatLng(_spot.lat, _spot.lon), 14);
          await _settle(tester);
          expect(find.text('MOB 1 09:12Z'), findsNothing);
          expect(find.byKey(const Key('mark_old')), findsOneWidget);
          // The box is shorter without the name; the pin is where it was.
          expect((pin() - before).distance, lessThan(0.5));
          expect(find.text('Fuel berth'), findsOneWidget);
          await tester.tap(_cancel);
          await _settle(tester);
          expect(find.text('MOB 1 09:12Z'), findsOneWidget);
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('the_live_mark_is_a_ring_with_its_label_$where', (
          tester,
        ) async {
          await pump(tester);
          Future<Offset> label(double boatLon) async {
            await raise(
              tester,
              _state(
                [_mark(1, pos: _spot)],
                guidance: MobGuidanceDto(
                  boat: LatLonDto(lat: _spot.lat, lon: boatLon),
                  distanceNm: 0.5,
                  bearingDeg: 90,
                ),
              ),
            );
            final map = tester.widget<FlutterMap>(find.byType(FlutterMap));
            map.mapController!.move(LatLng(_spot.lat, _spot.lon), 12);
            await _settle(tester);
            final mark = find.byKey(const Key('mobMark_mob-mark-1'));
            expect(
              find.descendant(
                of: mark,
                matching: find.byWidgetPredicate(
                  (w) => w is CustomPaint && w.painter is MobSymbolPainter,
                ),
              ),
              findsNothing,
            );
            expect(find.byKey(const Key('mobDot_mob-mark-1')), findsOneWidget);
            final text = find.descendant(
              of: find.byKey(const Key('mobLabel_mob-mark-1')),
              matching: find.text('MOB 1'),
            );
            return tester.getCenter(text) - tester.getCenter(mark);
          }

          expect((await label(_spot.lon - 0.01)).dx, greaterThan(0));
          expect((await label(_spot.lon + 0.01)).dx, lessThan(0));
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }
  }
}

/// What is painted of the message, not the margin round it.
Rect _surface(WidgetTester tester) => tester.getRect(
  find
      .descendant(of: find.byType(SnackBar), matching: find.byType(Material))
      .first,
);
