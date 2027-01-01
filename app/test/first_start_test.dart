// SPDX-License-Identifier: GPL-3.0-or-later

// First start on the chart page: GPS first, then "Looking for GPS", the card
// that offers the charts for a place, and the chart that goes there.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/downloads/download_screen.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/downloads/find_place_screen.dart';
import 'package:dhruva/downloads/get_charts_screen.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/device_gps.dart';
import 'package:dhruva/map/chart_screen.dart';
import 'package:dhruva/settings/chart_view.dart';
import 'package:dhruva/settings/my_charts_page.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:geolocator/geolocator.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_gps_access.dart';
import 'package:dhruva_fakes/fake_network_state.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'fakes/download_fixtures.dart';
import 'strips_small_window_test.dart' show loadRoboto;

final _card = find.byKey(const Key('firstChartsCard'));
final _old = find.byKey(const Key('noChartCard'));
final _strip = find.byKey(const Key('gpsOffBanner'));
final _turnOn = find.byKey(const Key('gpsFixButton'));
final _notNow = find.byKey(const Key('gpsNotNow'));
final _looking = find.byKey(const Key('lookingForGps'));
final _mob = find.byKey(const Key('mobButton'));
final _download = find.byKey(const Key('firstChartsDownload'));
final _close = find.byKey(const Key('firstChartsClose'));

const _why = 'It shows where you are.';
const _lookingText = 'Looking for GPS. The first position can take a minute.';

const _kiel = LatLng(54.3, 10.2);
const _world = ChartView(20, 0, 2);

PositionFixDto _fix([LatLng at = _kiel]) => PositionFixDto(
  pos: LatLonDto(lat: at.latitude, lon: at.longitude),
  sogKn: 0,
  accuracyM: 4,
  timeMs: DateTime(2027, 1, 1, 12).millisecondsSinceEpoch,
  source: FixSourceDto.device,
);

PlaceDto _place() => PlaceDto(
  name: 'San Pedro',
  within: 'United States',
  area: box(-118.3, 33.7, -118.3, 33.7),
);

DownloadJobDto _job(JobPhaseDto phase) => DownloadJobDto(
  id: 'job1',
  sourceId: 'osm-kap',
  packId: 'baltic-kap',
  name: 'OpenSeaMap Baltic',
  phase: phase,
  doneBytes: mb(phase == JobPhaseDto.done ? 815 : 3),
  totalBytes: mb(815),
  isUpdate: false,
  waitingForScan: false,
  onlyUnpackLeft: false,
  keptAfterCancel: false,
);

void main() {
  setUpAll(loadRoboto);

  late FakeEngineApi api;
  late DownloadsController downloads;
  late FakeNetworkState network;
  late FakeGpsAccess access;
  late DeviceGps gps;
  late MapController map;

  setUp(() {
    api = FakeEngineApi()
      ..sources = fixtureSources(osmPlanningOnly: false)
      ..nextCheck = check()
      ..card = ChartCardKind.noCharts
      ..places = (_) => [_place()];
    downloads = DownloadsController(api: api);
    network = FakeNetworkState();
    access = FakeGpsAccess(permission: GpsPermission.denied);
    gps = DeviceGps(
      api,
      access: access,
      positions: (_) => StreamController<Position>().stream,
    );
    map = MapController();
  });
  tearDown(() async {
    debugDefaultTargetPlatformOverride = null;
    downloads.dispose();
    await network.close();
    await api.close();
  });

  Future<void> settle(WidgetTester tester) async {
    await tester.pump();
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Future<void> pump(
    WidgetTester tester, {
    Size size = const Size(412, 820),
    UiSize ui = UiSize.comfortable,
    double text = 1,
    ColourModeDto mode = ColourModeDto.day,
    bool on = false,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = text;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    if (on) access.permission = GpsPermission.granted;
    await gps.start();
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        mapController: map,
        initialChartView: _world,
        initialSize: ui,
        initialMode: mode,
        gpsOff: gps.off,
        deviceGps: gps,
        downloads: downloads,
        networkState: network,
        settingsPlatform: FakeSettingsPlatform(),
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
      ),
    );
    await settle(tester);
    addTearDown(() async {
      await gps.stop();
      await tester.pumpWidget(const SizedBox());
    });
  }

  Future<void> tap(WidgetTester tester, Finder f) async {
    await tester.tap(f);
    await settle(tester);
  }

  Future<void> emitFix(WidgetTester tester, [LatLng at = _kiel]) async {
    api.emitFix(_fix(at));
    await settle(tester);
  }

  void expectAt(LatLng at, double zoom) {
    expect(map.camera.center.latitude, closeTo(at.latitude, 1e-6));
    expect(map.camera.center.longitude, closeTo(at.longitude, 1e-6));
    expect(map.camera.zoom, zoom);
  }

  Future<void> pickPlace(WidgetTester tester) async {
    await tap(tester, find.byKey(const Key('firstChartsPlace')));
    await tester.enterText(find.byKey(const Key('findPlaceField')), 'San');
    await settle(tester);
    await tap(tester, find.byKey(const Key('findPlace_0')));
  }

  /// [f] is whole, on screen and nothing lies over it.
  void expectInReach(WidgetTester tester, Finder f, Size size) {
    expect(f.hitTestable(), findsOneWidget);
    final r = tester.getRect(f);
    expect(r.left, greaterThanOrEqualTo(0));
    expect(r.top, greaterThanOrEqualTo(0));
    expect(r.right, lessThanOrEqualTo(size.width + 0.5));
    expect(r.bottom, lessThanOrEqualTo(size.height + 0.5));
  }

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      final how = '${ui.name}${linux ? ', Linux' : ''}';
      void platform() {
        if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      }

      testWidgets('gps first and alone, with Not now ($how)', (tester) async {
        platform();
        await pump(tester, ui: ui);
        expect(_card, findsNothing);
        expect(_old, findsNothing);
        expect(find.text(_why), findsOneWidget);
        expect(find.text('Not now'), findsOneWidget);
        expect(find.text(linux ? 'Set up' : 'Turn on'), findsOneWidget);
        expect(_looking, findsNothing);
        await tap(tester, _notNow);
        expect(find.text('Where do you sail?'), findsOneWidget);
        // The strip stays, with its own button only.
        expect(_strip, findsOneWidget);
        expect(_turnOn, findsOneWidget);
        expect(_notNow, findsNothing);
        expect(find.text(_why), findsNothing);
        expect(api.downloadCalls.where((c) => c.startsWith('check')), isEmpty);
        debugDefaultTargetPlatformOverride = null;
      });
    }

    testWidgets('a refusal counts as an answer (${ui.name})', (tester) async {
      access.answer = GpsPermission.denied;
      await pump(tester, ui: ui);
      await tap(tester, _turnOn);
      expect(access.calls, ['request']);
      expect(find.text('Where do you sail?'), findsOneWidget);
      expect(_strip, findsOneWidget);
      expect(_notNow, findsNothing);
    });

    testWidgets('looking for GPS, and the card after 20 s (${ui.name})', (
      tester,
    ) async {
      await pump(tester, ui: ui);
      await tap(tester, _turnOn);
      expect(_strip, findsNothing);
      expect(find.text(_lookingText), findsOneWidget);
      expect(_card, findsNothing);
      await tester.pump(const Duration(seconds: 18));
      expect(_card, findsNothing);
      await tester.pump(const Duration(seconds: 3));
      await tester.pump();
      expect(find.text('Where do you sail?'), findsOneWidget);
      expect(_looking, findsOneWidget);
      // Then the boat's area.
      await emitFix(tester);
      expect(_looking, findsNothing);
      expect(find.text('No charts yet'), findsOneWidget);
      expect(find.text('Baltic'), findsOneWidget);
      expect(find.text('OpenSeaMap · 815 MB'), findsOneWidget);
    });

    testWidgets('the first position: to the boat, once (${ui.name})', (
      tester,
    ) async {
      await pump(tester, ui: ui, on: true);
      expect(_looking, findsOneWidget);
      await emitFix(tester);
      expectAt(_kiel, ChartScreen.fixZoom);
      expect(find.text('No charts yet'), findsOneWidget);
      expect(find.widgetWithText(FilledButton, 'Download'), findsOneWidget);
      expect(find.text('All areas'), findsOneWidget);
      // Later fixes only follow.
      map.move(map.camera.center, 5);
      await emitFix(tester, const LatLng(54.4, 10.3));
      expectAt(const LatLng(54.4, 10.3), 5);
    });

    testWidgets('on its side the card leaves the boat clear (${ui.name})', (
      tester,
    ) async {
      // A phone's cut-out on the left, as measured on a real one.
      tester.view.padding = const FakeViewPadding(
        left: 49,
        top: 24,
        bottom: 24,
      );
      const side = Size(914, 411);
      await pump(tester, size: side, ui: ui, on: true);
      await emitFix(tester);
      final card = tester.getRect(_card);
      final boat = tester.getRect(find.byKey(const Key('boat')));
      expect(card.overlaps(boat), isFalse, reason: '$card $boat');
      expect(card.left, greaterThanOrEqualTo(49));
      expectInReach(tester, _download, side);
      expect(card.contains(tester.getRect(_download).topLeft), isTrue);
      expect(card.contains(tester.getRect(_download).bottomRight), isTrue);
      expect(tester.takeException(), isNull);
    });

    testWidgets('a hand move before the first position stands (${ui.name})', (
      tester,
    ) async {
      await pump(tester, ui: ui, on: true);
      await tester.dragFrom(const Offset(150, 500), const Offset(60, 40));
      await settle(tester);
      final at = map.camera.center;
      await emitFix(tester);
      expectAt(at, _world.zoom);
      expect(find.text('Baltic'), findsOneWidget);
    });

    testWidgets('a position after a place was chosen (${ui.name})', (
      tester,
    ) async {
      await pump(tester, ui: ui);
      await tap(tester, _notNow);
      await pickPlace(tester);
      const pedro = LatLng(33.7, -118.3);
      expectAt(pedro, ChartScreen.fixZoom);
      expect(find.text('California'), findsOneWidget);
      await emitFix(tester);
      expectAt(pedro, ChartScreen.fixZoom);
      expect(find.text('California'), findsOneWidget);
    });

    testWidgets('no GPS: find a place (${ui.name})', (tester) async {
      await pump(tester, ui: ui);
      await tap(tester, _notNow);
      expect(find.text('Charts are offered for that place.'), findsOneWidget);
      await tap(tester, find.byKey(const Key('firstChartsPlace')));
      expect(find.byType(FindPlaceScreen), findsOneWidget);
    });

    testWidgets('download, then the chart goes there (${ui.name})', (
      tester,
    ) async {
      api.nextJobId = 'job1';
      await pump(tester, ui: ui, on: true);
      await emitFix(tester);
      expect(api.downloadCalls.where((c) => c.startsWith('check')), isEmpty);
      await tap(tester, _download);
      expect(
        api.downloadCalls,
        contains('downloadPack osm-kap baltic-kap metered=false'),
      );
      api.emitDownload(_job(JobPhaseDto.downloading));
      await settle(tester);
      expect(find.text('Cancel'), findsOneWidget);
      api.installed = const [
        InstalledPackDto(
          folder: '/charts/baltic',
          sourceId: 'osm-kap',
          packId: 'baltic-kap',
          licence: 'x',
        ),
      ];
      api.packViewAnswer = const PackViewDto(lat: 54.3, lon: 10.2, zoom: 11);
      // The engine reads the new charts, and its card goes.
      api.card = null;
      api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
      api.emitDownload(_job(JobPhaseDto.done));
      await settle(tester);
      expect(_card, findsNothing);
      expect(api.packViewRequests.single.$1, '/charts/baltic');
      // Asked about the place, not the middle of the whole pack.
      final asked = api.packViewRequests.single.$2;
      expect((asked.southDeg + asked.northDeg) / 2, closeTo(54.3, 1e-6));
      expect((asked.westDeg + asked.eastDeg) / 2, closeTo(10.2, 1e-6));
      expectAt(_kiel, 11);
    });

    testWidgets('no internet (${ui.name})', (tester) async {
      await pump(tester, ui: ui, on: true);
      await emitFix(tester);
      api.downloadErrors['checkPack'] = const BridgeError(
        kind: BridgeErrorKind.noInternet,
        message: 'no route',
      );
      await tap(tester, _download);
      expect(
        find.text(
          'No internet. You need it only to get charts, not to use them.',
        ),
        findsOneWidget,
      );
      expect(find.text('Try again'), findsOneWidget);
      await tap(tester, find.text('Add files'));
      expect(find.byType(MyChartsPage), findsOneWidget);
      // Its "Add files" is open at once.
      expect(find.byType(AlertDialog), findsOneWidget);
    });

    testWidgets('mobile data opens the download page (${ui.name})', (
      tester,
    ) async {
      network.set(true);
      await pump(tester, ui: ui, on: true);
      await emitFix(tester);
      await tap(tester, _download);
      expect(find.byType(DownloadScreen), findsOneWidget);
      expect(api.downloadCalls.where((c) => c.startsWith('downloadPack')), []);
    });

    testWidgets('All areas opens Get charts at all areas (${ui.name})', (
      tester,
    ) async {
      await pump(tester, ui: ui, on: true);
      await emitFix(tester);
      await tap(tester, find.byKey(const Key('firstChartsAll')));
      final page = tester.widget<GetChartsScreen>(find.byType(GetChartsScreen));
      expect(page.allAreas, isTrue);
    });

    testWidgets(
      'closed until the next start, whatever the state (${ui.name})',
      (tester) async {
        await pump(tester, ui: ui);
        await tap(tester, _notNow);
        await tap(tester, _close);
        expect(_card, findsNothing);
        expect(_old, findsNothing);
        await emitFix(tester);
        expect(_card, findsNothing);
      },
    );

    testWidgets('it gives way to a MOB and comes back (${ui.name})', (
      tester,
    ) async {
      await pump(tester, ui: ui, on: true);
      await emitFix(tester);
      expect(_card, findsOneWidget);
      api.emitMob(
        const MobStateDto(
          active: true,
          marks: [],
          causes: [],
          sounding: false,
          elapsedS: 1,
          tickSeq: 1,
          restored: false,
          simulatorNote: false,
        ),
      );
      await settle(tester);
      expect(_card, findsNothing);
    });

    testWidgets('a lost position is the GPS-lost strip, never looking '
        '(${ui.name})', (tester) async {
      await pump(tester, ui: ui, on: true);
      await emitFix(tester);
      api.emitPositionOld();
      await settle(tester);
      expect(find.textContaining('NO GPS POSITION'), findsOneWidget);
      expect(_looking, findsNothing);
    });

    testWidgets('following with no position: never only looking '
        '(${ui.name})', (tester) async {
      api.missing = true;
      await pump(tester, ui: ui, on: true);
      expect(find.text('NO GPS POSITION'), findsOneWidget);
      expect(_looking, findsNothing);
      await emitFix(tester);
      expect(find.textContaining('NO GPS POSITION'), findsNothing);
      expect(_looking, findsNothing);
    });

    testWidgets('looking gives way when the position is missed '
        '(${ui.name})', (tester) async {
      await pump(tester, ui: ui, on: true);
      expect(_looking, findsOneWidget);
      api.emitPositionMissing();
      await settle(tester);
      expect(find.text('NO GPS POSITION'), findsOneWidget);
      expect(_looking, findsNothing);
      // The route is stopped: looking again.
      api.missing = false;
      api.emit(const EngineEventDto(kind: EngineEventKind.follow));
      await settle(tester);
      expect(_looking, findsOneWidget);
    });

    testWidgets('GPS off after a position: the strip as ever (${ui.name})', (
      tester,
    ) async {
      await pump(tester, ui: ui, on: true);
      await emitFix(tester);
      gps.off.value = GpsOff.locationOff;
      await settle(tester);
      expect(_strip, findsOneWidget);
      expect(_notNow, findsNothing);
      expect(find.text(_why), findsNothing);
      expect(_card, findsOneWidget);
    });
  }

  testWidgets('with charts installed nothing changes', (tester) async {
    api.card = null;
    await pump(tester);
    expect(_card, findsNothing);
    expect(_strip, findsOneWidget);
    expect(_turnOn, findsOneWidget);
    expect(_notNow, findsNothing);
    expect(find.text(_why), findsNothing);
    await tap(tester, _turnOn);
    expect(_looking, findsNothing);
    await emitFix(tester);
    expectAt(_kiel, _world.zoom);
    expect(api.downloadCalls, isNot(contains('chartSources')));
  });

  testWidgets('the simulator counts as a position', (tester) async {
    await pump(tester, on: true);
    api.simulating.value = true;
    await settle(tester);
    expect(_looking, findsNothing);
    await emitFix(tester);
    expectAt(_kiel, ChartScreen.fixZoom);
    expect(find.text('Baltic'), findsOneWidget);
  });

  testWidgets('the 20 s timer goes with the page', (tester) async {
    await pump(tester, on: true);
    expect(_looking, findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    // The binding fails the test on a timer left behind.
  });

  testWidgets('the GPS strip over a page has both buttons', (tester) async {
    await pump(tester);
    await tap(tester, find.byKey(const Key('menuButton')));
    await tap(tester, find.byKey(const Key('menuPlace_settings')));
    expect(_notNow, findsOneWidget);
    await tap(tester, _notNow);
    expect(_notNow, findsNothing);
    expect(_turnOn, findsOneWidget);
  });

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      for (final size in [const Size(360, 640), const Size(640, 360)]) {
        testWidgets('MOB stays in reach in every state, ${size.width.toInt()}x'
            '${size.height.toInt()} at 200 %, ${ui.name}'
            '${linux ? ', Linux' : ''}', (tester) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          await pump(tester, size: size, ui: ui, text: 2);
          // GPS asks.
          expectInReach(tester, _mob, size);
          for (final button in [_notNow, _turnOn]) {
            await tester.ensureVisible(button);
            await tester.pumpAndSettle();
            expect(button.hitTestable(), findsOneWidget);
            final r = tester.getSize(button);
            expect(r.height, greaterThanOrEqualTo(40));
            expect(r.width, greaterThanOrEqualTo(40));
          }
          expect(tester.takeException(), isNull);
          await tap(tester, _notNow);
          // Where do you sail?
          expectInReach(tester, _mob, size);
          expect(tester.takeException(), isNull);
          // Looking.
          gps.off.value = null;
          await settle(tester);
          expect(_looking, findsOneWidget);
          expectInReach(tester, _mob, size);
          await tester.pump(const Duration(seconds: 21));
          await settle(tester);
          expectInReach(tester, _mob, size);
          // Found.
          await emitFix(tester);
          expectInReach(tester, _mob, size);
          expect(tester.takeException(), isNull);
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }
  }
}
