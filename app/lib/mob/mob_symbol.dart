// SPDX-License-Identifier: GPL-3.0-or-later

/// The man-overboard symbol, drawn with a [CustomPainter] so it takes the
/// theme's colours (no SVG package, no white in Night mode).
library;

import 'package:material_ui/material_ui.dart';

/// A person in the water with an arm raised, over a wave: the man-overboard
/// symbol. Drawn in one colour so Night mode stays red on black.
class MobSymbolPainter extends CustomPainter {
  const MobSymbolPainter(this.color);

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final w = size.width;
    final h = size.height;
    final line = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = w * 0.09
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round;
    // Head.
    canvas.drawCircle(
      Offset(w * 0.5, h * 0.22),
      w * 0.12,
      Paint()..color = color,
    );
    // Body and the raised arms.
    canvas.drawLine(Offset(w * 0.5, h * 0.38), Offset(w * 0.5, h * 0.62), line);
    canvas.drawLine(Offset(w * 0.5, h * 0.44), Offset(w * 0.2, h * 0.3), line);
    canvas.drawLine(Offset(w * 0.5, h * 0.44), Offset(w * 0.8, h * 0.3), line);
    // The waves.
    for (final y in [0.76, 0.92]) {
      final path = Path()..moveTo(0, h * y);
      for (var i = 0; i < 4; i++) {
        final x0 = w * i / 4;
        path.quadraticBezierTo(
          x0 + w / 8,
          h * (y - 0.1 * (i.isEven ? 1 : -1)),
          x0 + w / 4,
          h * y,
        );
      }
      canvas.drawPath(path, line);
    }
  }

  @override
  bool shouldRepaint(MobSymbolPainter o) => o.color != color;
}
