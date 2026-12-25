// SPDX-License-Identifier: GPL-3.0-or-later

// The chart's credit line (mock H): the attribution of a downloaded pack
// with a chart in view, bottom-left, small. Compact and Comfortable, Day,
// Dusk and Night, and as Linux.

import 'package:dhruva/app.dart';
import 'package:dhruva/downloads/pack_credit.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/download_fixtures.dart';
import 'fakes/fake_engine_api.dart';
import 'fakes/test_view.dart';

class _MemStore implements TidePrefsStore {
  @override
  Future<void> save(TidePrefs prefs) async {}
}

const osm = '© OpenStreetMap contributors, © OpenSeaMap';

InstalledPackDto pack(String folder, String? attribution) => InstalledPackDto(
  folder: folder,
  sourceId: 'osm-kap',
  packId: 'p',
  attribution: attribution,
  licence: 'CC BY-SA 2.0',
);

/// A chart in [folder] around the test view (18.92 N, 72.83 E), or far
/// away.
ChartInfoDto chart(String path, {bool far = false}) => ChartInfoDto(
  path: path,
  name: path,
  kind: ChartKindDto.bsb,
  south: far ? -5 : 18.5,
  west: far ? 54 : 72.5,
  north: far ? -3 : 19.5,
  east: far ? 56 : 73.5,
  scale: 50000,
);

void main() {
  test('listing_credits_once_each_without_a_view', () {
    final list = PackCredits.listOf([
      pack('/p/a', '© A'),
      pack('/p/b', ' © A '),
      pack('/p/c', ''),
      pack('/p/d', null),
      pack('/p/e', '© E'),
    ]);
    expect(list, ['© A', '© E']);
    expect(PackCredits.listOf(const []), isEmpty);
  });

  group('PackCredits', () {
    final view = LatLngBounds(const LatLng(18, 72), const LatLng(20, 74));

    test('joins the credits of packs in view, once each', () {
      final c = PackCredits.of(
        [
          pack('/c/OpenSeaMap Baltic', osm),
          pack('/c/OpenSeaMap North Sea', osm),
          pack('/c/NOAA California', 'NOAA'),
          pack('/c/No credit', null),
        ],
        [
          chart('/c/OpenSeaMap Baltic/a.kap'),
          chart('/c/OpenSeaMap North Sea/b.kap'),
          chart('/c/NOAA California/US5CA1.000'),
          chart('/c/No credit/x.kap'),
        ],
      );
      expect(c.at(view), '$osm · NOAA · Not for primary navigation');
    });

    test('nothing without a pack chart in view', () {
      final c = PackCredits.of(
        [pack('/c/OpenSeaMap Baltic', osm)],
        [
          chart('/c/OpenSeaMap Baltic/a.kap', far: true),
          // A folder that only starts with the same name is not the pack's.
          chart('/c/OpenSeaMap Baltic 2/a.kap'),
          chart('/c/Mine/a.kap'),
        ],
      );
      expect(c.at(view), isNull);
      expect(PackCredits.empty.at(view), isNull);
    });

    test('a chart across 180 is found from either side', () {
      final c = PackCredits.of(
        [pack('/c/Fiji', 'Fiji credit')],
        [
          const ChartInfoDto(
            path: '/c/Fiji/a.kap',
            name: 'a',
            kind: ChartKindDto.bsb,
            south: -18,
            west: 179,
            north: -16,
            east: -179,
            scale: 50000,
          ),
        ],
      );
      // flutter_map cuts a view at 180.
      final west = LatLngBounds(const LatLng(-20, 170), const LatLng(-10, 180));
      final east = LatLngBounds(
        const LatLng(-20, -180),
        const LatLng(-10, -170),
      );
      final away = LatLngBounds(const LatLng(-20, 0), const LatLng(-10, 10));
      expect(c.at(west), 'Fiji credit · Not for primary navigation');
      expect(c.at(east), 'Fiji credit · Not for primary navigation');
      expect(c.at(away), isNull);
    });
  });

  late FakeEngineApi api;
  setUp(() => api = FakeEngineApi());
  tearDown(() {
    debugDefaultTargetPlatformOverride = null;
    return api.close();
  });

  Future<MapController> pumpApp(
    WidgetTester tester, {
    required ColourModeDto mode,
    required UiSize ui,
    Size size = const Size(800, 1200),
    void Function()? eachFrame,
  }) async {
    final controller = MapController();
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        mapController: controller,
        tidePrefs: TidePrefsController(store: _MemStore()),
        initialSize: ui,
        initialMode: mode,
      ),
    );
    eachFrame?.call();
    for (var i = 0; i < 2; i++) {
      await tester.pump(const Duration(milliseconds: 100));
      eachFrame?.call();
    }
    return controller;
  }

  // CC BY-SA and ODbL need the credit seen: no map button may cover it,
  // also when the buttons wrap into a second column on a short screen
  // (640 x 300, a phone on its side with banners up; at 640 x 360 the three
  // buttons now fit one column); 360 x 560 and 412 x 915 are phones upright.
  for (final (w, h) in [
    (360.0, 560.0),
    (640.0, 360.0),
    (640.0, 300.0),
    (412.0, 915.0),
  ]) {
    for (final linux in [false, true]) {
      for (final ui in [UiSize.comfortable, UiSize.compact]) {
        final where =
            '${w.toInt()}x${h.toInt()}_${ui.name}_'
            '${linux ? 'linux' : 'default'}';
        testWidgets('credit_line_clear_of_buttons_$where', (tester) async {
          linuxIf(linux);
          api.installed = [pack('/c/OpenSeaMap Baltic', osm)];
          api.chartList = [chart('/c/OpenSeaMap Baltic/a.kap')];
          var size = Size(w, h);
          // Checked on every frame, from the first one the line shows in:
          // never one frame under a button.
          var framesWithLine = 0;
          void check() {
            final line = find.text('$osm · Not for primary navigation');
            if (line.evaluate().isEmpty) return;
            framesWithLine++;
            final text = tester.getRect(line);
            final box = tester.getRect(find.byKey(const Key('creditLine')));
            final screen = Offset.zero & size;
            for (final r in [text, box]) {
              expect(screen.contains(r.topLeft), isTrue, reason: '$r');
              expect(
                screen.contains(r.bottomRight - const Offset(0.1, 0.1)),
                isTrue,
                reason: '$r',
              );
            }
            for (final k in [
              'mobButton',
              'groupButton',
              'menuButton',
              'centreButton',
            ]) {
              final b = find.byKey(Key(k));
              expect(b, findsOneWidget, reason: k);
              final r = tester.getRect(b);
              expect(r.overlaps(box), isFalse, reason: '$k $r covers $box');
            }
          }

          bool wrapped() =>
              tester.getRect(find.byKey(const Key('centreButton'))).right <=
              tester.getRect(find.byKey(const Key('mobButton'))).left;

          await pumpApp(
            tester,
            mode: ColourModeDto.day,
            ui: ui,
            size: size,
            eachFrame: check,
          );
          expect(framesWithLine, greaterThan(0));
          if (h == 300 && ui == UiSize.comfortable) {
            // The short screen (a phone on its side) wraps the buttons
            // into a second column.
            expect(wrapped(), isTrue);
          }
          if (h == 915) {
            // Turn the phone, and back: the very next frame is clear too,
            // though the buttons change their layout.
            final group = tester.getRect(find.byKey(const Key('groupButton')));
            for (final turned in [Size(h, w), Size(w, h)]) {
              size = turned;
              tester.view.physicalSize = size;
              await tester.pump();
              final before = framesWithLine;
              check();
              expect(framesWithLine, before + 1);
              if (turned.width > turned.height) {
                expect(
                  tester.getRect(find.byKey(const Key('groupButton'))),
                  isNot(group),
                );
              }
            }
          }
        });
      }
    }
  }

  for (final mode in ColourModeDto.values) {
    for (final linux in [false, true]) {
      for (final ui in [UiSize.comfortable, UiSize.compact]) {
        final where = '${mode.name}_${ui.name}_${linux ? 'linux' : 'default'}';

        testWidgets('credit_line_when_pack_in_view_$where', (tester) async {
          linuxIf(linux);
          api.installed = [pack('/c/OpenSeaMap Baltic', osm)];
          api.chartList = [chart('/c/OpenSeaMap Baltic/a.kap')];
          final map = await pumpApp(tester, mode: mode, ui: ui);
          final line = find.byKey(const Key('creditLine'));
          expect(line, findsOneWidget);
          expect(
            find.text('$osm · Not for primary navigation'),
            findsOneWidget,
          );
          // Bottom-left and small.
          final at = tester.getBottomLeft(line);
          final screen = tester.getSize(find.byType(FlutterMap));
          expect(at.dx, lessThan(screen.width / 4));
          expect(at.dy, greaterThan(screen.height * 3 / 4));
          final style = tester
              .widget<Text>(find.text('$osm · Not for primary navigation'))
              .style;
          final body = Theme.of(tester.element(line)).textTheme.bodyMedium!;
          expect(style!.fontSize!, lessThan(body.fontSize!));
          if (mode == ColourModeDto.night) {
            expectNoWhite(tester, line);
          }
          // Taps go through to the chart.
          expect(
            find.ancestor(of: line, matching: find.byType(IgnorePointer)),
            findsWidgets,
          );
          // Pan away from the pack: the line goes.
          map.move(const LatLng(-30, 10), 9);
          await tester.pump();
          await tester.pump(const Duration(milliseconds: 300));
          expect(find.byKey(const Key('creditLine')), findsNothing);
        });

        testWidgets('wide_credit_line_is_in_the_sidebar_$where', (
          tester,
        ) async {
          linuxIf(linux);
          api.installed = [pack('/c/OpenSeaMap Baltic', osm)];
          api.chartList = [chart('/c/OpenSeaMap Baltic/a.kap')];
          await pumpApp(
            tester,
            mode: mode,
            ui: ui,
            size: const Size(1280, 800),
          );
          final bar = find.byKey(const Key('sidebar'));
          expect(bar, findsOneWidget);
          final line = find.descendant(
            of: bar,
            matching: find.byKey(const Key('creditLine')),
          );
          expect(line, findsOneWidget);
          final text = find.text('$osm · Not for primary navigation');
          expect(text, findsOneWidget);
          // Whole inside the sidebar, and only one credit line on screen.
          final r = tester.getRect(line);
          final b = tester.getRect(bar);
          expect(b.contains(r.topLeft), isTrue);
          expect(b.contains(r.bottomRight - const Offset(0.1, 0.1)), isTrue);
          expect(find.byKey(const Key('creditLine')), findsOneWidget);
          if (mode == ColourModeDto.night) expectNoWhite(tester, line);
        });

        testWidgets('no_credit_line_without_pack_$where', (tester) async {
          linuxIf(linux);
          // Charts in view, but not from a download.
          api.chartList = [chart('/c/Mine/a.kap')];
          api.installed = [pack('/c/OpenSeaMap Baltic', osm)];
          await pumpApp(tester, mode: mode, ui: ui);
          expect(find.byKey(const Key('creditLine')), findsNothing);
          // A pack arrives (a download finished): the line follows.
          api.chartList = [
            chart('/c/Mine/a.kap'),
            chart('/c/OpenSeaMap Baltic/a.kap'),
          ];
          api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
          await tester.pump();
          await tester.pump(const Duration(milliseconds: 300));
          expect(find.byKey(const Key('creditLine')), findsOneWidget);
          // Reading the credits is no engine call per frame: no
          // installedPacks call while the map moves.
          final before = api.downloadCalls.length;
          await tester.drag(find.byType(FlutterMap), const Offset(40, 30));
          await tester.pump(const Duration(milliseconds: 300));
          expect(api.downloadCalls.length, before);
        });
      }
    }
  }
}
