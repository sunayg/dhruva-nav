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

/// Where the chart layers on screen show a danger (a rock, a wreck, an
/// obstruction), so that what is laid over the chart, a tint or a plugin's
/// filled area, can leave it clear (issues #259, #260, #262). The vector
/// chart layers say where; the others read it as they paint.
class DangerMarks extends ChangeNotifier {
  final _by = <Object, (List<Object?>, List<DangerMark>)>{};
  bool _told = true;
  bool _gone = false;

  bool get isEmpty => _by.values.every((v) => v.$2.isEmpty);

  Iterable<DangerMark> get all => _by.values.expand((v) => v.$2);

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
    if (!_told) return;
    _told = false;
    SchedulerBinding.instance
      ..addPostFrameCallback((_) {
        _told = true;
        if (!_gone) notifyListeners();
      })
      ..ensureVisualUpdate();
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
