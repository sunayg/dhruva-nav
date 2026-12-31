// SPDX-License-Identifier: GPL-3.0-or-later

/// Paints decoded draw lists on the GPU. It follows the "Painting" and
/// "Painter contract" sections of `crates/dhruva-s52/src/drawlist.rs`;
/// the engine's `paint.rs` is the reference. It only follows the list: the
/// engine chose what is in it.
library;

import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_map/flutter_map.dart' show MapCamera;

import '../../engine/engine_api.dart';
import 'danger_marks.dart';
import 'draw_list.dart';
import 'symbol_atlas.dart';
import 'tile_images.dart';

/// The bundled chart font (`assets/fonts/`), the engine's DejaVu Sans, so
/// text boxes match the engine's de-overlap.
const kChartFontFamily = 'DejaVuSans';

/// Dash and dot on, off lengths in millimetres (OpenCPN's; see
/// `drawlist.rs`).
const _dashMm = (1.98, 1.02);
const _dotMm = (0.5, 0.5);
const _maxLinePx = 128.0;
const _maxTextPx = 256.0;

/// Tile units per pixel at a tile's own size (256 px).
const _unitsPerPx = kTileUnits / 256;

/// Half-size beyond the tile, in tile units, of the rect a ClipOut cuts
/// its rings from: far past any view (at least ~180 000 px at the
/// smallest scale a tile is shown at).
const _clipOutReach = 4194304.0;

/// Rings are cut to the tile grown by this many tile units (two tiles):
/// labels spill past the tile by at most their size (256 px at most).
const _ringReach = 8192.0;

/// Triangles reaching further than this past the tile are cut to it.
const _areaReach = 1024.0;

/// Device pixels a tile image reaches past its tile on each side, so an
/// image placed to the nearest pixel during a gesture still covers the
/// tile.
const _imageMargin = 2;

/// The engine's `sane_px_per_mm`.
double sanePxPerMm(double v) =>
    (v.isFinite && v > 0 ? v : logicalPxPerMm()).clamp(0.5, 50.0);

/// Screen angle of a symbol, in degrees clockwise. A symbol with no
/// rotation stays upright on screen. A set rotation is a charted bearing,
/// relative to north, so it turns with the map.
double symbolScreenRotationDeg(double rotationDeg, double mapRotationDeg) =>
    rotationDeg == 0 ? 0 : mapRotationDeg + rotationDeg;

/// One tile to paint. [x] may be outside 0..2^z when the world repeats.
class VectorTileView {
  const VectorTileView(this.z, this.x, this.y, this.tile);
  final int z;
  final int x;
  final int y;
  final PreparedTile tile;

  /// Same place and the very same prepared tile.
  @override
  bool operator ==(Object other) =>
      other is VectorTileView &&
      other.z == z &&
      other.x == x &&
      other.y == y &&
      identical(other.tile, tile);

  @override
  int get hashCode => Object.hash(z, x, y, identityHashCode(tile));
}

/// A tile of another zoom shown in place of tile ([z], [x], [y]) of the
/// current zoom until that one is drawn (issue #87): a parent, or one of
/// its children. Only its areas and lines show, cut to the missing tile.
@immutable
class VectorStandIn {
  const VectorStandIn(this.view, this.z, this.x, this.y);
  final VectorTileView view;
  final int z;
  final int x;
  final int y;

  @override
  bool operator ==(Object other) =>
      other is VectorStandIn &&
      other.view == view &&
      other.z == z &&
      other.x == x &&
      other.y == y;

  @override
  int get hashCode => Object.hash(view, z, x, y);
}

/// The most a plugin's filled area may be opaque: the engine caps it there
/// (`plugins/layers.rs`).
const int kMaxAreaAlpha = 128;

/// A decoded draw list made ready to paint: vertices and paths are built
/// once here, text paragraphs and symbol batches once per colour table and
/// atlas.
class PreparedTile {
  PreparedTile._(
    this.pxPerMm,
    this._geom,
    this._labels,
    this._firstRound,
    this._plainText,
    this.clears,
  );

  /// What the tile marks as a danger: radius in logical pixels and x, y
  /// pairs in tile units ([ClearItem]).
  final List<(Float32List, double)> clears;

  /// The tile has filled areas that [VectorPainter.keepClear] cuts.
  late final bool hasAreas = _geom.any(
    (o) => o is _Tris && o.alpha <= kMaxAreaAlpha,
  );

  /// [pxPerMm] is the density the list was built at; by default the
  /// platform's ([logicalPxPerMm]).
  factory PreparedTile(DrawList list, {double? pxPerMm}) {
    final ppm = sanePxPerMm(pxPerMm ?? logicalPxPerMm());
    final geom = <_Op>[];
    final labels = <_Op>[];
    final clears = <(Float32List, double)>[];
    var anyLabel = false;
    // Labels between two clip items: all symbols in one drawRawAtlas
    // call, then the texts in list order.
    var symbols = <SymbolItem>[];
    var texts = <_Op>[];
    void flush() {
      if (symbols.isNotEmpty) labels.add(_Symbols(symbols));
      labels.addAll(texts);
      symbols = [];
      texts = [];
    }

    // Pattern marks in a row: one drawRawAtlas call, in the geometry, at
    // their place among the areas and lines (issue #22).
    var marks = <SymbolItem>[];
    void flushMarks() {
      if (marks.isNotEmpty) geom.add(_Symbols(marks));
      marks = [];
    }

    for (final item in list.items) {
      if (item is! PatternMarkItem) flushMarks();
      switch (item) {
        case PatternMarkItem():
          marks.add(SymbolItem(item.id, item.x, item.y, 0));
        case TrianglesItem():
          final v = _vertices(item.vertices);
          if (v != null) geom.add(_Tris(item.colour, item.alpha, v));
        case LineItem():
          final w = item.widthPx;
          if (!(w > 0)) break;
          final width = math.min(w, _maxLinePx);
          final path = _linePath(item.points, width, item.dash, ppm);
          if (path != null) geom.add(_Stroke(item.colour, width, path));
        case SymbolItem():
          anyLabel = true;
          symbols.add(item);
        case TextItem():
          anyLabel = true;
          if (item.sizePx >= 1 && item.sizePx <= _maxTextPx) {
            texts.add(_Text(item));
          }
        case ClipOutItem():
          flush();
          final c = _Clip(_clipOutPath(item.rings));
          geom.add(c);
          labels.add(c);
        case ClearItem():
          if (item.radiusPx > 0 && item.points.length >= 2) {
            clears.add((item.points, math.min(item.radiusPx, _maxLinePx)));
          }
        case ClipResetItem():
          flush();
          geom.add(const _Reset());
          labels.add(const _Reset());
      }
    }
    flush();
    flushMarks();
    final kept = anyLabel ? _labelOps(labels) : <_Op>[];
    return PreparedTile._(
      ppm,
      geom,
      kept,
      kept.any((o) => o is _Symbols || (o is _Text && o.item.important)),
      kept.any((o) => o is _Text && !o.item.important),
      clears,
    );
  }

  /// [ops] without the clips the label pass need not replay: a ClipOut
  /// followed by a ClipReset with no label between them, and a ClipReset
  /// with no clip before it. The engine puts every label after the
  /// ClipReset, so usually no clip is left.
  static List<_Op> _labelOps(List<_Op> ops) {
    final kept = <_Op>[];
    var labelAhead = false;
    for (final op in ops.reversed) {
      switch (op) {
        case _Symbols() || _Text():
          labelAhead = true;
          kept.add(op);
        case _Reset():
          labelAhead = false;
          kept.add(op);
        case _Clip():
          if (labelAhead) kept.add(op);
        case _Tris() || _Stroke():
          break;
      }
    }
    final out = <_Op>[];
    var clipped = false;
    for (final op in kept.reversed) {
      switch (op) {
        case _Clip():
          clipped = true;
          out.add(op);
        case _Reset():
          if (clipped) out.add(op);
          clipped = false;
        default:
          out.add(op);
      }
    }
    return out;
  }

  /// The px_per_mm the list was built with: sizes symbols.
  final double pxPerMm;
  final List<_Op> _geom;
  final List<_Op> _labels;

  /// The tile has symbols or important text: the first label round.
  final bool _firstRound;

  /// The tile has text that is not important: the second label round.
  final bool _plainText;
  bool _disposed = false;
  bool get disposed => _disposed;

  /// Frees the GPU vertices and text paragraphs. The tile is not painted
  /// after this.
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    for (final op in _geom) {
      if (op is _Tris) op.vertices.dispose();
    }
    for (final op in _labels) {
      if (op is _Text) op.dispose();
    }
  }
}

sealed class _Op {
  const _Op();
}

class _Tris extends _Op {
  _Tris(this.colour, this.alpha, this.vertices);
  final int colour;
  final int alpha;
  final ui.Vertices vertices;
  final paint = Paint();
}

class _Stroke extends _Op {
  _Stroke(this.colour, this.widthPx, this.path);
  final int colour;
  final double widthPx;
  final Path path;
  final paint = Paint()
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.butt
    ..strokeJoin = StrokeJoin.round
    ..isAntiAlias = true;
}

/// A big rect minus the rings, even-odd, in tile units.
class _Clip extends _Op {
  const _Clip(this.path);
  final Path path;
}

class _Reset extends _Op {
  const _Reset();
}

/// The symbols between two clip items: one drawRawAtlas call.
class _Symbols extends _Op {
  _Symbols(this.items);
  final List<SymbolItem> items;

  ui.Image? _atlas;
  Map<int, S52SymbolDto>? _symbols;

  /// Per drawn symbol: x, y (tile units), rotation (deg), scale (the size
  /// factor of the symbol included), pivot x, pivot y.
  Float32List _params = Float32List(0);
  Float32List _rects = Float32List(0);
  Float32List _transforms = Float32List(0);

  /// Picks the symbols the atlas can draw. A symbol with an unknown id, an
  /// empty rect or a rect outside the atlas draws nothing.
  void resolve(ui.Image atlas, Map<int, S52SymbolDto> symbols, double ppm) {
    if (identical(atlas, _atlas) && identical(symbols, _symbols)) return;
    _atlas = atlas;
    _symbols = symbols;
    final params = <double>[];
    final rects = <double>[];
    for (final s in items) {
      final def = symbols[s.id];
      if (def == null) continue;
      final (x, y, w, h) = (def.x, def.y, def.w, def.h);
      if (w == 0 || h == 0) continue;
      if (x + w > atlas.width || y + h > atlas.height) continue;
      final k = def.widthMm * ppm / w * s.size;
      if (!(k > 0 && k.isFinite)) continue;
      params.addAll([
        s.x,
        s.y,
        s.rotationDeg,
        k,
        def.pivotX.toDouble(),
        def.pivotY.toDouble(),
      ]);
      rects.addAll([
        x.toDouble(),
        y.toDouble(),
        (x + w).toDouble(),
        (y + h).toDouble(),
      ]);
    }
    _params = Float32List.fromList(params);
    _rects = Float32List.fromList(rects);
    _transforms = Float32List(rects.length);
  }
}

class _Text extends _Op {
  _Text(this.item);
  final TextItem item;
  ui.Paragraph? _para;
  List<ui.Color>? _colours;

  ui.Paragraph paragraph(VectorStyle style) {
    final p = _para;
    if (p != null && identical(_colours, style.colours)) return p;
    dispose();
    final outline = style.textOutline;
    if (outline != null && !style.textPlates) {
      _under = _build(
        ui.TextStyle(
          foreground: Paint()
            ..style = PaintingStyle.stroke
            ..strokeWidth = 2 * _outlinePx
            ..strokeJoin = StrokeJoin.round
            ..color = style.colour(outline),
          fontFamily: kChartFontFamily,
          fontSize: item.sizePx,
          fontFeatures: const [ui.FontFeature.disable('kern')],
        ),
      );
    }
    _colours = style.colours;
    return _para = _build(
      ui.TextStyle(
        color: style.colour(item.colour),
        fontFamily: kChartFontFamily,
        fontSize: style.textPlates
            ? item.sizePx * _plateTextScale
            : item.sizePx,
        fontWeight: style.textPlates ? ui.FontWeight.w700 : null,
        fontFeatures: const [ui.FontFeature.disable('kern')],
      ),
    );
  }

  /// The outline under the text, once [paragraph] has made it.
  ui.Paragraph? get under => _under;
  ui.Paragraph? _under;

  ui.Paragraph _build(ui.TextStyle text) {
    final b =
        ui.ParagraphBuilder(
            ui.ParagraphStyle(maxLines: 1, textDirection: ui.TextDirection.ltr),
          )
          ..pushStyle(text)
          ..addText(item.text);
    return b.build()
      ..layout(const ui.ParagraphConstraints(width: double.infinity));
  }

  void dispose() {
    _para?.dispose();
    _para = null;
    _under?.dispose();
    _under = null;
  }
}

/// The outline of a field's text, on each side (the wind look design §3).
const _outlinePx = 1.3;

/// A text on a label (see [VectorStyle.textPlates]): how much larger it is,
/// and the label's edge around it.
const _plateTextScale = 7 / 6;
const _plateX = 4.0;
const _plateY = 1.0;

/// Paints the visible tiles: first every tile's areas and lines, each
/// clipped to its tile, then every tile's symbols and text, unclipped by
/// the tile, so a label that spills into a neighbour is not painted over
/// by the neighbour's areas. Each pass replays the tile's ClipOuts (the label
/// pass only those that still cut a label).
///
/// One difference from the list order, for speed: a tile's symbols
/// between two clip items are drawn in one batch, then its texts. Labels
/// are de-overlapped by the engine, so this only shows where a text and a
/// symbol overlap, and then the text is on top.
///
/// Texts never overlap on screen (ruling R33, as OpenCPN's one text rect
/// list per render, `CheckTextRectList`): the engine de-overlaps one tile
/// at a time, so two tiles' labels can still meet at their edge. A text
/// whose screen box overlaps one already drawn this frame, in any tile, is
/// left out; the first drawn wins. Labels go in two rounds over all tiles
/// (ruling R35): symbols and important text (S-52 text group under 20,
/// such as a bridge clearance) first, then the rest, so a name never hides
/// a clearance. Within a round, tiles go in (z, x, y) order and each
/// tile's labels in list order, so the same text wins on every frame with
/// the same tiles; a label can still change once when a tile arrives.
/// Symbols are never left out.
///
/// With [images] (ruling R36), each tile's areas and lines are drawn once
/// into an image, which later frames only copy. At rest the image is
/// exactly the live drawing: it is drawn again when the zoom, the colour
/// mode, the device pixel ratio or the sub-pixel place of the tile
/// changed. While the map moves ([settled] false) an older image is
/// copied instead, scaled and placed to the nearest pixel, slightly
/// blurred until the map stops. A tile with no image, beyond the images
/// one frame may draw, is drawn live. A rotated map is always drawn live.
///
/// [standIns] (ruling R46) are drawn first, each cut to the tile it stands
/// in for, and only their areas and lines.
class VectorPainter extends CustomPainter {
  VectorPainter({
    required this.camera,
    required this.tiles,
    this.standIns = const [],
    required this.style,
    this.images,
    this.devicePixelRatio = 1.0,
    this.settled = true,
    this.tick = 0,
    this.keepClear,
  }) : super(repaint: keepClear);

  /// Filled areas are cut out where this marks a danger; lines and symbols
  /// are drawn as they are.
  final DangerMarks? keepClear;

  final MapCamera camera;
  final List<VectorTileView> tiles;

  /// Tiles of other zooms standing in for [tiles] not drawn yet.
  final List<VectorStandIn> standIns;
  final VectorStyle style;

  /// Tile images to draw from and keep; none: every frame is drawn live.
  final VectorTileImages? images;
  final double devicePixelRatio;

  /// The map has stopped moving: images not exactly right are drawn again.
  final bool settled;

  /// Changed by the layer to repaint for the images one frame left over.
  final int tick;

  static final _atlasPaint = Paint()..filterQuality = FilterQuality.low;
  static final _imagePaint = Paint();
  static final _scaledImagePaint = Paint()..filterQuality = FilterQuality.low;

  /// Screen boxes of the texts drawn this frame, across all tiles: left,
  /// top, right, bottom for each of the first [_textCount]. Reused from
  /// frame to frame; it only grows.
  static Float64List _textBoxes = Float64List(4 * 256);
  static int _textCount = 0;

  /// Whether the box overlaps a text drawn this frame. Touching is not
  /// overlapping.
  static bool _overlapsText(double l, double t, double r, double b) {
    final boxes = _textBoxes;
    for (var i = 0; i < _textCount * 4; i += 4) {
      if (l < boxes[i + 2] &&
          boxes[i] < r &&
          t < boxes[i + 3] &&
          boxes[i + 1] < b) {
        return true;
      }
    }
    return false;
  }

  static void _addText(double l, double t, double r, double b) {
    if ((_textCount + 1) * 4 > _textBoxes.length) {
      _textBoxes = Float64List(_textBoxes.length * 2)..setAll(0, _textBoxes);
    }
    final i = _textCount * 4;
    _textBoxes[i] = l;
    _textBoxes[i + 1] = t;
    _textBoxes[i + 2] = r;
    _textBoxes[i + 3] = b;
    _textCount++;
  }

  /// Tiles in (z, x, y) order, so the same text wins every frame.
  static int _byTile(VectorTileView a, VectorTileView b) {
    if (a.z != b.z) return a.z.compareTo(b.z);
    if (a.x != b.x) return a.x.compareTo(b.x);
    return a.y.compareTo(b.y);
  }

  @override
  void paint(Canvas canvas, Size size) {
    final views = <(VectorTileView, _Xform)>[
      for (final t in tiles)
        if (!t.tile.disposed) (t, _Xform(camera, t.z, t.x, t.y)),
    ]..sort((a, b) => _byTile(a.$1, b.$1));
    final marks =
        (keepClear?.isEmpty ?? true) || !tiles.any((t) => t.tile.hasAreas)
        ? null
        : keepClear;
    // A tile's image would hold its fills, so none is used when some of
    // them must be cut out.
    final cache = marks == null ? images : null;
    cache?.beginFrame();
    if (marks != null) {
      // The fills alone, cut; then everything else over them.
      canvas.saveLayer(null, Paint());
      _areasAndLines(canvas, cache, views, fills: true);
      marks.cutOut(canvas, camera);
      canvas.restore();
      _areasAndLines(canvas, cache, views, fills: false);
    } else {
      _areasAndLines(canvas, cache, views);
    }
    _textCount = 0;
    for (final (view, xf) in views) {
      if (view.tile._firstRound) {
        _labels(canvas, view.tile, xf, size, important: true);
      }
    }
    for (final (view, xf) in views) {
      if (view.tile._plainText) {
        _labels(canvas, view.tile, xf, size, important: false);
      }
    }
  }

  /// The mask of the water whose colour id is in [shallow]: its opaque
  /// areas in opaque red, every other opaque area in black, in the order
  /// [paint] draws them, cut as they are there. No lines, symbols, text or
  /// see-through fills.
  void paintShallowMask(Canvas canvas, Set<int> shallow) {
    Color? mask(_Tris op) => op.alpha < 255
        ? null
        : Color(shallow.contains(op.colour) ? 0xFFFF0000 : 0xFF000000);
    final views = [
      for (final t in tiles)
        if (!t.tile.disposed) t,
    ]..sort(_byTile);
    for (final s in standIns) {
      if (!s.view.tile.disposed) _standIn(canvas, null, s, null, mask: mask);
    }
    for (final v in views) {
      _geometry(canvas, v.tile, _Xform(camera, v.z, v.x, v.y), mask: mask);
    }
  }

  /// The stand-ins' and the tiles' areas and lines; with [fills] only the
  /// filled areas (true) or only the rest (false).
  void _areasAndLines(
    Canvas canvas,
    VectorTileImages? cache,
    List<(VectorTileView, _Xform)> views, {
    bool? fills,
  }) {
    // Stand-ins first: each is cut to a missing tile, which no tile of
    // the current zoom covers.
    for (final s in standIns) {
      if (!s.view.tile.disposed) _standIn(canvas, cache, s, fills);
    }
    for (final (view, xf) in views) {
      if (cache != null && xf.axisAligned) {
        _cachedGeometry(canvas, cache, view, xf);
      } else {
        _geometry(canvas, view.tile, xf, fills: fills);
      }
    }
  }

  /// A tile's areas and lines from its image: drawn into a new image when
  /// the one kept is not right (see the class comment), live when this
  /// frame may draw no more images.
  void _cachedGeometry(
    Canvas canvas,
    VectorTileImages cache,
    VectorTileView view,
    _Xform xf,
  ) {
    final tile = view.tile;
    final r = xf.screenRect;
    if (tile._geom.isEmpty || r.isEmpty) return;
    final dpr = devicePixelRatio;
    // The tile's origin in device pixels.
    final ox = xf.ox * dpr, oy = xf.oy * dpr;
    var img = _usable(cache.lookup(view));
    final exact =
        img != null &&
        img.scale == xf.scale &&
        _whole(ox - img.contentX) &&
        _whole(oy - img.contentY);
    if (img == null || (!exact && settled)) {
      if (!cache.reserveRender()) {
        _geometry(canvas, tile, xf);
        return;
      }
      img = _render(tile, xf, r, dpr, ox, oy);
      cache.put(view, img);
    }
    _copy(canvas, img, xf, r);
  }

  /// [img] if it was drawn in the current colours, atlas and device pixel
  /// ratio; else null.
  VectorTileImage? _usable(VectorTileImage? img) =>
      img != null &&
          identical(img.colours, style.colours) &&
          identical(img.atlas, style.atlas) &&
          img.devicePixelRatio == devicePixelRatio
      ? img
      : null;

  /// A stand-in's areas and lines, cut to the tile it stands in for: from
  /// its image if it has one, scaled; else drawn live. Never drawn into a
  /// new image: it shows only until the missing tile comes.
  void _standIn(
    Canvas canvas,
    VectorTileImages? cache,
    VectorStandIn s,
    bool? fills, {
    Color? Function(_Tris op)? mask,
  }) {
    final tile = s.view.tile;
    if (tile._geom.isEmpty) return;
    final xf = _Xform(camera, s.view.z, s.view.x, s.view.y);
    final target = _Xform(camera, s.z, s.x, s.y);
    if (!xf.axisAligned) {
      canvas.save();
      canvas.transform(target.m);
      canvas.clipRect(
        const Rect.fromLTWH(0, 0, kTileUnits, kTileUnits),
        doAntiAlias: false,
      );
      canvas.transform(target.inv);
      _geometry(canvas, tile, xf, fills: fills, mask: mask);
      canvas.restore();
      return;
    }
    final clip = xf.screenRect.intersect(target.screenRect);
    if (clip.width <= 0 || clip.height <= 0) return;
    final img = _usable(cache?.lookup(s.view));
    if (img != null) {
      _copy(canvas, img, xf, clip);
    } else {
      _geometry(canvas, tile, xf, clip: clip, fills: fills, mask: mask);
    }
  }

  /// Copies a tile's image to the screen, cut to [clip]: placed to the
  /// whole device pixel when drawn at this scale, scaled when not.
  void _copy(Canvas canvas, VectorTileImage img, _Xform xf, Rect clip) {
    final dpr = devicePixelRatio;
    final ox = xf.ox * dpr, oy = xf.oy * dpr;
    final k = xf.scale / img.scale;
    canvas.save();
    canvas.clipRect(clip, doAntiAlias: false);
    canvas.scale(1 / dpr);
    if (k == 1) {
      canvas.drawImage(
        img.image,
        Offset(
          (ox - img.contentX).roundToDouble(),
          (oy - img.contentY).roundToDouble(),
        ),
        _imagePaint,
      );
    } else {
      final w = img.image.width.toDouble(), h = img.image.height.toDouble();
      canvas.drawImageRect(
        img.image,
        Rect.fromLTWH(0, 0, w, h),
        Rect.fromLTWH(
          ox - img.contentX * k,
          oy - img.contentY * k,
          w * k,
          h * k,
        ),
        _scaledImagePaint,
      );
    }
    canvas.restore();
  }

  static bool _whole(double v) => (v - v.roundToDouble()).abs() < 1e-3;

  /// Draws the tile's areas and lines into an image of device pixels, just
  /// as [_geometry] draws them on screen, a little past the tile's rect.
  VectorTileImage _render(
    PreparedTile tile,
    _Xform xf,
    Rect r,
    double dpr,
    double ox,
    double oy,
  ) {
    final left = (r.left * dpr).floor() - _imageMargin;
    final top = (r.top * dpr).floor() - _imageMargin;
    final right = (r.right * dpr).ceil() + _imageMargin;
    final bottom = (r.bottom * dpr).ceil() + _imageMargin;
    final rec = ui.PictureRecorder();
    final c = Canvas(rec)
      ..translate(-left.toDouble(), -top.toDouble())
      ..scale(dpr);
    _geometry(c, tile, xf, clip: r.inflate(_imageMargin / dpr));
    final picture = rec.endRecording();
    final image = picture.toImageSync(right - left, bottom - top);
    picture.dispose();
    return VectorTileImage(
      image: image,
      left: left,
      top: top,
      contentX: ox - left,
      contentY: oy - top,
      scale: xf.scale,
      devicePixelRatio: dpr,
      colours: style.colours,
      atlas: style.atlas,
    );
  }

  /// A tile's areas and lines, drawn live. An axis-aligned tile is cut to
  /// [clip], by default its screen rect. With [mask] only the areas it gives
  /// a colour are drawn, in that colour.
  void _geometry(
    Canvas canvas,
    PreparedTile tile,
    _Xform xf, {
    Rect? clip,
    bool? fills,
    Color? Function(_Tris op)? mask,
  }) {
    if (tile._geom.isEmpty) return;
    canvas.save();
    var open = false;
    void openRun() {
      canvas.save();
      if (xf.axisAligned) {
        canvas.clipRect(clip ?? xf.screenRect, doAntiAlias: false);
      }
      canvas.transform(xf.m);
      if (!xf.axisAligned) {
        canvas.clipRect(
          const Rect.fromLTWH(0, 0, kTileUnits, kTileUnits),
          doAntiAlias: false,
        );
      }
      open = true;
    }

    void closeRun() {
      if (open) canvas.restore();
      open = false;
    }

    for (final op in tile._geom) {
      // Clips apply to both halves.
      if (fills != null && op is! _Clip && op is! _Reset) {
        // A filled area is see-through ([kMaxAreaAlpha]); a plugin's
        // point symbol, also triangles, is not, and is never cut.
        if (fills != (op is _Tris && op.alpha <= kMaxAreaAlpha)) continue;
      }
      if (mask != null && (op is _Stroke || op is _Symbols)) continue;
      switch (op) {
        case _Tris():
          final masked = mask?.call(op);
          if (mask != null && masked == null) continue;
          if (!open) openRun();
          if (masked != null) {
            op.paint.color = masked;
          } else {
            final c = style.colour(op.colour);
            op.paint.color = c.withAlpha(
              ((c.a * 255).round() * op.alpha + 127) ~/ 255,
            );
          }
          canvas.drawVertices(op.vertices, BlendMode.srcOver, op.paint);
        case _Stroke():
          if (!open) openRun();
          op.paint
            ..color = style.colour(op.colour)
            ..strokeWidth = op.widthPx / xf.scale;
          canvas.drawPath(op.path, op.paint);
        case _Clip():
          closeRun();
          _clipOut(canvas, op, xf);
        case _Reset():
          closeRun();
          canvas.restore();
          canvas.save();
        case _Symbols():
          // Pattern marks (labels are not in the geometry): drawn in
          // screen space, cut to the tile like the areas.
          closeRun();
          final atlas = style.atlas;
          if (atlas == null) break;
          op.resolve(atlas, style.symbols, tile.pxPerMm);
          canvas.save();
          if (xf.axisAligned) {
            canvas.clipRect(clip ?? xf.screenRect, doAntiAlias: false);
          } else {
            canvas.transform(xf.m);
            canvas.clipRect(
              const Rect.fromLTWH(0, 0, kTileUnits, kTileUnits),
              doAntiAlias: false,
            );
            canvas.transform(xf.inv);
          }
          _drawSymbols(canvas, op, atlas, xf);
          canvas.restore();
        case _Text():
          break;
      }
    }
    closeRun();
    canvas.restore();
  }

  /// A ClipOut stays in force for later items: it is set outside any
  /// save that a run restores. The clip is not anti-aliased, so two
  /// ClipOuts that share an edge leave no seam between them.
  static void _clipOut(Canvas canvas, _Clip op, _Xform xf) {
    canvas.transform(xf.m);
    canvas.clipPath(op.path, doAntiAlias: false);
    canvas.transform(xf.inv);
  }

  /// One label round of [tile]: with [important], its symbols and important
  /// texts; without, its other texts. Its clips are replayed in each.
  void _labels(
    Canvas canvas,
    PreparedTile tile,
    _Xform xf,
    Size size, {
    required bool important,
  }) {
    if (tile._labels.isEmpty) return;
    canvas.save();
    for (final op in tile._labels) {
      switch (op) {
        case _Clip():
          _clipOut(canvas, op, xf);
        case _Reset():
          canvas.restore();
          canvas.save();
        case _Symbols():
          final atlas = style.atlas;
          if (atlas == null || !important) break;
          op.resolve(atlas, style.symbols, tile.pxPerMm);
          _drawSymbols(canvas, op, atlas, xf);
        case _Text():
          if (op.item.important == important) _drawText(canvas, op, xf, size);
        case _Tris() || _Stroke():
          break;
      }
    }
    canvas.restore();
  }

  void _drawSymbols(Canvas canvas, _Symbols op, ui.Image atlas, _Xform xf) {
    final p = op._params;
    final t = op._transforms;
    final n = p.length ~/ 6;
    if (n == 0) return;
    for (var i = 0; i < n; i++) {
      final (ax, ay) = xf.apply(p[i * 6], p[i * 6 + 1]);
      final rad =
          symbolScreenRotationDeg(p[i * 6 + 2], camera.rotation) *
          math.pi /
          180;
      final k = p[i * 6 + 3];
      final scos = k * math.cos(rad), ssin = k * math.sin(rad);
      final px = p[i * 6 + 4], py = p[i * 6 + 5];
      t[i * 4] = scos;
      t[i * 4 + 1] = ssin;
      t[i * 4 + 2] = ax - scos * px + ssin * py;
      t[i * 4 + 3] = ay - ssin * px - scos * py;
    }
    canvas.drawRawAtlas(atlas, t, op._rects, null, null, null, _atlasPaint);
  }

  void _drawText(Canvas canvas, _Text op, _Xform xf, Size size) {
    final it = op.item;
    final (ax, ay) = xf.apply(it.x, it.y);
    final x = ax + it.offsetX, y = ay + it.offsetY;
    // Far off screen: no paragraph is made for it. A glyph is at most
    // about one em wide.
    final reach = it.sizePx * (it.text.length + 1) * _plateTextScale;
    if (x + reach < 0 ||
        x - reach > size.width ||
        y + reach < 0 ||
        y - reach > size.height) {
      return;
    }
    final para = op.paragraph(style);
    final w = para.maxIntrinsicWidth, h = para.height;
    final left = switch (it.hjust) {
      2 => x - w,
      3 => x,
      _ => x - w / 2,
    }.roundToDouble();
    final top = switch (it.vjust) {
      1 => y - h,
      3 => y,
      _ => y - h / 2,
    }.roundToDouble();
    if (left + w < -1 ||
        left > size.width + 1 ||
        top + h < -1 ||
        top > size.height + 1) {
      return;
    }
    // Ruling R33: a text over one already drawn this frame is left out.
    final plate = style.textPlates ? style.textOutline : null;
    final px = plate == null ? 0.0 : _plateX,
        py = plate == null ? 0.0 : _plateY;
    final (l, t, r, b) = (left - px, top - py, left + w + px, top + h + py);
    if (_overlapsText(l, t, r, b)) return;
    _addText(l, t, r, b);
    if (plate != null) {
      canvas.drawRRect(
        RRect.fromLTRBR(l, t, r, b, const Radius.circular(4)),
        Paint()..color = style.colour(plate),
      );
    }
    if (op.under case final under?) {
      canvas.drawParagraph(under, Offset(left, top));
    }
    canvas.drawParagraph(para, Offset(left, top));
  }

  /// A new painter is made on every build: it repaints only when the
  /// camera, the style or the tiles shown (each by place and identity)
  /// changed.
  @override
  bool shouldRepaint(VectorPainter old) =>
      !identical(old.camera, camera) ||
      !identical(old.style, style) ||
      !identical(old.images, images) ||
      !identical(old.keepClear, keepClear) ||
      old.devicePixelRatio != devicePixelRatio ||
      old.settled != settled ||
      old.tick != tick ||
      !listEquals(old.tiles, tiles) ||
      !listEquals(old.standIns, standIns);
}

/// Tile units of one tile to screen pixels: a scale, the map's rotation
/// about the view centre, and a shift. Worked out in doubles, so deep
/// zooms keep their precision.
class _Xform {
  factory _Xform(MapCamera camera, int z, int x, int y) {
    final f = camera.getZoomScale(camera.zoom, z.toDouble());
    final c = camera.projectAtZoom(camera.center);
    final h = camera.nonRotatedSize.center(Offset.zero);
    final th = camera.rotationRad;
    final cos = math.cos(th), sin = math.sin(th);
    final px = x * 256 * f - c.dx, py = y * 256 * f - c.dy;
    final ox = cos * px - sin * py + h.dx;
    final oy = sin * px + cos * py + h.dy;
    final s = f / _unitsPerPx;
    final axis = camera.rotation == 0;
    return _Xform._(
      s * cos,
      s * sin,
      ox,
      oy,
      s,
      axis,
      axis
          ? Rect.fromLTRB(
              (px + h.dx).roundToDouble(),
              (py + h.dy).roundToDouble(),
              ((x + 1) * 256 * f - c.dx + h.dx).roundToDouble(),
              ((y + 1) * 256 * f - c.dy + h.dy).roundToDouble(),
            )
          : Rect.zero,
    );
  }

  _Xform._(
    this.a,
    this.b,
    this.ox,
    this.oy,
    this.scale,
    this.axisAligned,
    this.screenRect,
  );

  final double a, b, ox, oy;

  /// Screen pixels per tile unit.
  final double scale;

  /// The map is not rotated: the tile's clip is [screenRect], whose edges
  /// are whole pixels shared exactly with its neighbours.
  final bool axisAligned;
  final Rect screenRect;

  (double, double) apply(double u, double v) =>
      (a * u - b * v + ox, b * u + a * v + oy);

  /// Made once per tile and frame, however many runs and clips use it.
  late final Float64List m = Float64List.fromList([
    a, b, 0, 0, //
    -b, a, 0, 0,
    0, 0, 1, 0,
    ox, oy, 0, 1,
  ]);

  late final Float64List inv = () {
    final d = a * a + b * b;
    final ia = a / d, ib = -b / d;
    // Inverse of [[a, -b], [b, a]] is [[ia, -ib], [ib, ia]].
    return Float64List.fromList([
      ia, ib, 0, 0, //
      -ib, ia, 0, 0,
      0, 0, 1, 0,
      -(ia * ox - ib * oy), -(ib * ox + ia * oy), 0, 1,
    ]);
  }();
}

/// Triangles as GPU vertices. Triangles with no area are left out; one
/// reaching far past the tile is cut to it first (and fanned again).
ui.Vertices? _vertices(Float32List v) {
  const lo = -_areaReach, hi = kTileUnits + _areaReach;
  final out = <double>[];
  for (var i = 0; i + 5 < v.length; i += 6) {
    final tri = [v[i], v[i + 1], v[i + 2], v[i + 3], v[i + 4], v[i + 5]];
    var far = false;
    for (final c in tri) {
      if (c < lo || c > hi) far = true;
    }
    final poly = far ? _clipPolygon(tri, lo, hi) : tri;
    if (poly.length < 6) continue;
    final n = poly.length ~/ 2;
    for (var k = 2; k < n; k++) {
      final ax = poly[0], ay = poly[1];
      final bx = poly[(k - 1) * 2], by = poly[(k - 1) * 2 + 1];
      final cx = poly[k * 2], cy = poly[k * 2 + 1];
      final area = (bx - ax) * (cy - ay) - (cx - ax) * (by - ay);
      if (area.isNaN || area.abs() <= 1e-12) continue;
      out.addAll([ax, ay, bx, by, cx, cy]);
    }
  }
  if (out.isEmpty) return null;
  return ui.Vertices.raw(ui.VertexMode.triangles, Float32List.fromList(out));
}

/// Cuts a closed polygon (x, y pairs) to the square lo..hi
/// (Sutherland–Hodgman).
List<double> _clipPolygon(List<double> poly, double lo, double hi) {
  var out = poly;
  for (final (axis, bound, keepAbove) in [
    (0, lo, true),
    (0, hi, false),
    (1, lo, true),
    (1, hi, false),
  ]) {
    if (out.isEmpty) break;
    bool ins(double x, double y) {
      final c = axis == 0 ? x : y;
      return keepAbove ? c >= bound : c <= bound;
    }

    final src = out;
    out = <double>[];
    final n = src.length ~/ 2;
    for (var i = 0; i < n; i++) {
      final cx = src[i * 2], cy = src[i * 2 + 1];
      final j = (i + n - 1) % n;
      final px = src[j * 2], py = src[j * 2 + 1];
      final ci = ins(cx, cy), pi = ins(px, py);
      if (ci != pi) {
        final pc = axis == 0 ? px : py, cc = axis == 0 ? cx : cy;
        var t = (bound - pc) / (cc - pc);
        t = t.isFinite ? t.clamp(0.0, 1.0) : 0.5;
        var x = px + (cx - px) * t, y = py + (cy - py) * t;
        if (axis == 0) {
          x = bound;
          if (!y.isFinite) y = cy.isFinite ? cy : 0;
        } else {
          y = bound;
          if (!x.isFinite) x = cx.isFinite ? cx : 0;
        }
        out
          ..add(x)
          ..add(y);
      }
      if (ci) {
        out
          ..add(cx)
          ..add(cy);
      }
    }
  }
  for (var i = 0; i < out.length; i++) {
    out[i] = out[i].clamp(lo, hi);
  }
  return out;
}

/// A ClipOut's path in tile units: a rect far past any view minus the
/// rings (even-odd, so a ring inside a ring stays visible).
Path _clipOutPath(List<Float32List> rings) {
  final path = Path()
    ..fillType = PathFillType.evenOdd
    ..addRect(
      const Rect.fromLTRB(
        -_clipOutReach,
        -_clipOutReach,
        kTileUnits + _clipOutReach,
        kTileUnits + _clipOutReach,
      ),
    );
  const lo = -_ringReach, hi = kTileUnits + _ringReach;
  for (final ring in rings) {
    var pts = List<double>.of(ring);
    if (pts.any((c) => c < lo || c > hi)) pts = _clipPolygon(pts, lo, hi);
    if (pts.length < 6) continue;
    path.addPolygon([
      for (var i = 0; i + 1 < pts.length; i += 2) Offset(pts[i], pts[i + 1]),
    ], true);
  }
  return path;
}

/// A line's path in tile units: cut to near the tile, then dashed with
/// the pattern running on across vertices. Dash lengths are sized at the
/// tile's own 256 px, as the engine paints it.
Path? _linePath(Float32List pts, double widthPx, LineDash dash, double ppm) {
  // Past the edge by half the line and a little, at up to twice the
  // tile's own scale away (the view shows a tile at 0.7 to 1.4 times).
  final margin = (widthPx / 2 + 2) * _unitsPerPx * 2;
  final runs = _clipRuns(pts, margin);
  if (runs.isEmpty) return null;
  final mm = switch (dash) {
    LineDash.solid => null,
    LineDash.dash => _dashMm,
    LineDash.dot => _dotMm,
  };
  final path = Path();
  var any = false;
  for (final (run, start) in runs) {
    final pieces = mm == null
        ? [run]
        : () {
            final on = mm.$1 * ppm * _unitsPerPx;
            final off = mm.$2 * ppm * _unitsPerPx;
            return dashPolyline(run, on, off, phase: start % (on + off));
          }();
    for (final p in pieces) {
      if (p.length < 4) continue;
      path.moveTo(p[0], p[1]);
      for (var i = 2; i + 1 < p.length; i += 2) {
        path.lineTo(p[i], p[i + 1]);
      }
      any = true;
    }
  }
  return any ? path : null;
}

/// The parts of a polyline inside the tile grown by [m] (Liang–Barsky per
/// segment), each with its distance from the line's first point.
List<(Float32List, double)> _clipRuns(Float32List pts, double m) {
  final r = [-m, -m, kTileUnits + m, kTileUnits + m];
  final out = <(Float32List, double)>[];
  List<double>? cur;
  double curStart = 0;
  var open = false;
  var along = 0.0;
  void finish() {
    final c = cur;
    if (c != null && c.length >= 4) {
      out.add((Float32List.fromList(c), curStart));
    }
    cur = null;
  }

  for (var i = 0; i + 3 < pts.length; i += 2) {
    final ax = pts[i], ay = pts[i + 1], bx = pts[i + 2], by = pts[i + 3];
    final dx = bx - ax, dy = by - ay;
    final len = math.sqrt(dx * dx + dy * dy);
    final t = _clipSegment(ax, ay, dx, dy, r);
    if (t == null) {
      open = false;
    } else {
      final (t0, t1) = t;
      if (t0 > 0 || !open) {
        finish();
        cur = [ax + dx * t0, ay + dy * t0];
        curStart = along + len * t0;
      }
      cur!.addAll([ax + dx * t1, ay + dy * t1]);
      open = t1 >= 1;
    }
    along += len;
  }
  finish();
  return out;
}

(double, double)? _clipSegment(
  double ax,
  double ay,
  double dx,
  double dy,
  List<double> r,
) {
  var t0 = 0.0, t1 = 1.0;
  for (final (p, q) in [
    (-dx, ax - r[0]),
    (dx, r[2] - ax),
    (-dy, ay - r[1]),
    (dy, r[3] - ay),
  ]) {
    if (p == 0) {
      if (q < 0) return null;
    } else {
      final t = q / p;
      if (!t.isFinite) return null;
      if (p < 0) {
        t0 = math.max(t0, t);
      } else {
        t1 = math.min(t1, t);
      }
    }
  }
  return t0 <= t1 ? (t0, t1) : null;
}

/// Splits a polyline (x, y pairs) into its "on" pieces for a dash of [on]
/// then [off] units, starting [phase] units into the pattern. The pattern
/// runs on across vertices; a piece that spans a vertex keeps it, so the
/// join is drawn.
@visibleForTesting
List<Float32List> dashPolyline(
  Float32List pts,
  double on,
  double off, {
  double phase = 0,
}) {
  final period = on + off;
  if (!(on > 0 && off >= 0 && period.isFinite)) return [pts];
  if (off == 0) return [pts];
  var pos = phase.isFinite ? phase % period : 0.0;
  var inOn = pos < on;
  final out = <Float32List>[];
  var cur = <double>[];
  if (pts.length < 4) return out;
  if (inOn) cur.addAll([pts[0], pts[1]]);
  for (var i = 0; i + 3 < pts.length; i += 2) {
    final ax = pts[i], ay = pts[i + 1], bx = pts[i + 2], by = pts[i + 3];
    final dx = bx - ax, dy = by - ay;
    final len = math.sqrt(dx * dx + dy * dy);
    var t = 0.0;
    while (true) {
      final toNext = inOn ? on - pos : period - pos;
      if (t + toNext > len) {
        pos += len - t;
        break;
      }
      t += toNext;
      final f = len > 0 ? t / len : 0.0;
      final x = ax + dx * f, y = ay + dy * f;
      if (inOn) {
        cur.addAll([x, y]);
        out.add(Float32List.fromList(cur));
        cur = <double>[];
        inOn = false;
        pos = on;
      } else {
        cur = [x, y];
        inOn = true;
        pos = 0;
      }
    }
    if (inOn &&
        !(cur.length >= 2 && cur[cur.length - 2] == bx && cur.last == by)) {
      cur.addAll([bx, by]);
    }
  }
  if (inOn && cur.length >= 4) out.add(Float32List.fromList(cur));
  return out;
}
