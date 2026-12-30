// SPDX-License-Identifier: GPL-3.0-or-later

/// The field layers on the chart (design §5.3). Each layer
/// that is on, and has data at the chart time, is drawn from the
/// engine's field tiles: a draw list (barbs, arrows, lines, numbers) through
/// the vector painter with the plugin palette, or a PNG (shading) through a
/// tile provider. The engine draws for the chart time, so a tile's key holds
/// the time, the look, the run and the colour mode: a change of any asks for
/// new tiles. Drawn above the charts, under the plugin layers and the track.
library;

import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_map/flutter_map.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../map/engine_tile_provider.dart' show RenderQueue;
import '../map/vector/draw_list.dart' show logicalPxPerMm;
import '../map/vector/danger_marks.dart';
import '../map/vector/vector_layer.dart';
import 'time_bar.dart';
import 'field_format.dart';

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

/// The tile of a field layer at [timeMs], asked again while the engine is
/// busy.
Future<FieldTileDto?> _askTile(
  EngineApi api,
  String layer,
  int z,
  int x,
  int y,
  double pxPerMm,
  ColourModeDto mode,
  int timeMs, {
  required bool wash,
}) async {
  final ask = wash ? api.fieldWashTile : api.fieldMarksTile;
  for (var i = 0; ; i++) {
    try {
      return await ask(layer, z, x, y, pxPerMm, mode, timeMs);
    } catch (e) {
      if (!_isBusy(e)) rethrow;
      if (i >= fieldTileBackoff.length) throw const TileBusy();
      await Future<void>.delayed(fieldTileBackoff[i]);
    }
  }
}

/// The palette id of the marks' outline.
const fieldOutlineColour = 17;

/// The sizes of barbs and arrows in the theme.
FieldMarkSizesDto fieldMarkSizes(DhruvaSizes s) => FieldMarkSizesDto(
  staff: s.markStaff,
  barb: s.markBarb,
  gap: s.markGap,
  pennant: s.markPennant,
  calm: s.markCalm,
  line: s.markLine,
  spacing: s.markSpacing,
);

/// All the field layers that are on, as map layers: every wash first, then
/// every layer's marks, so no colour lies over a barb.
class FieldLayers extends StatelessWidget {
  const FieldLayers({
    super.key,
    required this.api,
    required this.mode,
    required this.controller,
    this.dangerMarks,
  });

  /// Where the chart shows dangers: the wash is left clear there.
  final DangerMarks? dangerMarks;

  final EngineApi api;
  final ColourModeDto mode;
  final ChartTimeController controller;

  @override
  Widget build(BuildContext context) {
    final sizes = fieldMarkSizes(DhruvaSizes.of(context));
    final scale = MediaQuery.devicePixelRatioOf(context);
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) {
        // At now the clock moves on every read: the tiles are drawn for the
        // minute, so they have one key a minute (the bar reads the time
        // again every minute while a field layer is on).
        final c = controller.time;
        final t = c.isNow ? c.utcMs - c.utcMs % 60000 : c.utcMs;
        final shown = [
          for (final l in controller.fields)
            if (l.on_ && fieldInRange(l, t)) l,
        ];
        if (shown.isEmpty) return const SizedBox.shrink();
        // Before any tile or sprite is asked for.
        api.setFieldMarkSizes(sizes);
        FieldLayer layer(FieldLayerDto l, {required bool wash}) => FieldLayer(
          // Marks of another size or density are other sprites.
          key: ValueKey((l.id, wash, wash ? null : (sizes, scale))),
          api: api,
          layer: l.id,
          wash: wash,
          look: l.look,
          runMs: l.runMs,
          dataGeneration: l.generation,
          chartMs: t,
          mode: mode,
          sizes: sizes,
          scale: scale,
          dangerMarks: wash ? dangerMarks : null,
        );
        return Stack(
          fit: StackFit.expand,
          children: [
            for (final l in shown)
              if (l.wash) layer(l, wash: true),
            for (final l in shown)
              if (l.marks) layer(l, wash: false),
          ],
        );
      },
    );
  }
}

/// The wash or the marks of one field layer.
class FieldLayer extends StatelessWidget {
  const FieldLayer({
    super.key,
    required this.api,
    required this.layer,
    required this.wash,
    required this.look,
    required this.runMs,
    this.dataGeneration = 0,
    required this.chartMs,
    required this.mode,
    required this.sizes,
    required this.scale,
    this.dangerMarks,
  });

  final DangerMarks? dangerMarks;

  final EngineApi api;
  final String layer;

  /// The colour under the marks (PNG tiles), or the marks (draw lists).
  final bool wash;
  final FieldLookDto look;
  final int runMs;

  /// The engine's generation of the layer's data: it changes when the data
  /// does, even with the same run (a resumed download, a wider area).
  final int dataGeneration;

  /// The chart time the tiles are drawn for.
  final int chartMs;
  final ColourModeDto mode;

  /// The sizes of the marks, and the screen's device pixels to a logical one.
  final FieldMarkSizesDto sizes;
  final double scale;

  /// What the tiles depend on: look, run, data, time, colour mode and, for
  /// marks, their sizes.
  int get generation =>
      Object.hash(
        look.index,
        runMs,
        dataGeneration,
        chartMs,
        mode.index,
        wash ? null : sizes,
      ) &
      0x3fffffff;

  Future<Uint8List?> _drawList(int z, int x, int y, double pxPerMm) async {
    // Asked for this widget's time: the time of the generation the tile is
    // kept under, whatever the chart time is when the engine draws it.
    final t = await _askTile(
      api,
      layer,
      z,
      x,
      y,
      pxPerMm,
      mode,
      chartMs,
      wash: false,
    );
    return t == null || t.png ? null : t.bytes;
  }

  @override
  Widget build(BuildContext context) {
    // The same widget at every step (no key that changes): the tiles of the
    // step before stay drawn until the new step's tiles arrive.
    if (wash) {
      return FieldPngLayer(
        api: api,
        layer: layer,
        mode: mode,
        generation: generation,
        chartMs: chartMs,
        dangerMarks: dangerMarks,
      );
    }
    return VectorChartLayer(
      api: api,
      mode: mode,
      generation: generation,
      tileSource: _drawList,
      colourSource: (m) => api.fieldPalette(m),
      atlasSource: (m) {
        final glyphs = api.fieldGlyphs(m, scale, logicalPxPerMm());
        return (glyphs.png, glyphs.symbols);
      },
      textOutline: fieldOutlineColour,
      inFlight: 2,
      keepStale: true,
    );
  }
}

/// A shaded field layer: PNG tiles drawn on the map. Like a vector layer
/// that keeps stale tiles, a new [generation] (the chart time moved) keeps
/// the images of the step before, each until its new tile is decoded; a
/// tile of an older step never lands over a newer one. A tile that fails
/// (or cannot be decoded) drops the old image there, and is asked again
/// only after [VectorChartLayerState.retryAfter]. A new colour mode drops
/// every image at once: no Day shading is ever drawn in Night.
///
/// Where [DangerMarks] says so, the shading is cut out over dangers and
/// marks, and is fainter over shallow water ([shallowWashKeep]).
class FieldPngLayer extends StatefulWidget {
  const FieldPngLayer({
    super.key,
    required this.api,
    required this.layer,
    required this.mode,
    required this.generation,
    required this.chartMs,
    this.dangerMarks,
  });

  /// Patches left clear in the tiles.
  final DangerMarks? dangerMarks;

  final EngineApi api;
  final String layer;
  final ColourModeDto mode;
  final int generation;

  /// The chart time of [generation]: what its tiles are asked for.
  final int chartMs;

  @override
  State<FieldPngLayer> createState() => FieldPngLayerState();
}

typedef _PngKey = (int, int, int);

class _PngTile {
  _PngTile(this.generation, this.timeMs, this.image, this.rank);
  final int generation;

  /// The time the tile was asked for, and so is drawn at.
  final int timeMs;

  /// Null: the tile has nothing.
  final ui.Image? image;
  final int rank;
}

@visibleForTesting
class FieldPngLayerState extends State<FieldPngLayer> {
  /// Tiles kept, at most (a screen of tiles is far fewer).
  static const maxTiles = 96;

  final _tiles = <_PngKey, _PngTile>{};
  final _pending = <(int, int, int, int)>{};
  final _queue = RenderQueue(2);
  Set<_PngKey> _wanted = const {};
  Timer? _busy;

  /// Places whose tile failed, kept empty until [_retry] fires.
  final _failed = <_PngKey>{};
  Timer? _retry;

  /// Bumped by [_clear]: an answer asked before it is dropped.
  int _epoch = 0;
  int _rank = 0;
  final _ranks = <int, int>{};

  /// Tiles painted now, for tests: place and the generation they were
  /// asked for.
  @visibleForTesting
  Map<(int, int, int), int> get debugShown => {
    for (final e in _tiles.entries)
      if (e.value.image != null) e.key: e.value.generation,
  };

  /// Tiles painted now, for tests: place and the time they were asked for.
  @visibleForTesting
  Map<(int, int, int), int> get debugShownTimes => {
    for (final e in _tiles.entries)
      if (e.value.image != null) e.key: e.value.timeMs,
  };

  /// Tiles kept now, with or without an image, for tests.
  @visibleForTesting
  int get debugTileCount => _tiles.length;

  @override
  void initState() {
    super.initState();
    _ranks[widget.generation] = _rank++;
  }

  @override
  void didUpdateWidget(FieldPngLayer oldWidget) {
    super.didUpdateWidget(oldWidget);
    final old = oldWidget;
    if (old.generation != widget.generation) {
      _ranks[widget.generation] = _rank++;
      final held = {
        for (final t in _tiles.values) t.generation,
        ...{for (final g in _pending) g.$4},
        widget.generation,
      };
      _ranks.removeWhere((g, _) => !held.contains(g));
    }
    if (!identical(old.api, widget.api) ||
        old.layer != widget.layer ||
        old.mode != widget.mode) {
      _clear();
    }
  }

  @override
  void dispose() {
    _busy?.cancel();
    _clear();
    super.dispose();
  }

  void _clear() {
    for (final t in _tiles.values) {
      t.image?.dispose();
    }
    _tiles.clear();
    _failed.clear();
    _retry?.cancel();
    _retry = null;
    _epoch++;
  }

  /// Empties the failed places, so the next build asks for those in view.
  void _retryFailed() {
    _retry = null;
    if (!mounted || _failed.isEmpty) return;
    setState(() {
      for (final key in _failed) {
        final t = _tiles[key];
        if (t != null && t.image == null) _tiles.remove(key);
      }
      _failed.clear();
    });
  }

  Future<void> _fetch(_PngKey key, int gen, int timeMs) async {
    final id = (key.$1, key.$2, key.$3, gen);
    final epoch = _epoch;
    _pending.add(id);
    FieldTileDto? tile;
    var failed = false;
    var busy = false;
    await _queue.acquire();
    try {
      // Scrolled off, or the step moved on, before its turn.
      if (!mounted || !_wanted.contains(key) || gen != widget.generation) {
        return;
      }
      tile = await _askTile(
        widget.api,
        widget.layer,
        key.$1,
        key.$2,
        key.$3,
        logicalPxPerMm(),
        widget.mode,
        timeMs,
        wash: true,
      );
    } on TileBusy {
      busy = true;
    } catch (e) {
      debugPrint('Field tile ${key.$1}/${key.$2}/${key.$3} failed: $e');
      failed = true;
    } finally {
      _queue.release();
      _pending.remove(id);
    }
    // Asked before a mode change (or a new layer): dropped.
    if (!mounted || epoch != _epoch) return;
    if (busy) {
      _busy ??= Timer(const Duration(seconds: 1), () {
        _busy = null;
        if (mounted) setState(() {});
      });
      return;
    }
    ui.Image? image;
    if (!failed && tile != null && tile.png) {
      try {
        final codec = await ui.instantiateImageCodec(tile.bytes);
        final frame = await codec.getNextFrame();
        codec.dispose();
        image = frame.image;
      } catch (e) {
        debugPrint('Field tile cannot be drawn: $e');
        failed = true;
      }
    }
    if (!mounted || epoch != _epoch) {
      image?.dispose();
      return;
    }
    // An older step's tile never lands over a newer one.
    final mine = _ranks[gen] ?? -1;
    final have = _tiles[key];
    if (have != null && have.rank > mine) {
      image?.dispose();
      return;
    }
    // A failed tile is kept empty: the old image there goes (it is of
    // another step), and the place is not asked again until [_retry].
    if (failed) {
      _failed.add(key);
      _retry ??= Timer(VectorChartLayerState.retryAfter, _retryFailed);
    } else {
      _failed.remove(key);
    }
    setState(() {
      have?.image?.dispose();
      // Least recently used first: an update goes to the end.
      _tiles.remove(key);
      _tiles[key] = _PngTile(gen, timeMs, image, mine);
      _evict();
    });
  }

  /// Drop the tiles used least recently, never one in view, down to
  /// [maxTiles].
  void _evict() {
    if (_tiles.length <= maxTiles) return;
    final out = <_PngKey>[];
    var over = _tiles.length - maxTiles;
    for (final k in _tiles.keys) {
      if (over == 0) break;
      if (_wanted.contains(k)) continue;
      out.add(k);
      over--;
    }
    for (final k in out) {
      _tiles.remove(k)?.image?.dispose();
      _failed.remove(k);
    }
  }

  @override
  Widget build(BuildContext context) {
    final camera = MapCamera.of(context);
    final z = camera.zoom.round().clamp(0, 22);
    final n = 1 << z;
    final wanted = <_PngKey>{};
    final shown = <(_PngKey, ui.Image)>[];
    for (final (x, y) in VectorChartLayerState.visibleTiles(camera, z)) {
      final key = (z, x % n, y);
      wanted.add(key);
      final have = _tiles[key];
      if (have == null || have.generation != widget.generation) {
        if (!_pending.contains((key.$1, key.$2, key.$3, widget.generation))) {
          _fetch(key, widget.generation, widget.chartMs);
        }
      }
      if (have != null) {
        // In view: used now.
        _tiles.remove(key);
        _tiles[key] = have;
      }
      if (have?.image case final img?) shown.add(((z, x, y), img));
    }
    _wanted = wanted;
    return RepaintBoundary(
      child: SizedBox.expand(
        child: CustomPaint(
          painter: _PngPainter(camera, shown, widget.dangerMarks),
        ),
      ),
    );
  }
}

/// The part of its opacity the wash keeps over water shallower than the
/// safety depth, so shallow blue still reads as shallow.
const shallowWashKeep = 0.5;

/// Turns the shallow water mask (red shallow, black or nothing elsewhere)
/// into the opacity to take out of the wash.
const _shallowFade = ColorFilter.matrix([
  0, 0, 0, 0, 0, //
  0, 0, 0, 0, 0, //
  0, 0, 0, 0, 0, //
  1 - shallowWashKeep, 0, 0, 0, 0, //
]);

class _PngPainter extends CustomPainter {
  _PngPainter(this.camera, this.tiles, this.clear) : super(repaint: clear);

  /// Where nothing may be tinted, and where the tint is fainter.
  final DangerMarks? clear;

  final MapCamera camera;
  final List<(_PngKey, ui.Image)> tiles;

  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()..filterQuality = FilterQuality.low;
    final c = camera.projectAtZoom(camera.center);
    final h = camera.nonRotatedSize.center(Offset.zero);
    final th = camera.rotationRad;
    // The patches are cut out of the tiles alone, not out of the chart
    // under them.
    final marks = tiles.isEmpty ? null : clear;
    final cut = marks != null && !marks.isEmpty;
    final shallow = marks != null && marks.hasShallow;
    if (cut || shallow) canvas.saveLayer(null, Paint());
    for (final ((z, x, y), image) in tiles) {
      final f = camera.getZoomScale(camera.zoom, z.toDouble());
      canvas.save();
      canvas.translate(h.dx, h.dy);
      canvas.rotate(th);
      canvas.translate(x * 256 * f - c.dx, y * 256 * f - c.dy);
      canvas.scale(f);
      canvas.drawImageRect(
        image,
        Rect.fromLTWH(0, 0, image.width.toDouble(), image.height.toDouble()),
        const Rect.fromLTWH(0, 0, 256, 256),
        paint,
      );
      canvas.restore();
    }
    if (shallow) {
      canvas.saveLayer(
        null,
        Paint()
          ..blendMode = BlendMode.dstOut
          ..colorFilter = _shallowFade,
      );
      marks.paintShallow(canvas, camera);
      canvas.restore();
    }
    if (cut) marks.cutOut(canvas, camera);
    if (cut || shallow) canvas.restore();
  }

  // A new frame whenever the widget rebuilt: the tiles list is new.
  @override
  bool shouldRepaint(_PngPainter old) => true;
}
