// SPDX-License-Identifier: GPL-3.0-or-later

// The map stacks one layer per chart band, bottom band first, and rebuilds
// them when the chart set (or the folder order) changes.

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

import 'package:dhruva_fakes/fake_engine_api.dart';

const _raster = ChartBandDto(vector: false);
const _vector = ChartBandDto(vector: true);

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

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
        return _children(tester);
      }

      /// The band layers, bottom first, as (kind, band index).
      List<(String, int)> bandLayers(List<Widget> children) => [
        for (final c in children)
          if (c is TileLayer && c.tileProvider is EngineTileProvider)
            ('raster', (c.tileProvider as EngineTileProvider).band!)
          else if (c is VectorChartLayer)
            ('vector', c.band!),
      ];

      testWidgets('builds_one_layer_per_band_in_order_$tag', (tester) async {
        api.bands = const [_raster, _vector, _raster];
        final children = await pumpChildren(tester);
        expect(bandLayers(children), [
          ('raster', 2),
          ('vector', 1),
          ('raster', 0),
        ]);
        // Overlays stay above every band.
        final top = children.lastIndexWhere(
          (c) => c is TileLayer || c is VectorChartLayer,
        );
        expect(
          children.indexWhere(
            // In an IgnorePointer, for picking a place.
            (c) => c is IgnorePointer && c.child is TideStationsLayer,
          ),
          greaterThan(top),
        );
      });

      testWidgets('default_bands_three_layers_$tag', (tester) async {
        final children = await pumpChildren(tester);
        expect(bandLayers(children).length, 3);
        expect(children.whereType<TileLayer>().length, 2);
        expect(children.whereType<VectorChartLayer>().length, 1);
        // Each band asks the engine for its own tiles.
        final asked = {for (final r in api.bandTileRequests) r.$1};
        expect(asked, {0, 1, 2});
      });

      testWidgets('single_raster_band_one_layer_$tag', (tester) async {
        api.bands = const [_raster];
        final children = await pumpChildren(tester);
        expect(bandLayers(children), [('raster', 0)]);
      });

      testWidgets('unreadable_bands_fall_back_to_whole_stack_$tag', (
        tester,
      ) async {
        api.chartBandsFail = true;
        final children = await pumpChildren(tester);
        // One raster layer for the whole stack (no band) and one vector
        // layer for every ENC and CM93 set (no band).
        final tiles = [
          for (final c in children.whereType<TileLayer>())
            if (c.tileProvider is EngineTileProvider)
              c.tileProvider as EngineTileProvider,
        ];
        expect(tiles.map((t) => t.band), [null]);
        expect(tiles.single.layer, EngineTileLayer.charts);
        expect(children.whereType<VectorChartLayer>().map((v) => v.band), [
          null,
        ]);
        // They ask for the whole map's tiles, not a band's.
        expect(api.bandTileRequests, isEmpty);
        expect(api.tileRequests, isNotEmpty);
        expect(api.vectorTileRequests, isNotEmpty);
      });

      testWidgets('new_generation_rebuilds_band_layers_$tag', (tester) async {
        api.bands = const [_raster, _vector, _raster];
        var children = await pumpChildren(tester);
        final oldKeys = [
          for (final c in children.whereType<TileLayer>()) c.key,
        ];
        expect(oldKeys.length, 2);

        api.bands = const [_vector, _raster];
        api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 100));
        children = _children(tester);
        expect(bandLayers(children), [('raster', 1), ('vector', 0)]);
        for (final c in children.whereType<TileLayer>()) {
          expect(oldKeys, isNot(contains(c.key)));
        }
        final vector = children.whereType<VectorChartLayer>().single;
        expect(vector.generation, 1);
      });
    }
  }
}

List<Widget> _children(WidgetTester tester) =>
    tester.widget<FlutterMap>(find.byType(FlutterMap)).children;
