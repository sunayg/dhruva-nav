// SPDX-License-Identifier: GPL-3.0-or-later

// The overlay pack tile layer: its key, where it sits among the map layers,
// and that it is not in the tree while no overlay pack is on.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/engine_tile_provider.dart';
import 'package:dhruva/map/vector/vector_layer.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/tides/tide_layer.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fakes/fake_engine_api.dart';

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  test('chart_and_overlay_tiles_have_different_keys', () {
    final charts = EngineTileImage(
      api,
      3,
      4,
      5,
      ColourModeDto.day,
      2,
      layer: EngineTileLayer.charts,
    );
    final overlay = EngineTileImage(
      api,
      3,
      4,
      5,
      ColourModeDto.day,
      2,
      layer: EngineTileLayer.overlayPacks,
    );
    expect(charts, isNot(equals(overlay)));
    expect(charts.hashCode, isNot(overlay.hashCode));
  });

  for (final size in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      final tag = '${size.name}${linux ? '_on_linux' : ''}';

      Future<List<Widget>> pumpChildren(WidgetTester tester) async {
        if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        addTearDown(() => debugDefaultTargetPlatformOverride = null);
        tester.view.physicalSize = const Size(800, 1200);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(DhruvaApp(api: api, initialSize: size));
        await tester.pump(const Duration(milliseconds: 100));
        return tester.widget<FlutterMap>(find.byType(FlutterMap)).children;
      }

      testWidgets('overlay_layer_absent_when_none_on_$tag', (tester) async {
        api.overlayPacksOnValue = false;
        api.overlayTileBytes = Uint8List.fromList([1, 2, 3]);
        final children = await pumpChildren(tester);
        expect(children.whereType<TileLayer>().length, 1);
        expect(api.overlayTileRequests, isEmpty);
      });

      testWidgets('overlay_layer_above_vector_below_tides_$tag', (
        tester,
      ) async {
        api.overlayPacksOnValue = true;
        final children = await pumpChildren(tester);
        final tiles = children.whereType<TileLayer>().toList();
        expect(tiles.length, 2);
        final overlay = children.indexOf(tiles.last);
        final vector = children.indexWhere((c) => c is VectorChartLayer);
        final tide = children.indexWhere((c) => c is TideStationsLayer);
        expect(vector, isNonNegative);
        expect(tide, isNonNegative);
        expect(overlay, greaterThan(vector));
        expect(overlay, lessThan(tide));
        expect(api.overlayTileRequests, isNotEmpty);
      });

      testWidgets('overlay_layer_follows_charts_changed_$tag', (tester) async {
        api.overlayPacksOnValue = false;
        var children = await pumpChildren(tester);
        expect(children.whereType<TileLayer>().length, 1);

        api.overlayPacksOnValue = true;
        api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 100));
        children = tester.widget<FlutterMap>(find.byType(FlutterMap)).children;
        expect(children.whereType<TileLayer>().length, 2);

        api.overlayPacksOnValue = false;
        api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 100));
        children = tester.widget<FlutterMap>(find.byType(FlutterMap)).children;
        expect(children.whereType<TileLayer>().length, 1);
      });
    }
  }
}
