// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter/gestures.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../engine/ids.dart';
import '../map/overlays.dart';
import '../settings/ui_prefs.dart';
import '../theme.dart';
import '../widgets/bearing_text.dart';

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
                child: RawGestureDetector(
                  key: Key('editPoint$i'),
                  behavior: HitTestBehavior.opaque,
                  gestures: {
                    TapGestureRecognizer:
                        GestureRecognizerFactoryWithHandlers<
                          TapGestureRecognizer
                        >(TapGestureRecognizer.new, (t) {
                          t.onTap = () => onTapPoint(i);
                        }),
                    _PointDragRecognizer:
                        GestureRecognizerFactoryWithHandlers<
                          _PointDragRecognizer
                        >(_PointDragRecognizer.new, (r) {
                          r.onUpdate = (d) => _drag(camera, i, d.delta);
                        }),
                  },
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
    required this.api,
    required this.onDone,
    required this.onCancel,
    this.bearings = BearingMode.trueOnly,
  });

  final RouteEdit edit;
  final EngineApi api;

  /// True, magnetic or both, for the leg bearing.
  final BearingMode bearings;

  /// The bearing of the last leg, or null with fewer than 2 points. The
  /// magnetic value uses the variation at the leg's start point, worked out
  /// by the engine; null there (blackout) shows as "—°M".
  String? legText() {
    final pts = edit.points;
    if (pts.length < 2) return null;
    final a = pts[pts.length - 2].pos;
    final b = pts.last.pos;
    final t = trueBearingDeg(a, b);
    double? m;
    if (bearings != BearingMode.trueOnly) {
      try {
        m = api.magneticBearing(a.lat, a.lon, t);
      } catch (_) {
        m = null;
      }
    }
    return 'Leg ${pts.length - 1}: ${bearingLabel(t, m, bearings)}';
  }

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
            padding: EdgeInsets.all(DhruvaSizes.of(context).gap),
            child: Row(
              children: [
                OutlinedButton(
                  key: const Key('cancelEditButton'),
                  style: OutlinedButton.styleFrom(
                    minimumSize: Size(110, DhruvaSizes.of(context).button),
                  ),
                  onPressed: onCancel,
                  child: const Text('Cancel'),
                ),
                Expanded(
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        edit.points.isEmpty
                            ? 'Tap the chart to add points'
                            : '${edit.points.length} points',
                        textAlign: TextAlign.center,
                        style: Theme.of(context).textTheme.titleLarge,
                      ),
                      if (legText() case final leg?)
                        Text(
                          leg,
                          key: const Key('legBearing'),
                          textAlign: TextAlign.center,
                          style: Theme.of(context).textTheme.titleMedium,
                        ),
                    ],
                  ),
                ),
                FilledButton(
                  key: const Key('doneButton'),
                  style: FilledButton.styleFrom(
                    minimumSize: Size(140, DhruvaSizes.of(context).bigButton),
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

/// A free (both axes) drag that claims the gesture after the same 18 px as
/// the map's own axis-wise recognisers. A stock [PanGestureRecognizer]
/// needs twice that and so always loses to the map pan.
class _PointDragRecognizer extends PanGestureRecognizer {
  Offset? _down;
  Offset? _last;

  @override
  void addAllowedPointer(PointerDownEvent event) {
    _down = _last = event.position;
    super.addAllowedPointer(event);
  }

  @override
  void handleEvent(PointerEvent event) {
    _last = event.position;
    super.handleEvent(event);
  }

  @override
  bool hasSufficientGlobalDistanceToAccept(
    PointerDeviceKind pointerDeviceKind,
    double? deviceTouchSlop,
  ) {
    final d = _down, l = _last;
    return d != null && l != null && (l - d).distance > kTouchSlop;
  }
}
