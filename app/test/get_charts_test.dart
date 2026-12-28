// SPDX-License-Identifier: GPL-3.0-or-later

// Get charts (mocks A, B, G): map and list, with the downloads; the entry
// points in Settings and the chart sheet; the box that crosses 180°.
// Compact and Comfortable, Day, Dusk and Night, and as Linux.

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/downloads/download_screen.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/downloads/get_charts_screen.dart';
import 'package:dhruva/downloads/pack_map.dart';
import 'package:dhruva/downloads/updates_list.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/sidebar.dart';
import 'package:dhruva/settings/chart_import_controller.dart';
import 'package:dhruva/settings/settings_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/settings/chart_view.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/segments.dart';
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

  // The Baltic is under the cross; the map's smaller packs sort first.
  const baltic = LatLng(60, 20);

  Future<void> pump(
    WidgetTester tester, {
    UiDensity density = UiDensity.comfortable,
    ColourModeDto? mode,
    bool linux = false,
    LatLng centre = baltic,
    Size size = const Size(500, 1000),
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
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
  }

  List<Polygon> polygons(WidgetTester tester) => tester
      .widget<PolygonLayer>(find.byKey(const Key('packOutlines')))
      .polygons;

  group('regions', () {
    test('one row per region, smallest first at a point', () {
      final r = regionsOf(fixtureSources());
      expect(r.regions.map((e) => e.title), [
        'Baltic',
        'North Sea',
        'Europa1',
        'Adria',
        'Fiji',
        'California',
      ]);
      expect(r.unavailable.single.id, 'open-waters');
      final baltic = r.regions.first;
      expect(baltic.forms.map((f) => f.key), [
        'osm-kap/baltic-kap',
        'osm-mbtiles/baltic-mbtiles',
      ]);
      expect(baltic.bytes, mb(815));
      final here = regionsAt(r.regions, const LatLng(60, 20));
      expect(here.map((e) => e.title), ['Baltic', 'Europa1']);
    });

    test('a box across 180 holds both sides of it', () {
      final fiji = box(170, -20, -170, -10);
      expect(boxContains(fiji, const LatLng(-15, 179.5)), isTrue);
      expect(boxContains(fiji, const LatLng(-15, -179.5)), isTrue);
      expect(boxContains(fiji, const LatLng(-15, 0)), isFalse);
      expect(boxContains(fiji, const LatLng(-25, 179.5)), isFalse);
      // One outline, cut at 180 where the map ends: the halves meet there.
      final parts = crossingParts(fiji);
      expect(parts, hasLength(2));
      expect(parts[0].first, const LatLng(-10, 180));
      expect(parts[0].last, const LatLng(-20, 180));
      expect(parts[1].first, const LatLng(-10, -180));
      expect(parts[1].last, const LatLng(-20, -180));
      expect(parts[0].map((p) => p.longitude).toSet(), {180.0, 170.0});
      expect(parts[1].map((p) => p.longitude).toSet(), {-180.0, -170.0});
    });

    test('editions read as dates', () {
      expect(formatEdition('2026-05-25'), '25 May 2026');
      expect(formatEdition('spring'), 'spring');
    });
  });

  // ---- One list (Part 3, task 3.6) ----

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

        testWidgets('no_tabs_$where', (tester) async {
          await pump(tester, density: density, linux: linux);
          for (final k in ['tabMap', 'tabList', 'tabDownloads']) {
            expect(find.byKey(Key(k)), findsNothing, reason: k);
          }
          expect(find.byType(Segments<Object?>), findsNothing);
          expect(find.text('Downloads'), findsNothing);
          expect(find.text('List'), findsNothing);
          // The map above the list stays on a narrow screen; the packs
          // here are rows of the one list, smallest first.
          expect(find.byType(PackMap), findsOneWidget);
          final baltic = tester.getTopLeft(
            find.byKey(const Key('region_OpenSeaMap|baltic')),
          );
          final europa = tester.getTopLeft(
            find.byKey(const Key('region_OpenSeaMap|europa1')),
          );
          expect(baltic.dy, lessThan(europa.dy));
          expect(find.text('815 MB'), findsOneWidget);
          expect(tester.takeException(), isNull);
        });

        testWidgets('downloading_row_shows_progress_$where', (tester) async {
          api.jobs = [job('a', JobPhaseDto.downloading)];
          await pump(tester, density: density, linux: linux);
          final status = find.byKey(const Key('rowStatus_OpenSeaMap|baltic'));
          expect(tester.widget<Text>(status).data, 'Downloading');
          // The Download button is gone while it runs.
          expect(
            find.byKey(const Key('downloadRegion_OpenSeaMap|baltic')),
            findsNothing,
          );
          final bar = find.descendant(
            of: find.byKey(const Key('job_a')),
            matching: find.byType(LinearProgressIndicator),
          );
          expect(
            tester.widget<LinearProgressIndicator>(bar).value,
            closeTo(342 / 815, 0.001),
          );
          expect(find.text('342 of 815 MB'), findsOneWidget);
          // Pause still reaches the engine.
          await tester.tap(find.byKey(const Key('pausea')));
          await tester.pump();
          expect(api.downloadCalls, contains('pauseDownload a'));
          // Finished: the row says Downloaded, with the job's Details.
          api.installed = [installedPack('baltic-kap')];
          api.emitDownload(job('a', JobPhaseDto.done, done: 815, total: 815));
          await tester.pump();
          await tester.pump();
          expect(tester.widget<Text>(status).data, 'Downloaded');
          expect(find.byKey(const Key('detailsa')), findsOneWidget);
          // A row nobody is getting offers Download.
          expect(
            find.byKey(const Key('downloadRegion_OpenSeaMap|europa1')),
            findsOneWidget,
          );
        });

        testWidgets('refresh_and_updates_in_menu_$where', (tester) async {
          api.installed = [installedPack('baltic-kap')];
          await pump(tester, density: density, linux: linux);
          // Out of sight until the ⋯ is opened.
          expect(find.byKey(const Key('refreshListButton')), findsNothing);
          expect(find.byKey(const Key('openUpdatesButton')), findsNothing);
          final more = find.byKey(const Key('moreButton'));
          final floor = DhruvaSizes.forDensity(density).tapFloor;
          expect(tester.getSize(more).width, greaterThanOrEqualTo(floor));
          expect(tester.getSize(more).height, greaterThanOrEqualTo(floor));
          await tester.tap(more);
          await tester.pumpAndSettle();
          expect(find.text('Refresh list'), findsOneWidget);
          expect(find.text('Check for updates'), findsOneWidget);
          api.refreshResult = true;
          await tester.tap(find.byKey(const Key('refreshListButton')));
          await tester.pumpAndSettle();
          expect(
            api.downloadCalls.where((c) => c == 'refreshChartSources'),
            hasLength(1),
          );
          expect(find.text('The list is up to date now.'), findsOneWidget);
          await tester.tap(more);
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('openUpdatesButton')));
          await tester.pumpAndSettle();
          expect(find.byType(UpdatesScreen), findsOneWidget);
        });

        testWidgets('no_updates_entry_without_downloaded_packs_$where', (
          tester,
        ) async {
          api.installed = [];
          await pump(tester, density: density, linux: linux);
          await tester.tap(find.byKey(const Key('moreButton')));
          await tester.pumpAndSettle();
          expect(find.text('Refresh list'), findsOneWidget);
          expect(find.text('Check for updates'), findsNothing);
        });

        testWidgets('multi_source_region_opens_in_place_$where', (
          tester,
        ) async {
          await pump(tester, density: density, linux: linux);
          // Baltic comes from two sources; Adria from one.
          await tester.tap(
            find.byKey(const Key('downloadRegion_OpenSeaMap|baltic')),
          );
          await tester.pumpAndSettle();
          expect(find.byType(DownloadScreen), findsNothing);
          expect(find.text('Smaller download · KAP'), findsOneWidget);
          expect(find.text('Single file · MBTiles'), findsOneWidget);
          expect(find.text('1.8 GB'), findsOneWidget);
          expect(
            api.downloadCalls.where((c) => c.startsWith('checkPack')),
            isEmpty,
            reason: 'a choice is no network call',
          );
          await tester.tap(
            find.byKey(const Key('downloadForm_osm-mbtiles/baltic-mbtiles')),
          );
          await tester.pumpAndSettle();
          expect(find.byType(DownloadScreen), findsOneWidget);
          // The choice is made: that form only, no picker over again.
          expect(find.byType(Segments<int>), findsNothing);
          expect(api.downloadCalls.where((c) => c.startsWith('checkPack')), [
            'checkPack osm-mbtiles baltic-mbtiles',
          ]);
          await tester.tap(find.byKey(const Key('cancelButton')));
          await tester.pumpAndSettle();
          // The open row folds again with a second tap.
          await tester.tap(
            find.byKey(const Key('downloadRegion_OpenSeaMap|baltic')),
          );
          await tester.pumpAndSettle();
          expect(find.text('Single file · MBTiles'), findsOneWidget);
          await tester.tap(
            find.byKey(const Key('downloadRegion_OpenSeaMap|baltic')),
          );
          await tester.pumpAndSettle();
          expect(find.text('Single file · MBTiles'), findsNothing);
          // Another region with two sources: its choices open in its row.
          await tester.tap(
            find.byKey(const Key('downloadRegion_OpenSeaMap|europa1')),
          );
          await tester.pumpAndSettle();
          expect(find.text('Single file · MBTiles'), findsOneWidget);
        });

        testWidgets('single_source_region_goes_to_download_$where', (
          tester,
        ) async {
          await pump(
            tester,
            density: density,
            linux: linux,
            centre: const LatLng(42, 16),
          );
          await tester.tap(
            find.byKey(const Key('downloadRegion_OpenSeaMap|adria')),
          );
          await tester.pumpAndSettle();
          expect(find.byType(DownloadScreen), findsOneWidget);
          expect(api.downloadCalls.where((c) => c.startsWith('checkPack')), [
            'checkPack osm-kap adria-kap',
          ]);
        });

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
          // The packs over the view, smallest first.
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
          // The first tap on a name fits the chart to it and the place
          // stays open.
          await tester.tap(find.byKey(const Key('rowName_OpenSeaMap|fiji')));
          await tester.pump();
          expect(fits.single.westDeg, 170.0);
          expect(find.byType(GetChartsScreen), findsOneWidget);
          expect(find.byType(DownloadScreen), findsNothing);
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

    testWidgets('offline_notice_kept_on_top_of_the_list', (tester) async {
      api.downloadErrors['refreshChartSources'] = const BridgeError(
        kind: BridgeErrorKind.noInternet,
        message: 'No internet.',
      );
      await pump(tester);
      await tester.tap(find.byKey(const Key('moreButton')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('refreshListButton')));
      await tester.pumpAndSettle();
      expect(find.text(offlineLine), findsOneWidget);
      expect(find.text('Baltic'), findsOneWidget);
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
          await tapKey(tester, 'rowName_OpenSeaMap|north-sea');
          // The North Sea is 5° W–10° E, 50–62° N; the chart is on it now.
          expect(find.byType(GetChartsScreen), findsOneWidget);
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

  testWidgets('narrow_phone_fits', (tester) async {
    api.jobs = [
      job('a', JobPhaseDto.downloading),
      job('b', JobPhaseDto.paused, why: PauseWhyDto.noInternet),
    ];
    await pump(tester, size: const Size(360, 740));
    expect(tester.takeException(), isNull, reason: 'no overflow');
    await tester.tap(find.byKey(const Key('moreButton')));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
  });

  for (final groupMode in ColourModeDto.values) {
    group(groupMode.name, () {
      setUp(() => theme = groupMode);
      for (final density in densities) {
        for (final linux in [false, true]) {
          final where = '${density.name}_${linux ? 'linux' : 'default'}';

          testWidgets('list_shows_regions_and_labels_$where', (tester) async {
            await pump(
              tester,
              density: density,
              linux: linux,
              size: const Size(500, 2400),
            );
            // A region in two forms is one row, with both formats on it.
            expect(find.text('Baltic'), findsOneWidget);
            expect(find.byKey(const Key('region_OpenSeaMap|baltic')), findsOne);
            expect(find.text('KAP · MBTiles'), findsWidgets);
            expect(find.text('815 MB'), findsOneWidget);
            expect(find.text('2026-05-25'), findsOneWidget);
            expect(find.text('Planning only'), findsWidgets);
            // Only what is under the cross; the rest is further away.
            expect(find.text('Adria'), findsNothing);
            // Smallest first.
            final first = tester
                .getTopLeft(find.byKey(const Key('region_OpenSeaMap|baltic')))
                .dy;
            final second = tester
                .getTopLeft(find.byKey(const Key('region_OpenSeaMap|europa1')))
                .dy;
            expect(first, lessThan(second));
            // A source that needs a newer Dhruva comes last.
            await tester.scrollUntilVisible(
              find.text('Needs a newer Dhruva'),
              200,
              scrollable: find.byType(Scrollable).last,
            );
            expect(find.text('Open Waters Seamap'), findsOneWidget);
            expect(find.text('PMTiles · CC BY 4.0 / ODbL'), findsOne);
          });

          testWidgets('opening_the_screen_makes_no_network_call_$where', (
            tester,
          ) async {
            await pump(tester, density: density, linux: linux);
            expect(api.downloadCalls.toSet(), {
              'chartSources',
              'installedPacks',
              'downloads',
            }, reason: 'only local reads until a person taps');
          });

          testWidgets('download_shows_in_the_row_$where', (tester) async {
            await pump(tester, density: density, linux: linux);
            await tester.tap(
              find.byKey(const Key('downloadRegion_OpenSeaMap|baltic')),
            );
            await tester.pumpAndSettle();
            await tester.tap(
              find.byKey(const Key('downloadForm_osm-kap/baltic-kap')),
            );
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('downloadButton')));
            await tester.pumpAndSettle();
            expect(find.byType(DownloadScreen), findsNothing);
            // The engine reports the job; the row and its card follow.
            api.emitDownload(job('job1', JobPhaseDto.downloading));
            await tester.pump();
            await tester.pump();
            expect(
              find.text('OpenSeaMap Baltic · downloading'),
              findsOneWidget,
            );
            expect(find.text('342 of 815 MB'), findsOneWidget);
            await tester.tap(find.byKey(const Key('pausejob1')));
            await tester.pump();
            expect(api.downloadCalls, contains('pauseDownload job1'));
          });

          testWidgets('downloads_tab_buttons_by_phase_$where', (tester) async {
            api.jobs = [
              job('q', JobPhaseDto.queued, name: 'OpenSeaMap Adria'),
              job('p', JobPhaseDto.paused, why: PauseWhyDto.noInternet),
              job(
                'f',
                JobPhaseDto.failed,
                name: 'NOAA California',
                failed: 'Check failed.',
              ),
              job('d', JobPhaseDto.done, name: 'OpenSeaMap Fiji'),
            ];
            await pump(
              tester,
              density: density,
              linux: linux,
              size: const Size(500, 2000),
            );
            expect(find.byKey(const Key('cancelq')), findsOneWidget);
            expect(find.text('Remove'), findsOneWidget);
            expect(
              find.text('342 of 815 MB · Connection lost'),
              findsOneWidget,
            );
            expect(find.text('Check failed.'), findsOneWidget);
            await tester.tap(find.byKey(const Key('resumep')));
            await tester.pump();
            await tester.tap(find.byKey(const Key('cancelp')));
            await tester.pumpAndSettle();
            expect(find.text('Discard the download?'), findsOneWidget);
            expect(
              find.text('342 MB downloaded so far is deleted.'),
              findsOneWidget,
            );
            await tester.tap(find.byKey(const Key('discardConfirmButton')));
            await tester.pumpAndSettle();
            expect(
              api.downloadCalls,
              contains('resumeDownload p metered=false'),
            );
            expect(api.downloadCalls, contains('cancelDownload p'));
          });

          testWidgets('resume_on_mobile_data_asks_first_$where', (
            tester,
          ) async {
            network = FakeNetworkState(true);
            api.jobs = [job('p', JobPhaseDto.paused, why: PauseWhyDto.metered)];
            await pump(tester, density: density, linux: linux);
            await tester.tap(find.byKey(const Key('resumep')));
            await tester.pumpAndSettle();
            expect(find.text('You are on mobile data.'), findsOneWidget);
            expect(find.text('This uses 473 MB of data.'), findsOneWidget);
            await tester.tap(find.byKey(const Key('waitForWifiButton')));
            await tester.pumpAndSettle();
            expect(
              api.downloadCalls.where((c) => c.startsWith('resumeDownload')),
              isEmpty,
            );
            await tester.tap(find.byKey(const Key('resumep')));
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('useMobileDataButton')));
            await tester.pumpAndSettle();
            expect(
              api.downloadCalls,
              contains('resumeDownload p metered=true'),
            );
          });

          testWidgets('offline_shows_saved_list_$where', (tester) async {
            api.downloadErrors['refreshChartSources'] = const BridgeError(
              kind: BridgeErrorKind.noInternet,
              message: 'No internet.',
            );
            await pump(tester, density: density, linux: linux);
            expect(find.byKey(const Key('offlineNotice')), findsNothing);
            await tester.tap(find.byKey(const Key('moreButton')));
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('refreshListButton')));
            await tester.pump();
            await tester.pump();
            expect(find.text(offlineLine), findsOneWidget);
            // The saved list and its sizes stay.
            expect(find.text('Baltic'), findsOneWidget);
            expect(find.text('815 MB'), findsOneWidget);
            // Opening a pack offline says so and keeps the saved size.
            api.downloadErrors['checkPack'] = const BridgeError(
              kind: BridgeErrorKind.noInternet,
              message: 'No internet.',
            );
            await tester.tap(
              find.byKey(const Key('downloadRegion_OpenSeaMap|baltic')),
            );
            await tester.pumpAndSettle();
            await tester.tap(
              find.byKey(const Key('downloadForm_osm-kap/baltic-kap')),
            );
            await tester.pumpAndSettle();
            expect(find.text('No internet.'), findsOneWidget);
            expect(find.text('815 MB'), findsOneWidget);
          });

          testWidgets('refresh_list_reloads_the_list_$where', (tester) async {
            await pump(tester, density: density, linux: linux);
            api.refreshResult = true;
            api.sources = [
              source('osm-kap', 'OpenSeaMap', SourceFormatDto.kap, [
                pack('new-kap', 'Brand New', size: 10),
              ]),
            ];
            await tester.tap(find.byKey(const Key('moreButton')));
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('refreshListButton')));
            await tester.pump();
            await tester.pump();
            // No box on the new pack: it is listed with the unplaced ones.
            expect(find.text('Brand New'), findsOneWidget);
            expect(find.text('Baltic'), findsNothing);
            expect(
              api.downloadCalls.where((c) => c == 'refreshChartSources'),
              hasLength(1),
            );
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
            expect(widths['Baltic'], sizes.packOutlineSelected);
            expect(widths['Europa1'], sizes.packOutline);
          });

          testWidgets('empty_here_says_so_$where', (tester) async {
            await pump(
              tester,
              density: density,
              linux: linux,
              centre: const LatLng(-40, 100),
            );
            expect(find.byKey(const Key('noPacksHere')), findsOneWidget);
          });

          testWidgets('tap_targets_min_size_$where', (tester) async {
            await pump(tester, density: density, linux: linux);
            final floor = DhruvaSizes.forDensity(density).tapFloor;
            api.emitDownload(job('a', JobPhaseDto.downloading));
            api.emitDownload(job('b', JobPhaseDto.paused));
            api.emitDownload(job('c', JobPhaseDto.queued));
            await tester.pump();
            await tester.pump();
            // The row's choices, open in place, count too.
            await tester.tap(
              find.byKey(const Key('downloadRegion_OpenSeaMap|europa1')),
            );
            await tester.pumpAndSettle();
            final tappable = find.byWidgetPredicate(
              (w) =>
                  w is FilledButton ||
                  w is OutlinedButton ||
                  w is TextButton ||
                  w is IconButton ||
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
              await tester.tap(find.byKey(const Key('moreButton')));
              await tester.pumpAndSettle();
              await tester.tap(find.byKey(const Key('refreshListButton')));
              await tester.pumpAndSettle();
              expect(find.byKey(const Key('offlineNotice')), findsOneWidget);
              expectNoWhite(tester, find.byType(GetChartsScreen));
              await tester.tap(
                find.byKey(const Key('downloadRegion_OpenSeaMap|europa1')),
              );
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
            final other = find.byKey(
              Key(android ? 'addChartsButton' : 'addFolderButton'),
            );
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
            expect(find.byKey(const Key('region_OpenSeaMap|baltic')), findsOne);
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
          final all = find.byKey(const Key('groupChoice_all'));
          expect(
            find.descendant(of: all, matching: find.text('No charts here')),
            findsOneWidget,
          );
          // One button, on the "All charts" line: nothing covers this view.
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
    Future<void> pumpDownloads(WidgetTester tester) =>
        pump(tester, size: const Size(500, 1400));

    for (final (name, phase, id) in [
      ('downloading', JobPhaseDto.downloading, 'a'),
      ('paused', JobPhaseDto.paused, 'p'),
    ]) {
      testWidgets('discard_asks_then_row_goes_$name', (tester) async {
        api.jobs = [job(id, phase), job('z', JobPhaseDto.queued)];
        await pumpDownloads(tester);
        await tester.tap(find.byKey(Key('cancel$id')));
        await tester.pumpAndSettle();
        expect(find.text('Discard the download?'), findsOneWidget);
        expect(api.downloadCalls, isNot(contains('cancelDownload $id')));
        await tester.tap(find.byKey(const Key('discardConfirmButton')));
        await tester.pumpAndSettle();
        expect(api.downloadCalls, contains('cancelDownload $id'));
        expect(find.byKey(Key('job_$id')), findsNothing);
        // The engine drops the job and says Failed("Cancelled"): the row
        // does not come back.
        api.emitDownload(job(id, JobPhaseDto.failed, failed: 'Cancelled'));
        await tester.pump();
        await tester.pump();
        expect(find.byKey(Key('job_$id')), findsNothing);
        expect(find.text('Cancelled'), findsNothing);
      });

      testWidgets('keep_leaves_the_download_$name', (tester) async {
        api.jobs = [job(id, phase)];
        await pumpDownloads(tester);
        await tester.tap(find.byKey(Key('cancel$id')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('keepButton')));
        await tester.pumpAndSettle();
        expect(
          api.downloadCalls.where((c) => c.startsWith('cancelDownload')),
          isEmpty,
        );
        expect(find.byKey(Key('job_$id')), findsOneWidget);
      });
    }

    testWidgets('remove_a_queued_job_needs_no_question', (tester) async {
      // Nothing downloaded yet. (A queued job that was resumed has bytes
      // on disk: Remove asks first, as Discard does.)
      api.jobs = [job('q', JobPhaseDto.queued, done: 0)];
      await pumpDownloads(tester);
      await tester.tap(find.byKey(const Key('cancelq')));
      await tester.pumpAndSettle();
      expect(find.text('Discard the download?'), findsNothing);
      expect(find.byKey(const Key('job_q')), findsNothing);
    });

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

  testWidgets('list_rows_show_the_pack_kind', (tester) async {
    await pump(
      tester,
      centre: const LatLng(37, -120),
      size: const Size(500, 2000),
    );
    // The format is a label of its own; the edition is the line.
    expect(find.text('S-57'), findsOneWidget);
    expect(find.text('2026-11-30'), findsOneWidget);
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
