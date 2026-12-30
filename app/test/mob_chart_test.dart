// SPDX-License-Identifier: GPL-3.0-or-later

// Chart on the MOB screen shows who is searched for (#313), never while the
// crew is placing the mark, and closes the pages that hide the chart (#332),
// never a dialog.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

const _boat = LatLonDto(lat: 18.9, lon: 72.8);
const _one = LatLonDto(lat: 18.95, lon: 72.85);
const _two = LatLonDto(lat: 18.7, lon: 72.6);
const _away = LatLng(10, 60);

const _fix = PositionFixDto(pos: _boat, timeMs: 1, source: FixSourceDto.device);

MobMarkDto _mark(int n, {LatLonDto? pos, LatLonDto? lastKnown}) => MobMarkDto(
  id: 'mob-mark-$n',
  number: n,
  pressedAtMs: 1766000000000 + n,
  pos: pos,
  placedByHand: false,
  movedByHand: false,
  simulated: false,
  lastKnown: lastKnown,
  lastKnownAgeS: lastKnown == null ? null : 60,
);

MobStateDto _state(List<MobMarkDto> marks, {String? target}) => MobStateDto(
  active: true,
  marks: marks,
  targetId: target ?? marks.first.id,
  causes: const [MobCauseDto(kind: MobCauseKind.press, acknowledged: false)],
  sounding: true,
  elapsedS: 5,
  tickSeq: 1,
  restored: false,
  simulatorNote: false,
);

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi()..boat = true);
  tearDown(() => api.close());

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      for (final size in const [Size(360, 640), Size(1280, 800)]) {
        final where =
            '${ui.name}${linux ? '_linux' : ''}_${size.width.toInt()}x'
            '${size.height.toInt()}';

        Future<void> settle(WidgetTester tester) async {
          await tester.pump();
          for (var i = 0; i < 8; i++) {
            await tester.pump(const Duration(milliseconds: 100));
          }
        }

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

        MapCamera camera(WidgetTester tester) =>
            MapCamera.of(tester.element(find.byType(TileLayer).first));

        Future<void> moveTo(
          WidgetTester tester,
          LatLng at, [
          double zoom = 14,
        ]) async {
          tester
              .widget<FlutterMap>(find.byType(FlutterMap))
              .mapController!
              .move(at, zoom);
          await settle(tester);
        }

        /// Silence, then Chart, on the MOB screen.
        Future<void> toChart(WidgetTester tester, MobStateDto s) async {
          api.emitMob(s);
          await settle(tester);
          await tester.tap(find.byKey(const Key('mobSilenceButton')));
          await settle(tester);
          await tester.tap(find.byKey(const Key('mobChartButton')));
          await settle(tester);
        }

        void expectCentre(WidgetTester tester, double lat, double lon) {
          final c = camera(tester).center;
          expect(c.latitude, closeTo(lat, 1e-6));
          expect(c.longitude, closeTo(lon, 1e-6));
        }

        void expectAt(WidgetTester tester, LatLonDto at) =>
            expectCentre(tester, at.lat, at.lon);

        void done(WidgetTester tester) {
          expect(tester.takeException(), isNull);
          debugDefaultTargetPlatformOverride = null;
        }

        testWidgets('chart_dragged_far_comes_to_the_mark_$where', (
          tester,
        ) async {
          await pump(tester);
          await tester.drag(find.byType(FlutterMap), const Offset(80, 80));
          await settle(tester);
          await moveTo(tester, _away);
          await toChart(tester, _state([_mark(1, pos: _one)]));
          expectAt(tester, _one);
          expect(camera(tester).zoom, 14, reason: 'never zoomed out');
          done(tester);
        });

        testWidgets('it_stays_on_the_mark_after_a_new_fix_$where', (
          tester,
        ) async {
          await pump(tester);
          api.emitFix(_fix);
          await settle(tester);
          await toChart(tester, _state([_mark(1, pos: _one)]));
          expectAt(tester, _one);
          api.emitFix(_fix);
          await settle(tester);
          expectAt(tester, _one);
          done(tester);
        });

        testWidgets('the_target_of_two_$where', (tester) async {
          await pump(tester);
          await moveTo(tester, _away);
          await toChart(
            tester,
            _state([
              _mark(1, pos: _one),
              _mark(2, pos: _two),
            ], target: 'mob-mark-2'),
          );
          expectAt(tester, _two);
          done(tester);
        });

        testWidgets('pending_shows_the_last_known_place_$where', (
          tester,
        ) async {
          await pump(tester);
          api.emitFix(_fix);
          await settle(tester);
          await moveTo(tester, _away);
          await toChart(tester, _state([_mark(1, lastKnown: _one)]));
          expectAt(tester, _one);
          done(tester);
        });

        testWidgets('pending_shows_the_boat_without_one_$where', (
          tester,
        ) async {
          await pump(tester);
          api.emitFix(_fix);
          await settle(tester);
          await moveTo(tester, _away);
          await toChart(tester, _state([_mark(1)]));
          expectAt(tester, _boat);
          done(tester);
        });

        testWidgets('nothing_known_leaves_the_chart_$where', (tester) async {
          await pump(tester);
          await moveTo(tester, _away, 8);
          await toChart(tester, _state([_mark(1)]));
          expectCentre(tester, _away.latitude, _away.longitude);
          expect(camera(tester).zoom, 8);
          done(tester);
        });

        testWidgets('zoomed_out_comes_in_to_12_$where', (tester) async {
          await pump(tester);
          await moveTo(tester, _away, 5);
          await toChart(tester, _state([_mark(1, pos: _one)]));
          expectAt(tester, _one);
          expect(camera(tester).zoom, 12);
          done(tester);
        });

        testWidgets('chart_while_placing_keeps_the_cross_$where', (
          tester,
        ) async {
          await pump(tester);
          await toChart(tester, _state([_mark(1, lastKnown: _one)]));
          final place = find.byKey(const Key('mobStripPlaceButton'));
          await tester.ensureVisible(place);
          await settle(tester);
          await tester.tap(place);
          await settle(tester);
          await moveTo(tester, _away);
          // The strip opens the screen; Chart comes back.
          await tester.tap(find.byKey(const Key('mobStripFigures')));
          await settle(tester);
          await tester.tap(find.byKey(const Key('mobChartButton')));
          await settle(tester);
          expect(find.byKey(const Key('pickBar')), findsOneWidget);
          expectCentre(tester, _away.latitude, _away.longitude);
          done(tester);
        });

        // #332: a page open over the chart (on the sidebar's side when wide).
        final wide = size.width > 600;
        final settings = find.byKey(const Key('settingsPage'));

        Future<void> openSettings(WidgetTester tester) async {
          if (!wide) {
            await tester.tap(find.byKey(const Key('menuButton')));
            await settle(tester);
          }
          final row = find.byKey(const Key('menuPlace_settings'));
          await tester.ensureVisible(row);
          await settle(tester);
          await tester.tap(row);
          await settle(tester);
          expect(settings, findsOneWidget);
          // On the phone the page hides the chart.
          expect(find.byType(FlutterMap), wide ? findsOneWidget : findsNothing);
        }

        testWidgets('chart_from_a_page_shows_the_mark_$where', (tester) async {
          await pump(tester);
          await moveTo(tester, _away);
          await openSettings(tester);
          await toChart(tester, _state([_mark(1, pos: _one)]));
          expect(find.byKey(const Key('mobScreen')), findsNothing);
          expect(find.byType(FlutterMap), findsOneWidget);
          expectAt(tester, _one);
          expect(settings, wide ? findsOneWidget : findsNothing);
          done(tester);
        });

        if (!wide) {
          testWidgets('chart_from_two_pages_deep_shows_the_mark_$where', (
            tester,
          ) async {
            await pump(tester);
            await moveTo(tester, _away);
            await openSettings(tester);
            final row = find.byKey(const Key('settingsRow_charts'));
            await tester.ensureVisible(row);
            await settle(tester);
            await tester.tap(row);
            await settle(tester);
            expect(settings, findsNothing);
            await toChart(tester, _state([_mark(1, pos: _one)]));
            expect(find.byType(FlutterMap), findsOneWidget);
            expectAt(tester, _one);
            expect(
              find.byKey(const Key('settingsPage'), skipOffstage: false),
              findsNothing,
            );
            done(tester);
          });
        }

        testWidgets('chart_leaves_an_open_dialog_$where', (tester) async {
          await pump(tester);
          unawaited(
            showDialog<void>(
              context: tester.element(find.byType(FlutterMap)),
              builder: (_) => const AlertDialog(
                key: Key('someDialog'),
                title: Text('Delete something?'),
              ),
            ),
          );
          await settle(tester);
          await toChart(tester, _state([_mark(1, pos: _one)]));
          expect(find.byKey(const Key('mobScreen')), findsNothing);
          expect(find.byKey(const Key('someDialog')), findsOneWidget);
          done(tester);
        });

        // Silence also gives the MOB screen away when the anchor alarm is up:
        // that is not a press of Chart, and closes nothing.
        testWidgets('silence_under_the_anchor_alarm_keeps_the_page_$where', (
          tester,
        ) async {
          api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
          api.anchor = const AnchorStateDto(
            kind: AnchorStateKind.watching,
            isAlarm: false,
            distanceM: 5,
            bearingDeg: 0,
          );
          await pump(tester);
          await openSettings(tester);
          api.emitAnchor(
            const AnchorStateDto(
              kind: AnchorStateKind.dragging,
              isAlarm: true,
              distanceM: 87,
            ),
          );
          await settle(tester);
          api.emitMob(_state([_mark(1, pos: _one)]));
          await settle(tester);
          await tester.tap(find.byKey(const Key('mobSilenceButton')));
          await settle(tester);
          expect(find.byKey(const Key('mobScreen')), findsNothing);
          expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
          expect(settings, findsOneWidget);
          done(tester);
        });
      }
    }
  }
}
