// SPDX-License-Identifier: GPL-3.0-or-later

// A plugin layer's data may change once a second (a routing search drawing
// itself): the lines of the data before stay until the new ones are drawn.
// A new colour mode or opacity keeps nothing, since both are drawn into the
// tiles by the engine.

import 'dart:typed_data';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/vector/vector_layer.dart';
import 'package:dhruva/map/vector/vector_painter.dart';
import 'package:dhruva/plugins/plugin_layer.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

/// The fake, with tiles that take a while, fail or are busy.
class _SlowApi extends FakeEngineApi {
  Duration delay = Duration.zero;
  Object? error;

  @override
  Future<Uint8List?> pluginLayerTile(
    String plugin,
    String layer,
    int z,
    int x,
    int y,
    double pxPerMm,
  ) async {
    if (delay > Duration.zero) await Future<void>.delayed(delay);
    if (error case final e?) throw e;
    return super.pluginLayerTile(plugin, layer, z, x, y, pxPerMm);
  }
}

const _plugin = 'org.example.routing';
const _layer = 'search';

PluginLayerInfoDto _info({bool on = true, double opacity = 1}) =>
    PluginLayerInfoDto(
      plugin: _plugin,
      layer: _layer,
      name: 'Search',
      on_: on,
      opacity: opacity,
      stopped: false,
      timed: false,
      timeState: 0,
    );

void main() {
  late _SlowApi api;

  setUp(() {
    api = _SlowApi()
      ..pluginTileBytes = FakeEngineApi.drawListSample
      ..pluginLayerList = [_info()];
    PluginLayer.backoff = const [Duration(milliseconds: 10)];
  });
  tearDown(() {
    PluginLayer.backoff = PluginLayer.defaultBackoff;
    api.close();
  });

  Widget app(ColourModeDto mode) => MaterialApp(
    home: FlutterMap(
      options: const MapOptions(
        initialCenter: LatLng(15, 73.8),
        initialZoom: 8,
      ),
      children: [PluginLayers(api: api, mode: mode)],
    ),
  );

  List<VectorTileView> drawn(WidgetTester tester) => tester
      .widgetList<CustomPaint>(find.byType(CustomPaint))
      .map((c) => c.painter)
      .whereType<VectorPainter>()
      .expand((p) => p.tiles)
      .toList();

  Set<PreparedTile> tiles(WidgetTester tester) => {
    for (final v in drawn(tester)) v.tile,
  };

  Set<int> cachedGenerations(WidgetTester tester) => {
    for (final k
        in tester
            .state<VectorChartLayerState>(find.byType(VectorChartLayer))
            .debugCachedKeys)
      k.$4,
  };

  Future<void> shown(WidgetTester tester) async {
    tester.view.physicalSize = const Size(400, 400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(app(ColourModeDto.day));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
    expect(drawn(tester), isNotEmpty);
    api.delay = const Duration(milliseconds: 300);
  }

  Future<void> changed(WidgetTester tester) async {
    api.emitPluginEvent(
      const PluginEventDto(
        kind: PluginEventKind.layerChanged,
        plugin: _plugin,
        layer: _layer,
        extensions: [],
        names: [],
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 20));
  }

  /// The slow tiles arrive (two are asked at a time).
  Future<void> arrive(WidgetTester tester) async {
    for (var i = 0; i < 20; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  testWidgets('new data: the old lines stay until the new are drawn', (
    tester,
  ) async {
    await shown(tester);
    final old = tiles(tester);
    final places = drawn(tester).length;
    final oldGen = cachedGenerations(tester);
    await changed(tester);
    expect(drawn(tester), hasLength(places), reason: 'the layer blinked');
    expect(tiles(tester), old);
    await arrive(tester);
    expect(drawn(tester), hasLength(places));
    expect(tiles(tester).intersection(old), isEmpty);
    expect(cachedGenerations(tester), hasLength(1));
    expect(cachedGenerations(tester), isNot(oldGen));
  });

  testWidgets('nothing in the new data: the old lines go', (tester) async {
    await shown(tester);
    api.pluginTileBytes = null;
    await changed(tester);
    await arrive(tester);
    expect(drawn(tester), isEmpty);
    expect(cachedGenerations(tester), hasLength(1));
  });

  testWidgets('a layer switched off is gone at once', (tester) async {
    await shown(tester);
    api.pluginLayerList = [_info(on: false)];
    await changed(tester);
    expect(find.byType(VectorChartLayer), findsNothing);
    expect(drawn(tester), isEmpty);
  });

  testWidgets('Day to Night: no tile drawn for Day is left', (tester) async {
    // The engine draws the Night fill cap into a tile: a Day tile under the
    // Night colours would be too bright.
    await shown(tester);
    final day = tiles(tester);
    await tester.pumpWidget(app(ColourModeDto.night));
    expect(tiles(tester).intersection(day), isEmpty);
    expect(drawn(tester), isEmpty);
    await arrive(tester);
    expect(drawn(tester), isNotEmpty);
    expect(tiles(tester).intersection(day), isEmpty);
  });

  testWidgets('a new opacity keeps no tile of the old one', (tester) async {
    await shown(tester);
    final old = tiles(tester);
    api.pluginLayerList = [_info(opacity: 0.5)];
    await changed(tester);
    expect(tiles(tester).intersection(old), isEmpty);
    await arrive(tester);
    expect(drawn(tester), isNotEmpty);
  });

  testWidgets('the new tile fails: the old lines go', (tester) async {
    await shown(tester);
    api.error = const BridgeError(
      kind: BridgeErrorKind.notFound,
      message: 'plugin crashed',
    );
    await changed(tester);
    await arrive(tester);
    expect(drawn(tester), isEmpty);
  });

  testWidgets('busy: the old lines stay until the engine answers', (
    tester,
  ) async {
    await shown(tester);
    final old = tiles(tester);
    api.delay = Duration.zero;
    api.error = const BridgeError(
      kind: BridgeErrorKind.invalidInput,
      message: 'plugin layers are busy',
    );
    await changed(tester);
    await arrive(tester);
    expect(tiles(tester), old);
    api.error = null;
    await tester.pump(VectorChartLayerState.busyRetryAfter);
    await arrive(tester);
    expect(tiles(tester).intersection(old), isEmpty);
    expect(drawn(tester), isNotEmpty);
    expect(cachedGenerations(tester), hasLength(1));
  });
}
