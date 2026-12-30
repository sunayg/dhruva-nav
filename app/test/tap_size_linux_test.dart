// SPDX-License-Identifier: GPL-3.0-or-later

// Comfortable is the touch-first size: every tap target is at least 48 px,
// also on Linux, where Flutter's desktop density would take 8 px off.
// Compact keeps its 40 px floor. Each screen is checked as Linux, through
// the semantics tree (everything a finger can press).

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_gpx_files.dart';

import 'helpers/menu_pages.dart';

const _boat = LatLonDto(lat: 18.92, lon: 72.83);

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  for (final (size, floor) in const [
    (UiSize.comfortable, 48.0),
    (UiSize.compact, 40.0),
  ]) {
    final guideline = MinimumTapTargetGuideline(
      size: Size(floor, floor),
      link: 'CLAUDE.md: tap targets',
    );

    group('${size.name} as Linux', () {
      Future<SemanticsHandle> pumpApp(WidgetTester tester) async {
        debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        addTearDown(() => debugDefaultTargetPlatformOverride = null);
        tester.view.physicalSize = const Size(800, 1200);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final semantics = tester.ensureSemantics();
        api.routes['r1'] = const RouteDto(
          id: 'r1',
          name: 'Harbour',
          points: [
            WaypointDto(id: 'a', name: 'WP1', pos: _boat),
            WaypointDto(
              id: 'b',
              name: 'WP2',
              pos: LatLonDto(lat: 19, lon: 72.7),
            ),
          ],
        );
        api.tracks['t1'] = const TrackDto(
          id: 't1',
          name: 'Morning sail',
          points: [TrackPointDto(pos: _boat)],
        );
        await tester.pumpWidget(
          DhruvaApp(
            api: api,
            gpxFiles: FakeGpxFiles(),
            alarmService: FakeAlarmService(),
            alarmPlayer: FakeAlarmPlayer(),
            initialSize: size,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        api.setSimulator(
          const SimConfigDto(start: _boat, sogKn: 6, cogDeg: 250),
        );
        await tester.pump(const Duration(milliseconds: 100));
        return semantics;
      }

      Future<void> expectFloor(WidgetTester tester, String screen) async {
        await expectLater(
          tester,
          meetsGuideline(guideline),
          reason: '$screen has a tap target under $floor px',
        );
      }

      /// [expectFloor] at every scroll position of the page's list.
      Future<void> expectFloorScrolled(WidgetTester tester, String page) async {
        final list = find.byType(Scrollable).first;
        if (list.evaluate().isEmpty) return expectFloor(tester, page);
        final position = tester.state<ScrollableState>(list).position;
        for (var i = 0; i < 20; i++) {
          await expectFloor(tester, '$page (scrolled to ${position.pixels})');
          if (position.pixels >= position.maxScrollExtent) break;
          position.jumpTo(
            (position.pixels + 600).clamp(0, position.maxScrollExtent),
          );
          await tester.pumpAndSettle();
        }
      }

      Future<void> openFromMenu(WidgetTester tester, String item) async {
        await tester.tap(find.byKey(const Key('menuButton')));
        await tester.pumpAndSettle();
        await tester.tap(find.text(item));
        await tester.pumpAndSettle();
      }

      Future<void> back(WidgetTester tester) async {
        await tester.tap(find.byKey(const Key('backButton')));
        await tester.pumpAndSettle();
      }

      testWidgets('chart_and_menu', (tester) async {
        final semantics = await pumpApp(tester);
        await expectFloor(tester, 'the chart');
        await tester.tap(find.byKey(const Key('menuButton')));
        await tester.pumpAndSettle();
        await expectFloor(tester, 'the menu');
        semantics.dispose();
      });

      for (final item in ['Marks', 'Routes', 'Tracks', 'Settings']) {
        testWidgets('${item.toLowerCase()}_page', (tester) async {
          final semantics = await pumpApp(tester);
          await openFromMenu(tester, item);
          await expectFloorScrolled(tester, item);
          await back(tester);
          semantics.dispose();
        });
      }

      testWidgets('anchor_page', (tester) async {
        final semantics = await pumpApp(tester);
        api.boat = true;
        await tester.tap(find.byKey(const Key('menuButton')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('menuPlace_anchor')));
        await tester.pumpAndSettle();
        await expectFloorScrolled(tester, 'Anchor');
        await back(tester);
        semantics.dispose();
      });

      testWidgets('settings_list', (tester) async {
        final semantics = await pumpApp(tester);
        await openFromMenu(tester, 'Settings');
        await expectFloorScrolled(tester, 'Settings');
        semantics.dispose();
      });

      // Each Settings page, and the pages some of them open.
      for (final (row, key, page) in const [
        ('charts', null, 'Charts'),
        ('gps', null, 'GPS'),
        ('display', null, 'Display'),
        ('tides', null, 'Tides'),
        ('about', null, 'About'),
        ('charts', 'chartGroupsButton', 'Groups'),
        ('charts', 'depthsRow', 'Depths'),
      ]) {
        testWidgets('settings_${row}_${key ?? 'page'}', (tester) async {
          // The Groups row shows once there is a chart.
          api
            ..dirs = ['/c']
            ..chartList = const [
              ChartInfoDto(
                path: '/c/one.kap',
                name: 'one',
                kind: ChartKindDto.bsb,
                south: 18,
                west: 72,
                north: 19,
                east: 73,
                scale: 50000,
              ),
            ];
          final semantics = await pumpApp(tester);
          await openFromMenu(tester, 'Settings');
          await tester.tap(find.byKey(Key('settingsRow_$row')));
          await tester.pumpAndSettle();
          if (key != null) {
            await tester.scrollUntilVisible(
              find.byKey(Key(key)),
              300,
              scrollable: find.byType(Scrollable).first,
            );
            await tester.tap(find.byKey(Key(key)));
            await tester.pumpAndSettle();
          }
          await expectFloorScrolled(tester, page);
          semantics.dispose();
        });
      }

      testWidgets('new_route_editing', (tester) async {
        final semantics = await pumpApp(tester);
        await newRouteFromMenu(tester);
        await expectFloor(tester, 'route editing');
        semantics.dispose();
      });

      testWidgets('mob_screen', (tester) async {
        final semantics = await pumpApp(tester);
        api.emitMob(
          const MobStateDto(
            active: true,
            marks: [
              MobMarkDto(
                id: 'a',
                number: 1,
                pressedAtMs: 1,
                pos: _boat,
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
              boat: LatLonDto(lat: 18.9, lon: 72.8),
            ),
            causes: [
              MobCauseDto(kind: MobCauseKind.press, acknowledged: false),
            ],
            sounding: true,
            elapsedS: 65,
            tickSeq: 1,
            restored: false,
            simulatorNote: false,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        expect(find.byKey(const Key('mobScreen')), findsOneWidget);
        await expectFloor(tester, 'the MOB screen');
        semantics.dispose();
      });
    });
  }
}
