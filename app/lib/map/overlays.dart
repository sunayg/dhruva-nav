// SPDX-License-Identifier: GPL-3.0-or-later

/// Things drawn by Flutter over the engine's chart tiles.
library;

import 'dart:math' as math;

import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';

LatLng toLatLng(LatLonDto p) => LatLng(p.lat, p.lon);

/// The boat at [fix], pointing along its course over ground. The map is
/// always north-up, so the icon turns by COG alone.
class BoatLayer extends StatelessWidget {
  const BoatLayer({super.key, required this.fix});

  final PositionFixDto? fix;

  static const size = 44.0;

  @override
  Widget build(BuildContext context) {
    final f = fix;
    if (f == null) return const SizedBox.shrink();
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    final cog = f.cogDeg;
    return MarkerLayer(
      markers: [
        Marker(
          point: toLatLng(f.pos),
          width: size,
          height: size,
          child: Transform.rotate(
            key: const Key('boat'),
            angle: (cog ?? 0) * math.pi / 180,
            child: CustomPaint(
              size: const Size.square(size),
              painter: _BoatPainter(
                fill: colors.boat,
                outline: colors.boatOutline,
                hasCourse: cog != null,
              ),
            ),
          ),
        ),
      ],
    );
  }
}

class _BoatPainter extends CustomPainter {
  _BoatPainter({
    required this.fill,
    required this.outline,
    required this.hasCourse,
  });

  final Color fill;
  final Color outline;
  final bool hasCourse;

  @override
  void paint(Canvas canvas, Size size) {
    final w = size.width;
    final h = size.height;
    final fillPaint = Paint()..color = fill;
    final linePaint = Paint()
      ..color = outline
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2;
    if (!hasCourse) {
      // No course known: a plain dot.
      canvas.drawCircle(Offset(w / 2, h / 2), w * 0.25, fillPaint);
      canvas.drawCircle(Offset(w / 2, h / 2), w * 0.25, linePaint);
      return;
    }
    final hull = Path()
      ..moveTo(w / 2, 0)
      ..lineTo(w * 0.82, h * 0.95)
      ..lineTo(w / 2, h * 0.75)
      ..lineTo(w * 0.18, h * 0.95)
      ..close();
    canvas.drawPath(hull, fillPaint);
    canvas.drawPath(hull, linePaint);
  }

  @override
  bool shouldRepaint(_BoatPainter old) =>
      old.fill != fill || old.outline != outline || old.hasCourse != hasCourse;
}
