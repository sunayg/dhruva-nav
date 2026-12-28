// SPDX-License-Identifier: GPL-3.0-or-later

// Issue #55: the chart opens at the last viewed place, or the whole world
// on a first run (never a fixed home), and saves where it is looking.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_screen.dart';
import 'package:dhruva/settings/chart_view.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'ui_size_theme_test.dart' show FakeUiPrefsStore;

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  for (final density in UiDensity.values) {
    for (final linux in [false, true]) {
      final name = '${density.name}${linux ? '_as_linux' : ''}';

      Future<MapController> pump(
        WidgetTester tester, {
        ChartView? view,
        FakeUiPrefsStore? store,
      }) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        tester.view.physicalSize = const Size(800, 1200);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final controller = MapController();
        await tester.pumpWidget(
          DhruvaApp(
            api: api,
            mapController: controller,
            initialChartView: view,
            uiPrefsStore: store,
            initialSize: density == UiDensity.compact
                ? UiSize.compact
                : UiSize.comfortable,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        return controller;
      }

      testWidgets('first_run_shows_the_whole_world_$name', (tester) async {
        final map = await pump(tester);
        expect(map.camera.zoom, ChartView.minZoom);
        expect(map.camera.center.latitude, closeTo(0, 1e-9));
        expect(map.camera.center.longitude, closeTo(0, 1e-9));
        expect(tester.takeException(), isNull);
      });

      testWidgets('saved_view_is_where_the_chart_opens_$name', (tester) async {
        final map = await pump(tester, view: const ChartView(50.8, -1.1, 12));
        expect(map.camera.zoom, 12);
        expect(map.camera.center.latitude, closeTo(50.8, 1e-6));
        expect(map.camera.center.longitude, closeTo(-1.1, 1e-6));
      });

      testWidgets('a_fix_still_wins_over_the_saved_view_$name', (tester) async {
        api.fix = const PositionFixDto(
          pos: LatLonDto(lat: -33.86, lon: 151.21),
          sogKn: 0,
          accuracyM: 5,
          timeMs: 1766000000000,
          source: FixSourceDto.device,
        );
        final map = await pump(tester, view: const ChartView(50.8, -1.1, 12));
        expect(map.camera.center.latitude, closeTo(-33.86, 1e-6));
        expect(map.camera.zoom, ChartScreen.fixZoom);
      });

      testWidgets('moving_the_chart_saves_the_view_once_it_rests_$name', (
        tester,
      ) async {
        final store = FakeUiPrefsStore();
        final map = await pump(tester, store: store);
        map.move(const LatLng(10, 20), 6);
        await tester.pump(const Duration(milliseconds: 100));
        map.move(const LatLng(11, 21), 7);
        await tester.pump(ChartScreen.viewSaveDelay);
        await tester.pump(const Duration(milliseconds: 10));
        expect(store.views, hasLength(1), reason: 'one save for both moves');
        expect(store.views.single.lat, closeTo(11, 1e-6));
        expect(store.views.single.lon, closeTo(21, 1e-6));
        expect(store.views.single.zoom, 7);
      });
    }
  }
}
