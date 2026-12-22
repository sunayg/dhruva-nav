// SPDX-License-Identifier: GPL-3.0-or-later

// Issue #65: the MOB strip beside the chart (a short, wide screen) must fit,
// or scroll without hiding anything, at text scale 1.3 and with the system's
// insets (status bar, navigation bar, notch): its numbers stay in view, and
// its Place-by-hand button is whole, full size and tappable.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_alarm.dart';
import 'fakes/fake_engine_api.dart';

/// Every urgent line a MOB can have, a target with no position (so Place by
/// hand shows) and the other notes.
const _mob = MobStateDto(
  active: true,
  marks: [
    MobMarkDto(
      id: 'm1',
      number: 1,
      pressedAtMs: 1766000000000,
      pos: null,
      placedByHand: false,
      movedByHand: false,
      simulated: true,
      lastKnown: LatLonDto(lat: 18.92, lon: 72.83),
      lastKnownAgeS: 60,
    ),
  ],
  targetId: 'm1',
  guidance: MobGuidanceDto(
    distanceNm: 0.42,
    bearingDeg: 247,
    bearingMagDeg: 251,
    boat: LatLonDto(lat: 18.9, lon: 72.8),
  ),
  causes: [
    MobCauseDto(kind: MobCauseKind.press, acknowledged: false),
    MobCauseDto(kind: MobCauseKind.gpsLost, acknowledged: false),
    MobCauseDto(kind: MobCauseKind.stateLost, acknowledged: false),
    MobCauseDto(kind: MobCauseKind.poorAccuracy, acknowledged: false),
  ],
  sounding: true,
  elapsedS: 125,
  tickSeq: 1,
  restored: true,
  simulatorNote: true,
);

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  for (final density in UiDensity.values) {
    for (final linux in [false, true]) {
      for (final scale in const [1.0, 1.3]) {
        for (final insets in [false, true]) {
          testWidgets('mob_strip_beside_${density.name}'
              '${linux ? '_as_linux' : ''}_x${scale}_'
              '${insets ? 'insets' : 'plain'}', (tester) async {
            tester.platformDispatcher.textScaleFactorTestValue = scale;
            addTearDown(tester.platformDispatcher.clearAllTestValues);
            if (linux) {
              debugDefaultTargetPlatformOverride = TargetPlatform.linux;
              addTearDown(() => debugDefaultTargetPlatformOverride = null);
            }
            api.boat = true;
            api.fix = const PositionFixDto(
              pos: LatLonDto(lat: 18.9, lon: 72.8),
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
                alarmService: FakeAlarmService(),
                alarmPlayer: FakeAlarmPlayer(),
                initialInstrumentsFolded: false,
                initialSize: density == UiDensity.compact
                    ? UiSize.compact
                    : UiSize.comfortable,
              ),
            );
            await tester.pump(const Duration(milliseconds: 100));
            api.emitMob(_mob);
            await tester.pump(const Duration(milliseconds: 100));
            await tester.tap(find.byKey(const Key('mobChartButton')));
            const view = Size(640, 360);
            tester.view.physicalSize = view;
            if (insets) {
              // Landscape on Android: status bar, a notch at the left and
              // the navigation bar at the right.
              const pad = FakeViewPadding(
                left: 40,
                top: 24,
                right: 48,
                bottom: 24,
              );
              tester.view.padding = pad;
              tester.view.viewPadding = pad;
            }
            await tester.pumpAndSettle();
            await tester.pump();
            expect(tester.takeException(), isNull);

            final strip = find.byKey(const Key('mobStrip'));
            expect(strip, findsOneWidget);
            final screen = Offset.zero & view;
            // The numbers are in view, at the top of the strip.
            final figures = tester.getRect(
              find.byKey(const Key('mobStripFigures')),
            );
            expect(
              screen.contains(figures.topLeft),
              isTrue,
              reason: '$figures',
            );
            expect(figures.top, lessThan(view.height / 2));
            // At rest the bearing, the first number, is whole in view and not
            // under the strip's own "More below" cue; the rest of the
            // numbers and the place button are reached by scrolling (below).
            final bearing = tester.getRect(
              find
                  .descendant(
                    of: find.byKey(const Key('mobStripFigures')),
                    matching: find.byType(Text),
                  )
                  .first,
            );
            expect(screen.contains(bearing.topLeft), isTrue);
            expect(screen.contains(bearing.bottomRight), isTrue);
            for (final c in find.byKey(const Key('moreBelowCue')).evaluate()) {
              final cr = tester.getRect(find.byWidget(c.widget));
              if (cr.overlaps(tester.getRect(strip))) {
                expect(bearing.bottom, lessThanOrEqualTo(cr.top + 0.5));
              }
            }

            // Place by hand: reached whole, full size, tappable.
            final place = find.byKey(const Key('mobStripPlaceButton'));
            expect(place, findsOneWidget);
            await tester.ensureVisible(place);
            await tester.pumpAndSettle();
            final r = tester.getRect(place);
            final floor = density == UiDensity.comfortable ? 48.0 : 40.0;
            expect(r.height, greaterThanOrEqualTo(floor));
            expect(screen.contains(r.topLeft), isTrue, reason: '$r');
            expect(r.bottom, lessThanOrEqualTo(view.height + 0.5));
            expect(place.hitTestable(), findsOneWidget);
            // The MOB button stays tappable: the instruments leave the chart
            // room for it.
            expect(
              find.byKey(const Key('mobButton')).hitTestable(),
              findsOneWidget,
            );
            expect(tester.takeException(), isNull);
          });
        }
      }
    }
  }
}
