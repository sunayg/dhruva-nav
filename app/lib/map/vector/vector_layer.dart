// SPDX-License-Identifier: GPL-3.0-or-later

/// The vector chart layer: asks the engine for the draw list of each
/// visible tile and paints them on the GPU with [VectorPainter]. It sits
/// above the raster tiles and below routes, tracks, marks and the boat. It
/// tells [DangerMarks] where it shows dangers and shallow water.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_map/flutter_map.dart' show MapCamera;
import 'package:latlong2/latlong.dart' show LatLng;

import '../../engine/engine_api.dart';
import '../engine_tile_provider.dart' show RenderQueue;
import 'danger_marks.dart';
import 'draw_list.dart';
import 'symbol_atlas.dart';
import 'tile_images.dart';
import 'vector_painter.dart';

/// A cached tile: (z, x, y, generation).
typedef VectorTileKey = (int, int, int, int);

/// A tile source may say "too busy, ask again later" with this. The tile is
/// then not cached, not even as an empty one: it is asked again after
/// [VectorChartLayerState.busyRetryAfter].
class TileBusy implements Exception {
  const TileBusy();

  @override
  String toString() => 'TileBusy';
}

/// Where a layer gets the draw list of a tile: the engine's chart tiles by
/// default, a plugin layer's through [PluginLayer].
typedef TileSource = Future<Uint8List?> Function(
  int z,
  int x,
  int y,
  double pxPerMm,
);

class VectorChartLayer extends StatefulWidget {
  const VectorChartLayer({
    super.key,
    required this.api,
    required this.mode,
    required this.generation,
    this.tileSource,
    this.colourSource,
    this.atlasSource,
    this.textOutline,
    this.textPlates = false,
    this.inFlight = VectorChartLayerState.maxInFlight,
    this.band,
    this.keepStale = false,
    this.dangerMarks,
    this.keepClear,
  });

  /// Told where this layer marks a danger, and where it shows shallow
  /// water.
  final DangerMarks? dangerMarks;

  /// This layer's filled areas are cut out there: a plugin's layer lies
  /// over the chart.
  final DangerMarks? keepClear;

  /// A new [generation] does not empty the layer: the tiles of the older
  /// generation stay drawn, each until its tile of the new one arrives (a
  /// layer whose time moves: no blank frame between two steps). A tile
  /// of an older generation never lands over a newer one, and a request for
  /// an older generation that has not started is dropped.
  final bool keepStale;

  /// Draw lists from here instead of `api.vectorTile`.
  final TileSource? tileSource;

  /// The 16 or more RGBA colours the draw lists index, from here instead of
  /// `api.s52Colours`.
  final Uint8List Function(ColourModeDto mode)? colourSource;

  /// The symbols the draw lists name and their atlas PNG, from here instead
  /// of the S-52 ones.
  final (Uint8List, List<S52SymbolDto>) Function(ColourModeDto mode)?
  atlasSource;

  /// The colour id every text is outlined in; none when null.
  final int? textOutline;

  /// Texts stand on small solid labels, see [VectorStyle.textPlates].
  final bool textPlates;

  /// At most this many tiles are asked at once.
  final int inFlight;

  final EngineApi api;

  /// The vector band this layer draws: an index into `chartBands()`. Null
  /// draws every vector chart as one list (the fallback when the bands
  /// cannot be read).
  final int? band;
  final ColourModeDto mode;

  /// Changes whenever the charts or the S-52 settings change: tiles of an
  /// older generation are never shown or cached.
  final int generation;

  @override
  State<VectorChartLayer> createState() => VectorChartLayerState();
}

class VectorChartLayerState extends State<VectorChartLayer> {
  /// At most this many tiles are asked of the engine at once.
  static const maxInFlight = 4;

  /// A tile that failed (an engine error, or a list that cannot be drawn)
  /// is kept as empty this long, then asked again.
  static const retryAfter = Duration(seconds: 5);

  /// Tiles kept at least (a tile with no vector chart counts too).
  static const minCached = 256;

  /// A missing tile borrows a cached parent at most this many zooms out
  /// (issue #87).
  static const standInLevels = 4;

  /// The map counts as stopped this long after its last move: then tile
  /// images not drawn for the current view are drawn again (ruling R36).
  static const settleAfter = Duration(milliseconds: 200);

  /// Tiles kept now: [minCached], or twice the visible tiles on a screen
  /// large enough to show more (ruling R25). So the visible tiles never
  /// push each other out, and the cache stays bounded by the screen size.
  int _capacity = minCached;

  @visibleForTesting
  int get debugCapacity => _capacity;

  /// A tile the source found too busy is asked again after this.
  static const busyRetryAfter = Duration(seconds: 1);

  late final _queue = RenderQueue(widget.inFlight);
  Timer? _busyTimer;

  /// Least recently used first (a map literal keeps insertion order). A
  /// null tile has no vector chart.
  final _cache = <VectorTileKey, PreparedTile?>{};
  final _pending = <VectorTileKey>{};

  /// Tiles cached as empty because they failed, asked again when [_retry]
  /// fires (one timer for all of them).
  final _failed = <VectorTileKey>{};
  Timer? _retry;
  Set<VectorTileKey> _wanted = const {};

  /// With [VectorChartLayer.keepStale]: the order the generations were
  /// shown in (a later one has a higher number).
  final _rank = <int, int>{};

  /// How many generations [_rank] holds, for tests.
  @visibleForTesting
  int get debugRankCount => _rank.length;
  int _nextRank = 0;

  /// Each tile's areas and lines as an image (ruling R36), bounded in
  /// bytes.
  final _images = VectorTileImages();
  bool _settled = true;
  Timer? _settleTimer;
  (LatLng, double, double)? _lastView;

  /// Bumped to repaint when a frame left tiles without their image.
  int _tick = 0;

  @visibleForTesting
  VectorTileImages get debugImages => _images;

  VectorStyle? _style;
  int _styleToken = 0;

  /// The colour ids of water shallower than the safety depth.
  Set<int> _shallow = const {};
  List<S52SymbolDto>? _symbols;

  @visibleForTesting
  Iterable<VectorTileKey> get debugCachedKeys => _cache.keys;

  /// When set, tiles are prepared with this instead (to make one fail).
  @visibleForTesting
  static PreparedTile Function(Uint8List bytes)? debugPrepareTile;

  @override
  void initState() {
    super.initState();
    if (widget.keepStale) _rank[widget.generation] = _nextRank++;
    _loadStyle(widget.mode);
    _loadShallow();
  }

  /// Asked again with every generation: the safety depth is a setting.
  void _loadShallow() {
    _shallow = const {};
    if (widget.dangerMarks == null) return;
    try {
      _shallow = widget.api.s52ShallowColours().toSet();
    } catch (e) {
      debugPrint('Vector shallow colours failed: $e');
    }
  }

  @override
  void didUpdateWidget(VectorChartLayer oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!identical(oldWidget.api, widget.api)) _symbols = null;
    if (oldWidget.mode != widget.mode ||
        !identical(oldWidget.api, widget.api)) {
      _loadStyle(widget.mode);
    }
    final genChanged = oldWidget.generation != widget.generation;
    if (genChanged || !identical(oldWidget.api, widget.api)) _loadShallow();
    // Only a layer that keeps old tiles needs the order of generations.
    if (genChanged && widget.keepStale) _rank[widget.generation] = _nextRank++;
    if (widget.keepStale &&
        genChanged &&
        oldWidget.band == widget.band &&
        identical(oldWidget.api, widget.api)) {
      _retireGeneration();
    } else if (genChanged ||
        oldWidget.band != widget.band ||
        !identical(oldWidget.api, widget.api)) {
      _clear();
    }
  }

  /// A new generation begins and the old tiles stay as stand-ins. Failed
  /// marks and the retry belong to the old one.
  void _retireGeneration() {
    _retry?.cancel();
    _retry = null;
    _failed.clear();
    // Forget the order of generations no tile holds any more.
    final held = {for (final k in _cache.keys) k.$4, widget.generation};
    _rank.removeWhere((g, _) => !held.contains(g));
  }

  /// The newest older-generation tile at the same place, if one is cached.
  VectorTileKey? _staleFor(int z, int x, int y, int gen) {
    VectorTileKey? best;
    var bestRank = -1;
    for (final k in _cache.keys) {
      if (k.$1 != z || k.$2 != x || k.$3 != y || k.$4 == gen) continue;
      final r = _rank[k.$4] ?? -1;
      if (r > bestRank) {
        best = k;
        bestRank = r;
      }
    }
    return best;
  }

  /// Is a tile of a later generation than [key]'s cached at its place?
  bool _newerCached(VectorTileKey key) {
    final r = _rank[key.$4] ?? -1;
    for (final k in _cache.keys) {
      if (k.$1 == key.$1 &&
          k.$2 == key.$2 &&
          k.$3 == key.$3 &&
          k.$4 != key.$4) {
        if ((_rank[k.$4] ?? -1) > r) return true;
      }
    }
    return false;
  }

  @override
  void dispose() {
    widget.dangerMarks?.set(this, const [], () => const []);
    widget.dangerMarks?.setShallow(this, const [], 0, (_, _) {});
    _styleToken++;
    _busyTimer?.cancel();
    _settleTimer?.cancel();
    _clear();
    _style?.atlas?.dispose();
    super.dispose();
  }

  void _clear() {
    _retry?.cancel();
    _retry = null;
    _failed.clear();
    _images.clear();
    for (final t in _cache.values) {
      t?.dispose();
    }
    _cache.clear();
  }

  /// Frees a tile and its images.
  void _drop(PreparedTile? tile) {
    if (tile == null) return;
    _images.removeTile(tile);
    tile.dispose();
  }

  void _settle() {
    _settleTimer = null;
    if (mounted) setState(() => _settled = true);
  }

  /// The colours and atlas of [mode]. The old atlas is disposed of at
  /// once: a day atlas is never drawn at night. Symbols wait for the new
  /// atlas to decode; areas, lines and text draw meanwhile.
  void _loadStyle(ColourModeDto mode) {
    final token = ++_styleToken;
    final api = widget.api;
    Uint8List rgba;
    try {
      rgba = (widget.colourSource ?? api.s52Colours)(mode);
    } catch (e) {
      debugPrint('Vector colours (${mode.name}) failed: $e');
      rgba = Uint8List(0);
    }
    final own = widget.atlasSource;
    Uint8List? png;
    var symbols = const <S52SymbolDto>[];
    try {
      if (own != null) {
        (png, symbols) = own(mode);
      } else {
        symbols = _symbols ??= api.s52Symbols();
      }
    } catch (e) {
      debugPrint('Vector symbols (${mode.name}) failed: $e');
    }
    final old = _style?.atlas;
    _style = VectorStyle(
      mode: mode,
      rgba: rgba,
      symbols: symbols,
      textOutline: widget.textOutline,
      textPlates: widget.textPlates,
    );
    old?.dispose();
    try {
      png ??= api.s52Atlas(mode);
    } catch (e) {
      debugPrint('Vector atlas (${mode.name}) failed: $e');
      return;
    }
    // No sprites at all.
    if (png.isEmpty) return;
    decodeAtlas(png).then(
      (image) {
        if (!mounted || token != _styleToken) {
          image.dispose();
          return;
        }
        setState(() => _style = _style!.withAtlas(image));
      },
      onError: (Object e) {
        debugPrint('Vector atlas (${mode.name}) is not an image: $e');
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final camera = MapCamera.of(context);
    final gen = widget.generation;
    final views = <VectorTileView>[];
    final standIns = <VectorStandIn>[];
    final wanted = <VectorTileKey>{};
    final borrowed = <VectorTileKey>{};
    final z = camera.zoom.round().clamp(0, 22);
    for (final (x, y) in visibleTiles(camera, z)) {
      final n = 1 << z;
      final key = (z, x % n, y, gen);
      wanted.add(key);
      if (_cache.containsKey(key)) {
        final tile = _cache.remove(key);
        _cache[key] = tile; // most recently used
        if (tile != null) views.add(VectorTileView(z, x, y, tile));
      } else {
        if (!_pending.contains(key)) _fetch(key);
        final stale = widget.keepStale ? _staleFor(z, key.$2, y, gen) : null;
        if (stale != null) {
          // The older step's tile stays until this one arrives.
          borrowed.add(stale);
          final tile = _cache[stale];
          if (tile != null) views.add(VectorTileView(z, x, y, tile));
        } else {
          _standInsFor(z, x, y, gen, standIns, borrowed);
        }
      }
    }
    // Stand-ins draw their lines, so theirs count too.
    _publishDangers([...views, for (final s in standIns) s.view]);
    _publishShallow(views, standIns);
    // Stand-ins in use are not pushed out of the cache.
    for (final key in borrowed) {
      final tile = _cache.remove(key);
      _cache[key] = tile;
    }
    _wanted = wanted;
    _capacity = math.max(minCached, 2 * wanted.length + borrowed.length);
    final view = (camera.center, camera.zoom, camera.rotation);
    if (_lastView != null && _lastView != view) {
      _settled = false;
      _settleTimer?.cancel();
      _settleTimer = Timer(settleAfter, _settle);
    }
    _lastView = view;
    // A frame that left tiles without their image asks for one more.
    SchedulerBinding.instance.addPostFrameCallback((_) {
      if (mounted && _images.wantsMore) setState(() => _tick++);
    });
    // Its own layer: a repaint elsewhere (the boat on a GPS fix) does not
    // replay the vector draw, and the painter repaints only on a change.
    return RepaintBoundary(
      child: SizedBox.expand(
        child: CustomPaint(
          painter: VectorPainter(
            camera: camera,
            tiles: views,
            standIns: standIns,
            style: _style!,
            images: _images,
            devicePixelRatio: MediaQuery.devicePixelRatioOf(context),
            settled: _settled,
            tick: _tick,
            keepClear: widget.keepClear,
          ),
        ),
      ),
    );
  }

  /// Where [views] mark a danger, for what is drawn over the chart.
  void _publishDangers(List<VectorTileView> views) {
    widget.dangerMarks?.set(
      this,
      [...views],
      () => [
        for (final v in views)
          for (final (points, radius) in v.tile.clears)
            (
              [
                for (var i = 0; i + 1 < points.length; i += 2)
                  Offset(
                        v.x + points[i] / kTileUnits,
                        v.y + points[i + 1] / kTileUnits,
                      ) *
                      (256 / (1 << v.z)),
              ],
              radius,
            ),
      ],
    );
  }

  /// How to paint where [views] and [standIns] show shallow water.
  void _publishShallow(
    List<VectorTileView> views,
    List<VectorStandIn> standIns,
  ) {
    final shallow = _shallow;
    final style = _style!;
    final tiles = [...views], others = [...standIns];
    widget.dangerMarks?.setShallow(
      this,
      shallow.isEmpty || (tiles.isEmpty && others.isEmpty)
          ? const []
          : [...tiles, ...others, ...shallow],
      widget.band ?? 0,
      (canvas, camera) => VectorPainter(
        camera: camera,
        tiles: tiles,
        standIns: others,
        style: style,
      ).paintShallowMask(canvas, shallow),
    );
  }

  /// What stands in for tile ([z], [x], [y]) until it is drawn (issue
  /// #87): its four children when all are cached (the map zoomed out),
  /// else the nearest cached parent (it zoomed in). A tile cached as
  /// having no vector chart stands in as nothing. Only tiles of the same
  /// [gen] are used. Keys used are added to [borrowed].
  void _standInsFor(
    int z,
    int x,
    int y,
    int gen,
    List<VectorStandIn> out,
    Set<VectorTileKey> borrowed,
  ) {
    if (z < 22) {
      final n = 1 << (z + 1);
      final kids = [
        for (var dy = 0; dy < 2; dy++)
          for (var dx = 0; dx < 2; dx++) (2 * x + dx, 2 * y + dy),
      ];
      final keys = [for (final (cx, cy) in kids) (z + 1, cx % n, cy, gen)];
      if (keys.every(_cache.containsKey)) {
        for (var i = 0; i < 4; i++) {
          borrowed.add(keys[i]);
          final tile = _cache[keys[i]];
          if (tile == null) continue;
          final (cx, cy) = kids[i];
          out.add(VectorStandIn(VectorTileView(z + 1, cx, cy, tile), z, x, y));
        }
        return;
      }
    }
    for (var d = 1; d <= standInLevels && d <= z; d++) {
      final pz = z - d;
      // An arithmetic shift: a parent of a repeated world's x < 0 too.
      final px = x >> d, py = y >> d;
      final key = (pz, px % (1 << pz), py, gen);
      if (!_cache.containsKey(key)) continue;
      borrowed.add(key);
      final tile = _cache[key];
      if (tile != null) {
        out.add(VectorStandIn(VectorTileView(pz, px, py, tile), z, x, y));
      }
      return;
    }
  }

  Future<void> _fetch(VectorTileKey key) async {
    _pending.add(key);
    final (z, x, y, gen) = key;
    // Asked and painted at the same density (ruling R34).
    final ppm = logicalPxPerMm();
    Uint8List? bytes;
    var failed = false;
    var busy = false;
    await _queue.acquire();
    try {
      // Scrolled off, or the charts changed, before its turn.
      if (!mounted || !_wanted.contains(key)) return;
      final source = widget.tileSource;
      final band = widget.band;
      bytes = source != null
          ? await source(z, x, y, ppm)
          : band == null
          ? await widget.api.vectorTile(z, x, y, ppm)
          : await widget.api.vectorBandTile(band, z, x, y, ppm);
    } on TileBusy {
      busy = true;
    } catch (e) {
      debugPrint('Vector tile $z/$x/$y failed: $e');
      failed = true;
    } finally {
      _queue.release();
      _pending.remove(key);
    }
    // Asked before the latest chart or settings change: dropped. (A layer
    // that keeps old tiles takes a late one, unless a newer one is there.)
    if (!mounted) return;
    if (gen != widget.generation) {
      if (!widget.keepStale || busy || failed || _newerCached(key)) return;
    }
    if (busy) {
      // Nothing is kept for it: not even an empty tile. The next build asks
      // again, which this timer makes happen.
      _busyTimer ??= Timer(busyRetryAfter, () {
        _busyTimer = null;
        if (mounted) setState(() => _tick++);
      });
      return;
    }
    PreparedTile? tile;
    if (!failed && bytes != null) {
      try {
        final prepare = debugPrepareTile;
        tile = prepare != null
            ? prepare(bytes)
            : PreparedTile(DrawList.decode(bytes), pxPerMm: ppm);
      } catch (e) {
        // Any error, not only a bad list: the tile is kept as empty below.
        debugPrint('Vector tile $z/$x/$y cannot be drawn: $e');
        failed = true;
      }
    }
    // A failed tile is kept as empty for [retryAfter], so it is not asked
    // again on every frame, and then asked again: the engine may have
    // recovered (a card back in, a cell reloaded).
    if (failed) {
      _failed.add(key);
      _retry ??= Timer(retryAfter, _retryFailed);
    } else {
      _failed.remove(key);
    }
    setState(() {
      _drop(_cache.remove(key));
      _cache[key] = tile;
      if (widget.keepStale) {
        // The older steps of this place are done with.
        final r = _rank[gen] ?? -1;
        final old = [
          for (final k in _cache.keys)
            if (k.$1 == z &&
                k.$2 == x &&
                k.$3 == y &&
                k.$4 != gen &&
                (_rank[k.$4] ?? -1) < r)
              k,
        ];
        for (final k in old) {
          _drop(_cache.remove(k));
        }
      }
      while (_cache.length > _capacity) {
        final oldest = _cache.keys.first;
        _drop(_cache.remove(oldest));
      }
    });
  }

  /// Drops the failed tiles from the cache, so the next build asks for
  /// those still in view.
  void _retryFailed() {
    _retry = null;
    if (!mounted || _failed.isEmpty) return;
    setState(() {
      for (final key in _failed) {
        if (_cache.containsKey(key)) _drop(_cache.remove(key));
      }
      _failed.clear();
    });
  }

  /// The tiles (x, y) at zoom [z] that the view shows, rotation included.
  /// x is not wrapped (the world may repeat); y stays on the world.
  static List<(int, int)> visibleTiles(MapCamera camera, int z) {
    final size = camera.nonRotatedSize;
    if (!(size.width > 0 && size.height > 0) ||
        !size.width.isFinite ||
        !size.height.isFinite) {
      return const [];
    }
    final f = camera.getZoomScale(camera.zoom, z.toDouble());
    final c = camera.projectAtZoom(camera.center);
    final h = size.center(Offset.zero);
    final th = -camera.rotationRad;
    final cos = math.cos(th), sin = math.sin(th);
    var minX = double.infinity, minY = double.infinity;
    var maxX = -double.infinity, maxY = -double.infinity;
    for (final s in [
      Offset.zero,
      Offset(size.width, 0),
      Offset(0, size.height),
      Offset(size.width, size.height),
    ]) {
      final dx = s.dx - h.dx, dy = s.dy - h.dy;
      final px = (cos * dx - sin * dy + c.dx) / f / 256;
      final py = (sin * dx + cos * dy + c.dy) / f / 256;
      minX = math.min(minX, px);
      maxX = math.max(maxX, px);
      minY = math.min(minY, py);
      maxY = math.max(maxY, py);
    }
    final n = 1 << z;
    final x0 = minX.floor(), x1 = maxX.ceil() - 1;
    final y0 = math.max(0, minY.floor()), y1 = math.min(n - 1, maxY.ceil() - 1);
    return [
      for (var y = y0; y <= y1; y++)
        for (var x = x0; x <= x1; x++) (x, y),
    ];
  }
}
