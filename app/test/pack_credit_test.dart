// SPDX-License-Identifier: GPL-3.0-or-later

// The chart's credit line (mock H): the attribution of a downloaded pack
// with a chart in view, bottom-left, small. Compact and Comfortable, Day,
// Dusk and Night, and as Linux.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/downloads/pack_credit.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/download_fixtures.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';
import 'plugins/weather_support.dart' show stepsFrom;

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

  // A phone with a navigation bar: the instrument strip takes its height,
  // so the chart's buttons and the (i) sit close above the time bar, and the
  // (i) shares the colour scale's row.
  for (final linux in [false, true]) {
    for (final ui in [UiSize.comfortable, UiSize.compact]) {
      for (final wash in [false, true]) {
        final where =
            '${ui.name}_${linux ? 'linux' : 'default'}_'
            '${wash ? 'scale' : 'no_scale'}';
        testWidgets('no_empty_band_above_the_bar_$where', (tester) async {
          linuxIf(linux);
          api.installed = [pack('/c/OpenSeaMap Baltic', osm)];
          api.chartList = [chart('/c/OpenSeaMap Baltic/a.kap')];
          api.chartButtonList = [
            const ChartButtonDto(
              plugin: 'org.example.harbours',
              id: 'b',
              label: [
                UiCellDto(kind: UiCellKind.text, text: 'Wind', fieldIds: []),
              ],
              level: PluginLevelDto.info,
              outsideOnly: false,
            ),
          ];
          if (wash) {
            api.fieldLegendBands = const [
              FieldLegendBandDto(lo: 0, argb: 0xFF400000, ground: 0),
              FieldLegendBandDto(lo: 5, argb: 0xFF800000, ground: 0),
            ];
            api.fieldLayerList = [
              FieldLayerDto(
                id: 'f',
                plugin: 'org.example.harbours',
                quantity: FieldQuantityDto.wind,
                source: 'Made up',
                runMs: api.pluginNowMs,
                validTimes: stepsFrom(api.pluginNowMs, 24),
                on_: true,
                look: FieldLookDto.shading,
                looks: const [FieldLookDto.shading],
                wash: true,
                marks: false,
                inRangeAtChartTime: true,
                stopped: false,
                generation: 1,
              ),
            ];
          }
          tester.view.padding = const FakeViewPadding(bottom: 48);
          tester.view.viewPadding = const FakeViewPadding(bottom: 48);
          await pumpApp(
            tester,
            mode: ColourModeDto.day,
            ui: ui,
            size: const Size(412, 915),
          );
          for (var i = 0; i < 4; i++) {
            await tester.pump(const Duration(milliseconds: 100));
          }
          final chip = find.byKey(
            const Key('chartButton_org.example.harbours_b'),
          );
          final info = find.byKey(const Key('creditInfo'));
          final line = find.byKey(const Key('creditLine'));
          final bottom = tester.getRect(find.byType(FlutterMap)).bottom;
          final close = DhruvaSizes.of(tester.element(info)).gapSmall;
          expect(
            bottom - tester.getRect(chip).bottom,
            lessThanOrEqualTo(close),
          );
          // The right-hand column too, its own margin above the bar; MOB is
          // its usual size and clear of everything.
          final sizes = DhruvaSizes.of(tester.element(info));
          final centre = tester.getRect(find.byKey(const Key('centreButton')));
          expect(bottom - centre.bottom, lessThanOrEqualTo(sizes.mapButtonGap));
          final mob = tester.getRect(find.byKey(const Key('mobButton')));
          expect(mob.size, Size.square(sizes.mobButton));
          for (final other in [chip, info]) {
            expect(mob.overlaps(tester.getRect(other)), isFalse);
          }

          void clear() {
            final button = tester.getRect(chip);
            expect(button.overlaps(tester.getRect(info)), isFalse);
            if (line.evaluate().isNotEmpty) {
              expect(button.overlaps(tester.getRect(line)), isFalse);
            }
          }

          expect(line, findsOneWidget);
          clear();
          final button = tester.getRect(chip);
          final mark = tester.getRect(info);
          if (wash) {
            final scale = tester.getRect(find.byKey(const Key('fieldScale')));
            expect(mark.top, lessThan(scale.bottom));
            expect(mark.bottom, greaterThan(scale.top));
            expect(mark.overlaps(scale), isFalse);
          }
          // The credit fades and comes back: nothing under it moves.
          await tester.pump(FadingCredit.shownFor);
          await tester.pump(const Duration(milliseconds: 400));
          expect(line, findsNothing);
          expect(tester.getRect(chip), button);
          expect(tester.getRect(info), mark);
          await tester.tap(info);
          await tester.pump(const Duration(milliseconds: 400));
          expect(line, findsOneWidget);
          expect(tester.getRect(chip), button);
          expect(tester.getRect(info), mark);
          clear();
          await tester.pumpWidget(const SizedBox.shrink());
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

  // The credit on a phone: shown at first and when it changes, gone after
  // 5 s or on the first pan, and an (i) brings it back.
  group('FadingCredit', () {
    const credit = '$osm · Not for primary navigation';
    for (final linux in [false, true]) {
      for (final density in densities) {
        final where = '${density.name}_${linux ? 'linux' : 'default'}';

        Future<StreamController<void>> pumpFading(
          WidgetTester tester,
          ValueNotifier<String?> text, {
          ColourModeDto mode = ColourModeDto.day,
        }) async {
          linuxIf(linux);
          final moved = StreamController<void>.broadcast();
          addTearDown(moved.close);
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(mode, density: density),
              home: Scaffold(
                body: ValueListenableBuilder<String?>(
                  valueListenable: text,
                  builder: (_, t, _) =>
                      FadingCredit(text: t, mapMoved: moved.stream),
                ),
              ),
            ),
          );
          return moved;
        }

        testWidgets('credit_fades_after_5s_$where', (tester) async {
          final text = ValueNotifier<String?>(credit);
          await pumpFading(tester, text);
          expect(find.byKey(const Key('creditLine')), findsOneWidget);
          await tester.pump(const Duration(seconds: 4));
          expect(find.byKey(const Key('creditLine')), findsOneWidget);
          await tester.pump(const Duration(seconds: 1));
          await tester.pump(const Duration(seconds: 1));
          expect(find.byKey(const Key('creditLine')), findsNothing);
          // The (i) stays.
          expect(find.byKey(const Key('creditInfo')), findsOneWidget);
        });

        testWidgets('credit_fades_on_pan_$where', (tester) async {
          final text = ValueNotifier<String?>(credit);
          final moved = await pumpFading(tester, text);
          expect(find.byKey(const Key('creditLine')), findsOneWidget);
          moved.add(null);
          await tester.pump();
          await tester.pump(const Duration(seconds: 1));
          expect(find.byKey(const Key('creditLine')), findsNothing);
          expect(find.byKey(const Key('creditInfo')), findsOneWidget);
        });

        testWidgets('info_brings_credit_back_$where', (tester) async {
          final text = ValueNotifier<String?>(credit);
          await pumpFading(tester, text);
          await tester.pump(const Duration(seconds: 6));
          await tester.pump(const Duration(seconds: 1));
          expect(find.byKey(const Key('creditLine')), findsNothing);
          await tester.tap(find.byKey(const Key('creditInfo')));
          await tester.pump();
          await tester.pump(const Duration(seconds: 1));
          expect(find.byKey(const Key('creditLine')), findsOneWidget);
          // And it fades again after 5 s.
          await tester.pump(const Duration(seconds: 5));
          await tester.pump(const Duration(seconds: 1));
          expect(find.byKey(const Key('creditLine')), findsNothing);
        });

        testWidgets('credit_shows_again_when_text_changes_$where', (
          tester,
        ) async {
          final text = ValueNotifier<String?>(credit);
          await pumpFading(tester, text);
          await tester.pump(const Duration(seconds: 6));
          await tester.pump(const Duration(seconds: 1));
          expect(find.byKey(const Key('creditLine')), findsNothing);
          text.value = 'NOAA · Not for primary navigation';
          await tester.pump();
          await tester.pump(const Duration(seconds: 1));
          expect(
            find.text('NOAA · Not for primary navigation'),
            findsOneWidget,
          );
          // No credit in view: nothing, not even the (i).
          text.value = null;
          await tester.pump(const Duration(seconds: 1));
          expect(find.byKey(const Key('creditLine')), findsNothing);
          expect(find.byKey(const Key('creditInfo')), findsNothing);
        });

        testWidgets('info_button_is_tap_sized_$where', (tester) async {
          final text = ValueNotifier<String?>(credit);
          await pumpFading(tester, text);
          final size = tester.getSize(find.byKey(const Key('creditInfo')));
          final floor = DhruvaSizes.of(
            tester.element(find.byKey(const Key('creditInfo'))),
          ).tapFloor;
          expect(size.width, greaterThanOrEqualTo(floor));
          expect(size.height, greaterThanOrEqualTo(floor));
        });

        testWidgets('night_credit_has_no_white_$where', (tester) async {
          final text = ValueNotifier<String?>(credit);
          await pumpFading(tester, text, mode: ColourModeDto.night);
          expectNoWhite(tester, find.byKey(const Key('creditLine')));
          expectNoWhite(tester, find.byKey(const Key('creditInfo')));
        });
      }
    }
  });

  // On a phone, in the whole app: a hand moving the chart fades the credit;
  // the chart following the boat does not.
  for (final linux in [false, true]) {
    for (final ui in [UiSize.comfortable, UiSize.compact]) {
      final where = '${ui.name}_${linux ? 'linux' : 'default'}';

      testWidgets('real_pan_fades_the_credit_on_a_phone_$where', (
        tester,
      ) async {
        linuxIf(linux);
        api.installed = [pack('/c/OpenSeaMap Baltic', osm)];
        api.chartList = [chart('/c/OpenSeaMap Baltic/a.kap')];
        await pumpApp(
          tester,
          mode: ColourModeDto.day,
          ui: ui,
          size: const Size(360, 640),
        );
        expect(find.byKey(const Key('creditLine')), findsOneWidget);
        await tester.drag(find.byType(FlutterMap), const Offset(30, 20));
        await tester.pump();
        await tester.pump(const Duration(seconds: 1));
        expect(find.byKey(const Key('creditLine')), findsNothing);
        expect(find.byKey(const Key('creditInfo')), findsOneWidget);
      });

      testWidgets('following_the_boat_does_not_fade_the_credit_$where', (
        tester,
      ) async {
        linuxIf(linux);
        api.installed = [pack('/c/OpenSeaMap Baltic', osm)];
        api.chartList = [chart('/c/OpenSeaMap Baltic/a.kap')];
        final map = await pumpApp(
          tester,
          mode: ColourModeDto.day,
          ui: ui,
          size: const Size(360, 640),
        );
        final before = map.camera.center;
        api.emitFix(
          const PositionFixDto(
            pos: LatLonDto(lat: 19.0, lon: 73.0),
            sogKn: 5,
            cogDeg: 90,
            accuracyM: 5,
            timeMs: 1766000000000,
            source: FixSourceDto.device,
          ),
        );
        for (var i = 0; i < 10; i++) {
          await tester.pump(const Duration(milliseconds: 200));
        }
        expect(map.camera.center, isNot(before), reason: 'the chart followed');
        // Two seconds in: still showing, the fade is five.
        expect(find.byKey(const Key('creditLine')), findsOneWidget);
      });
    }
  }

  // On a phone the (i) sits at the bottom left and never reaches the MOB
  // button, the map buttons or a safety strip beside the chart.
  for (final (w, h) in [(360.0, 640.0), (640.0, 360.0)]) {
    for (final linux in [false, true]) {
      for (final ui in [UiSize.comfortable, UiSize.compact]) {
        final where =
            '${w.toInt()}x${h.toInt()}_${ui.name}_'
            '${linux ? 'linux' : 'default'}';
        testWidgets('info_button_is_tap_sized_and_clear_of_mob_and_strips_'
            '$where', (tester) async {
          linuxIf(linux);
          api.installed = [pack('/c/OpenSeaMap Baltic', osm)];
          api.chartList = [chart('/c/OpenSeaMap Baltic/a.kap')];
          final off = ValueNotifier<String?>(
            'Location is turned off on this device',
          );
          tester.view.physicalSize = Size(w, h);
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            DhruvaApp(
              initialChartView: testView,
              api: api,
              gpsOff: off,
              tidePrefs: TidePrefsController(store: _MemStore()),
              initialSize: ui,
            ),
          );
          for (var i = 0; i < 3; i++) {
            await tester.pump(const Duration(milliseconds: 100));
          }
          final info = find.byKey(const Key('creditInfo'));
          expect(info, findsOneWidget);
          final r = tester.getRect(info);
          final floor = DhruvaSizes.of(tester.element(info)).tapFloor;
          expect(r.width, greaterThanOrEqualTo(floor));
          expect(r.height, greaterThanOrEqualTo(floor));
          expect((Offset.zero & Size(w, h)).contains(r.topLeft), isTrue);
          expect(
            (Offset.zero & Size(w, h)).contains(
              r.bottomRight - const Offset(0.1, 0.1),
            ),
            isTrue,
          );
          for (final k in [
            'mobButton',
            'groupButton',
            'menuButton',
            'centreButton',
            'gpsOffBanner',
          ]) {
            final b = find.byKey(Key(k));
            expect(b, findsOneWidget, reason: k);
            expect(
              tester.getRect(b).overlaps(r),
              isFalse,
              reason: '$k ${tester.getRect(b)} covers $r',
            );
          }
          // The credit, once it fades, leaves the (i) where it was.
          await tester.pump(const Duration(seconds: 6));
          await tester.pump(const Duration(seconds: 1));
          expect(find.byKey(const Key('creditLine')), findsNothing);
          expect(tester.getRect(info), r);
        });
      }
    }
  }

  // Folded, the sidebar gives up the credit: the narrow rule applies.
  testWidgets('folded_sidebar_credit_fades_over_the_chart', (tester) async {
    api.installed = [pack('/c/OpenSeaMap Baltic', osm)];
    api.chartList = [chart('/c/OpenSeaMap Baltic/a.kap')];
    await pumpApp(
      tester,
      mode: ColourModeDto.day,
      ui: UiSize.comfortable,
      size: const Size(1280, 800),
    );
    expect(find.byKey(const Key('creditInfo')), findsNothing);
    await tester.tap(find.byKey(const Key('sidebarFold')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.byKey(const Key('creditLine')), findsOneWidget);
    expect(find.byKey(const Key('creditInfo')), findsOneWidget);
    await tester.pump(const Duration(seconds: 6));
    await tester.pump(const Duration(seconds: 1));
    expect(find.byKey(const Key('creditLine')), findsNothing);
    // Unfolded again: in the sidebar for good.
    await tester.tap(find.byKey(const Key('sidebarOpen')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.byKey(const Key('creditInfo')), findsNothing);
    expect(
      find.descendant(
        of: find.byKey(const Key('sidebar')),
        matching: find.byKey(const Key('creditLine')),
      ),
      findsOneWidget,
    );
  });

  // On a wide window the credit sits in the sidebar and never fades.
  testWidgets('wide_credit_in_sidebar_never_fades', (tester) async {
    api.installed = [pack('/c/OpenSeaMap Baltic', osm)];
    api.chartList = [chart('/c/OpenSeaMap Baltic/a.kap')];
    await pumpApp(
      tester,
      mode: ColourModeDto.day,
      ui: UiSize.comfortable,
      size: const Size(1280, 800),
    );
    final line = find.descendant(
      of: find.byKey(const Key('sidebar')),
      matching: find.byKey(const Key('creditLine')),
    );
    expect(line, findsOneWidget);
    await tester.drag(find.byType(FlutterMap), const Offset(40, 30));
    await tester.pump(const Duration(seconds: 10));
    expect(line, findsOneWidget);
    expect(find.byKey(const Key('creditInfo')), findsNothing);
  });
}
