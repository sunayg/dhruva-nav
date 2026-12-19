// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_map/flutter_map.dart';

import '../engine/engine_api.dart';

/// A flutter_map [TileProvider] whose tiles the Rust engine draws. Offline:
/// no network.
class EngineTileProvider extends TileProvider {
  EngineTileProvider(this.api, this.mode);

  final EngineApi api;
  final ColourModeDto Function() mode;

  @override
  ImageProvider getImage(TileCoordinates coordinates, TileLayer options) =>
      EngineTileImage(api, coordinates.z, coordinates.x, coordinates.y, mode());
}

/// One engine tile. The cache key is (z, x, y, mode), so a colour-mode
/// change never shows a tile cached for another mode.
@immutable
class EngineTileImage extends ImageProvider<EngineTileImage> {
  const EngineTileImage(this.api, this.z, this.x, this.y, this.mode);

  final EngineApi api;
  final int z;
  final int x;
  final int y;
  final ColourModeDto mode;

  @override
  Future<EngineTileImage> obtainKey(ImageConfiguration configuration) =>
      SynchronousFuture(this);

  @override
  ImageStreamCompleter loadImage(
    EngineTileImage key,
    ImageDecoderCallback decode,
  ) => MultiFrameImageStreamCompleter(
    codec: _load(decode),
    scale: 1,
    debugLabel: 'engine tile $z/$x/$y ${mode.name}',
  );

  Future<ui.Codec> _load(ImageDecoderCallback decode) async {
    final png = await api.renderTile(z, x, y, mode);
    return decode(await ui.ImmutableBuffer.fromUint8List(png));
  }

  @override
  bool operator ==(Object other) =>
      other is EngineTileImage &&
      identical(other.api, api) &&
      other.z == z &&
      other.x == x &&
      other.y == y &&
      other.mode == mode;

  @override
  int get hashCode => Object.hash(identityHashCode(api), z, x, y, mode);
}
