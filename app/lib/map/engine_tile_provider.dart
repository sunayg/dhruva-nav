// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:collection';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_map/flutter_map.dart';

import '../engine/engine_api.dart';

/// A flutter_map [TileProvider] whose tiles the Rust engine draws. Offline:
/// no network.
///
/// [generation] changes whenever the chart set changes; it is part of each
/// tile's image key, so tiles of the old chart set are never reused.
class EngineTileProvider extends TileProvider {
  EngineTileProvider(this.api, this.mode, this.generation);

  final EngineApi api;
  final ColourModeDto Function() mode;
  final int Function() generation;

  /// At most this many renders are handed to the engine at once. The rest
  /// wait here, so a tile that scrolls off screen before its turn is
  /// never rendered.
  static const maxConcurrentRenders = 4;
  final _queue = RenderQueue(maxConcurrentRenders);

  @override
  bool get supportsCancelLoading => true;

  @override
  ImageProvider getImage(TileCoordinates coordinates, TileLayer options) =>
      _image(coordinates, null);

  @override
  ImageProvider getImageWithCancelLoadingSupport(
    TileCoordinates coordinates,
    TileLayer options,
    Future<void> cancelLoading,
  ) => _image(coordinates, cancelLoading);

  EngineTileImage _image(TileCoordinates c, Future<void>? cancelLoading) =>
      EngineTileImage(
        api,
        c.z,
        c.x,
        c.y,
        mode(),
        generation(),
        cancelLoading: cancelLoading,
        queue: _queue,
      );
}

/// A first-in, first-out limit on concurrent async jobs.
class RenderQueue {
  RenderQueue(this.max);

  final int max;
  int _running = 0;
  final _waiting = Queue<Completer<void>>();

  Future<void> acquire() {
    if (_running < max) {
      _running++;
      return Future.value();
    }
    final c = Completer<void>();
    _waiting.add(c);
    return c.future;
  }

  void release() {
    if (_waiting.isNotEmpty) {
      _waiting.removeFirst().complete(); // The slot passes straight on.
    } else {
      _running--;
    }
  }
}

/// One engine tile. Its key is (api, z, x, y, mode, chart generation): a
/// colour-mode or chart-set change never shows a tile made for another.
@immutable
class EngineTileImage extends ImageProvider<EngineTileImage> {
  const EngineTileImage(
    this.api,
    this.z,
    this.x,
    this.y,
    this.mode,
    this.generation, {
    this.cancelLoading,
    this.queue,
  });

  final EngineApi api;
  final int z;
  final int x;
  final int y;
  final ColourModeDto mode;
  final int generation;

  /// Completes when flutter_map drops the tile. Not part of the key.
  final Future<void>? cancelLoading;
  final RenderQueue? queue;

  @override
  Future<EngineTileImage> obtainKey(ImageConfiguration configuration) =>
      SynchronousFuture(this);

  @override
  ImageStreamCompleter loadImage(
    EngineTileImage key,
    ImageDecoderCallback decode,
  ) {
    var loaded = false;
    // A dropped tile that is not drawn yet leaves the cache at once, so a
    // later request for the same tile renders afresh instead of getting
    // the blank stand-in below.
    cancelLoading?.then((_) {
      if (!loaded) PaintingBinding.instance.imageCache.evict(key);
    });
    return MultiFrameImageStreamCompleter(
      codec: _load(key, decode).whenComplete(() => loaded = true),
      scale: 1,
      debugLabel: 'engine tile $z/$x/$y ${mode.name} g$generation',
    );
  }

  Future<ui.Codec> _load(
    EngineTileImage key,
    ImageDecoderCallback decode,
  ) async {
    // A transparent stand-in, never shown: the tile was dropped or its
    // render failed.
    Future<ui.Codec> blank({required bool evict}) async {
      // A failed render must not stay cached. A dropped tile was already
      // evicted when it was dropped; evicting again could remove a newer
      // request's entry for the same tile, so don't.
      if (evict) {
        scheduleMicrotask(() => PaintingBinding.instance.imageCache.evict(key));
      }
      return decode(
        await ui.ImmutableBuffer.fromUint8List(TileProvider.transparentImage),
      );
    }

    var cancelled = false;
    cancelLoading?.then((_) => cancelled = true);

    await queue?.acquire();
    Uint8List png;
    try {
      if (cancelled) return await blank(evict: false);
      png = await api.renderTile(z, x, y, mode);
    } catch (e) {
      debugPrint('Tile $z/$x/$y (${mode.name}) failed: $e');
      return blank(evict: true);
    } finally {
      queue?.release();
    }
    return decode(await ui.ImmutableBuffer.fromUint8List(png));
  }

  @override
  bool operator ==(Object other) =>
      other is EngineTileImage &&
      identical(other.api, api) &&
      other.z == z &&
      other.x == x &&
      other.y == y &&
      other.mode == mode &&
      other.generation == generation;

  @override
  int get hashCode =>
      Object.hash(identityHashCode(api), z, x, y, mode, generation);
}
