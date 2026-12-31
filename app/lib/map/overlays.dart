// SPDX-License-Identifier: GPL-3.0-or-later

/// Things drawn by Flutter over the engine's chart tiles.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../downloads/downloads_controller.dart' show crossingParts, outlineOf;
import '../downloads/get_charts_screen.dart' show PackOutline;
import '../engine/engine_api.dart';
import 'mark_symbols.dart';
import '../mob/mob_text.dart' show mobTarget;
import '../mob/mob_watch.dart';
import '../theme.dart';

LatLng toLatLng(LatLonDto p) => LatLng(p.lat, p.lon);

/// The boat at [fix], pointing along its course over ground. The map is
/// always north-up, so the icon turns by COG alone. It takes no taps: a
/// mark under it (one dropped on the boat) still opens.
class BoatLayer extends StatelessWidget {
  const BoatLayer({
    super.key,
    required this.fix,
    this.cogDeg,
    this.old = false,
  });

  /// The last known place, not where the boat is: a hollow ring with a "?",
  /// pointing nowhere.
  final bool old;

  final PositionFixDto? fix;

  /// The course to point the boat at: the last course shown, kept while
  /// the course is hidden. Null: the boat points up.
  final double? cogDeg;

  static const size = 44.0;

  @override
  Widget build(BuildContext context) {
    final f = fix;
    if (f == null) return const SizedBox.shrink();
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    final cog = cogDeg;
    if (old) {
      // The "?" is painted, so it needs the app's font given to it.
      final font = Theme.of(context).textTheme.titleLarge!;
      return MarkerLayer(
        markers: [
          Marker(
            point: toLatLng(f.pos),
            width: size,
            height: size,
            child: IgnorePointer(
              child: Semantics(
                key: const Key('boatOld'),
                label: 'Last known position',
                child: CustomPaint(
                  size: const Size.square(size),
                  painter: _OldBoatPainter(
                    color: colors.boat,
                    outline: colors.boatOutline,
                    font: font,
                  ),
                ),
              ),
            ),
          ),
        ],
      );
    }
    return MarkerLayer(
      markers: [
        Marker(
          point: toLatLng(f.pos),
          width: size,
          height: size,
          child: IgnorePointer(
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
        ),
      ],
    );
  }
}

/// A ring and a "?", each with the outline colour behind, so they read on
/// any chart.
class _OldBoatPainter extends CustomPainter {
  _OldBoatPainter({
    required this.color,
    required this.outline,
    required this.font,
  });

  final Color color;
  final Color outline;
  final TextStyle font;

  @override
  void paint(Canvas canvas, Size size) {
    final centre = size.center(Offset.zero);
    Paint stroke(Color c, double width) => Paint()
      ..color = c
      ..style = PaintingStyle.stroke
      ..strokeWidth = width;
    final radius = size.width * 0.36;
    canvas.drawCircle(centre, radius, stroke(outline, 7));
    canvas.drawCircle(centre, radius, stroke(color, 4));
    for (final paint in [stroke(outline, 3), Paint()..color = color]) {
      final mark = TextPainter(
        text: TextSpan(
          text: '?',
          style: TextStyle(
            fontFamily: font.fontFamily,
            fontFamilyFallback: font.fontFamilyFallback,
            fontSize: size.width * 0.5,
            fontWeight: FontWeight.w900,
            foreground: paint,
          ),
        ),
        textDirection: TextDirection.ltr,
      )..layout();
      mark.paint(canvas, centre - mark.size.center(Offset.zero));
      mark.dispose();
    }
  }

  @override
  bool shouldRepaint(_OldBoatPainter old) =>
      old.color != color || old.outline != outline || old.font != font;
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
        // The dot keeps its size: large text or a long number fits into it.
        child: FittedBox(
          fit: BoxFit.scaleDown,
          child: Text(
            '$number',
            style: TextStyle(
              fontWeight: FontWeight.w900,
              fontSize: 16,
              color: highlighted ? scheme.onPrimary : scheme.onSurface,
            ),
          ),
        ),
      ),
    );
  }
}

/// Marks show their names from this zoom level.
const marksLabelZoom = 11.0;

/// How long the view must rest before the marks in it are asked for again.
const marksSettle = Duration(milliseconds: 250);

/// A group of marks on the chart: a round badge with the count. It is a
/// tap target of at least the theme's cluster size.
class ClusterBadge extends StatelessWidget {
  const ClusterBadge({super.key, required this.cluster, required this.onTap});

  final MarkClusterDto cluster;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final scheme = Theme.of(context).colorScheme;
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTap: onTap,
      child: SizedBox(
        width: sizes.clusterBadge,
        height: sizes.clusterBadge,
        child: DecoratedBox(
          decoration: BoxDecoration(
            shape: BoxShape.circle,
            color: scheme.surface,
            border: Border.all(color: scheme.primary, width: sizes.noteBorder),
          ),
          // A count of five or six digits shrinks to fit the badge.
          child: Padding(
            padding: EdgeInsets.all(sizes.clusterBadge * 0.1),
            child: Center(
              child: FittedBox(
                fit: BoxFit.scaleDown,
                child: Text(
                  '${cluster.count}',
                  maxLines: 1,
                  style: TextStyle(
                    fontWeight: FontWeight.w800,
                    fontSize: sizes.clusterBadge * 0.34,
                    color: scheme.primary,
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Stand-alone waypoints (marks). Only the marks in view (plus a small
/// margin) are asked for, from the engine, once the view has rested for
/// [marksSettle] and whenever [version] changes. Above 300 marks the engine
/// sends clusters. A reply older than the newest request is dropped. The
/// marker list is kept until the marks or the view change (a position fix
/// does not rebuild it).
class MarksLayer extends StatefulWidget {
  const MarksLayer({
    super.key,
    required this.api,
    required this.version,
    required this.onTap,
    this.onError,
    this.hideMobNames = false,
  });

  /// The names of past MOB marks step aside (a mark is being placed); their
  /// pins stay.
  final bool hideMobNames;

  /// How many times the marker list was built (for tests).
  static int debugListBuilds = 0;

  final EngineApi api;

  /// Raise it when marks may have changed: they are asked for again.
  final int version;
  final void Function(WaypointDto mark) onTap;
  final void Function(Object error)? onError;

  @override
  State<MarksLayer> createState() => _MarksLayerState();
}

class _MarksLayerState extends State<MarksLayer> {
  List<MarkItemDto> _items = const [];
  int _seq = 0;
  int? _askedVersion;
  (LatLng, double, Size)? _askedFor;
  (LatLng, double, Size)? _wanted;
  Timer? _settle;
  MapCamera? _camera;

  List<MarkItemDto>? _forItems;
  LatLng? _forCenter;
  Size? _forSize;
  double? _forZoom;
  ColorScheme? _forScheme;
  bool? _forHideMobNames;
  TextScaler? _forTextScaler;
  List<Marker> _markers = const [];

  @override
  void dispose() {
    _settle?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final camera = MapCamera.of(context);
    final scheme = Theme.of(context).colorScheme;
    final size = Size(camera.size.width, camera.size.height);
    final textScaler = MediaQuery.textScalerOf(context);
    _camera = camera;
    final view = (camera.center, camera.zoom, size);
    if (_askedVersion != widget.version || _askedFor == null) {
      // The first look, or the marks changed: ask now.
      _settle?.cancel();
      _askedVersion = widget.version;
      _wanted = view;
      _ask(camera);
    } else if (view != _wanted) {
      _wanted = view;
      _settle?.cancel();
      _settle = Timer(marksSettle, () {
        final camera = _camera;
        if (mounted && camera != null) _ask(camera);
      });
    }
    final same =
        identical(_forItems, _items) &&
        _forCenter == camera.center &&
        _forSize == size &&
        _forZoom == camera.zoom &&
        _forScheme == scheme &&
        _forHideMobNames == widget.hideMobNames &&
        _forTextScaler == textScaler;
    if (!same) {
      _forItems = _items;
      _forCenter = camera.center;
      _forSize = size;
      _forZoom = camera.zoom;
      _forScheme = scheme;
      _forHideMobNames = widget.hideMobNames;
      _forTextScaler = textScaler;
      _build(context, camera, camera.zoom >= marksLabelZoom, scheme);
    }
    return MarkerLayer(markers: _markers);
  }

  /// Ask the engine for the marks in the view and a margin around it.
  void _ask(MapCamera camera) {
    final sizes = DhruvaSizes.of(context);
    _askedFor = (
      camera.center,
      camera.zoom,
      Size(camera.size.width, camera.size.height),
    );
    final bounds = camera.visibleBounds;
    final latMargin = (bounds.north - bounds.south) * 0.1;
    final south = math.max(-90.0, bounds.south - latMargin);
    final north = math.min(90.0, bounds.north + latMargin);
    // flutter_map's visibleBounds stops at +-180, so the longitude reach is
    // measured from the centre, in degrees per pixel.
    final reach = camera.size.width / camera.crs.scale(camera.zoom) * 180 * 1.1;
    final double west;
    final double east;
    if (reach >= 180) {
      west = -180;
      east = 180;
    } else {
      west = _wrap(camera.center.longitude - reach);
      east = _wrap(camera.center.longitude + reach);
    }
    final seq = ++_seq;
    widget.api
        .marksInView(south, west, north, east, camera.zoom, sizes.clusterCellPx)
        .then(
          (r) {
            if (!mounted || seq != _seq) return; // a newer request is out
            setState(() => _items = r.items);
          },
          onError: (Object e) {
            if (!mounted || seq != _seq) return;
            widget.onError?.call(e);
          },
        );
  }

  static double _wrap(double lon) => ((lon + 180) % 360 + 360) % 360 - 180;

  /// A mark's box: the symbol at the top, centred, and its name under it.
  static const _markWidth = 120.0;
  static const _symbolSize = 44.0;

  /// The box's height without a name, and the least with one.
  static const _markHeight = 48.0;

  /// Where in the box the mark's position is, so that the symbol's own
  /// point is on it whatever the box's height.
  static Alignment _markAlignment(String? sym, double height) {
    final f = markSymbolPoint(markSymbolFor(sym));
    final x = (_markWidth - _symbolSize) / 2 + f.dx * _symbolSize;
    final y = f.dy * _symbolSize;
    // flutter_map puts the position (1 - alignment) / 2 of the way across.
    return Alignment(1 - 2 * x / _markWidth, 1 - 2 * y / height);
  }

  /// A saved man overboard mark's name: its number and the time of the
  /// press (the engine's `mob_mark_name`).
  static final _mobName = RegExp(r'^MOB \d+ (\d\d:\d\dZ?)$');

  /// A mark's name under its symbol: one line, cut with an ellipsis. A man
  /// overboard mark's time is never cut: the number goes, and the rest may
  /// be wider than the mark's box.
  Widget _nameText(BuildContext context, String name, TextStyle style) {
    final time = _mobName.firstMatch(name)?.group(1);
    var shown = name;
    if (time != null) {
      final p = TextPainter(
        text: TextSpan(
          text: name,
          style: DefaultTextStyle.of(context).style.merge(style),
        ),
        textDirection: TextDirection.ltr,
        textScaler: MediaQuery.textScalerOf(context),
        maxLines: 1,
      )..layout();
      if (p.width > _markWidth) shown = 'MOB $time';
      p.dispose();
    }
    final text = Text(
      shown,
      maxLines: 1,
      softWrap: false,
      overflow: time == null ? TextOverflow.ellipsis : TextOverflow.visible,
      textAlign: TextAlign.center,
      style: style,
    );
    if (time == null) return text;
    return SizedBox(
      height: _nameHeight(context, style),
      child: OverflowBox(maxWidth: double.infinity, child: text),
    );
  }

  /// The height of one line of a name at the current text size.
  double _nameHeight(BuildContext context, TextStyle style) {
    final line = TextPainter(
      text: TextSpan(
        text: 'Ag',
        style: DefaultTextStyle.of(context).style.merge(style),
      ),
      textDirection: TextDirection.ltr,
      textScaler: MediaQuery.textScalerOf(context),
      maxLines: 1,
    )..layout();
    final height = line.height;
    line.dispose();
    return height;
  }

  void _build(
    BuildContext context,
    MapCamera camera,
    bool labels,
    ColorScheme scheme,
  ) {
    MarksLayer.debugListBuilds++;
    final sizes = DhruvaSizes.of(context);
    final centre = camera.center;
    // Drawn on the side of the date line the view is on.
    double lonNear(double lon) =>
        centre.longitude + ((lon - centre.longitude + 540) % 360) - 180;
    final nameStyle = TextStyle(
      fontWeight: FontWeight.w700,
      color: scheme.onSurface,
      backgroundColor: scheme.surface.withAlpha(0xB0),
    );
    final namedHeight = math.max(
      _markHeight,
      _symbolSize + _nameHeight(context, nameStyle),
    );
    final out = <Marker>[];
    for (final item in _items) {
      final m = item.mark;
      final c = item.cluster;
      if (m != null) {
        final named =
            labels &&
            !(widget.hideMobNames && markSymbolFor(m.sym) == MarkSymbol.mob);
        final height = named ? namedHeight : _markHeight;
        out.add(
          Marker(
            point: LatLng(m.pos.lat, lonNear(m.pos.lon)),
            width: _markWidth,
            height: height,
            alignment: _markAlignment(m.sym, height),
            child: GestureDetector(
              key: Key('mark_${m.id}'),
              behavior: HitTestBehavior.opaque,
              onTap: () => widget.onTap(m),
              // A name in a script with taller letters may reach below the
              // box: it is drawn whole and moves nothing.
              child: Stack(
                clipBehavior: Clip.none,
                children: [
                  Positioned(
                    top: 0,
                    left: (_markWidth - _symbolSize) / 2,
                    child: MarkSymbolIcon(
                      sym: m.sym,
                      size: _symbolSize,
                      color: scheme.primary,
                    ),
                  ),
                  if (named)
                    Positioned(
                      top: _symbolSize,
                      left: 0,
                      right: 0,
                      child: _nameText(context, m.name, nameStyle),
                    ),
                ],
              ),
            ),
          ),
        );
      } else if (c != null) {
        out.add(
          Marker(
            point: LatLng(c.center.lat, lonNear(c.center.lon)),
            width: sizes.clusterBadge,
            height: sizes.clusterBadge,
            child: ClusterBadge(
              key: Key('cluster_${c.center.lat}_${c.center.lon}'),
              cluster: c,
              onTap: () => zoomToCluster(
                MapController.of(context),
                c,
                sizes.clusterBadge,
              ),
            ),
          ),
        );
      }
    }
    _markers = out;
  }
}

/// Fit the map to a cluster's bounds, with [padding] all round. A cluster
/// over the date line is fitted around longitude 0 and moved back, so the
/// way round stays the short one.
void zoomToCluster(MapController map, MarkClusterDto c, double padding) {
  final span = c.east - c.west;
  final centreLon = ((c.west + span / 2 + 180) % 360 + 360) % 360 - 180;
  final fit = CameraFit.bounds(
    bounds: LatLngBounds(LatLng(c.south, -span / 2), LatLng(c.north, span / 2)),
    padding: EdgeInsets.all(padding),
    maxZoom: 18,
  ).fit(map.camera);
  map.move(LatLng(fit.center.latitude, centreLon), fit.zoom);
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

/// A route chosen to be looked at, not followed: dashed like a route under
/// edit, with its numbered points. It takes no taps, so the marks and the
/// chart under it keep theirs.
class ShownRouteLayer extends StatelessWidget {
  const ShownRouteLayer({super.key, required this.route});

  final RouteDto route;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final pts = route.points;
    return IgnorePointer(
      child: Stack(
        children: [
          if (pts.length > 1)
            PolylineLayer(
              polylines: [
                Polyline(
                  points: [for (final p in pts) toLatLng(p.pos)],
                  strokeWidth: 5,
                  color: scheme.primary,
                  pattern: StrokePattern.dashed(segments: const [14, 8]),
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
                  child: NumberedDot(key: Key('shownPoint$i'), number: i + 1),
                ),
            ],
          ),
        ],
      ),
    );
  }
}

/// The lines of a track: one for each segment, so that a gap stays a gap. A
/// segment of one point draws nothing.
List<List<LatLng>> trackLines(List<TrackPointDto> points) {
  final lines = <List<LatLng>>[];
  var from = 0;
  for (var i = 1; i <= points.length; i++) {
    if (i < points.length && points[i].segment == points[from].segment) {
      continue;
    }
    if (i - from > 1) {
      lines.add([for (var j = from; j < i; j++) toLatLng(points[j].pos)]);
    }
    from = i;
  }
  return lines;
}

/// A recorded track shown on the chart.
class TrackLayer extends StatelessWidget {
  const TrackLayer({super.key, required this.track});

  final TrackDto track;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final lines = trackLines(track.points);
    if (lines.isEmpty) return const SizedBox.shrink();
    return PolylineLayer(
      polylines: [
        for (final line in lines)
          Polyline(
            points: line,
            strokeWidth: 4,
            color: scheme.outline,
            pattern: StrokePattern.dotted(),
          ),
      ],
    );
  }
}

/// The anchor and its alarm circle, drawn to scale in metres; thicker
/// while the alarm is on. Two map layers, to stack over the chart.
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

/// A dashed circle of [radiusM] metres around [boat]: the anchor radius
/// being chosen. Display only; the theme's accent (red at night).
Widget anchorPreviewLayer(BuildContext context, LatLng boat, double radiusM) {
  final sizes = DhruvaSizes.of(context);
  const steps = 72;
  const earthM = 3440.065 * 1852; // design: Earth radius 3440.065 nm
  final lat = boat.latitudeInRad;
  final lon = boat.longitudeInRad;
  final d = radiusM / earthM;
  final points = <LatLng>[];
  for (var i = 0; i <= steps; i++) {
    final b = 2 * math.pi * i / steps;
    final lat2 = math.asin(
      math.sin(lat) * math.cos(d) + math.cos(lat) * math.sin(d) * math.cos(b),
    );
    final lon2 =
        lon +
        math.atan2(
          math.sin(b) * math.sin(d) * math.cos(lat),
          math.cos(d) - math.sin(lat) * math.sin(lat2),
        );
    points.add(LatLng(lat2 * 180 / math.pi, lon2 * 180 / math.pi));
  }
  return PolylineLayer(
    key: const Key('anchorPreview'),
    polylines: [
      Polyline(
        points: points,
        strokeWidth: sizes.outlineWidth,
        color: Theme.of(context).colorScheme.primary,
        pattern: StrokePattern.dashed(segments: [sizes.dashOn, sizes.dashOff]),
      ),
    ],
  );
}

/// The boxes of the packs Get charts lists, drawn on the chart while it is
/// open beside it: dashed where nothing is downloaded, solid where it is.
/// A box across 180° is drawn as its two halves. Display only; the theme's
/// accent (red at night).
Widget packOutlinesLayer(BuildContext context, List<PackOutline> outlines) {
  if (outlines.isEmpty) return const SizedBox.shrink();
  final colour = Theme.of(context).colorScheme.primary;
  final sizes = DhruvaSizes.of(context);
  final width = sizes.packOutline;
  final lines = <Polyline>[];
  for (final o in outlines) {
    final box = o.box;
    final rings = box.westDeg > box.eastDeg
        ? crossingParts(box)
        : [
            [...outlineOf(box), outlineOf(box).first],
          ];
    for (final ring in rings) {
      lines.add(
        Polyline(
          points: ring,
          strokeWidth: width,
          color: colour,
          pattern: o.downloaded
              ? const StrokePattern.solid()
              : StrokePattern.dashed(segments: [sizes.dashOn, sizes.dashOff]),
        ),
      );
    }
  }
  return PolylineLayer(key: const Key('chartPackOutlines'), polylines: lines);
}

/// The MOB marks, each a ring with a dot and its name on the side away from
/// the boat, and a line from the boat to the target. Both come from the
/// engine's MOB state, so the line and the numbers never mix a device fix
/// with a simulator fix. A pending mark has no position and is not drawn
/// (its last known position is never drawn as the mark).
class MobLayer extends StatelessWidget {
  const MobLayer({
    super.key,
    required this.mob,
    required this.onTapMark,
    this.boat,
  });

  final MobWatch mob;
  final void Function(MobMarkDto mark) onTapMark;

  /// The boat as the chart draws it, for the side of the names while there
  /// is no guidance.
  final LatLonDto? boat;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: mob,
    builder: (context, _) {
      final s = mob.state;
      if (!s.active) return const SizedBox.shrink();
      final theme = Theme.of(context);
      final colors = theme.extension<DhruvaColors>()!;
      final sizes = DhruvaSizes.of(context);
      final target = mobTarget(s);
      final guided = s.guidance?.boat;
      final targetPos = target?.pos;
      final from = guided ?? boat;
      // The name goes left of the mark when the boat is east of it (the
      // short way round).
      bool boatEast(LatLonDto pos) =>
          from != null && ((from.lon - pos.lon + 540) % 360) - 180 > 0;
      final labelWidth = sizes.mobButton * 3;
      return Stack(
        fit: StackFit.expand,
        children: [
          if (guided != null && targetPos != null)
            PolylineLayer(
              key: const Key('mobLine'),
              polylines: [
                Polyline(
                  points: [toLatLng(guided), toLatLng(targetPos)],
                  color: colors.mob,
                  strokeWidth: sizes.noteBorder * 2,
                ),
              ],
            ),
          MarkerLayer(
            markers: [
              for (final m in s.marks)
                if (m.pos case final pos?) ...[
                  Marker(
                    point: toLatLng(pos),
                    width: sizes.mobButton,
                    height: sizes.mobButton,
                    child: GestureDetector(
                      key: Key('mobMark_${m.id}'),
                      behavior: HitTestBehavior.opaque,
                      onTap: () => onTapMark(m),
                      child: Center(
                        child: Container(
                          key: Key('mobRing_${m.id}'),
                          width: sizes.mobButton / 2,
                          height: sizes.mobButton / 2,
                          alignment: Alignment.center,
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
                          child: Container(
                            key: Key('mobDot_${m.id}'),
                            width: sizes.mobButton / 6,
                            height: sizes.mobButton / 6,
                            decoration: BoxDecoration(
                              color: colors.mob,
                              shape: BoxShape.circle,
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
                  Marker(
                    point: toLatLng(pos),
                    width: labelWidth,
                    height: sizes.mobButton,
                    alignment: boatEast(pos)
                        ? Alignment.centerLeft
                        : Alignment.centerRight,
                    child: IgnorePointer(
                      child: Padding(
                        // Clear of the ring.
                        padding: EdgeInsets.symmetric(
                          horizontal: sizes.mobButton / 4 + sizes.gapSmall,
                        ),
                        child: Align(
                          key: Key('mobLabel_${m.id}'),
                          alignment: boatEast(pos)
                              ? Alignment.centerRight
                              : Alignment.centerLeft,
                          child: FittedBox(
                            fit: BoxFit.scaleDown,
                            child: ColoredBox(
                              color: colors.panel,
                              child: Text(
                                'MOB ${m.number}',
                                maxLines: 1,
                                style: theme.textTheme.titleSmall?.copyWith(
                                  color: colors.mob,
                                  fontWeight: FontWeight.w900,
                                ),
                              ),
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
                ],
            ],
          ),
        ],
      );
    },
  );
}
