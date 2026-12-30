// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:ui' show BlendMode, Canvas, Offset, Paint, PaintingStyle, Path;
import 'dart:ui' show StrokeCap, StrokeJoin;

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter_map/flutter_map.dart' show MapCamera;

/// A part of the chart nothing may be laid over: the points of a line in
/// world pixels at zoom 0 (one point is a disc), and the radius, or half
/// width, in logical pixels on screen.
typedef DangerMark = (List<Offset>, double);

/// Paints a chart layer's shallow water mask: opaque red where the water is
/// shallower than the safety depth, black where the layer draws anything
/// else, nothing where it draws no area.
typedef ShallowPainter = void Function(Canvas canvas, MapCamera camera);

/// Where the chart layers on screen show a danger (a rock, a wreck, an
/// obstruction), so that what is laid over the chart, a tint or a plugin's
/// filled area, can leave it clear (issues #259, #260, #262); and where they
/// show shallow water, so that a tint can be fainter there. The vector chart
/// layers say where; the others read it as they paint.
class DangerMarks extends ChangeNotifier {
  final _by = <Object, (List<Object?>, List<DangerMark>)>{};

  /// Per owner: what its mask is made of, its place in the draw order (the
  /// highest is drawn first) and its painter.
  final _water = <Object, (List<Object?>, int, ShallowPainter)>{};
  bool _told = true;
  bool _gone = false;

  bool get isEmpty => _by.values.every((v) => v.$2.isEmpty);

  Iterable<DangerMark> get all => _by.values.expand((v) => v.$2);

  /// Some chart on screen has shallow water to paint. Not part of
  /// [isEmpty]: that is about dangers only.
  bool get hasShallow => _water.isNotEmpty;

  /// What [owner] shows now. [marks] is asked only when [from], what the
  /// marks are made of, has changed; an empty [from] takes them away. Safe
  /// to call while widgets build: listeners hear after the frame.
  void set(
    Object owner,
    List<Object?> from,
    List<DangerMark> Function() marks,
  ) {
    if (_gone || listEquals(_by[owner]?.$1 ?? const [], from)) return;
    if (from.isEmpty) {
      _by.remove(owner);
    } else {
      _by[owner] = (from, marks());
    }
    _tell();
  }

  /// The shallow water [owner] shows now, painted by [paint]; [order] is its
  /// vector band, 0 the top one. [from] is as for [set].
  void setShallow(
    Object owner,
    List<Object?> from,
    int order,
    ShallowPainter paint,
  ) {
    final old = _water[owner];
    if (_gone ||
        (listEquals(old?.$1 ?? const [], from) &&
            (old?.$2 ?? order) == order)) {
      return;
    }
    if (from.isEmpty) {
      _water.remove(owner);
    } else {
      _water[owner] = (from, order, paint);
    }
    _tell();
  }

  /// Listeners hear once, after the frame.
  void _tell() {
    if (!_told) return;
    _told = false;
    SchedulerBinding.instance
      ..addPostFrameCallback((_) {
        _told = true;
        if (!_gone) notifyListeners();
      })
      ..ensureVisualUpdate();
  }

  /// Paints every chart's mask, the bottom chart first, so that a finer
  /// chart's deep water and land cover the shallows of one under it.
  void paintShallow(Canvas canvas, MapCamera camera) {
    final layers = _water.values.toList()..sort((a, b) => b.$2.compareTo(a.$2));
    for (final (_, _, paint) in layers) {
      paint(canvas, camera);
    }
  }

  /// Rubs every mark out of what was drawn since the last `saveLayer`.
  void cutOut(Canvas canvas, MapCamera camera) {
    final scale = camera.getZoomScale(camera.zoom, 0);
    final centre = camera.projectAtZoom(camera.center);
    final middle = camera.nonRotatedSize.center(Offset.zero);
    final disc = Paint()..blendMode = BlendMode.clear;
    final band = Paint()
      ..blendMode = BlendMode.clear
      ..style = PaintingStyle.stroke
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round;
    canvas.save();
    canvas.translate(middle.dx, middle.dy);
    canvas.rotate(camera.rotationRad);
    for (final (points, radius) in all) {
      Offset at(Offset p) => p * scale - centre;
      if (points.length == 1) {
        canvas.drawCircle(at(points.first), radius, disc);
        continue;
      }
      final first = at(points.first);
      final path = Path()..moveTo(first.dx, first.dy);
      for (final p in points.skip(1)) {
        final q = at(p);
        path.lineTo(q.dx, q.dy);
      }
      canvas.drawPath(path, band..strokeWidth = 2 * radius);
    }
    canvas.restore();
  }

  @override
  void dispose() {
    _gone = true;
    super.dispose();
  }
}
