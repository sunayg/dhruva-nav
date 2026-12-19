// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../engine/ids.dart';
import '../map/overlays.dart';

/// The route being built or edited on the chart. Route points are copies
/// of positions with ids of their own, never links to marks.
class RouteEdit extends ChangeNotifier {
  RouteEdit({String? id, this.name, List<WaypointDto> points = const []})
    : id = id ?? newId(),
      points = List.of(points);

  final String id;

  /// Null for a new route: [toRoute] then names it "Route" plus the date.
  final String? name;
  final List<WaypointDto> points;

  void add(LatLng at) {
    points.add(
      WaypointDto(
        id: newId(),
        name: 'WP${points.length + 1}',
        pos: LatLonDto(lat: at.latitude, lon: at.longitude),
      ),
    );
    notifyListeners();
  }

  void move(int i, LatLng to) {
    final p = points[i];
    points[i] = WaypointDto(
      id: p.id,
      name: p.name,
      pos: LatLonDto(lat: to.latitude, lon: to.longitude),
    );
    notifyListeners();
  }

  void removeAt(int i) {
    points.removeAt(i);
    notifyListeners();
  }

  RouteDto toRoute(DateTime now) => RouteDto(
    id: id,
    name: name ?? 'Route ${dateStamp(now)}',
    points: List.of(points),
  );
}

/// The points of a route under edit: each one a 48 dp touch target. Drag
/// moves it, a tap calls [onTapPoint].
class RouteEditLayer extends StatelessWidget {
  const RouteEditLayer({
    super.key,
    required this.edit,
    required this.onTapPoint,
  });

  final RouteEdit edit;
  final void Function(int index) onTapPoint;

  void _drag(MapCamera camera, int i, Offset by) {
    final from = camera.latLngToScreenOffset(toLatLng(edit.points[i].pos));
    edit.move(i, camera.screenOffsetToLatLng(from + by));
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final camera = MapCamera.of(context);
    final pts = edit.points;
    return Stack(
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
                child: GestureDetector(
                  key: Key('editPoint$i'),
                  behavior: HitTestBehavior.opaque,
                  onTap: () => onTapPoint(i),
                  // Axis-wise drag recognisers, like the map's own, so this
                  // point wins the arena over the map pan.
                  onHorizontalDragUpdate: (d) =>
                      _drag(camera, i, Offset(d.delta.dx, 0)),
                  onVerticalDragUpdate: (d) =>
                      _drag(camera, i, Offset(0, d.delta.dy)),
                  child: NumberedDot(number: i + 1),
                ),
              ),
          ],
        ),
      ],
    );
  }
}

/// Bottom bar while editing: Cancel and a large Done.
class RouteEditBar extends StatelessWidget {
  const RouteEditBar({
    super.key,
    required this.edit,
    required this.onDone,
    required this.onCancel,
  });

  final RouteEdit edit;
  final VoidCallback onDone;
  final VoidCallback onCancel;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: edit,
      builder: (context, _) => Material(
        color: Theme.of(context).scaffoldBackgroundColor,
        child: SafeArea(
          top: false,
          child: Padding(
            padding: const EdgeInsets.all(12),
            child: Row(
              children: [
                OutlinedButton(
                  key: const Key('cancelEditButton'),
                  style: OutlinedButton.styleFrom(
                    minimumSize: const Size(110, 56),
                  ),
                  onPressed: onCancel,
                  child: const Text('Cancel'),
                ),
                Expanded(
                  child: Text(
                    edit.points.isEmpty
                        ? 'Tap the chart to add points'
                        : '${edit.points.length} points',
                    textAlign: TextAlign.center,
                    style: Theme.of(context).textTheme.titleLarge,
                  ),
                ),
                FilledButton(
                  key: const Key('doneButton'),
                  style: FilledButton.styleFrom(
                    minimumSize: const Size(140, 64),
                    textStyle: Theme.of(context).textTheme.headlineSmall,
                  ),
                  onPressed: edit.points.isEmpty ? null : onDone,
                  child: const Text('Done'),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
