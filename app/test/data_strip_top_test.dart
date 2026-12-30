// SPDX-License-Identifier: GPL-3.0-or-later

// Issue #50: with the safety strips across the top (narrow windows), the
// data-file strip is last and must still be reachable by scrolling.

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_screen.dart' show AnchorStrip;
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/widgets/data_store_strip.dart';
import 'package:flutter/foundation.dart';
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

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  for (final density in UiDensity.values) {
    for (final linux in [false, true]) {
      for (final view in const [Size(400, 500), Size(360, 640)]) {
        testWidgets('top_strips_reach_the_data_button_${density.name}'
            '${linux ? '_as_linux' : ''}_${view.width.toInt()}x'
            '${view.height.toInt()}', (tester) async {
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
              initialSize: density == UiDensity.compact
                  ? UiSize.compact
                  : UiSize.comfortable,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          // Arm, drag, fail the stop three times, close anyway: the anchor
          // strip and "sound may be on" show.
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
          tester.view.physicalSize = view;
          await tester.pumpAndSettle();
          await tester.pump();
          expect(tester.takeException(), isNull);

          final sound = find.byKey(const Key('soundMayBeOnStrip'));
          final gpsOff = find.byKey(const Key('gpsOffBanner'));
          final mob = find.byKey(const Key('mobStrip'));
          final data = find.byKey(const Key('dataStoreStrip'));
          final anchorStrip = find.byType(AnchorStrip);
          for (final f in [sound, gpsOff, mob, data, anchorStrip]) {
            expect(f, findsOneWidget);
          }
          final column = find.byKey(const Key('topStrips'));
          expect(column, findsOneWidget);
          final port = tester.getRect(column);
          expect(port.width, view.width);
          expect(port.bottom, lessThanOrEqualTo(view.height + 0.5));

          // Every safety strip is whole: full width, and not clipped when
          // scrolled to.
          for (final f in [sound, gpsOff, anchorStrip]) {
            await tester.ensureVisible(f);
            await tester.pumpAndSettle();
            final r = tester.getRect(f);
            expect(r.width, view.width);
            if (r.height <= port.height) {
              expect(r.top, greaterThanOrEqualTo(port.top - 0.5));
              expect(r.bottom, lessThanOrEqualTo(port.bottom + 0.5));
            } else {
              // Taller than the room: it starts in view and scrolls.
              expect(r.top, closeTo(port.top, 0.5));
            }
          }

          // The MOB strip sits above the pages, outside the scrolling
          // strips, and is whole on screen at once.
          final m = tester.getRect(mob);
          expect(m.width, view.width);
          expect(m.top, greaterThanOrEqualTo(0));
          expect(m.bottom, lessThanOrEqualTo(port.top + 0.5));

          // The data strip is last, and its button is reached by scrolling.
          final button = find.byKey(const Key('dataStoreStartNew'));
          await tester.ensureVisible(button);
          await tester.pumpAndSettle();
          final floor = density == UiDensity.comfortable ? 48.0 : 40.0;
          final b = tester.getRect(button);
          expect(b.height, greaterThanOrEqualTo(floor));
          expect(b.width, greaterThanOrEqualTo(floor));
          expect(b.top, greaterThanOrEqualTo(port.top - 0.5));
          expect(b.bottom, lessThanOrEqualTo(port.bottom + 0.5));
          expect(b.bottom, lessThanOrEqualTo(view.height + 0.5));
          await tester.tap(button);
          await tester.pumpAndSettle();
          expect(find.text(DataStoreStrip.questionTitle), findsOneWidget);
          await tester.tap(find.byKey(const Key('dataStoreConfirm')));
          await tester.pumpAndSettle();
          expect(api.startNewDataFileCalls, 1);
          expect(tester.takeException(), isNull);
        });
      }
    }
  }
}
