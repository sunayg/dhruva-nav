// SPDX-License-Identifier: GPL-3.0-or-later

// A two-finger slide on a trackpad zooms the map round the pointer; pinch,
// mouse and touch work as before.

import 'package:dhruva/app.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/downloads/get_charts_screen.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_network_state.dart';

import 'fakes/download_fixtures.dart';
import 'fakes/test_view.dart';

void main() {
  late FakeEngineApi api;
  late MapController map;

  setUp(() {
    api = FakeEngineApi();
    map = MapController();
  });
  tearDown(() => api.close());

  Future<void> pumpApp(
    WidgetTester tester, {
    UiSize size = UiSize.comfortable,
  }) async {
    tester.view.physicalSize = const Size(800, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        mapController: map,
        initialChartView: testView,
        initialSize: size,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  Offset middle(WidgetTester tester) =>
      tester.getCenter(find.byType(FlutterMap));

  /// Two fingers on a trackpad with the pointer at [at]: they slide by [pan]
  /// and spread to [scale], in [steps] events.
  Future<void> trackpad(
    WidgetTester tester, {
    Offset? at,
    Offset pan = Offset.zero,
    double scale = 1,
    int steps = 10,
  }) async {
    final p = at ?? middle(tester);
    final g = await tester.createGesture(kind: PointerDeviceKind.trackpad);
    await g.panZoomStart(p);
    for (var i = 1; i <= steps; i++) {
      final t = i / steps;
      await g.panZoomUpdate(p, pan: pan * t, scale: 1 + (scale - 1) * t);
      await tester.pump(const Duration(milliseconds: 16));
    }
    await g.panZoomEnd();
    await tester.pump(const Duration(milliseconds: 500));
  }

  for (final size in [UiSize.compact, UiSize.comfortable]) {
    testWidgets('slide_zooms_in_and_out_${size.name}', (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
      await pumpApp(tester, size: size);
      expect(map.camera.zoom, 9);
      await trackpad(tester, pan: const Offset(0, 140));
      expect(map.camera.zoom, closeTo(10, 1e-6));
      await trackpad(tester, pan: const Offset(0, -280));
      expect(map.camera.zoom, closeTo(8, 1e-6));
      debugDefaultTargetPlatformOverride = null;
    });
  }

  testWidgets('slide_keeps_the_spot_under_the_pointer', (tester) async {
    await pumpApp(tester);
    final at = middle(tester) + const Offset(200, -250);
    final local = at - tester.getTopLeft(find.byType(FlutterMap));
    final before = map.camera.screenOffsetToLatLng(local);
    await trackpad(tester, at: at, pan: const Offset(0, 140));
    final after = map.camera.screenOffsetToLatLng(local);
    expect(map.camera.zoom, closeTo(10, 1e-6));
    expect(after.latitude, closeTo(before.latitude, 1e-6));
    expect(after.longitude, closeTo(before.longitude, 1e-6));
  });

  testWidgets('a_small_slide_already_zooms', (tester) async {
    await pumpApp(tester);
    await trackpad(tester, pan: const Offset(0, 10), steps: 2);
    expect(map.camera.zoom, closeTo(9 + 10 / 140, 1e-6));
  });

  testWidgets('a_sideways_slide_does_nothing', (tester) async {
    await pumpApp(tester);
    final before = map.camera.center;
    await trackpad(tester, pan: const Offset(300, 0));
    expect(map.camera.zoom, 9);
    expect(map.camera.center, before);
  });

  testWidgets('pinch_zooms', (tester) async {
    await pumpApp(tester);
    await trackpad(tester, scale: 2);
    expect(map.camera.zoom, closeTo(10, 1e-6));
    await trackpad(tester, scale: 0.5);
    expect(map.camera.zoom, closeTo(9, 1e-6));
  });

  testWidgets('a_small_pinch_zooms', (tester) async {
    await pumpApp(tester);
    await trackpad(tester, scale: 1.1, steps: 3);
    // log2(1.1)
    expect(map.camera.zoom, closeTo(9.1375, 1e-3));
  });

  testWidgets('a_pinch_that_drifts_zooms_by_the_pinch_only', (tester) async {
    await pumpApp(tester);
    final before = map.camera.center;
    await trackpad(tester, pan: const Offset(50, 200), scale: 2);
    expect(map.camera.zoom, closeTo(10, 1e-6));
    // The pointer is in the middle, and the drift is not a pan.
    expect(map.camera.center.latitude, closeTo(before.latitude, 1e-6));
    expect(map.camera.center.longitude, closeTo(before.longitude, 1e-6));
  });

  testWidgets('slide_stops_at_the_zoom_limits', (tester) async {
    await pumpApp(tester);
    await trackpad(tester, pan: const Offset(0, 2800), steps: 20);
    expect(map.camera.zoom, 20);
    await trackpad(tester, pan: const Offset(0, -4200), steps: 30);
    expect(map.camera.zoom, 2);
  });

  testWidgets('slide_zoom_ends_following', (tester) async {
    await pumpApp(tester);
    api.emitFix(
      const PositionFixDto(
        pos: LatLonDto(lat: 18.92, lon: 72.83),
        timeMs: 1766000000000,
        source: FixSourceDto.device,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await trackpad(tester, pan: const Offset(0, 140));
    expect(map.camera.zoom, closeTo(10, 1e-6));
    final at = map.camera.center;
    api.emitFix(
      const PositionFixDto(
        pos: LatLonDto(lat: 18.95, lon: 72.80),
        timeMs: 1766000001000,
        source: FixSourceDto.device,
      ),
    );
    await tester.pump(const Duration(milliseconds: 500));
    expect(map.camera.center, at);
  });

  testWidgets('slide_over_a_route_point_zooms_and_leaves_it', (tester) async {
    await pumpApp(tester);
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('New route'));
    await tester.pumpAndSettle();
    await tester.tapAt(middle(tester));
    await tester.pump(const Duration(seconds: 1));
    final point = find.byKey(const Key('editPoint0'));
    final at = tester.getCenter(point);
    final was = map.camera.screenOffsetToLatLng(
      at - tester.getTopLeft(find.byType(FlutterMap)),
    );

    await trackpad(tester, at: at, pan: const Offset(0, 140));
    expect(map.camera.zoom, closeTo(10, 1e-6));
    await tester.tap(find.byKey(const Key('doneButton')));
    await tester.pump(const Duration(milliseconds: 100));
    final p = api.savedRoutes.single.points.single.pos;
    expect(p.lat, closeTo(was.latitude, 1e-4));
    expect(p.lon, closeTo(was.longitude, 1e-4));
  });

  testWidgets('get_charts_map_slides_too', (tester) async {
    tester.view.physicalSize = const Size(500, 1000);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    api.sources = fixtureSources();
    final controller = DownloadsController(api: api);
    final network = FakeNetworkState();
    addTearDown(() async {
      controller.dispose();
      await network.close();
    });
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day),
        home: GetChartsScreen(
          api: api,
          controller: controller,
          network: network,
          mode: ValueNotifier(ColourModeDto.day),
          centre: const LatLng(60, 20),
          view: null,
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
    MapCamera camera() => tester
        .widget<FlutterMap>(find.byType(FlutterMap))
        .mapController!
        .camera;
    final zoom = camera().zoom;
    await trackpad(tester, pan: const Offset(0, 140));
    expect(camera().zoom, closeTo(zoom + 1, 1e-6));
    await trackpad(tester, pan: const Offset(0, 2800), steps: 20);
    expect(camera().zoom, 9);
  });

  testWidgets('a_mouse_drag_still_pans', (tester) async {
    await pumpApp(tester);
    final before = map.camera.center;
    await tester.drag(
      find.byType(FlutterMap),
      const Offset(0, 200),
      kind: PointerDeviceKind.mouse,
    );
    await tester.pumpAndSettle();
    expect(map.camera.center.latitude, greaterThan(before.latitude));
    expect(map.camera.zoom, 9);
  });

  testWidgets('a_two_finger_touch_drag_still_pans', (tester) async {
    await pumpApp(tester);
    final before = map.camera.center;
    final c = middle(tester);
    final a = await tester.startGesture(c - const Offset(60, 0), pointer: 1);
    final b = await tester.startGesture(c + const Offset(60, 0), pointer: 2);
    for (var i = 0; i < 20; i++) {
      await a.moveBy(const Offset(0, 10));
      await b.moveBy(const Offset(0, 10));
      await tester.pump(const Duration(milliseconds: 16));
    }
    await a.up();
    await b.up();
    await tester.pumpAndSettle();
    expect(map.camera.center.latitude, greaterThan(before.latitude));
    expect(map.camera.zoom, closeTo(9, 0.1));
  });

  testWidgets('a_touch_pinch_still_zooms', (tester) async {
    await pumpApp(tester);
    final c = middle(tester);
    final a = await tester.startGesture(c - const Offset(60, 0), pointer: 1);
    final b = await tester.startGesture(c + const Offset(60, 0), pointer: 2);
    for (var i = 0; i < 20; i++) {
      await a.moveBy(const Offset(-6, 0));
      await b.moveBy(const Offset(6, 0));
      await tester.pump(const Duration(milliseconds: 16));
    }
    await a.up();
    await b.up();
    await tester.pumpAndSettle();
    expect(map.camera.zoom, greaterThan(9.5));
  });

  testWidgets('the_mouse_wheel_still_zooms', (tester) async {
    await pumpApp(tester);
    final mouse = TestPointer(1, PointerDeviceKind.mouse);
    await tester.sendEventToBinding(mouse.hover(middle(tester)));
    await tester.sendEventToBinding(mouse.scroll(const Offset(0, -100)));
    await tester.pumpAndSettle();
    expect(map.camera.zoom, greaterThan(9.1));
  });
}
