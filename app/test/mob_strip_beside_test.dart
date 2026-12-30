// SPDX-License-Identifier: GPL-3.0-or-later

// Issue #65: the MOB strip beside the chart (a short, wide screen) must fit,
// or scroll without hiding anything, at text scale 1.3 and with the system's
// insets (status bar, navigation bar, notch): its numbers stay in view, and
// its Place-by-hand button is whole, full size and tappable.

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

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
            api.simulating.value = true;
            api.s52RestoreErrorText = 'Saved depths could not be read.';
            api.setDataStoreError(
              const DataStoreErrorDto(
                message: 'Marks, routes and tracks could not be opened.',
                canStartNew: true,
                cause: DataStoreCauseDto.damaged,
              ),
            );
            final gps = ValueNotifier<GpsOff?>(GpsOff.locationOff);
            addTearDown(gps.dispose);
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
                gpsOff: gps,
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
            // The alarm sounds: Silence first, then Chart.
            await tester.tap(find.byKey(const Key('mobSilenceButton')));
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
            // At rest, with nothing scrolled, all the numbers and the place
            // button are whole, inside the strip and the screen, and not
            // under the strip's own "More below" cue.
            final placeFinder = find.byKey(const Key('mobStripPlaceButton'));
            final stripRect = tester.getRect(strip);
            final restPlace = tester.getRect(placeFinder);
            for (final r0 in [figures, restPlace]) {
              expect(screen.contains(r0.topLeft), isTrue, reason: '$r0');
              expect(screen.contains(r0.bottomRight), isTrue, reason: '$r0');
              expect(r0.bottom, lessThanOrEqualTo(stripRect.bottom + 0.5));
            }
            for (final c in find.byKey(const Key('moreBelowCue')).evaluate()) {
              // What is painted: the cue is clipped to its scroll area.
              final cue = find.byWidget(c.widget);
              final clip = find
                  .ancestor(of: cue, matching: find.byType(ClipRect))
                  .first;
              final cr = tester.getRect(cue).intersect(tester.getRect(clip));
              if (cr.height > 0 && cr.overlaps(stripRect)) {
                expect(figures.bottom, lessThanOrEqualTo(cr.top + 0.5));
                expect(restPlace.bottom, lessThanOrEqualTo(cr.top + 0.5));
              }
            }
            expect(placeFinder.hitTestable(), findsOneWidget);
            expect(
              find.byKey(const Key('mobStripFigures')).hitTestable(),
              findsOneWidget,
            );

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
            // The MOB button stays tappable, however narrow the screen is
            // and whatever the system's insets: nothing covers it, and it
            // is whole on the screen.
            final mobButton = find.byKey(const Key('mobButton'));
            expect(mobButton.hitTestable(), findsOneWidget);
            final mb = tester.getRect(mobButton);
            expect(screen.contains(mb.topLeft), isTrue, reason: '$mb');
            expect(screen.contains(mb.bottomRight), isTrue, reason: '$mb');
            expect(mb.width, greaterThanOrEqualTo(48));
            expect(mb.height, greaterThanOrEqualTo(48));

            // The other map buttons stay whole and tappable too, with MOB
            // pinned: where the chart is narrow they sit in a column that
            // scrolls, never cut off. (Out of scope: windows under about 560
            // px wide in landscape; Android's smallest landscape is 640 dp.)
            for (final k in const [
              'groupButton',
              'menuButton',
              'centreButton',
            ]) {
              final b = find.byKey(Key(k));
              expect(b, findsOneWidget, reason: k);
              await tester.ensureVisible(b);
              await tester.pumpAndSettle();
              final br = tester.getRect(b);
              expect(screen.contains(br.topLeft), isTrue, reason: '$k $br');
              expect(screen.contains(br.bottomRight), isTrue, reason: '$k $br');
              expect(br.height, greaterThanOrEqualTo(floor), reason: k);
              expect(b.hitTestable(), findsOneWidget, reason: k);
              expect(mobButton.hitTestable(), findsOneWidget, reason: k);
            }

            // If the lines below the numbers are cut to a sliver, the cue
            // still says so in words, inside what is painted.
            for (final c in find.byKey(const Key('moreBelowCue')).evaluate()) {
              final cue = find.byWidget(c.widget);
              final clip = find
                  .ancestor(of: cue, matching: find.byType(ClipRect))
                  .first;
              final words = find.descendant(
                of: cue,
                matching: find.textContaining('More below'),
              );
              final seen = tester
                  .getRect(clip)
                  .intersect(tester.getRect(words));
              expect(
                seen.height,
                greaterThanOrEqualTo(tester.getRect(words).height - 0.5),
                reason: 'the cue text is cut off: $seen',
              );
            }
            expect(tester.takeException(), isNull);
          });
        }
      }
    }
  }
}
