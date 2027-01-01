// SPDX-License-Identifier: GPL-3.0-or-later

// Get charts: the list of what covers the area in view, "All areas", the
// search, the map, the outlines on the chart and the entry point in Settings.
// Compact and Comfortable, Day, Dusk and Night, and as Linux.

import 'dart:async';

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/downloads/download_screen.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/downloads/downloads_list.dart';
import 'package:dhruva/downloads/get_charts_screen.dart';
import 'package:dhruva/downloads/pack_map.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/sidebar.dart';
import 'package:dhruva/settings/chart_import_controller.dart';
import 'package:dhruva/settings/settings_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/settings/chart_view.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/download_fixtures.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_chart_import_platform.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_network_state.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'fakes/test_view.dart';
import 'helpers/open_settings_row.dart';

/// Its place searches answer only when the test says so.
class _SlowPlaces extends FakeEngineApi {
  final asked = <String, Completer<List<PlaceDto>>>{};

  @override
  Future<List<PlaceDto>> searchPlaces(String query) =>
      (asked[query] = Completer<List<PlaceDto>>()).future;
}

PlaceDto place(String name, String within, PackBoxDto area) =>
    PlaceDto(name: name, within: within, area: area);

PlaceDto town(String name, String within, double lat, double lon) =>
    place(name, within, box(lon, lat, lon, lat));

class _MemStore implements TidePrefsStore {
  @override
  Future<void> save(TidePrefs prefs) async {}
}

DownloadJobDto job(
  String id,
  JobPhaseDto phase, {
  String name = 'OpenSeaMap Baltic',
  int done = 342,
  int total = 815,
  PauseWhyDto? why,
  String? failed,
  bool isUpdate = false,
  bool? onlyUnpackLeft,
  bool keptAfterCancel = false,
}) => DownloadJobDto(
  id: id,
  sourceId: 'osm-kap',
  packId: 'baltic-kap',
  name: name,
  phase: phase,
  pauseWhy: why,
  failedWhy: failed,
  doneBytes: mb(done),
  totalBytes: mb(total),
  isUpdate: isUpdate,
  // As the engine says it for a whole, checked archive.
  onlyUnpackLeft: onlyUnpackLeft ?? (total > 0 && done >= total),
  keptAfterCancel: keptAfterCancel,
  waitingForScan: false,
);

/// A paused job of a pack that need not be in the list.
class DownloadJobDtoFixture {
  const DownloadJobDtoFixture();

  DownloadJobDto paused(String id, String sourceId, String packId) =>
      DownloadJobDto(
        id: id,
        sourceId: sourceId,
        packId: packId,
        name: 'Old pack',
        phase: JobPhaseDto.paused,
        doneBytes: mb(10),
        totalBytes: mb(100),
        isUpdate: false,
        onlyUnpackLeft: false,
        keptAfterCancel: false,
        waitingForScan: false,
      );
}

void main() {
  late FakeEngineApi api;
  late DownloadsController controller;
  late FakeNetworkState network;

  /// The colour mode of the group of tests that runs.
  var theme = ColourModeDto.day;

  setUp(() {
    api = FakeEngineApi()..sources = fixtureSources();
    controller = DownloadsController(api: api);
    network = FakeNetworkState();
  });
  tearDown(() async {
    debugDefaultTargetPlatformOverride = null;
    controller.dispose();
    await network.close();
    await api.close();
  });

  // The Baltic is at the middle of the opening view.
  const baltic = LatLng(60, 20);

  Future<void> pump(
    WidgetTester tester, {
    UiDensity density = UiDensity.comfortable,
    ColourModeDto? mode,
    bool linux = false,
    LatLng centre = baltic,
    Size size = const Size(500, 1000),
    ValueListenable<LatLngBounds>? view,
  }) async {
    mode ??= theme;
    linuxIf(linux);
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: GetChartsScreen(
          api: api,
          controller: controller,
          network: network,
          mode: ValueNotifier(mode),
          centre: centre,
          view: view,
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
  }

  Finder rowOf(String name) => find.byKey(Key('region_OpenSeaMap|$name'));

  String status(WidgetTester tester, String key) =>
      tester.widget<Text>(find.byKey(Key('rowStatus_$key'))).data!;

  Future<void> search(WidgetTester tester, String text) async {
    await tester.enterText(find.byKey(const Key('searchPlace')), text);
    await tester.pump();
  }

  /// The world coastline, whose box is the whole world.
  SourceDto world() =>
      source('gshhg', 'GSHHG world coastline', SourceFormatDto.shapefile, [
        pack(
          'gshhg-all',
          'World coastline',
          size: 150,
          bbox: box(-180, -90, 180, 90),
        ),
      ], publisher: 'SOEST, University of Hawaii');

  /// Seen from Mumbai: a large sea, the world and an official pack far off.
  List<SourceDto> mumbaiSources() => [
    source('osm-kap', 'OpenSeaMap', SourceFormatDto.kap, [
      pack(
        'arabian-kap',
        'Arabian Sea',
        size: 396,
        bbox: box(22.5, -41, 90, 41),
      ),
    ]),
    world(),
    source(
      'noaa-enc',
      'NOAA ENC',
      SourceFormatDto.s57,
      [pack('ri', 'Rhode Island', size: 9, bbox: box(-72, 41, -71, 42))],
      publisher: 'NOAA',
      official: true,
      planningOnly: false,
    ),
  ];

  /// About 1° of chart off Mumbai.
  final mumbai = LatLngBounds.unsafe(
    north: 19.45,
    south: 18.45,
    east: 73.33,
    west: 72.33,
  );

  /// [n] small packs east of the Baltic, the last one nearest to 20° E.
  SourceDto many(int n) => source('many', 'Many', SourceFormatDto.kap, [
    for (var i = 0; i < n; i++)
      pack(
        'p$i',
        'P$i',
        size: 1,
        // Smaller the further off, so area order differs from distance.
        bbox: box(
          20 + (n - 1 - i) * 0.3,
          59.9,
          20 + (n - 1 - i) * 0.3 + 0.1 + i * 0.01,
          60.1,
        ),
      ),
  ]);

  String textOf(WidgetTester tester, String key) =>
      tester.widget<Text>(find.byKey(Key(key))).data!;

  double topOf(WidgetTester tester, Finder f) => tester.getTopLeft(f).dy;

  MapCamera camera(WidgetTester tester) =>
      tester.widget<FlutterMap>(find.byType(FlutterMap)).mapController!.camera;

  List<Polygon> polygons(WidgetTester tester) => tester
      .widget<PolygonLayer>(find.byKey(const Key('packOutlines')))
      .polygons;

  InstalledPackDto installedPack(String packId) => InstalledPackDto(
    folder: '/charts/$packId',
    sourceId: 'osm-kap',
    packId: packId,
    edition: '2026-05-25',
    attribution: osmCredit,
    licence: 'CC BY-SA 2.0 · ODbL',
  );

  /// A view of the chart around [c], about 10° wide.
  LatLngBounds around(LatLng c) => LatLngBounds.unsafe(
    north: c.latitude + 5,
    south: c.latitude - 5,
    east: c.longitude + 5,
    west: c.longitude - 5,
  );

  /// The page as the sidebar shows it: no map of its own, the view and
  /// the outlines go to the chart.
  Future<void> pumpSide(
    WidgetTester tester, {
    required ValueListenable<LatLngBounds> view,
    required ValueChanged<List<PackOutline>> onOutlines,
    ValueChanged<PackBoxDto>? onFit,
    UiDensity density = UiDensity.comfortable,
    bool linux = false,
    Size size = const Size(1280, 800),
  }) async {
    linuxIf(linux);
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day, density: density),
        home: SidebarScope(
          navigatorOf: () => throw StateError('no sidebar navigator'),
          child: Align(
            alignment: Alignment.centerLeft,
            child: SizedBox(
              width: 360,
              child: GetChartsScreen(
                api: api,
                controller: controller,
                network: network,
                view: view,
                onOutlines: onOutlines,
                onFit: onFit,
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
  }

  group('one list', () {
    for (final density in densities) {
      for (final linux in [false, true]) {
        final where = '${density.name}_${linux ? 'linux' : 'default'}';

        testWidgets('wide_draws_outlines_and_lists_view_$where', (
          tester,
        ) async {
          api.installed = [installedPack('baltic-kap')];
          final view = ValueNotifier(around(baltic));
          addTearDown(view.dispose);
          final seen = <List<PackOutline>>[];
          final fits = <PackBoxDto>[];
          await pumpSide(
            tester,
            view: view,
            onOutlines: seen.add,
            onFit: fits.add,
            density: density,
            linux: linux,
          );
          // No map of its own: the chart is the map.
          expect(find.byType(PackMap), findsNothing);
          expect(find.byKey(const Key('packMapBox')), findsNothing);
          // What covers the chart's view.
          expect(find.text('This area'), findsOneWidget);
          expect(find.byKey(const Key('areaLine')), findsNothing);
          expect(find.text('Bigger areas'), findsOneWidget);
          expect(
            find.byKey(const Key('region_OpenSeaMap|baltic')),
            findsOneWidget,
          );
          expect(
            find.byKey(const Key('region_OpenSeaMap|europa1')),
            findsOneWidget,
          );
          expect(find.byKey(const Key('region_OpenSeaMap|fiji')), findsNothing);
          expect(
            find.byKey(const Key('region_noaa-enc|california')),
            findsNothing,
          );
          expect(seen, isNotEmpty);
          var now = seen.last;
          expect(now.map((o) => o.box.westDeg).toSet(), {10.0, -30.0});
          expect(
            now.firstWhere((o) => o.box.westDeg == 10).downloaded,
            isTrue,
            reason: 'Baltic is installed',
          );
          expect(
            now.firstWhere((o) => o.box.westDeg == -30).downloaded,
            isFalse,
          );
          // Pan the chart: the list follows.
          view.value = around(const LatLng(-15, 175));
          await tester.pump();
          await tester.pump();
          expect(
            find.byKey(const Key('region_OpenSeaMap|baltic')),
            findsNothing,
          );
          expect(
            find.byKey(const Key('region_OpenSeaMap|fiji')),
            findsOneWidget,
          );
          now = seen.last;
          expect(now, hasLength(1));
          expect(now.single.box.westDeg, 170.0);
          expect(now.single.box.eastDeg, -170.0);
          // A tap on a row opens its page. It is one of this area, so the
          // chart stays, and the list is the same on the way back.
          await tester.tap(find.byKey(const Key('rowName_OpenSeaMap|fiji')));
          await tester.pumpAndSettle();
          expect(fits, isEmpty);
          expect(find.byType(DownloadScreen), findsOneWidget);
          await tester.tap(find.byKey(const Key('backButton')));
          await tester.pumpAndSettle();
          // One found by name, far from here: the chart goes there.
          await search(tester, 'baltic');
          await tester.tap(find.byKey(const Key('rowName_OpenSeaMap|baltic')));
          await tester.pumpAndSettle();
          expect(fits.single.westDeg, 10.0);
        });

        testWidgets('wide_view_across_180_$where', (tester) async {
          // As the map gives it: the edges cut at 180°, the width kept.
          final view = ValueNotifier(
            LatLngBounds.worldSafe(
              north: -10,
              south: -20,
              longitudeCenter: -178,
              longitudeWidth: 14,
            ),
          );
          addTearDown(view.dispose);
          await pumpSide(
            tester,
            view: view,
            onOutlines: (_) {},
            density: density,
            linux: linux,
          );
          expect(rowOf('fiji'), findsOneWidget);
          view.value = LatLngBounds.worldSafe(
            north: -10,
            south: -20,
            longitudeCenter: 165,
            longitudeWidth: 14,
          );
          await tester.pump();
          expect(rowOf('fiji'), findsOneWidget, reason: 'east edge past 170');
        });

        testWidgets('wide_world_pack_stays_off_the_chart_$where', (
          tester,
        ) async {
          api.sources = [...fixtureSources(), world()];
          final view = ValueNotifier(around(baltic));
          addTearDown(view.dispose);
          final seen = <List<PackOutline>>[];
          final fits = <PackBoxDto>[];
          await pumpSide(
            tester,
            view: view,
            onOutlines: seen.add,
            onFit: fits.add,
            density: density,
            linux: linux,
            size: const Size(1280, 2000),
          );
          // One section for the bigger areas and the world.
          expect(find.text('Bigger areas'), findsOneWidget);
          expect(find.text('Whole world'), findsNothing);
          expect(seen.last.map((o) => o.box.westDeg).toSet(), {10.0, -30.0});
          await search(tester, 'coastline');
          await tester.pump();
          expect(seen.last, isEmpty);
          await tester.tap(find.byKey(const Key('rowName_gshhg|gshhg-all')));
          await tester.pumpAndSettle();
          expect(fits, isEmpty, reason: 'the chart stays where it is');
          expect(find.byType(DownloadScreen), findsOneWidget);
          expect(find.byKey(const Key('showOnChartButton')), findsNothing);
        });

        testWidgets('wide_all_areas_stays_as_the_chart_moves_$where', (
          tester,
        ) async {
          final view = ValueNotifier(around(baltic));
          addTearDown(view.dispose);
          final seen = <List<PackOutline>>[];
          await pumpSide(
            tester,
            view: view,
            onOutlines: seen.add,
            density: density,
            linux: linux,
            size: const Size(1280, 2000),
          );
          await tester.tap(find.byKey(const Key('allAreasButton')));
          await tester.pump();
          view.value = around(const LatLng(-15, 175));
          await tester.pump();
          await tester.pump();
          expect(find.byKey(const Key('thisAreaButton')), findsOneWidget);
          expect(rowOf('baltic'), findsOneWidget);
          // The chart still shows the packs over its view.
          expect(seen.last.single.box.westDeg, 170.0);
        });

        testWidgets('outlines_cleared_on_close_$where', (tester) async {
          final view = ValueNotifier(around(baltic));
          addTearDown(view.dispose);
          final seen = <List<PackOutline>>[];
          await pumpSide(
            tester,
            view: view,
            onOutlines: seen.add,
            density: density,
            linux: linux,
          );
          expect(seen.last, isNotEmpty);
          await tester.pumpWidget(const SizedBox.shrink());
          await tester.pump();
          expect(seen.last, isEmpty, reason: 'nothing left on the chart');
        });
      }
    }

    testWidgets('narrow_draws_no_outlines_on_the_chart', (tester) async {
      final seen = <List<PackOutline>>[];
      final view = ValueNotifier(around(baltic));
      addTearDown(view.dispose);
      tester.view.physicalSize = const Size(500, 1000);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        MaterialApp(
          theme: DhruvaTheme.of(ColourModeDto.day),
          home: GetChartsScreen(
            api: api,
            controller: controller,
            network: network,
            centre: baltic,
            view: view,
            onOutlines: seen.add,
          ),
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.byType(PackMap), findsOneWidget);
      expect(seen.where((l) => l.isNotEmpty), isEmpty);
    });
  });

  // The page in the sidebar of the whole app: its outlines on the chart.
  group('on the chart', () {
    const wide = Size(1280, 800);
    const narrow = Size(700, 900);
    final layer = find.byKey(const Key('chartPackOutlines'));

    Future<void> settle(WidgetTester tester) async {
      await tester.pump();
      for (var i = 0; i < 6; i++) {
        await tester.pump(const Duration(milliseconds: 100));
      }
    }

    Future<void> tapKey(WidgetTester tester, String key) async {
      // The top page is the last in the tree.
      final f = find.byKey(Key(key)).last;
      await tester.ensureVisible(f);
      await settle(tester);
      await tester.tap(f);
      await settle(tester);
    }

    Future<MapController> openWide(
      WidgetTester tester, {
      required UiDensity density,
      bool linux = false,
    }) async {
      linuxIf(linux);
      tester.view.devicePixelRatio = 1;
      tester.view.physicalSize = wide;
      addTearDown(tester.view.reset);
      final map = MapController();
      addTearDown(map.dispose);
      await tester.pumpWidget(
        DhruvaApp(
          api: api,
          downloads: controller,
          networkState: network,
          mapController: map,
          initialChartView: const ChartView(60, 20, 5),
          initialSize: density == UiDensity.compact
              ? UiSize.compact
              : UiSize.comfortable,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await tapKey(tester, 'menuPlace_settings');
      await tapKey(tester, 'settingsRow_charts');
      await tapKey(tester, 'getChartsButton');
      expect(find.byType(GetChartsScreen), findsOneWidget);
      return map;
    }

    List<Polyline> lines(WidgetTester tester) =>
        tester.widget<PolylineLayer>(layer).polylines;

    for (final density in densities) {
      for (final linux in [false, true]) {
        final where = '${density.name}_${linux ? 'linux' : 'default'}';

        testWidgets('outlines_on_the_chart_follow_the_view_$where', (
          tester,
        ) async {
          api.installed = [installedPack('baltic-kap')];
          final map = await openWide(tester, density: density, linux: linux);
          expect(find.byType(PackMap), findsNothing);
          expect(layer, findsOneWidget);
          final sizes = DhruvaSizes.forDensity(density);
          // Dashed where nothing is downloaded, solid where it is.
          final solid = lines(tester).where((l) => l.pattern.segments == null);
          final dashed = lines(tester).where((l) => l.pattern.segments != null);
          expect(solid, hasLength(1), reason: 'Baltic is installed');
          expect(dashed, isNotEmpty);
          for (final l in lines(tester)) {
            expect(l.strokeWidth, sizes.packOutline);
          }
          // Pan to Fiji: the chart sees it after it has been still.
          map.move(const LatLng(-15, 175), 5);
          await settle(tester);
          expect(
            find.byKey(const Key('region_OpenSeaMap|baltic')),
            findsNothing,
          );
          expect(find.byKey(const Key('region_OpenSeaMap|fiji')), findsOne);
          // A box across 180° is drawn in its two halves.
          expect(lines(tester), hasLength(2));
          // ‹ takes the outlines away.
          await tapKey(tester, 'backButton');
          expect(layer, findsNothing);
        });

        testWidgets('tapping_a_name_fits_the_chart_$where', (tester) async {
          final map = await openWide(tester, density: density, linux: linux);
          await tester.enterText(find.byKey(const Key('searchPlace')), 'north');
          await settle(tester);
          await tapKey(tester, 'rowName_OpenSeaMap|north-sea');
          // The North Sea is 5° W–10° E, 50–62° N; the chart is on it now.
          expect(find.byType(DownloadScreen), findsOneWidget);
          expect(map.camera.center.latitude, closeTo(56, 1));
          expect(map.camera.center.longitude, closeTo(2.5, 1));
        });
      }
    }

    testWidgets('outlines_cleared_when_window_crosses_cut_off', (tester) async {
      await openWide(tester, density: UiDensity.comfortable);
      expect(layer, findsOneWidget);
      tester.view.physicalSize = narrow;
      await settle(tester);
      expect(tester.takeException(), isNull);
      // A full page with its own map; the chart shows nothing of it.
      expect(find.byType(GetChartsScreen), findsOneWidget);
      expect(find.byType(PackMap), findsOneWidget);
      expect(layer, findsNothing, reason: 'nothing stale on the chart');
      tester.view.physicalSize = wide;
      await settle(tester);
      expect(tester.takeException(), isNull);
      expect(find.byType(PackMap), findsNothing);
      expect(layer, findsOneWidget, reason: 'the reopened page draws again');
      await tapKey(tester, 'backButton');
      expect(layer, findsNothing);
    });
  });

  for (final density in densities) {
    for (final linux in [false, true]) {
      testWidgets('large_text_on_a_phone_${density.name}_$linux', (
        tester,
      ) async {
        api.jobs = [
          job('a', JobPhaseDto.downloading),
          job('b', JobPhaseDto.paused, why: PauseWhyDto.noInternet),
        ];
        tester.platformDispatcher.textScaleFactorTestValue = 2;
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        await pump(
          tester,
          density: density,
          linux: linux,
          size: const Size(360, 640),
        );
        expect(tester.takeException(), isNull, reason: 'no overflow');
        await tester.drag(find.byType(ListView).last, const Offset(0, -3000));
        await tester.pump();
        await search(tester, 'a');
        expect(tester.takeException(), isNull, reason: 'no overflow');
        await search(tester, 'nowhere at all');
        expect(tester.takeException(), isNull, reason: 'no overflow');
      });
    }
  }

  for (final groupMode in ColourModeDto.values) {
    group(groupMode.name, () {
      setUp(() => theme = groupMode);
      for (final density in densities) {
        for (final linux in [false, true]) {
          final where = '${density.name}_${linux ? 'linux' : 'default'}';

          testWidgets('rows_by_area_and_labels_$where', (tester) async {
            api.sources = [...fixtureSources(), world()];
            await pump(
              tester,
              density: density,
              linux: linux,
              size: const Size(500, 2400),
            );
            expect(rowOf('baltic'), findsOneWidget);
            // Only what is in view.
            expect(find.text('Adria'), findsNothing);
            // All these are large areas, the smaller first; then the world.
            expect(find.text('This area'), findsOneWidget);
            double top(Finder f) => tester.getTopLeft(f).dy;
            expect(
              top(find.text('Bigger areas')),
              lessThan(top(rowOf('baltic'))),
            );
            expect(top(rowOf('baltic')), lessThan(top(rowOf('europa1'))));
            expect(find.text('Whole world'), findsNothing);
            expect(
              find.descendant(
                of: find.byKey(const Key('region_gshhg|gshhg-all')),
                matching: find.text('Planning only'),
              ),
              findsOneWidget,
            );
            expect(find.textContaining('SOEST'), findsNothing);
            expect(find.text('815 MB'), findsOneWidget);
            // No buttons and no format badges in the list.
            expect(find.text('Download'), findsNothing);
            expect(find.textContaining('KAP'), findsNothing);
            // A source that needs a newer Dhruva is not shown.
            expect(find.text('Needs a newer Dhruva'), findsNothing);
            expect(find.text('Open Waters Seamap'), findsNothing);
            expect(find.textContaining('PMTiles'), findsNothing);
          });

          testWidgets('a_small_area_is_first_$where', (tester) async {
            api.sources = [
              source(
                'noaa-enc',
                'NOAA ENC',
                SourceFormatDto.s57,
                [
                  pack(
                    'ri',
                    'Rhode Island',
                    size: 9,
                    bbox: box(-72, 41, -71, 42),
                  ),
                  pack('nv', 'Nevada', size: 1, bbox: box(-120, 35, -114, 42)),
                ],
                publisher: 'NOAA Office of Coast Survey',
                official: true,
                planningOnly: false,
              ),
            ];
            await pump(
              tester,
              density: density,
              linux: linux,
              centre: const LatLng(41.45, -71.36),
            );
            expect(find.text('Bigger areas'), findsNothing);
            expect(find.byKey(const Key('noOfficialHere')), findsNothing);
            expect(find.text('Rhode Island'), findsWidgets);
            expect(find.text('Official, NOAA'), findsOneWidget);
            expect(find.byKey(const Key('region_noaa-enc|nv')), findsNothing);
          });

          testWidgets('search_finds_by_name_anywhere_$where', (tester) async {
            await pump(
              tester,
              density: density,
              linux: linux,
              size: const Size(500, 2000),
            );
            await search(tester, 'adri');
            expect(find.byType(PackMap), findsNothing);
            expect(find.text('1 area'), findsOneWidget);
            expect(rowOf('adria'), findsOneWidget);
            expect(rowOf('baltic'), findsNothing);
            await search(tester, 'atlantis');
            await tester.pump();
            expect(
              find.text('Nothing found. Try a town, a sea or a country.'),
              findsOneWidget,
            );
            await search(tester, '');
            expect(find.byType(PackMap), findsOneWidget);
            expect(rowOf('baltic'), findsOneWidget);
          });

          testWidgets('opening_the_screen_makes_no_network_call_$where', (
            tester,
          ) async {
            await pump(tester, density: density, linux: linux);
            await search(tester, 'a');
            expect(api.downloadCalls.toSet(), {
              'chartSources',
              'installedPacks',
              'downloads',
            }, reason: 'only local reads until a person taps');
          });

          testWidgets('the_row_follows_its_download_$where', (tester) async {
            await pump(tester, density: density, linux: linux);
            await tester.tap(
              find.byKey(const Key('rowName_OpenSeaMap|baltic')),
            );
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('downloadButton')));
            await tester.pump();
            // The engine reports the job; the page stays and follows it.
            api.emitDownload(job('job1', JobPhaseDto.downloading));
            await tester.pump();
            await tester.pump();
            expect(find.byKey(const Key('pausejob1')), findsOneWidget);
            await tester.tap(find.byKey(const Key('backButton')));
            await tester.pump();
            await tester.pump(const Duration(seconds: 1));
            expect(status(tester, 'OpenSeaMap|baltic'), '342 of 815 MB');
            // The row is enough: no card for a pack that is listed.
            expect(find.byType(JobCard), findsNothing);
            const states = {
              JobPhaseDto.queued: 'Waiting',
              JobPhaseDto.paused: 'Paused at 41%',
              JobPhaseDto.failed: 'Failed',
              JobPhaseDto.unpacking: 'Unpacking',
              JobPhaseDto.committing: 'Checking',
            };
            for (final MapEntry(key: phase, value: words) in states.entries) {
              api.emitDownload(job('job1', phase));
              await tester.pump();
              await tester.pump();
              expect(status(tester, 'OpenSeaMap|baltic'), words);
            }
            api.installed = [installedPack('baltic-kap')];
            api.emitDownload(job('job1', JobPhaseDto.done, done: 815));
            await tester.pump();
            await tester.pump();
            expect(status(tester, 'OpenSeaMap|baltic'), 'On device');
          });

          testWidgets('downloads_away_from_here_stay_reachable_$where', (
            tester,
          ) async {
            api.jobs = [job('a', JobPhaseDto.downloading)];
            await pump(
              tester,
              density: density,
              linux: linux,
              // The Pacific: the Baltic is far away.
              centre: const LatLng(-40, -150),
            );
            expect(rowOf('baltic'), findsNothing);
            expect(find.byKey(const Key('noPacksHere')), findsOneWidget);
            await tester.tap(find.byKey(const Key('job_a')));
            await tester.pumpAndSettle();
            expect(find.byType(DownloadScreen), findsOneWidget);
            expect(find.byKey(const Key('pausea')), findsOneWidget);
          });

          testWidgets('a_pack_no_longer_listed_has_its_page_$where', (
            tester,
          ) async {
            api.jobs = [
              const DownloadJobDtoFixture().paused('x', 'gone', 'gone-kap'),
            ];
            await pump(tester, density: density, linux: linux);
            await tester.tap(find.byKey(const Key('job_x')));
            await tester.pumpAndSettle();
            expect(find.byKey(const Key('resumex')), findsOneWidget);
          });

          testWidgets('refresh_reloads_the_list_and_dates_it_$where', (
            tester,
          ) async {
            await pump(
              tester,
              density: density,
              linux: linux,
              size: const Size(500, 2000),
            );
            expect(find.byKey(const Key('listDate')), findsNothing);
            api.refreshResult = true;
            api.sources = [
              for (final s in [
                source('osm-kap', 'OpenSeaMap', SourceFormatDto.kap, [
                  pack('new-kap', 'Brand New', size: 10),
                ]),
              ])
                SourceDto(
                  id: s.id,
                  name: s.name,
                  publisher: s.publisher,
                  home: s.home,
                  format: s.format,
                  official: s.official,
                  planningOnly: s.planningOnly,
                  licence: s.licence,
                  licenceUrl: s.licenceUrl,
                  needsReader: s.needsReader,
                  listDate: '2026-12-23',
                  packs: s.packs,
                ),
            ];
            await tester.tap(find.byKey(const Key('refreshListButton')));
            await tester.pump();
            await tester.pump();
            // No box on the new pack: it is never dropped.
            expect(find.text('Area not known'), findsOneWidget);
            expect(find.text('Brand New'), findsOneWidget);
            expect(find.text('Baltic'), findsNothing);
            expect(find.text('Updated 23 Dec 2026'), findsOneWidget);
            expect(find.text('List updated.'), findsOneWidget);
            expect(
              api.downloadCalls.where((c) => c == 'refreshChartSources'),
              hasLength(1),
            );
          });

          testWidgets('offline_shows_saved_list_$where', (tester) async {
            api.downloadErrors['refreshChartSources'] = const BridgeError(
              kind: BridgeErrorKind.noInternet,
              message: 'No internet.',
            );
            await pump(
              tester,
              density: density,
              linux: linux,
              size: const Size(500, 2000),
            );
            expect(find.byKey(const Key('offlineNotice')), findsNothing);
            await tester.tap(find.byKey(const Key('refreshListButton')));
            await tester.pump();
            await tester.pump();
            expect(find.text(offlineLine), findsOneWidget);
            expect(
              offlineLine,
              'No internet. Your charts and alarms still work.',
            );
            // The saved list and its sizes stay.
            expect(find.text('Baltic'), findsOneWidget);
            expect(find.text('815 MB'), findsOneWidget);
            // Back online, with nothing newer on the server.
            api.downloadErrors.remove('refreshChartSources');
            await tester.tap(find.byKey(const Key('refreshListButton')));
            await tester.pump();
            await tester.pump();
            expect(find.text('Already up to date.'), findsOneWidget);
          });

          testWidgets('a_failed_refresh_is_said_in_plain_words_$where', (
            tester,
          ) async {
            await pump(
              tester,
              density: density,
              linux: linux,
              size: const Size(500, 2000),
            );
            for (final (kind, shown) in [
              (
                BridgeErrorKind.unreachable,
                "Can't reach the chart list. Check the internet and try again.",
              ),
              (
                BridgeErrorKind.serverError,
                "Can't refresh the list. Try again later.",
              ),
              (BridgeErrorKind.busy, 'proxy answered 403'),
            ]) {
              api.downloadErrors['refreshChartSources'] = BridgeError(
                kind: kind,
                message: 'proxy answered 403',
              );
              await tester.tap(find.byKey(const Key('refreshListButton')));
              await tester.pump();
              await tester.pump();
              expect(find.text(shown), findsOneWidget);
              expect(find.text('Baltic'), findsOneWidget);
            }
          });

          testWidgets('pack_crossing_180_drawn_and_listed_$where', (
            tester,
          ) async {
            for (final at in const [LatLng(-15, 179.5), LatLng(-15, -179.5)]) {
              await pump(tester, density: density, linux: linux, centre: at);
              expect(
                find.byKey(const Key('region_OpenSeaMap|fiji')),
                findsOneWidget,
                reason: 'centre $at',
              );
              // One outline in two open halves that meet at the date line
              // (not two closed boxes), and the name on it once.
              final lines = tester
                  .widget<PolylineLayer>(
                    find.byKey(const Key('packCrossingOutlines')),
                  )
                  .polylines;
              expect(lines, hasLength(2));
              expect(
                lines.map((l) => l.points.map((p) => p.longitude).toSet()),
                [
                  {180.0, 170.0},
                  {-180.0, -170.0},
                ],
              );
              expect(
                polygons(tester).where((p) => p.label == 'Fiji'),
                hasLength(1),
              );
              expect(
                polygons(tester).where(
                  (p) =>
                      p.points.any((l) => l.longitude == 170) &&
                      p.borderStrokeWidth > 0,
                ),
                isEmpty,
                reason: 'no closed box from 170 to -170',
              );
            }
          });

          testWidgets('outlines_use_the_theme_widths_$where', (tester) async {
            await pump(tester, density: density, linux: linux);
            final sizes = DhruvaSizes.forDensity(density);
            final widths = {
              for (final p in polygons(tester)) p.label: p.borderStrokeWidth,
            };
            expect(widths['Baltic'], sizes.packOutline);
            expect(widths['Europa1'], sizes.packOutline);
          });

          testWidgets('empty_here_says_so_$where', (tester) async {
            await pump(
              tester,
              density: density,
              linux: linux,
              centre: const LatLng(-40, 100),
            );
            expect(
              textOf(tester, 'noPacksHere'),
              'No charts to download here. Move the map or add your own files.',
            );
            expect(find.byKey(const Key('noOfficialHere')), findsNothing);
          });

          testWidgets('phone_opens_on_the_chart_view_$where', (tester) async {
            final view = ValueNotifier(around(baltic));
            addTearDown(view.dispose);
            await pump(
              tester,
              density: density,
              linux: linux,
              // Not used: there is a view.
              centre: const LatLng(-40, -150),
              view: view,
              size: const Size(500, 2000),
            );
            expect(rowOf('baltic'), findsOneWidget);
            expect(rowOf('europa1'), findsOneWidget);
            expect(rowOf('fiji'), findsNothing);
            // The page's map is as wide as the chart's view, no wider: it is
            // low, and all of a tall chart in it would show far more sea.
            final seen = camera(tester).visibleBounds;
            expect(seen.west, closeTo(15, 0.1));
            expect(seen.east, closeTo(25, 0.1));
            expect(camera(tester).center.latitude, closeTo(60.2, 0.3));
            expect(camera(tester).center.longitude, closeTo(20, 0.1));
            // It opens there; the map is then its own.
            view.value = around(const LatLng(-15, 175));
            await tester.pump();
            await tester.pump();
            expect(rowOf('baltic'), findsOneWidget);
            expect(rowOf('fiji'), findsNothing);
          });

          testWidgets('the_first_frame_lists_the_opening_view_$where', (
            tester,
          ) async {
            api.sources = mumbaiSources();
            final view = ValueNotifier(mumbai);
            addTearDown(view.dispose);
            await pump(
              tester,
              density: density,
              linux: linux,
              view: view,
              size: const Size(500, 2000),
            );
            final sea = find.byKey(const Key('region_osm-kap|arabian-kap'));
            expect(sea, findsOneWidget);
            await tester.pump(const Duration(seconds: 1));
            await tester.pump(const Duration(seconds: 1));
            expect(sea, findsOneWidget);
          });

          testWidgets('a_tiny_view_opens_at_zoom_9_$where', (tester) async {
            final view = ValueNotifier(
              LatLngBounds.unsafe(
                north: 60.001,
                south: 60,
                east: 20.001,
                west: 20,
              ),
            );
            addTearDown(view.dispose);
            await pump(tester, density: density, linux: linux, view: view);
            expect(camera(tester).zoom, closeTo(9, 1e-6));
          });

          testWidgets('a_view_across_180_opens_at_the_centre_$where', (
            tester,
          ) async {
            final view = ValueNotifier(
              LatLngBounds.worldSafe(
                north: -10,
                south: -20,
                longitudeCenter: 178,
                longitudeWidth: 20,
              ),
            );
            addTearDown(view.dispose);
            await pump(
              tester,
              density: density,
              linux: linux,
              centre: const LatLng(-15, 179),
              view: view,
            );
            expect(camera(tester).zoom, closeTo(6, 0.001));
            expect(camera(tester).center.longitude, closeTo(179, 0.05));
            expect(rowOf('fiji'), findsOneWidget);
          });

          testWidgets('mumbai_lists_what_covers_it_$where', (tester) async {
            api.sources = mumbaiSources();
            final view = ValueNotifier(mumbai);
            addTearDown(view.dispose);
            await pump(
              tester,
              density: density,
              linux: linux,
              view: view,
              size: const Size(500, 2000),
            );
            expect(find.text('This area'), findsOneWidget);
            expect(find.byKey(const Key('areaLine')), findsNothing);
            expect(
              textOf(tester, 'noOfficialHere'),
              'No official charts to download.',
            );
            expect(find.byKey(const Key('noPacksHere')), findsNothing);
            expect(find.text('Rhode Island'), findsNothing);
            final sea = find.byKey(const Key('region_osm-kap|arabian-kap'));
            final all = find.byKey(const Key('region_gshhg|gshhg-all'));
            expect(
              topOf(tester, find.text('Bigger areas')),
              lessThan(topOf(tester, sea)),
            );
            expect(find.text('Whole world'), findsNothing);
            expect(topOf(tester, sea), lessThan(topOf(tester, all)));
            // The world's box is not drawn, and a tap does not find it.
            expect(
              polygons(tester).where((p) => p.label == 'World coastline'),
              isEmpty,
            );
            final map = tester.widget<FlutterMap>(find.byType(FlutterMap));
            map.options.onTap!(
              const TapPosition(Offset.zero, Offset.zero),
              const LatLng(0, -40),
            );
            await tester.pumpAndSettle();
            expect(find.byType(DownloadScreen), findsNothing);
          });

          testWidgets('dragging_the_map_changes_the_list_$where', (
            tester,
          ) async {
            await pump(tester, density: density, linux: linux);
            expect(rowOf('baltic'), findsOneWidget);
            for (var i = 0; i < 6; i++) {
              await tester.drag(
                find.byKey(const Key('packMapBox')),
                const Offset(-400, 0),
              );
              await tester.pump(const Duration(seconds: 1));
            }
            await tester.pump();
            expect(rowOf('baltic'), findsNothing);
            // The search leaves the map where it was.
            final at = camera(tester).center;
            await search(tester, 'a');
            await search(tester, '');
            await tester.pump();
            expect(camera(tester).center.longitude, closeTo(at.longitude, 0.1));
          });

          testWidgets('a_pack_with_no_box_is_area_not_known_$where', (
            tester,
          ) async {
            api.sources = [
              source('x', 'Extra', SourceFormatDto.kap, [
                pack('nobox', 'Somewhere', size: 1),
              ]),
            ];
            await pump(
              tester,
              density: density,
              linux: linux,
              centre: const LatLng(-40, 100),
              size: const Size(500, 2000),
            );
            expect(find.byKey(const Key('noPacksHere')), findsOneWidget);
            expect(
              topOf(tester, find.text('Area not known')),
              lessThan(topOf(tester, find.byKey(const Key('region_x|nobox')))),
            );
          });

          testWidgets('many_areas_are_nearest_first_$where', (tester) async {
            api.sources = [many(13)];
            await pump(
              tester,
              density: density,
              linux: linux,
              size: const Size(500, 3000),
            );
            expect(
              textOf(tester, 'manyHere'),
              '13 areas. Zoom in to see fewer.',
            );
            double at(int i) =>
                topOf(tester, find.byKey(Key('region_many|p$i')));
            // All still listed; the nearest (the largest) first.
            for (var i = 1; i < 13; i++) {
              expect(at(i), lessThan(at(i - 1)));
            }
          });

          testWidgets('twelve_areas_are_smallest_first_$where', (tester) async {
            api.sources = [many(12)];
            await pump(
              tester,
              density: density,
              linux: linux,
              size: const Size(500, 3000),
            );
            expect(find.byKey(const Key('manyHere')), findsNothing);
            expect(
              topOf(tester, find.byKey(const Key('region_many|p0'))),
              lessThan(topOf(tester, find.byKey(const Key('region_many|p11')))),
            );
          });

          testWidgets('all_areas_and_back_$where', (tester) async {
            api.sources = [...mumbaiSources(), many(2)];
            final view = ValueNotifier(mumbai);
            addTearDown(view.dispose);
            await pump(
              tester,
              density: density,
              linux: linux,
              view: view,
              size: const Size(500, 2400),
            );
            expect(find.text('Rhode Island'), findsNothing);
            await tester.tap(find.byKey(const Key('allAreasButton')));
            await tester.pump();
            expect(find.text('All areas'), findsOneWidget);
            expect(find.text('5 areas'), findsOneWidget);
            expect(find.byKey(const Key('areaLine')), findsNothing);
            expect(find.byKey(const Key('noOfficialHere')), findsNothing);
            expect(find.byType(PackMap), findsOneWidget);
            // By source, by name within it.
            // OpenSeaMap's two sources are one section.
            final names = [
              'OpenSeaMap',
              'Arabian Sea',
              'P0',
              'P1',
              'GSHHG world coastline',
              'World coastline',
              'NOAA, official',
              'Rhode Island',
            ];
            expect(find.text('NOAA ENC'), findsNothing);
            expect(find.text('Many'), findsNothing);
            expect(
              find.text('OpenSeaMap'),
              findsOneWidget,
              reason: 'one heading for both',
            );
            for (var i = 1; i < names.length; i++) {
              expect(
                topOf(tester, find.text(names[i - 1]).first),
                lessThan(topOf(tester, find.text(names[i]).first)),
                reason: names[i],
              );
            }
            await tester.tap(find.byKey(const Key('thisAreaButton')));
            await tester.pump();
            expect(find.text('This area'), findsOneWidget);
            expect(find.text('Rhode Island'), findsNothing);
          });

          testWidgets('search_is_the_whole_world_in_both_modes_$where', (
            tester,
          ) async {
            api.sources = mumbaiSources();
            final view = ValueNotifier(mumbai);
            addTearDown(view.dispose);
            await pump(
              tester,
              density: density,
              linux: linux,
              view: view,
              size: const Size(500, 2000),
            );
            await search(tester, 'rhode');
            expect(find.text('Rhode Island'), findsOneWidget);
            await search(tester, '');
            await tester.tap(find.byKey(const Key('allAreasButton')));
            await tester.pump();
            await search(tester, 'rhode');
            expect(find.text('Rhode Island'), findsOneWidget);
            expect(find.text('1 area'), findsOneWidget);
            await search(tester, '');
            expect(find.byKey(const Key('thisAreaButton')), findsOneWidget);
          });

          testWidgets('tap_targets_min_size_$where', (tester) async {
            await pump(tester, density: density, linux: linux);
            final floor = DhruvaSizes.forDensity(density).tapFloor;
            api.emitDownload(job('a', JobPhaseDto.downloading));
            api.emitDownload(
              const DownloadJobDtoFixture().paused('b', 'gone', 'gone-kap'),
            );
            await tester.pump();
            await tester.pump();
            final tappable = find.byWidgetPredicate(
              (w) =>
                  w is FilledButton ||
                  w is OutlinedButton ||
                  w is TextButton ||
                  w is IconButton ||
                  w is TextField ||
                  (w is InkWell && w.onTap != null),
            );
            expect(tappable, findsWidgets);
            for (final e in tappable.evaluate()) {
              final size = tester.getSize(find.byWidget(e.widget));
              expect(
                size.height,
                greaterThanOrEqualTo(floor),
                reason: '${e.widget}',
              );
              expect(
                size.width,
                greaterThanOrEqualTo(floor),
                reason: '${e.widget}',
              );
            }
          });

          if (groupMode == ColourModeDto.night) {
            testWidgets('night_has_no_white_$where', (tester) async {
              api.jobs = [
                job('a', JobPhaseDto.downloading),
                job('b', JobPhaseDto.paused, why: PauseWhyDto.metered),
                job('c', JobPhaseDto.failed, failed: 'Check failed.'),
              ];
              api.downloadErrors['refreshChartSources'] = const BridgeError(
                kind: BridgeErrorKind.noInternet,
                message: 'No internet.',
              );
              await pump(
                tester,
                density: density,
                linux: linux,
                mode: ColourModeDto.night,
                size: const Size(500, 2000),
              );
              expectNoWhite(tester, find.byType(GetChartsScreen));
              await tester.scrollUntilVisible(
                find.byKey(const Key('refreshListButton')),
                200,
                scrollable: find.byType(Scrollable).last,
              );
              await tester.tap(find.byKey(const Key('refreshListButton')));
              await tester.pumpAndSettle();
              expectNoWhite(tester, find.byType(GetChartsScreen));
              // The outline colours too: red, never white.
              final colours = [
                for (final p in polygons(tester)) p.borderColor,
                for (final l
                    in tester
                        .widget<PolylineLayer>(
                          find.byKey(const Key('packCrossingOutlines')),
                        )
                        .polylines)
                  l.color,
              ];
              expect(colours, isNotEmpty);
              for (final c in colours) {
                expect(c, isNot(const Color(0xFFFFFFFF)));
                expect(c.r, greaterThanOrEqualTo(c.b));
              }
            });
          }
        }
      }
    });
  }

  // ---- Places ----

  final bombay = town('Mumbai', 'India', 19.07, 72.88);
  final wales = town('Newport', 'Wales, United Kingdom', 51.59, -3);
  final rhode = town('Newport', 'Rhode Island, United States', 41.49, -71.31);
  const nothing = 'Nothing found. Try a town, a sea or a country.';

  /// The rows of the list that are packs, by key.
  Finder packRow(String key) => find.byKey(Key('region_$key'));

  group('places', () {
    for (final density in densities) {
      for (final linux in [false, true]) {
        final where = '${density.name}_${linux ? 'linux' : 'default'}';

        Future<void> open(
          WidgetTester tester, {
          Size size = const Size(500, 2000),
          ColourModeDto mode = ColourModeDto.day,
        }) => pump(
          tester,
          density: density,
          linux: linux,
          size: size,
          mode: mode,
        );

        /// Type, then let the engine's answer in.
        Future<void> type(WidgetTester tester, String text) async {
          await search(tester, text);
          await tester.pump();
        }

        testWidgets('a_town_lists_the_packs_that_cover_it_$where', (
          tester,
        ) async {
          api.sources = mumbaiSources();
          api.places = (_) => [bombay];
          await open(tester);
          await type(tester, 'Mumbai');
          expect(api.placeSearches, ['Mumbai']);
          final sea = packRow('osm-kap|arabian-kap');
          expect(
            topOf(tester, find.text('Mumbai, India')),
            lessThan(topOf(tester, sea)),
          );
          // Not the whole world, nor a pack far off.
          expect(packRow('gshhg|gshhg-all'), findsNothing);
          expect(find.text('Rhode Island'), findsNothing);
          expect(find.textContaining(' area'), findsNothing);
          expect(find.text(nothing), findsNothing);
          expect(find.text('Other places'), findsNothing);
          expect(find.byKey(const Key('noPacksForPlace')), findsNothing);
        });

        testWidgets('a_pack_found_by_name_is_not_repeated_$where', (
          tester,
        ) async {
          api.places = (_) => [place('Baltic Sea', '', box(10, 53, 30, 66))];
          await open(tester);
          await type(tester, 'balt');
          expect(find.text('1 area'), findsOneWidget);
          expect(packRow('OpenSeaMap|baltic'), findsOneWidget);
          final europa = packRow('OpenSeaMap|europa1');
          expect(
            topOf(tester, find.text('Baltic Sea')),
            lessThan(topOf(tester, europa)),
          );
          expect(
            topOf(tester, packRow('OpenSeaMap|baltic')),
            lessThan(topOf(tester, find.text('Baltic Sea'))),
          );
          // North Sea only touches it, at 10° E.
          expect(packRow('OpenSeaMap|north-sea'), findsNothing);

          // All its packs are above: no heading for it.
          api.places = (_) => [town('Baltic', 'Nowhere', 40, 16)];
          api.sources = [
            source('osm-kap', 'OpenSeaMap', SourceFormatDto.kap, [
              pack('a', 'Adria', size: 1, bbox: box(12, 39, 20, 46)),
            ]),
          ];
          api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
          await tester.pump();
          await type(tester, 'adria');
          expect(packRow('osm-kap|a'), findsOneWidget);
          expect(find.text('Baltic, Nowhere'), findsNothing);
          expect(find.byKey(const Key('noPacksForPlace')), findsNothing);
          expect(find.text(nothing), findsNothing);
        });

        testWidgets('a_tap_on_another_place_shows_it_$where', (tester) async {
          api.places = (_) => [wales, rhode];
          api.sources = [
            ...fixtureSources(),
            source(
              'ri',
              'NOAA ENC',
              SourceFormatDto.s57,
              [pack('ri', 'RI', size: 9, bbox: box(-72, 41, -71, 42))],
              publisher: 'NOAA',
              official: true,
              planningOnly: false,
            ),
          ];
          // Short, so the list has to scroll.
          await open(tester, size: const Size(500, 320));
          await type(tester, 'newport');
          final other = find.byKey(const Key('place_1'));
          await tester.scrollUntilVisible(
            other,
            100,
            scrollable: find.byType(Scrollable).last,
          );
          await tester.pump();
          expect(
            find.text('Other places', skipOffstage: false),
            findsOneWidget,
          );
          expect(find.byKey(const Key('place_0')), findsNothing);
          expect(
            find.descendant(
              of: other,
              matching: find.text('Rhode Island, United States'),
            ),
            findsOneWidget,
          );
          expect(
            find.descendant(
              of: other,
              matching: find.byIcon(Icons.chevron_right),
            ),
            findsOneWidget,
          );
          final sizes = DhruvaSizes.forDensity(density);
          expect(
            tester.getSize(other).height,
            greaterThanOrEqualTo(sizes.tile),
          );
          await tester.tap(other);
          await tester.pump();
          await tester.pump();
          // Back at the top, with the place now shown.
          expect(
            find.text('Newport, Rhode Island, United States'),
            findsOneWidget,
          );
          expect(packRow('ri|ri'), findsOneWidget);
          await tester.scrollUntilVisible(
            find.byKey(const Key('place_0')),
            100,
            scrollable: find.byType(Scrollable).last,
          );
          expect(find.byKey(const Key('place_1')), findsNothing);
          expect(tester.takeException(), isNull);
        });

        testWidgets('beside_the_chart_a_tap_moves_it_$where', (tester) async {
          api.places = (_) => [wales, rhode, town('Taveuni', '', -16.8, 179.9)];
          final view = ValueNotifier(around(baltic));
          addTearDown(view.dispose);
          final fits = <PackBoxDto>[];
          final outlines = <List<PackOutline>>[];
          await pumpSide(
            tester,
            view: view,
            onOutlines: outlines.add,
            onFit: fits.add,
            density: density,
            linux: linux,
            size: const Size(1280, 1400),
          );
          await type(tester, 'new');
          // Typing never moves the chart.
          expect(fits, isEmpty);
          // The outlines are of what is listed: these two cover Newport.
          expect(outlines.last.map((o) => o.box.westDeg), [-5, -30]);
          await tester.tap(find.byKey(const Key('place_1')));
          await tester.pump();
          await tester.pump();
          final at = fits.single;
          expect(at.westDeg, closeTo(-71.56, 1e-9));
          expect(at.eastDeg, closeTo(-71.06, 1e-9));
          expect(at.southDeg, closeTo(41.24, 1e-9));
          expect(at.northDeg, closeTo(41.74, 1e-9));
          expect(outlines.last, isEmpty);
          // Across the date line, west is larger than east.
          await tester.tap(find.byKey(const Key('place_2')));
          await tester.pump();
          await tester.pump();
          expect(fits.last.westDeg, closeTo(179.65, 1e-9));
          expect(fits.last.eastDeg, closeTo(-179.85, 1e-9));
        });

        testWidgets('a_place_with_an_area_is_fitted_as_it_is_$where', (
          tester,
        ) async {
          final sea = place('Irish Sea', '', box(-6.5, 51.5, -2.7, 55));
          api.places = (_) => [wales, sea];
          final view = ValueNotifier(around(baltic));
          addTearDown(view.dispose);
          final fits = <PackBoxDto>[];
          await pumpSide(
            tester,
            view: view,
            onOutlines: (_) {},
            onFit: fits.add,
            density: density,
            linux: linux,
          );
          await type(tester, 'sea');
          await tester.tap(find.byKey(const Key('place_1')));
          await tester.pump();
          expect(fits, [sea.area]);
        });

        testWidgets('a_place_with_no_packs_says_so_$where', (tester) async {
          api.places = (_) => [town('Ushuaia', 'Argentina', -54.8, -68.3)];
          await open(tester);
          await type(tester, 'ushuaia');
          expect(find.text('Ushuaia, Argentina'), findsOneWidget);
          expect(
            textOf(tester, 'noPacksForPlace'),
            'No charts to download for Ushuaia.',
          );
          expect(find.text(nothing), findsNothing);
        });

        testWidgets('nothing_found_only_once_answered_$where', (tester) async {
          await api.close();
          final slow = _SlowPlaces()..sources = fixtureSources();
          api = slow;
          controller.dispose();
          controller = DownloadsController(api: api);
          await open(tester);
          await search(tester, 'zzq');
          await tester.pump(const Duration(seconds: 1));
          expect(find.text(nothing), findsNothing);
          slow.asked['zzq']!.complete(const []);
          await tester.pump();
          await tester.pump();
          expect(find.text(nothing), findsOneWidget);
          // Nor for the next text, before its answer.
          await search(tester, 'zzqx');
          expect(find.text(nothing), findsNothing);
        });

        testWidgets('a_late_answer_for_an_old_text_is_dropped_$where', (
          tester,
        ) async {
          await api.close();
          final slow = _SlowPlaces()..sources = fixtureSources();
          api = slow;
          controller.dispose();
          controller = DownloadsController(api: api);
          await open(tester);
          await search(tester, 'new');
          await search(tester, 'newport');
          slow.asked['newport']!.complete([wales]);
          await tester.pump();
          slow.asked['new']!.complete([bombay]);
          await tester.pump();
          expect(find.text('Newport, Wales, United Kingdom'), findsOneWidget);
          expect(find.textContaining('Mumbai'), findsNothing);
          // The old places stay until the new answer comes.
          await search(tester, 'mum');
          expect(find.text('Newport, Wales, United Kingdom'), findsOneWidget);
          slow.asked['mum']!.complete([bombay]);
          await tester.pump();
          expect(find.textContaining('Newport'), findsNothing);
          expect(find.text('Mumbai, India'), findsOneWidget);
          // The page goes before the answer: nothing happens.
          await search(tester, 'gone');
          await tester.pumpWidget(const SizedBox());
          slow.asked['gone']!.complete([wales]);
          await tester.pump();
          expect(tester.takeException(), isNull);
        });

        testWidgets('a_new_text_shows_the_first_place_$where', (tester) async {
          api.places = (_) => [wales, rhode];
          await open(tester);
          await type(tester, 'newport');
          await tester.tap(find.byKey(const Key('place_1')));
          await tester.pump();
          expect(find.byKey(const Key('place_0')), findsOneWidget);
          await type(tester, 'newpor');
          expect(find.byKey(const Key('place_0')), findsNothing);
          expect(find.byKey(const Key('place_1')), findsOneWidget);
        });

        testWidgets('an_engine_error_leaves_the_packs_$where', (tester) async {
          api.places = (_) => throw const BridgeError(
            kind: BridgeErrorKind.busy,
            message: 'no list',
          );
          await open(tester);
          await type(tester, 'adria');
          expect(packRow('OpenSeaMap|adria'), findsOneWidget);
          expect(find.text('no list'), findsNothing);
          await type(tester, 'atlantis');
          expect(find.text(nothing), findsOneWidget);
          expect(tester.takeException(), isNull);
        });

        testWidgets('clearing_the_text_goes_back_to_the_area_$where', (
          tester,
        ) async {
          api.places = (_) => [wales, rhode];
          await open(tester);
          await type(tester, 'newport');
          expect(find.text('Other places'), findsOneWidget);
          await type(tester, '');
          expect(find.text('Other places'), findsNothing);
          expect(find.textContaining('Newport'), findsNothing);
          expect(find.text('This area'), findsOneWidget);
          expect(find.byType(PackMap), findsOneWidget);
          expect(api.placeSearches, ['newport']);
        });

        testWidgets('places_at_large_text_on_a_phone_$where', (tester) async {
          api.places = (_) => [
            rhode,
            town('Llanfairpwllgwyngyll', 'Wales, United Kingdom', 53.2, -4.2),
            town('Ushuaia', 'Tierra del Fuego, Argentina', -54.8, -68.3),
          ];
          tester.platformDispatcher.textScaleFactorTestValue = 2;
          addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
          await open(tester, size: const Size(360, 640));
          await type(tester, 'a place');
          await tester.scrollUntilVisible(
            find.byKey(const Key('place_2')),
            200,
            scrollable: find.byType(Scrollable).last,
          );
          expect(tester.takeException(), isNull, reason: 'no overflow');
          // Wholly in view: a tall row can be half past the edge.
          await tester.ensureVisible(find.byKey(const Key('place_2')));
          await tester.pump();
          await tester.tap(find.byKey(const Key('place_2')));
          await tester.pump();
          await tester.pump();
          // The list builds what is near: the line is under the heading.
          await tester.scrollUntilVisible(
            find.byKey(const Key('noPacksForPlace')),
            100,
            scrollable: find.byType(Scrollable).last,
          );
          expect(find.byKey(const Key('noPacksForPlace')), findsOneWidget);
          expect(tester.takeException(), isNull, reason: 'no overflow');
        });

        testWidgets('places_at_night_have_no_white_$where', (tester) async {
          api.places = (_) => [wales, rhode];
          await open(tester, mode: ColourModeDto.night);
          await type(tester, 'newport');
          expect(find.text('Other places'), findsOneWidget);
          expectNoWhite(tester, find.byType(GetChartsScreen));
        });
      }
    }
  });

  // ---- Settings ----

  for (final mode in ColourModeDto.values) {
    for (final linux in [false, true]) {
      for (final density in densities) {
        for (final android in [false, true]) {
          testWidgets('settings_has_get_charts_${mode.name}_${density.name}_'
              '${linux ? 'linux' : 'default'}_android$android', (tester) async {
            linuxIf(linux);
            final platform = FakeSettingsPlatform()..isAndroid = android;
            final importer = ChartImportController(
              api: api,
              platform: FakeChartImportPlatform(),
            );
            final watch = AnchorWatch(
              api: api,
              hub: AlarmHub(
                service: FakeAlarmService(),
                player: FakeAlarmPlayer(),
              ),
            )..start();
            addTearDown(() {
              watch.dispose();
              importer.dispose();
            });
            tester.view.physicalSize = const Size(800, 2400);
            tester.view.devicePixelRatio = 1;
            addTearDown(tester.view.reset);
            await tester.pumpWidget(
              MaterialApp(
                theme: DhruvaTheme.of(mode, density: density),
                home: SettingsScreen(
                  api: api,
                  watch: watch,
                  mode: ValueNotifier(mode),
                  size: ValueNotifier(UiSize.auto),
                  onSizeChanged: (_) {},
                  mapCentre: () => baltic,
                  platform: platform,
                  chartImport: android ? importer : null,
                  downloads: controller,
                  network: network,
                ),
              ),
            );
            await tester.pump(const Duration(milliseconds: 100));
            await openSettingsRow(tester, 'charts');
            final get = find.byKey(const Key('getChartsButton'));
            expect(get, findsOneWidget);
            if (mode == ColourModeDto.night) expectNoWhite(tester, get);
            expect(find.text('Get charts'), findsOneWidget);
            // First among the ways to add charts.
            final other = find.byKey(const Key('addFilesButton'));
            final g = tester.getTopLeft(get);
            final o = tester.getTopLeft(other);
            expect(g.dy < o.dy || (g.dy == o.dy && g.dx < o.dx), isTrue);
            expect(
              tester.getSize(get).height,
              greaterThanOrEqualTo(DhruvaSizes.forDensity(density).tapFloor),
            );
            await tester.tap(get);
            await tester.pumpAndSettle();
            expect(find.byType(GetChartsScreen), findsOneWidget);
            // It opens where the chart was looking.
            expect(rowOf('baltic'), findsOne);
          });
        }
      }
    }
  }

  testWidgets('settings_without_downloads_has_no_get_charts', (tester) async {
    final watch = AnchorWatch(
      api: api,
      hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
    )..start();
    addTearDown(watch.dispose);
    tester.view.physicalSize = const Size(800, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day),
        home: SettingsScreen(
          api: api,
          watch: watch,
          mode: ValueNotifier(ColourModeDto.day),
          size: ValueNotifier(UiSize.auto),
          onSizeChanged: (_) {},
          mapCentre: () => baltic,
          platform: FakeSettingsPlatform(),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await openSettingsRow(tester, 'charts');
    expect(find.byKey(const Key('getChartsButton')), findsNothing);
  });

  // ---- Chart sheet ----

  for (final mode in ColourModeDto.values) {
    for (final linux in [false, true]) {
      for (final ui in [UiSize.comfortable, UiSize.compact]) {
        testWidgets('empty_map_offers_get_charts_${mode.name}_${ui.name}_'
            '${linux ? 'linux' : 'default'}', (tester) async {
          linuxIf(linux);
          // Charts, but none near the test view; two groups.
          api.chartList = [
            const ChartInfoDto(
              path: '/c/far/a.kap',
              name: 'a',
              kind: ChartKindDto.bsb,
              south: -5,
              west: 54,
              north: -3,
              east: 56,
              scale: 50000,
            ),
          ];
          api.groups.addAll([
            ChartGroupDto(id: 'g1', name: 'West coast', elements: const []),
            ChartGroupDto(id: 'g2', name: 'Islands', elements: const []),
          ]);
          tester.view.physicalSize = const Size(800, 2400);
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            DhruvaApp(
              initialChartView: testView,
              api: api,
              tidePrefs: TidePrefsController(store: _MemStore()),
              initialSize: ui,
              initialMode: mode,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          await tester.tap(find.byKey(const Key('groupButton')));
          await tester.pumpAndSettle();
          if (mode == ColourModeDto.night) {
            expectNoWhite(tester, find.byKey(const Key('groupSheet')));
          }
          expect(
            find.descendant(
              of: find.byKey(const Key('noChartsHere')),
              matching: find.text('No charts here'),
            ),
            findsOneWidget,
          );
          // One button: nothing covers this view.
          expect(find.text('Get charts'), findsOneWidget);
          final button = find.byKey(const Key('getCharts_all'));
          expect(
            tester.getSize(button).height,
            greaterThanOrEqualTo(
              DhruvaSizes.forDensity(
                ui == UiSize.compact
                    ? UiDensity.compact
                    : UiDensity.comfortable,
              ).tapFloor,
            ),
          );
          await tester.tap(button);
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('groupSheet')), findsNothing);
          expect(find.byType(GetChartsScreen), findsOneWidget);
          // No group was picked on the way.
          expect(api.activeGroup, isNull);
        });
      }
    }
  }

  group('cancel', () {
    test('a failed cancel keeps the job', () async {
      api.jobs = [job('a', JobPhaseDto.downloading)];
      await controller.load();
      api.downloadErrors['cancelDownload'] = const BridgeError(
        kind: BridgeErrorKind.busy,
        message: 'busy',
      );
      await expectLater(controller.cancel('a'), throwsA(isA<BridgeError>()));
      expect(controller.jobs, hasLength(1));
    });
  });

  group('controller', () {
    test('a_cancelled_job_the_engine_keeps_shows_again', () async {
      api.jobs = [job('a', JobPhaseDto.downloading)];
      await controller.load();
      await controller.cancel('a');
      expect(controller.jobs, isEmpty);
      // The engine's usual answer stays hidden.
      api.emitDownload(job('a', JobPhaseDto.failed, failed: 'Cancelled'));
      await Future<void>.delayed(Duration.zero);
      expect(controller.jobs, isEmpty);
      // It could not put the old charts back: the job is kept, and shown.
      // The engine says so with the flag; the text is only shown.
      const kept = 'The old charts could not be put back.';
      api.emitDownload(
        job('a', JobPhaseDto.failed, failed: kept, keptAfterCancel: true),
      );
      await Future<void>.delayed(Duration.zero);
      expect(controller.jobs.single.failedWhy, kept);
    });

    test('a_dropped_job_stays_hidden_whatever_its_text', () async {
      api.jobs = [job('a', JobPhaseDto.downloading)];
      await controller.load();
      await controller.cancel('a');
      // Not kept: hidden even when the text is not "Cancelled".
      api.emitDownload(job('a', JobPhaseDto.failed, failed: 'Annulé'));
      await Future<void>.delayed(Duration.zero);
      expect(controller.jobs, isEmpty);
    });

    test('a_kept_job_in_the_list_shows_after_cancel', () async {
      api.jobs = [job('a', JobPhaseDto.downloading)];
      await controller.load();
      await controller.cancel('a');
      api.jobs = [
        job('a', JobPhaseDto.failed, failed: 'x', keptAfterCancel: true),
      ];
      await api.close();
      await Future<void>.delayed(Duration.zero);
      await controller.load();
      expect(controller.jobs.map((j) => j.id), ['a']);
    });

    test('discarding_a_failed_job_hides_it', () async {
      api.jobs = [job('f', JobPhaseDto.failed, failed: 'Check failed.')];
      await controller.load();
      await controller.cancel('f');
      expect(controller.jobs, isEmpty);
      api.emitDownload(job('f', JobPhaseDto.failed, failed: 'Cancelled'));
      await Future<void>.delayed(Duration.zero);
      expect(controller.jobs, isEmpty);
    });

    test('load tries again after a failed read', () async {
      api.jobs = [job('a', JobPhaseDto.downloading)];
      api.downloadErrors['downloads'] = const BridgeError(
        kind: BridgeErrorKind.store,
        message: 'x',
      );
      await controller.load();
      expect(controller.jobs, isEmpty);
      api.downloadErrors.clear();
      await controller.load();
      expect(controller.jobs.map((j) => j.id), ['a']);
      await controller.load();
      expect(api.downloadCalls.where((c) => c == 'downloads'), hasLength(2));
    });

    test('load tries again after the event stream ended', () async {
      await controller.load();
      await api.close();
      await Future<void>.delayed(Duration.zero);
      await controller.load();
      expect(api.downloadCalls.where((c) => c == 'downloads'), hasLength(2));
    });
  });

  // A sailor who already has charts still reaches the downloader.
  testWidgets('app_with_charts_reaches_get_charts_from_settings', (
    tester,
  ) async {
    api.chartList = [
      const ChartInfoDto(
        path: '/c/west/a.kap',
        name: 'a',
        kind: ChartKindDto.bsb,
        south: 17,
        west: 71,
        north: 20,
        east: 74,
        scale: 50000,
      ),
    ];
    tester.view.physicalSize = const Size(800, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        tidePrefs: TidePrefsController(store: _MemStore()),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
    await openSettingsRow(tester, 'charts');
    final get = find.byKey(const Key('getChartsButton'));
    expect(get, findsOneWidget);
    await tester.tap(get);
    await tester.pumpAndSettle();
    expect(find.byType(GetChartsScreen), findsOneWidget);
  });

  testWidgets('covered_map_has_no_get_charts_button', (tester) async {
    api.chartList = [
      const ChartInfoDto(
        path: '/c/west/a.kap',
        name: 'a',
        kind: ChartKindDto.bsb,
        south: 17,
        west: 71,
        north: 20,
        east: 74,
        scale: 50000,
      ),
    ];
    api.chartsHereList = [
      ChartHereDto(
        info: api.chartList.single,
        state: ChartHereStateDto.on_,
        folder: '/c/west',
        folderName: 'west',
        folderTotal: 1,
        onTop: false,
      ),
    ];
    tester.view.physicalSize = const Size(800, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        tidePrefs: TidePrefsController(store: _MemStore()),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('groupButton')));
    await tester.pumpAndSettle();
    expect(find.text('Get charts'), findsNothing);
  });
}
