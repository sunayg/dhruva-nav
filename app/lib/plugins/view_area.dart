// SPDX-License-Identifier: GPL-3.0-or-later

/// An area item with the hint `area` = `view`: the panel is a sheet that is
/// not modal, the chart above it stays live, and the box under the dashed
/// frame goes to the plugin when the chart comes to rest and before anything
/// else done in the panel.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart' hide Path;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';

/// How long the chart rests before its box is sent.
const viewAreaRest = Duration(milliseconds: 300);

/// Boxes closer than this, in degrees, are the same one.
const _same = 1e-4;

/// Whether this node is an area item the chart answers for.
bool isViewArea(UiNodeDto n) =>
    n.kind == UiKindDto.area &&
    n.hints.any((h) => h.name == 'area' && h.value == 'view');

/// The first such item of a panel, unless it is greyed out.
UiNodeDto? viewAreaNode(UiNodeDto tree) {
  if (tree.off != null) return null;
  if (isViewArea(tree)) return tree;
  for (final c in tree.children) {
    final found = viewAreaNode(c);
    if (found != null) return found;
  }
  return null;
}

/// Whether a panel has an area item at all, greyed out or not.
bool hasViewArea(UiNodeDto tree) =>
    isViewArea(tree) || tree.children.any(hasViewArea);

/// Where the camera's centre goes for [target] to be [fromTarget] away from
/// the middle of the chart, at [zoom].
LatLng _centreFor(Crs crs, LatLng target, double zoom, Offset fromTarget) {
  final p = crs.latLngToOffset(target, zoom);
  return crs.offsetToLatLng(p + fromTarget, zoom);
}

/// The frame on screen and the camera that shows [before] inside it. The
/// frame has the shape of [chart] and sits above [coveredBottom].
({Rect frame, double zoom, LatLng centre}) frameView({
  required Size chart,
  required double coveredBottom,
  required MapCamera before,
  required double margin,
}) {
  final free = Size(
    math.max(1, chart.width - 2 * margin),
    math.max(1, chart.height - coveredBottom - 2 * margin),
  );
  final scale = math.min(free.width / chart.width, free.height / chart.height);
  final frame = Rect.fromCenter(
    center: Offset(chart.width / 2, (chart.height - coveredBottom) / 2),
    width: chart.width * scale,
    height: chart.height * scale,
  );
  final zoom = before.zoom + math.log(scale) / math.ln2;
  return (
    frame: frame,
    zoom: zoom,
    centre: _centreFor(
      before.crs,
      before.center,
      zoom,
      chart.center(Offset.zero) - frame.center,
    ),
  );
}

double _wrap(double lon) => (lon + 180) % 360 - 180;

/// The west and east edges of [frame], not wrapped: east can be past 180°,
/// west past −180°.
({double west, double east}) lonsUnder(MapCamera camera, Rect frame) {
  // From the pixels: the camera's own bounds stop at 180°, and the ends
  // alone cannot tell a wide box from a narrow one.
  final scale = camera.crs.scale(camera.zoom);
  final middle = camera.nonRotatedSize.width / 2;
  double lon(double x) => camera.center.longitude + (x - middle) / scale * 360;
  return (west: lon(frame.left), east: lon(frame.right));
}

/// The box under [frame], longitudes wrapped, west above east over 180°.
GeoBoxDto boxUnder(MapCamera camera, Rect frame) {
  final lons = lonsUnder(camera, frame);
  final all = lons.east - lons.west >= 360;
  var east = _wrap(lons.east);
  if (east == -180) east = 180;
  double lat(Offset at) =>
      camera.screenOffsetToLatLng(at).latitude.clamp(-90.0, 90.0);
  return GeoBoxDto(
    south: lat(frame.bottomLeft),
    west: all ? -180 : _wrap(lons.west),
    north: lat(frame.topLeft),
    east: all ? 180 : east,
  );
}

bool _sameBox(GeoBoxDto? a, GeoBoxDto? b) {
  if (a == null || b == null) return a == null && b == null;
  return (a.south - b.south).abs() < _same &&
      (a.north - b.north).abs() < _same &&
      (a.west - b.west).abs() < _same &&
      (a.east - b.east).abs() < _same;
}

/// Keeps a panel's area item and the chart in step while it is open.
///
/// The box is sent when the chart has moved from the one the plugin knows:
/// once the chart rests, and always before anything else done in the panel.
/// A box the plugin already had, or one it changes after another input of
/// the person's, moves the chart to it instead. What comes back from the
/// app's own box (a plugin may enlarge it) moves nothing.
class ViewAreaController {
  ViewAreaController({
    required this.map,
    required this.frame,
    required this.send,
  });

  final MapController map;

  /// The frame, in the chart's own pixels.
  final Rect Function() frame;

  /// Give the plugin the box of the area item [node].
  final Future<void> Function(String node, GeoBoxDto box) send;

  String? _node;

  /// The box under the frame the last time the plugin and the chart agreed.
  GeoBoxDto? _agreed;

  /// The area item's box at the last look.
  GeoBoxDto? _seen;

  /// The next change of the item's box answers our own.
  bool _echo = false;
  Timer? _rest;
  bool _disposed = false;

  GeoBoxDto _under() => boxUnder(map.camera, frame());

  /// A panel was read. Call after the frame it was read in.
  void tree(UiNodeDto? tree) {
    if (_disposed) return;
    final node = tree == null ? null : viewAreaNode(tree);
    if (node == null) {
      _node = null;
      return;
    }
    final first = _node != node.id;
    final box = node.area;
    final changed = !_sameBox(box, _seen);
    _node = node.id;
    _seen = box;
    if (!first && !changed) return;
    if (box == null) {
      // None yet, or the plugin dropped it: it wants the one framed now.
      _echo = false;
      _agreed = null;
      unawaited(flush().catchError((Object e) => debugPrint('setArea: $e')));
      return;
    }
    if (!first && _echo) {
      _echo = false;
      return;
    }
    _rest?.cancel();
    _fit(box);
    _agreed = _under();
  }

  /// The chart moved, by a finger or otherwise.
  void moved() {
    _rest?.cancel();
    _rest = Timer(viewAreaRest, () {
      unawaited(flush().catchError((Object e) => debugPrint('setArea: $e')));
    });
  }

  /// The person did something else in the panel: what the plugin changes
  /// next is its own.
  void acted() => _echo = false;

  /// Send the box now if the chart has moved from it.
  Future<void> flush() async {
    _rest?.cancel();
    final node = _node;
    if (_disposed || node == null) return;
    final box = _under();
    if (_sameBox(box, _agreed)) return;
    final before = _agreed;
    _agreed = box;
    _echo = true;
    try {
      await send(node, box);
    } catch (_) {
      // Not sent: try again before the next thing.
      _agreed = before;
      _echo = false;
      rethrow;
    }
  }

  /// Move the chart so that all of [box] is in the frame.
  void _fit(GeoBoxDto box) {
    final camera = map.camera;
    final crs = camera.crs;
    final at = frame();
    final east = box.east < box.west ? box.east + 360 : box.east;
    final nw = crs.latLngToOffset(LatLng(box.north, box.west), camera.zoom);
    final se = crs.latLngToOffset(LatLng(box.south, east), camera.zoom);
    final w = se.dx - nw.dx, h = se.dy - nw.dy;
    if (w <= 0 || h <= 0) return;
    final zoom =
        camera.zoom +
        math.log(math.min(at.width / w, at.height / h)) / math.ln2;
    final middle = crs.offsetToLatLng((nw + se) / 2, camera.zoom);
    map.move(
      _centreFor(
        crs,
        middle,
        zoom,
        camera.nonRotatedSize.center(Offset.zero) - at.center,
      ),
      zoom,
    );
  }

  void dispose() {
    _disposed = true;
    _rest?.cancel();
  }
}

/// The dashed line round the area, over the chart. Takes no touches.
class ViewAreaFrame extends StatelessWidget {
  const ViewAreaFrame({super.key, this.frame});

  /// Where it is on the chart; without one, round all of the chart.
  final Rect? frame;

  @override
  Widget build(BuildContext context) {
    final line = IgnorePointer(
      child: CustomPaint(
        painter: _Dashes(
          Theme.of(context).colorScheme.primary,
          Theme.of(context).colorScheme.surface,
          DhruvaSizes.of(context).outlineWidth,
        ),
      ),
    );
    const key = Key('viewAreaFrame');
    return switch (frame) {
      final rect? => Positioned.fromRect(key: key, rect: rect, child: line),
      null => Positioned.fill(key: key, child: line),
    };
  }
}

/// Dashes on a wider plain line, so that they stand out on any chart.
class _Dashes extends CustomPainter {
  const _Dashes(this.colour, this.under, this.width);

  final Color colour;
  final Color under;
  final double width;

  @override
  void paint(Canvas canvas, Size size) {
    final path = Path()..addRect((Offset.zero & size).deflate(width));
    final paint = Paint()
      ..color = under
      ..style = PaintingStyle.stroke
      ..strokeWidth = width * 2;
    canvas.drawPath(path, paint);
    paint
      ..color = colour
      ..strokeWidth = width;
    for (final m in path.computeMetrics()) {
      for (var at = 0.0; at < m.length; at += width * 7) {
        canvas.drawPath(m.extractPath(at, at + width * 4), paint);
      }
    }
  }

  @override
  bool shouldRepaint(_Dashes old) =>
      old.colour != colour || old.under != under || old.width != width;
}
