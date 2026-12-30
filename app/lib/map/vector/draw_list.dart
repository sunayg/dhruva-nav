// SPDX-License-Identifier: GPL-3.0-or-later

/// The draw list of one vector tile, decoded. The format is written down in
/// `crates/dhruva-s52/src/drawlist.rs`; this decoder mirrors the Rust one.
/// Dart only decodes and paints: the engine chose what is in the list.
library;

import 'dart:convert';
import 'dart:typed_data';

import 'package:flutter/foundation.dart'
    show TargetPlatform, defaultTargetPlatform;

/// Logical pixels per millimetre on desktop (Linux): Flutter's "roughly 38
/// logical pixels per centimeter, or about 96 logical pixels per inch"
/// (sky_engine `ui/window.dart` 119). The engine's `LOGICAL_PX_PER_MM`.
const double kDesktopPxPerMm = 96.0 / 25.4;

/// Logical pixels per millimetre on Android: the embedder sets
/// `devicePixelRatio` to `DisplayMetrics.density`, which is dpi / 160
/// (`FlutterView.java`, `viewportMetrics.devicePixelRatio =
/// getResources().getDisplayMetrics().density`), so a logical pixel is
/// about 1/160 inch.
const double kAndroidPxPerMm = 160.0 / 25.4;

/// The logical pixels per millimetre the app builds and paints draw lists
/// at, on [platform] (default: the one running). Ruling R34: it depends on
/// the platform, while every S-52 size stays in millimetres, so symbols,
/// lines and text come out the same physical size on Linux and Android.
double logicalPxPerMm([TargetPlatform? platform]) =>
    (platform ?? defaultTargetPlatform) == TargetPlatform.android
    ? kAndroidPxPerMm
    : kDesktopPxPerMm;

/// Tile units across one 256 px tile.
const double kTileUnits = 4096.0;

/// How a [LineItem] is stroked. The names match the Rust fixture's JSON.
enum LineDash { solid, dash, dot }

sealed class DrawItem {
  const DrawItem();
}

/// Filled triangles: `vertices` holds x, y pairs, three points a triangle.
class TrianglesItem extends DrawItem {
  const TrianglesItem(this.colour, this.alpha, this.vertices);
  final int colour;

  /// Opacity, 0 to 255.
  final int alpha;
  final Float32List vertices;
}

/// A polyline: `points` holds x, y pairs.
class LineItem extends DrawItem {
  const LineItem(this.colour, this.widthPx, this.dash, this.points);
  final int colour;
  final double widthPx;
  final LineDash dash;
  final Float32List points;
}

/// A symbol with its pivot at ([x], [y]). [rotationDeg] is clockwise on
/// screen; 0 is upright. [size] (above 0, at most 1) is the factor it is
/// drawn smaller by, about its pivot.
class SymbolItem extends DrawItem {
  const SymbolItem(this.id, this.x, this.y, this.rotationDeg, [this.size = 1]);
  final int id;
  final double x;
  final double y;
  final double rotationDeg;
  final double size;
}

/// One line of text. hjust: 1 centre, 2 right, 3 left; vjust: 1 bottom,
/// 2 centre, 3 top. [important]: the S-52 text group is under 20
/// (clearances, depths and the like), ruling R35.
class TextItem extends DrawItem {
  const TextItem(
    this.text,
    this.x,
    this.y,
    this.offsetX,
    this.offsetY,
    this.sizePx,
    this.colour,
    this.hjust,
    this.vjust, [
    this.important = false,
  ]);
  final String text;
  final double x;
  final double y;
  final double offsetX;
  final double offsetY;
  final double sizePx;
  final int colour;
  final int hjust;
  final int vjust;
  final bool important;
}

/// Removes the union of [rings] (even-odd) from every later item, up to
/// the next [ClipResetItem]. Each ring holds x, y pairs and is closed.
class ClipOutItem extends DrawItem {
  const ClipOutItem(this.rings);
  final List<Float32List> rings;
}

/// Clears every [ClipOutItem] before it.
class ClipResetItem extends DrawItem {
  const ClipResetItem();
}

/// One mark of a bitmap area pattern (FOULAR01 and the like), its pivot at
/// ([x], [y]), upright. Part of the area, not a label: painted in list
/// order with the areas and lines, cut at the tile's edge.
class PatternMarkItem extends DrawItem {
  const PatternMarkItem(this.id, this.x, this.y);
  final int id;
  final double x;
  final double y;
}

/// Not drawn: a part of the chart that marks a danger to the hull. What is
/// laid over the chart leaves it clear: a disc of [radiusPx] on one point, a
/// band that far to each side of a line through more. [points] is x, y
/// pairs in tile units.
class ClearItem extends DrawItem {
  const ClearItem(this.radiusPx, this.points);
  final double radiusPx;
  final Float32List points;
}

class DrawList {
  const DrawList(this.items);
  final List<DrawItem> items;

  /// Decodes an encoded list. Throws only [FormatException]: on a bad
  /// magic (the old "DDL1" and "DDL2" too), an unknown kind or dash, a
  /// symbol size outside 0..1 (0 excluded), an important
  /// byte other than 0 or 1, text that is not UTF-8, a NaN or
  /// infinite number, a vertex count that is not a multiple of 3, a
  /// truncated list or trailing bytes. Every count is checked against the
  /// bytes left before anything is allocated.
  static DrawList decode(Uint8List b) {
    final r = _Reader(b);
    final magic = r.take(4);
    if (magic[0] != 0x44 ||
        magic[1] != 0x44 ||
        magic[2] != 0x4C ||
        magic[3] != 0x33) {
      throw const FormatException('not a draw list (bad magic)');
    }
    // The smallest item is a ClipReset: 1 byte.
    final count = r.len(1);
    final items = <DrawItem>[];
    for (var i = 0; i < count; i++) {
      final kind = r.u8();
      switch (kind) {
        case 0:
          final colour = r.u16();
          final alpha = r.u8();
          final v = r.points();
          if ((v.length ~/ 2) % 3 != 0) {
            throw const FormatException(
              'triangle vertices not a multiple of 3',
            );
          }
          items.add(TrianglesItem(colour, alpha, v));
        case 1:
          final colour = r.u16();
          final width = r.f32();
          final dash = switch (r.u8()) {
            0 => LineDash.solid,
            1 => LineDash.dash,
            2 => LineDash.dot,
            final k => throw FormatException('unknown line kind $k'),
          };
          items.add(LineItem(colour, width, dash, r.points()));
        case 2:
          final id = r.u16();
          final (x, y, rotation) = (r.f32(), r.f32(), r.f32());
          final size = r.f32();
          if (!(size > 0 && size <= 1)) {
            throw FormatException('symbol size $size is not in 0..1');
          }
          items.add(SymbolItem(id, x, y, rotation, size));
        case 3:
          final n = r.len(1);
          final String text;
          try {
            text = const Utf8Decoder(allowMalformed: false).convert(r.take(n));
          } on FormatException {
            throw const FormatException('text is not UTF-8');
          }
          items.add(
            TextItem(
              text,
              r.f32(),
              r.f32(),
              r.f32(),
              r.f32(),
              r.f32(),
              r.u16(),
              r.u8(),
              r.u8(),
              switch (r.u8()) {
                0 => false,
                1 => true,
                final k => throw FormatException('bad important flag $k'),
              },
            ),
          );
        case 4:
          final n = r.len(4); // a ring is at least its length word
          items.add(ClipOutItem([for (var j = 0; j < n; j++) r.points()]));
        case 5:
          items.add(const ClipResetItem());
        case 6:
          items.add(PatternMarkItem(r.u16(), r.f32(), r.f32()));
        case 7:
          items.add(ClearItem(r.f32(), r.points()));
        default:
          throw FormatException('unknown item kind $kind');
      }
    }
    if (r.pos != b.length) {
      throw FormatException('${b.length - r.pos} trailing bytes');
    }
    return DrawList(items);
  }
}

class _Reader {
  _Reader(this.b) : d = ByteData.sublistView(b);

  final Uint8List b;
  final ByteData d;
  int pos = 0;

  int get left => b.length - pos;

  void _need(int n) {
    if (n > left) throw const FormatException('draw list is truncated');
  }

  Uint8List take(int n) {
    _need(n);
    final s = Uint8List.sublistView(b, pos, pos + n);
    pos += n;
    return s;
  }

  int u8() {
    _need(1);
    return b[pos++];
  }

  int u16() {
    _need(2);
    final v = d.getUint16(pos, Endian.little);
    pos += 2;
    return v;
  }

  int u32() {
    _need(4);
    final v = d.getUint32(pos, Endian.little);
    pos += 4;
    return v;
  }

  double f32() {
    _need(4);
    final v = d.getFloat32(pos, Endian.little);
    pos += 4;
    if (!v.isFinite) {
      throw const FormatException('draw list holds a NaN or infinite number');
    }
    return v;
  }

  /// A u32 count of elements of at least [minEach] bytes each, checked
  /// against the bytes left.
  int len(int minEach) {
    final n = u32();
    if (n * minEach > left) {
      throw const FormatException('draw list length is larger than the data');
    }
    return n;
  }

  /// A point list as x, y pairs.
  Float32List points() {
    final n = len(8);
    final out = Float32List(n * 2);
    for (var i = 0; i < n * 2; i++) {
      out[i] = f32();
    }
    return out;
  }
}
