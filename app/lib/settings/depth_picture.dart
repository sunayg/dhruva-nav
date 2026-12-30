// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:flutter/foundation.dart';

import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import 'settings_summary.dart';

/// The shore from the side, coloured by the three depths as vector charts
/// colour it in this colour mode, with a boat.
class DepthPicture extends StatelessWidget {
  const DepthPicture({
    super.key,
    required this.shallowM,
    required this.safetyM,
    required this.deepM,
  });

  final double shallowM;
  final double safetyM;
  final double deepM;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return Semantics(
      container: true,
      label:
          'The shore from the side: darkest blue to ${depthText(shallowM)} m, '
          'bold line at ${depthText(safetyM)} m, palest from '
          '${depthText(deepM)} m',
      child: Center(
        child: ConstrainedBox(
          constraints: BoxConstraints(maxWidth: sizes.depthPictureWidth),
          child: AspectRatio(
            aspectRatio: _ShorePainter.size.aspectRatio,
            child: ClipRRect(
              borderRadius: BorderRadius.circular(sizes.noticeRadius),
              child: CustomPaint(
                painter: _ShorePainter(
                  depthsM: [shallowM, safetyM, deepM],
                  shore: theme.extension<DhruvaColors>()!.shore,
                  background: theme.colorScheme.surface,
                  foreground: theme.colorScheme.onSurface,
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Drawn in the units of [size] and scaled to the space.
class _ShorePainter extends CustomPainter {
  _ShorePainter({
    required this.depthsM,
    required this.shore,
    required this.background,
    required this.foreground,
  });

  /// Shallow, safety and deep.
  final List<double> depthsM;
  final ShoreColours shore;
  final Color background;
  final Color foreground;

  static const size = Size(360, 150);
  static const _water = 26.0;
  static const _shoreX = 70.0;

  /// The furthest a line goes: pale water still shows beyond it.
  static const _lastX = 320.0;

  /// The least space between the lines of two different depths.
  static const _minGap = 12.0;

  /// Where the lines go. Square root, so the first metres get the most room;
  /// a deep value past about 10 m narrows the scale so that it still fits.
  List<double> _lines() {
    final deepest = depthsM.reduce(math.max);
    final scale = deepest > 0
        ? math.min(78.0, (_lastX - _shoreX) / math.sqrt(deepest))
        : 78.0;
    final x = [for (final d in depthsM) _shoreX + math.sqrt(d) * scale];
    double gap(int i) => depthsM[i] == depthsM[i - 1] ? 0 : _minGap;
    for (var i = 1; i < x.length; i++) {
      x[i] = math.max(x[i], x[i - 1] + gap(i));
    }
    x.last = math.min(x.last, _lastX);
    for (var i = x.length - 1; i > 0; i--) {
      x[i - 1] = math.min(x[i - 1], x[i] - gap(i));
    }
    return x;
  }

  static double _seabed(double x) => _water + (x - _shoreX) / 78 * 28;

  @override
  void paint(Canvas canvas, Size space) {
    canvas.scale(space.width / size.width);
    canvas.drawRect(Offset.zero & size, Paint()..color = background);
    final lines = _lines();
    final xs = [_shoreX, ...lines, size.width];
    final colours = [
      shore.veryShallow,
      shore.mediumShallow,
      shore.mediumDeep,
      shore.deep,
    ];
    for (var i = 0; i < colours.length; i++) {
      if (xs[i + 1] <= xs[i]) continue;
      canvas.drawPath(
        Path()
          ..moveTo(xs[i], _water)
          ..lineTo(xs[i + 1], _water)
          ..lineTo(xs[i + 1], _seabed(xs[i + 1]))
          ..lineTo(xs[i], _seabed(xs[i]))
          ..close(),
        Paint()..color = colours[i],
      );
    }
    canvas.drawPath(
      Path()
        ..moveTo(0, 8)
        ..lineTo(40, 12)
        ..lineTo(_shoreX, _water)
        ..lineTo(size.width, _seabed(size.width))
        ..lineTo(size.width, size.height)
        ..lineTo(0, size.height)
        ..close(),
      Paint()..color = shore.land,
    );
    for (var i = 0; i < depthsM.length; i++) {
      final x = xs[i + 1];
      canvas.drawLine(
        Offset(x, _water),
        Offset(x, _seabed(x)),
        Paint()
          ..color = shore.contour
          // The safety contour is the bold one.
          ..strokeWidth = i == 1 ? 4 : 1.5,
      );
    }
    canvas.drawPath(
      Path()
        ..addPolygon(const [
          Offset(288, 21),
          Offset(332, 21),
          Offset(324, 32),
          Offset(296, 32),
        ], true)
        ..addPolygon(const [
          Offset(308, 21),
          Offset(308, 3),
          Offset(323, 18),
        ], true),
      Paint()..color = foreground,
    );
    _labels(canvas, lines);
  }

  /// The depths over their lines, kept apart and inside the picture.
  void _labels(Canvas canvas, List<double> lines) {
    final at = [...lines];
    for (var i = 1; i < at.length; i++) {
      at[i] = math.max(at[i], at[i - 1] + 34);
    }
    final over = math.max(0.0, at.last - 342);
    for (var i = 0; i < at.length; i++) {
      // A halo first, so the number reads over any line.
      for (final paint in [
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 4
          ..color = background,
        Paint()..color = foreground,
      ]) {
        final text = TextPainter(
          text: TextSpan(
            text: depthText(depthsM[i]),
            style: TextStyle(
              fontSize: 14,
              fontWeight: FontWeight.w700,
              foreground: paint,
            ),
          ),
          textDirection: TextDirection.ltr,
        )..layout();
        text.paint(canvas, Offset(at[i] - over - text.width / 2, 6));
        text.dispose();
      }
    }
  }

  @override
  bool shouldRepaint(_ShorePainter old) =>
      !listEquals(old.depthsM, depthsM) ||
      old.shore != shore ||
      old.background != background ||
      old.foreground != foreground;
}
