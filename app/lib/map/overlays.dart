// SPDX-License-Identifier: GPL-3.0-or-later

/// Things drawn by Flutter over the engine's chart tiles.
library;

import 'dart:math' as math;

import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import 'mark_symbols.dart';
import '../mob/mob_symbol.dart';
import '../mob/mob_text.dart' show mobTarget;
import '../mob/mob_watch.dart';
import '../gpx/gpx_actions.dart' show groupThousands;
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

/// The most marks drawn at once. Past it the rest are left out (and the
/// layer says so); zooming in brings them back.
const maxMarksDrawn = 300;

/// Marks show their names from this zoom level.
const marksLabelZoom = 11.0;

/// Stand-alone waypoints (marks). Each is a 48 dp target. Only the marks
/// in view are built, at most [maxMarksDrawn], and the list is kept until
/// the marks or the view change (a position fix does not rebuild it).
class MarksLayer extends StatefulWidget {
  const MarksLayer({super.key, required this.marks, required this.onTap});

  /// How many times the marker list was built (for tests).
  static int debugListBuilds = 0;

  final List<WaypointDto> marks;
  final void Function(WaypointDto mark) onTap;

  @override
  State<MarksLayer> createState() => _MarksLayerState();
}

class _MarksLayerState extends State<MarksLayer> {
  List<WaypointDto>? _forMarks;
  LatLng? _forCenter;
  Size? _forSize;
  double? _forZoom;
  ColorScheme? _forScheme;
  List<Marker> _markers = const [];
  int _inView = 0;

  @override
  Widget build(BuildContext context) {
    final camera = MapCamera.of(context);
    final scheme = Theme.of(context).colorScheme;
    final size = Size(camera.size.width, camera.size.height);
    final same =
        identical(_forMarks, widget.marks) &&
        _forCenter == camera.center &&
        _forSize == size &&
        _forZoom == camera.zoom &&
        _forScheme == scheme;
    if (!same) {
      _forMarks = widget.marks;
      _forCenter = camera.center;
      _forSize = size;
      _forZoom = camera.zoom;
      _forScheme = scheme;
      _build(camera, camera.zoom >= marksLabelZoom, scheme);
    }
    final sizes = DhruvaSizes.of(context);
    return Stack(
      children: [
        MarkerLayer(markers: _markers),
        if (_inView > _markers.length)
          Align(
            alignment: Alignment.topCenter,
            child: Padding(
              padding: EdgeInsets.all(sizes.pagePad),
              child: Material(
                key: const Key('marksHiddenNote'),
                color: scheme.surface,
                child: Padding(
                  padding: EdgeInsets.all(sizes.pagePad / 2),
                  child: Text(
                    'Showing ${_markers.length} of ${groupThousands(_inView)} '
                    'marks here. Zoom in to see more.',
                    style: TextStyle(color: scheme.onSurface),
                  ),
                ),
              ),
            ),
          ),
      ],
    );
  }

  void _build(MapCamera camera, bool labels, ColorScheme scheme) {
    MarksLayer.debugListBuilds++;
    // The view's box, with a margin so marks at the edge are not cut off.
    // flutter_map's visibleBounds stops at +-180, so a view over the date
    // line is measured here instead: by the longitude difference from the
    // centre, wrapped to -180..180.
    final bounds = camera.visibleBounds;
    final centre = camera.center;
    final latMargin = (bounds.north - bounds.south) * 0.1;
    final south = bounds.south - latMargin;
    final north = bounds.north + latMargin;
    final halfLon = camera.size.width / camera.crs.scale(camera.zoom) * 180;
    final reachLon = halfLon * 1.2;
    final found = <(double, WaypointDto, double)>[];
    for (final m in widget.marks) {
      final p = toLatLng(m.pos);
      if (p.latitude < south || p.latitude > north) continue;
      final dLon = ((p.longitude - centre.longitude + 540) % 360) - 180;
      if (dLon.abs() > reachLon) continue;
      final dLat = p.latitude - centre.latitude;
      found.add((dLat * dLat + dLon * dLon, m, dLon));
    }
    final inView = found.length;
    // Past the cap, the marks nearest the centre are the ones drawn.
    if (found.length > maxMarksDrawn) {
      found.sort((a, b) => a.$1.compareTo(b.$1));
    }
    final out = <Marker>[];
    for (final (_, m, dLon) in found.take(maxMarksDrawn)) {
      // Drawn on the side of the date line the view is on.
      final p = LatLng(m.pos.lat, centre.longitude + dLon);
      out.add(
        Marker(
          point: p,
          width: 120,
          height: labels ? 72 : 48,
          alignment: Alignment.topCenter,
          child: GestureDetector(
            key: Key('mark_${m.id}'),
            behavior: HitTestBehavior.opaque,
            onTap: () => widget.onTap(m),
            child: Column(
              children: [
                MarkSymbolIcon(sym: m.sym, size: 44, color: scheme.primary),
                if (labels)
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
      );
    }
    _markers = out;
    _inView = inView;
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

/// The MOB marks, each with a ring, and a line from the boat to the target.
/// Both come from the engine's MOB state, so the line and the numbers never
/// mix a device fix with a simulator fix. A pending mark has no position and
/// is not drawn (its last known position is never drawn as the mark).
class MobLayer extends StatelessWidget {
  const MobLayer({super.key, required this.mob, required this.onTapMark});

  final MobWatch mob;
  final void Function(MobMarkDto mark) onTapMark;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: mob,
    builder: (context, _) {
      final s = mob.state;
      if (!s.active) return const SizedBox.shrink();
      final colors = Theme.of(context).extension<DhruvaColors>()!;
      final sizes = DhruvaSizes.of(context);
      final target = mobTarget(s);
      final boat = s.guidance?.boat;
      final targetPos = target?.pos;
      return Stack(
        fit: StackFit.expand,
        children: [
          if (boat != null && targetPos != null)
            PolylineLayer(
              key: const Key('mobLine'),
              polylines: [
                Polyline(
                  points: [toLatLng(boat), toLatLng(targetPos)],
                  color: colors.mob,
                  strokeWidth: sizes.noteBorder * 2,
                ),
              ],
            ),
          MarkerLayer(
            markers: [
              for (final m in s.marks)
                if (m.pos case final pos?)
                  Marker(
                    point: toLatLng(pos),
                    width: sizes.mobButton,
                    height: sizes.mobButton,
                    child: GestureDetector(
                      key: Key('mobMark_${m.id}'),
                      behavior: HitTestBehavior.opaque,
                      onTap: () => onTapMark(m),
                      child: Container(
                        key: Key('mobRing_${m.id}'),
                        padding: EdgeInsets.all(sizes.mobButton * 0.2),
                        decoration: BoxDecoration(
                          color: colors.panel,
                          shape: BoxShape.circle,
                          border: Border.all(
                            color: colors.mob,
                            width: m.id == target?.id
                                ? sizes.noteBorder * 2
                                : sizes.noteBorder,
                          ),
                        ),
                        child: CustomPaint(
                          painter: MobSymbolPainter(colors.mob),
                        ),
                      ),
                    ),
                  ),
            ],
          ),
        ],
      );
    },
  );
}
