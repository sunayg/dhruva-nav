// SPDX-License-Identifier: GPL-3.0-or-later

// Issue #59: on a small window (400 x 500, 360 x 640, 640 x 360) every
// safety strip, at its tallest and with several up at once, is whole when
// scrolled to, with its buttons at full size and not under the "More below"
// cue. The MOB strip stays pinned above them.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_screen.dart' show AnchorStrip;
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_alarm.dart';
import 'fakes/fake_engine_api.dart';

const _broken = DataStoreErrorDto(
  message:
      'Marks, routes and tracks could not be opened: file is not a database. '
      'The file has not been changed.',
  canStartNew: true,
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

/// Which strips to bring up.
enum _Set { armed, restored }

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  for (final set in _Set.values) {
    for (final density in UiDensity.values) {
      for (final linux in [false, true]) {
        for (final view in const [
          Size(400, 500),
          Size(360, 640),
          Size(640, 360),
        ]) {
          testWidgets('strips_whole_${set.name}_${density.name}'
              '${linux ? '_as_linux' : ''}_${view.width.toInt()}x'
              '${view.height.toInt()}', (tester) async {
            if (linux) {
              debugDefaultTargetPlatformOverride = TargetPlatform.linux;
              addTearDown(() => debugDefaultTargetPlatformOverride = null);
            }
            final gps = ValueNotifier<String?>(null);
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
              // Following a route adds cells to the instruments. (Not in
              // landscape: there they can squeeze the strips' column; that
              // is a separate issue.)
              if (view.width < view.height) {
                api.follow = const FollowStatusDto(
                  nextIndex: 1,
                  nextName: 'WP2',
                  dtwNm: 1.5,
                  btwDeg: 90,
                  xteNm: 0.1,
                  finished: false,
                );
              }
              api.restoreError =
                  'The saved anchor could not be read: the file is damaged.';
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
                initialSize: density == UiDensity.compact
                    ? UiSize.compact
                    : UiSize.comfortable,
              ),
            );
            await tester.pump(const Duration(milliseconds: 100));
            if (set == _Set.armed) {
              await tester.tap(find.byKey(const Key('menuButton')));
              await tester.pumpAndSettle();
              await tester.tap(find.text('Anchor'));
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
            gps.value = 'Location is off';
            api.setDataStoreError(_broken);
            api.emitMob(_activeMob);
            await tester.pump(const Duration(milliseconds: 100));
            await tester.tap(find.byKey(const Key('mobChartButton')));
            tester.view.physicalSize = view;
            await tester.pumpAndSettle();
            await tester.pump();
            expect(tester.takeException(), isNull);

            final beside = view.width > view.height;
            final column = find.byKey(Key(beside ? 'sideStrips' : 'topStrips'));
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

            // Strips across the top get all the room but the instrument
            // strip's floor, so they scroll only when they must.
            final sizes = DhruvaSizes.of(tester.element(column));
            final cueNow = cueTop() != null;
            if (!beside && cueNow) {
              expect(
                port.bottom,
                greaterThanOrEqualTo(view.height - sizes.instrumentFloor - 0.5),
                reason:
                    'the strips leave the instruments more than their floor',
              );
            }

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
                expect(r.bottom, lessThanOrEqualTo(limit + 0.5), reason: '$f');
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
              expect(r.top, greaterThanOrEqualTo(port.top - 0.5), reason: '$b');
              expect(
                r.bottom,
                lessThanOrEqualTo(port.bottom + 0.5),
                reason: '$b',
              );
              expect(b.hitTestable(), findsOneWidget, reason: '$b');
            }

            // The instruments' first row is whole, and nothing covers it.
            // (Portrait only: beside the chart the instruments come first.)
            final instruments = find.byKey(const Key('positionCell'));
            expect(instruments, findsOneWidget);
            final inst = tester.getRect(instruments);
            final screen = Offset.zero & view;
            expect(screen.contains(inst.topLeft), isTrue);
            expect(inst.bottom, lessThanOrEqualTo(view.height + 0.5));
            expect(
              inst.height,
              greaterThanOrEqualTo(sizes.numeral),
              reason: 'the number is cut: $inst',
            );
            expect(
              instruments.hitTestable(),
              findsOneWidget,
              reason: 'something covers the number',
            );
            if (!beside) {
              expect(inst.top, greaterThanOrEqualTo(port.bottom - 0.5));
            }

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
