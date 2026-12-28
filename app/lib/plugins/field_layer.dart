// SPDX-License-Identifier: GPL-3.0-or-later

/// The weather field layers on the chart (weather plan, Task B5). Each layer
/// that is on, and has a forecast at the chart time, is drawn from the
/// engine's field tiles: a draw list (barbs, arrows, lines, numbers) through
/// the vector painter with the plugin palette, or a PNG (shading) through a
/// tile provider. The engine draws for the chart time, so a tile's key holds
/// the time, the look, the run and the colour mode: a change of any asks for
/// new tiles. Drawn above the charts and below the track.
library;

import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_map/flutter_map.dart';

import '../engine/engine_api.dart';
import '../map/engine_tile_provider.dart' show RenderQueue;
import '../map/vector/draw_list.dart' show logicalPxPerMm;
import '../map/vector/vector_layer.dart';
import 'time_bar.dart';
import 'weather_format.dart';

/// How long to wait before each new try when the engine says its plugin
/// tile pool is busy. After the last the tile is left for the layer to ask
/// again later.
const fieldTileBackoff = [
  Duration(milliseconds: 100),
  Duration(milliseconds: 300),
  Duration(seconds: 1),
];

bool _isBusy(Object e) =>
    e is BridgeError &&
    e.kind == BridgeErrorKind.invalidInput &&
    e.message.contains('busy');

/// The tile of a field layer, asked again while the engine is busy.
Future<FieldTileDto?> _askTile(
  EngineApi api,
  String layer,
  int z,
  int x,
  int y,
  double pxPerMm,
  ColourModeDto mode,
) async {
  for (var i = 0; ; i++) {
    try {
      return await api.fieldTile(layer, z, x, y, pxPerMm, mode);
    } catch (e) {
      if (!_isBusy(e)) rethrow;
      if (i >= fieldTileBackoff.length) throw const TileBusy();
      await Future<void>.delayed(fieldTileBackoff[i]);
    }
  }
}

/// All the field layers that are on, as map layers.
class FieldLayers extends StatelessWidget {
  const FieldLayers({
    super.key,
    required this.api,
    required this.mode,
    required this.controller,
  });

  final EngineApi api;
  final ColourModeDto mode;
  final ChartTimeController controller;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: controller,
    builder: (context, _) {
      final t = controller.time.utcMs;
      final shown = [
        for (final l in controller.fields)
          if (l.on_ && fieldInRange(l, t)) l,
      ];
      if (shown.isEmpty) return const SizedBox.shrink();
      return Stack(
        fit: StackFit.expand,
        children: [
          for (final l in shown)
            FieldLayer(
              key: ValueKey(l.id),
              api: api,
              layer: l.id,
              look: l.look,
              runMs: l.runMs,
              chartMs: t,
              mode: mode,
            ),
        ],
      );
    },
  );
}

/// One field layer.
class FieldLayer extends StatelessWidget {
  const FieldLayer({
    super.key,
    required this.api,
    required this.layer,
    required this.look,
    required this.runMs,
    required this.chartMs,
    required this.mode,
  });

  final EngineApi api;
  final String layer;
  final FieldLookDto look;
  final int runMs;

  /// The chart time the tiles are drawn for.
  final int chartMs;
  final ColourModeDto mode;

  /// What the tiles depend on: look, run, time and colour mode.
  int get generation =>
      Object.hash(look.index, runMs, chartMs, mode.index) & 0x3fffffff;

  Future<Uint8List?> _drawList(int z, int x, int y, double pxPerMm) async {
    final t = await _askTile(api, layer, z, x, y, pxPerMm, mode);
    // A PNG here means the look changed under the request: the new
    // generation asks again.
    return t == null || t.png ? null : t.bytes;
  }

  @override
  Widget build(BuildContext context) {
    if (look == FieldLookDto.shading) {
      return TileLayer(
        key: ValueKey((layer, generation)),
        tileProvider: FieldTileProvider(api, layer, mode, generation),
        maxNativeZoom: 20,
        tileDisplay: const TileDisplay.instantaneous(),
      );
    }
    return VectorChartLayer(
      api: api,
      mode: mode,
      generation: generation,
      tileSource: _drawList,
      colourSource: (m) => api.pluginPalette(m),
      inFlight: 2,
    );
  }
}

/// Tiles of a shaded field layer, as images.
class FieldTileProvider extends TileProvider {
  FieldTileProvider(this.api, this.layer, this.mode, this.generation);

  final EngineApi api;
  final String layer;
  final ColourModeDto mode;
  final int generation;

  final _queue = RenderQueue(2);

  @override
  ImageProvider getImage(TileCoordinates coordinates, TileLayer options) =>
      FieldTileImage(
        api,
        layer,
        coordinates.z,
        coordinates.x,
        coordinates.y,
        mode,
        generation,
        _queue,
      );
}

@immutable
class FieldTileImage extends ImageProvider<FieldTileImage> {
  const FieldTileImage(
    this.api,
    this.layer,
    this.z,
    this.x,
    this.y,
    this.mode,
    this.generation,
    this.queue,
  );

  final EngineApi api;
  final String layer;
  final int z;
  final int x;
  final int y;
  final ColourModeDto mode;
  final int generation;
  final RenderQueue queue;

  @override
  Future<FieldTileImage> obtainKey(ImageConfiguration configuration) =>
      SynchronousFuture(this);

  @override
  ImageStreamCompleter loadImage(
    FieldTileImage key,
    ImageDecoderCallback decode,
  ) => MultiFrameImageStreamCompleter(
    codec: _load(key, decode),
    scale: 1,
    debugLabel: 'field tile $layer $z/$x/$y g$generation',
  );

  Future<ui.Codec> _load(
    FieldTileImage key,
    ImageDecoderCallback decode,
  ) async {
    Future<ui.Codec> blank({required bool evict}) async {
      // A tile that failed must not stay cached.
      if (evict) {
        scheduleMicrotask(() => PaintingBinding.instance.imageCache.evict(key));
      }
      return decode(
        await ui.ImmutableBuffer.fromUint8List(TileProvider.transparentImage),
      );
    }

    await queue.acquire();
    FieldTileDto? tile;
    try {
      tile = await _askTile(api, layer, z, x, y, logicalPxPerMm(), mode);
    } catch (e) {
      debugPrint('Field tile $z/$x/$y failed: $e');
      return blank(evict: true);
    } finally {
      queue.release();
    }
    if (tile == null || !tile.png) return blank(evict: false);
    return decode(await ui.ImmutableBuffer.fromUint8List(tile.bytes));
  }

  @override
  bool operator ==(Object other) =>
      other is FieldTileImage &&
      identical(other.api, api) &&
      other.layer == layer &&
      other.z == z &&
      other.x == x &&
      other.y == y &&
      other.mode == mode &&
      other.generation == generation;

  @override
  int get hashCode =>
      Object.hash(identityHashCode(api), layer, z, x, y, mode, generation);
}
