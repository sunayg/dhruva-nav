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

/// A round numbered marker, at least 32 dp wide inside a 48 dp target.
class NumberedDot extends StatelessWidget {
  const NumberedDot({
    super.key,
    required this.number,
    this.highlighted = false,
  });

  final int number;
  final bool highlighted;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final d = highlighted ? 44.0 : 32.0;
    return Center(
      child: Container(
        width: d,
        height: d,
        alignment: Alignment.center,
        decoration: BoxDecoration(
          shape: BoxShape.circle,
          color: highlighted ? scheme.primary : scheme.surface,
          border: Border.all(color: scheme.primary, width: highlighted ? 4 : 3),
        ),
        child: Text(
          '$number',
          style: TextStyle(
            fontWeight: FontWeight.w900,
            fontSize: 16,
            color: highlighted ? scheme.onPrimary : scheme.onSurface,
          ),
        ),
      ),
    );
  }
}

/// Stand-alone waypoints (marks). Each is a 48 dp target.
class MarksLayer extends StatelessWidget {
  const MarksLayer({super.key, required this.marks, required this.onTap});

  final List<WaypointDto> marks;
  final void Function(WaypointDto mark) onTap;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return MarkerLayer(
      markers: [
        for (final m in marks)
          Marker(
            point: toLatLng(m.pos),
            width: 120,
            height: 72,
            alignment: Alignment.topCenter,
            child: GestureDetector(
              key: Key('mark_${m.id}'),
              behavior: HitTestBehavior.opaque,
              onTap: () => onTap(m),
              child: Column(
                children: [
                  Icon(Icons.place, size: 44, color: scheme.primary),
                  Text(
                    m.name,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontWeight: FontWeight.w700,
                      color: scheme.onSurface,
                      backgroundColor: scheme.surface.withAlpha(0xB0),
                    ),
                  ),
                ],
              ),
            ),
          ),
      ],
    );
  }
}

/// The route being followed: thick line, the next waypoint highlighted.
class ActiveRouteLayer extends StatelessWidget {
  const ActiveRouteLayer({super.key, required this.route, this.nextIndex});

  final RouteDto route;
  final int? nextIndex;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final pts = route.points;
    return Stack(
      children: [
        if (pts.length > 1)
          PolylineLayer(
            polylines: [
              Polyline(
                points: [for (final p in pts) toLatLng(p.pos)],
                strokeWidth: 8,
                color: scheme.primary,
                borderStrokeWidth: 2,
                borderColor: scheme.surface,
              ),
            ],
          ),
        MarkerLayer(
          markers: [
            for (var i = 0; i < pts.length; i++)
              Marker(
                point: toLatLng(pts[i].pos),
                width: 48,
                height: 48,
                child: NumberedDot(
                  key: Key('routePoint$i'),
                  number: i + 1,
                  highlighted: i == nextIndex,
                ),
              ),
          ],
        ),
      ],
    );
  }
}

/// A recorded track shown on the chart.
class TrackLayer extends StatelessWidget {
  const TrackLayer({super.key, required this.track});

  final TrackDto track;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    if (track.points.length < 2) return const SizedBox.shrink();
    return PolylineLayer(
      polylines: [
        Polyline(
          points: [for (final p in track.points) toLatLng(p.pos)],
          strokeWidth: 4,
          color: scheme.outline,
          pattern: StrokePattern.dotted(),
        ),
      ],
    );
  }
}

/// The anchor and its alarm circle, drawn to scale in metres; thicker
/// while the alarm is on. Two map layers, to put among the map's children.
List<Widget> anchorLayers(
  BuildContext context,
  AnchorConfigDto config, {
  required bool alarm,
}) {
  final colour = Theme.of(context).colorScheme.primary;
  final at = toLatLng(config.anchor);
  return [
    CircleLayer(
      key: const Key('anchorCircle'),
      circles: [
        CircleMarker(
          point: at,
          radius: config.radiusM,
          useRadiusInMeter: true,
          color: colour.withAlpha(alarm ? 0x50 : 0x20),
          borderColor: colour,
          borderStrokeWidth: alarm ? 6 : 3,
        ),
      ],
    ),
    MarkerLayer(
      markers: [
        Marker(
          point: at,
          width: 36,
          height: 36,
          child: Icon(
            Icons.anchor,
            key: const Key('anchorMarker'),
            color: colour,
            size: 32,
          ),
        ),
      ],
    ),
  ];
}
