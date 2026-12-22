// SPDX-License-Identifier: GPL-3.0-or-later

/// Cached tile images (ruling R36): each vector tile's areas and lines,
/// drawn once into an image the GPU then only copies. Redrawing every
/// line and area on every frame was most of a frame's GPU time on a budget
/// tablet. Bitmap pattern marks are part of the areas and are cached with
/// them. Point symbols and text are not cached: they are de-cluttered
/// across the whole screen on every frame (rulings R33, R35).
library;

import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';

import 'vector_painter.dart' show PreparedTile, VectorTileView;

/// One tile's areas and lines as an image, and how it was drawn. Image
/// pixels are device pixels: pixel (0, 0) was device pixel ([left], [top])
/// when it was drawn, and the tile's origin fell at ([contentX],
/// [contentY]) in the image.
class VectorTileImage {
  VectorTileImage({
    required this.image,
    required this.left,
    required this.top,
    required this.contentX,
    required this.contentY,
    required this.scale,
    required this.devicePixelRatio,
    required this.colours,
    this.atlas,
  });

  final ui.Image image;
  final int left;
  final int top;
  final double contentX;
  final double contentY;

  /// Logical pixels per tile unit it was drawn at.
  final double scale;
  final double devicePixelRatio;

  /// The colour table it was drawn with: one per colour mode.
  final List<ui.Color> colours;

  /// The symbol atlas its pattern marks were drawn from; null if it was
  /// not decoded yet (the marks are then missing, and it is drawn again).
  final ui.Image? atlas;

  int get bytes => image.width * image.height * 4;
}

/// The tile images, least recently drawn first, bounded in bytes. Images
/// drawn in the current frame are never evicted, so a screen that needs
/// more than [maxBytes] still shows every tile: the cache is then bounded
/// by the screen.
class VectorTileImages {
  VectorTileImages({this.maxBytes = defaultMaxBytes, this.rendersPerFrame = 6});

  /// 64 MiB: twice the tiles of a 1920 x 1200 screen at 1.5 device pixels
  /// per logical pixel.
  static const defaultMaxBytes = 64 << 20;

  final int maxBytes;

  /// Images drawn per frame at most. The first frame at a new zoom draws
  /// the rest of its tiles live, as before, rather than all at once.
  final int rendersPerFrame;

  final _entries = <VectorTileView, (VectorTileImage, int)>{};
  int _bytes = 0;
  int _frame = 0;
  int _renders = 0;
  bool _wantsMore = false;

  int get bytes => _bytes;
  int get length => _entries.length;

  /// A tile went without its image this frame: one more frame is needed.
  bool get wantsMore => _wantsMore;

  /// Images drawn in all.
  @visibleForTesting
  int debugRenders = 0;

  @visibleForTesting
  Iterable<VectorTileView> get debugViews => _entries.keys;

  /// Starts a frame: the render budget is full again, and tiles disposed
  /// since the last frame lose their images.
  void beginFrame() {
    _frame++;
    _renders = 0;
    _wantsMore = false;
    final gone = [
      for (final v in _entries.keys)
        if (v.tile.disposed) v,
    ];
    gone.forEach(remove);
  }

  /// The image of the tile at that place, if any; it becomes the most
  /// recent. (One tile may show at two places when the world repeats.)
  VectorTileImage? lookup(VectorTileView view) {
    final e = _entries.remove(view);
    if (e == null) return null;
    _entries[view] = (e.$1, _frame);
    return e.$1;
  }

  /// Whether one more image may be drawn this frame. If not, [wantsMore].
  bool reserveRender() {
    if (_renders >= rendersPerFrame) {
      _wantsMore = true;
      return false;
    }
    _renders++;
    return true;
  }

  /// Keeps [image] for [view], freeing the one it replaces, then frees the
  /// least recent images not drawn this frame until within [maxBytes].
  void put(VectorTileView view, VectorTileImage image) {
    remove(view);
    _entries[view] = (image, _frame);
    _bytes += image.bytes;
    debugRenders++;
    if (_bytes <= maxBytes) return;
    final old = [
      for (final MapEntry(:key, :value) in _entries.entries)
        if (value.$2 != _frame) key,
    ];
    for (final t in old) {
      if (_bytes <= maxBytes) break;
      remove(t);
    }
  }

  /// Frees the images of [tile], at every place it showed.
  void removeTile(PreparedTile tile) {
    final views = [
      for (final v in _entries.keys)
        if (identical(v.tile, tile)) v,
    ];
    views.forEach(remove);
  }

  void remove(VectorTileView view) {
    final e = _entries.remove(view);
    if (e == null) return;
    _bytes -= e.$1.bytes;
    e.$1.image.dispose();
  }

  void clear() {
    for (final (img, _) in _entries.values) {
      img.image.dispose();
    }
    _entries.clear();
    _bytes = 0;
  }
}
