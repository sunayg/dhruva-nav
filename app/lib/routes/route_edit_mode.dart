// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter/gestures.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../engine/ids.dart';
import '../map/overlays.dart';
import '../settings/ui_prefs.dart';
import '../widgets/instrument_strip.dart';
import '../theme.dart';
import 'leg_text.dart';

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

  /// Takes off the point added last; nothing with no points.
  void removeLast() {
    if (points.isEmpty) return;
    points.removeLast();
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
    final gestures = MediaQuery.maybeGestureSettingsOf(context);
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
                    PointDragRecognizer:
                        GestureRecognizerFactoryWithHandlers<
                          PointDragRecognizer
                        >(PointDragRecognizer.new, (r) {
                          r
                            ..gestureSettings = gestures
                            ..onUpdate = (d) => _drag(camera, i, d.delta);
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

/// The bar while editing: Cancel and a large Done under the chart; with
/// [inSidebar] (a wide window) the same in the sidebar, as a column: the
/// route's name, its points with their legs, Undo point, Cancel and Done.
/// With [onUndoPoint] the bar has "Undo point", which takes off the point
/// added last (off while there are none).
class RouteEditBar extends StatefulWidget {
  const RouteEditBar({
    super.key,
    required this.edit,
    required this.api,
    required this.onDone,
    required this.onCancel,
    this.onUndoPoint,
    this.inSidebar = false,
    this.bearings = BearingMode.trueOnly,
  });

  final RouteEdit edit;
  final EngineApi api;

  /// True, magnetic or both, for the leg bearing.
  final BearingMode bearings;

  final VoidCallback onDone;
  final VoidCallback onCancel;

  /// Takes off the last point; null: no Undo point button.
  final VoidCallback? onUndoPoint;

  /// In the sidebar, as a column.
  final bool inSidebar;

  @override
  State<RouteEditBar> createState() => _RouteEditBarState();
}

class _RouteEditBarState extends State<RouteEditBar> {
  final _scroll = ScrollController();

  /// How many points the list showed at the last build.
  int _shown = 0;

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  RouteEdit get edit => widget.edit;

  /// The bearing of the last leg, or null with fewer than 2 points. The
  /// magnetic value uses the variation at the leg's start point, worked out
  /// by the engine; null there (blackout) shows as "—°M".
  String? legText() {
    final pts = edit.points;
    if (pts.length < 2) return null;
    final a = pts[pts.length - 2].pos;
    final b = pts.last.pos;
    try {
      return 'Leg ${pts.length - 1}: '
          '${legInfo(widget.api, a, b, widget.bearings).label}';
    } catch (_) {
      return null;
    }
  }

  Widget _undo(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return OutlinedButton.icon(
      key: const Key('undoPointButton'),
      style: OutlinedButton.styleFrom(
        minimumSize: Size(sizes.tapFloor, sizes.button),
      ),
      onPressed: edit.points.isEmpty ? null : widget.onUndoPoint,
      icon: const Icon(Icons.undo),
      label: const Text('Undo point'),
    );
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: edit,
    builder: (context, _) =>
        widget.inSidebar ? _column(context) : _row(context),
  );

  /// Under the chart: the point count and the last leg across the top,
  /// Cancel and Done under them. The text has the bar's whole width, so on
  /// a phone it stays on one line and the chart keeps its room (#129).
  Widget _row(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final text = Theme.of(context).textTheme;
    final undo = widget.onUndoPoint == null ? null : _undo(context);
    return Material(
      color: Theme.of(context).scaffoldBackgroundColor,
      child: SafeArea(
        top: false,
        child: Padding(
          padding: EdgeInsets.all(sizes.gap),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              // Large text scrolls here rather than squeeze the chart.
              ConstrainedBox(
                constraints: BoxConstraints(
                  maxHeight:
                      MediaQuery.sizeOf(context).height *
                      sizes.editTextMaxScreenFraction,
                ),
                child: SingleChildScrollView(
                  primary: false,
                  // The count and the leg side by side when they fit.
                  child: Wrap(
                    alignment: WrapAlignment.center,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    spacing: sizes.gap,
                    children: [
                      Text(
                        edit.points.isEmpty
                            ? 'Tap the chart to add points'
                            : '${edit.points.length} points',
                        textAlign: TextAlign.center,
                        style: text.titleLarge,
                      ),
                      if (legText() case final leg?)
                        Text(
                          leg,
                          key: const Key('legBearing'),
                          textAlign: TextAlign.center,
                          style: text.titleMedium,
                        ),
                    ],
                  ),
                ),
              ),
              SizedBox(height: sizes.gapSmall),
              // Cancel at the left, Done at the right; with large text they
              // go one under the other, Done still at the right.
              OverflowBar(
                alignment: MainAxisAlignment.spaceBetween,
                overflowAlignment: OverflowBarAlignment.end,
                spacing: sizes.gapSmall,
                overflowSpacing: sizes.gapSmall,
                children: [
                  OutlinedButton(
                    key: const Key('cancelEditButton'),
                    style: OutlinedButton.styleFrom(
                      minimumSize: Size(sizes.editCancelWidth, sizes.button),
                    ),
                    onPressed: widget.onCancel,
                    child: const Text('Cancel'),
                  ),
                  ?undo,
                  FilledButton(
                    key: const Key('doneButton'),
                    style: FilledButton.styleFrom(
                      minimumSize: Size(sizes.editDoneWidth, sizes.bigButton),
                      textStyle: text.headlineSmall,
                    ),
                    onPressed: edit.points.isEmpty ? null : widget.onDone,
                    child: const Text('Done'),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }

  /// One leg line of a point row: bearing and length, or no reading.
  String _legLine(int i) {
    final pts = edit.points;
    try {
      final leg = legInfo(
        widget.api,
        pts[i - 1].pos,
        pts[i].pos,
        widget.bearings,
      );
      return 'Leg $i: ${leg.label} · '
          '${InstrumentStrip.distance(leg.distanceNm)} nm';
    } catch (_) {
      return 'Leg $i: no reading';
    }
  }

  Widget _column(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final pts = edit.points;
    // The newest point is the one at the bottom, in view: only when a point
    // is added. Any other change leaves the list where the person put it.
    if (pts.length > _shown) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (_scroll.hasClients) {
          _scroll.jumpTo(_scroll.position.maxScrollExtent);
        }
      });
    }
    _shown = pts.length;
    return Material(
      color: Colors.transparent,
      child: Padding(
        padding: EdgeInsets.all(sizes.gapSmall),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              edit.name ?? 'New route',
              key: const Key('editRouteName'),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: sizes.pageTitle(theme.textTheme),
            ),
            SizedBox(height: sizes.gapSmall),
            Expanded(
              child: pts.isEmpty
                  ? Text(
                      'Tap the chart to add points',
                      style: theme.textTheme.titleMedium,
                    )
                  : ListView.builder(
                      controller: _scroll,
                      itemCount: pts.length,
                      itemBuilder: (context, i) {
                        final last = i == pts.length - 1;
                        return Padding(
                          key: Key('editPointRow_$i'),
                          padding: EdgeInsets.symmetric(
                            vertical: sizes.gapSmall / 2,
                          ),
                          child: Row(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              NumberedDot(number: i + 1),
                              SizedBox(width: sizes.gapSmall),
                              Expanded(
                                child: Column(
                                  crossAxisAlignment: CrossAxisAlignment.start,
                                  children: [
                                    Text(
                                      pts[i].name,
                                      style: theme.textTheme.titleMedium,
                                    ),
                                    if (i > 0)
                                      Text(
                                        _legLine(i),
                                        key: last
                                            ? const Key('legBearing')
                                            : null,
                                        style: theme.textTheme.bodyMedium,
                                      ),
                                  ],
                                ),
                              ),
                            ],
                          ),
                        );
                      },
                    ),
            ),
            SizedBox(height: sizes.gapSmall),
            _undo(context),
            SizedBox(height: sizes.gapSmall),
            Row(
              children: [
                OutlinedButton(
                  key: const Key('cancelEditButton'),
                  style: OutlinedButton.styleFrom(
                    minimumSize: Size(sizes.tapFloor, sizes.button),
                  ),
                  onPressed: widget.onCancel,
                  child: const Text('Cancel'),
                ),
                SizedBox(width: sizes.gapSmall),
                Expanded(
                  child: FilledButton(
                    key: const Key('doneButton'),
                    style: FilledButton.styleFrom(
                      minimumSize: Size(sizes.tapFloor, sizes.bigButton),
                      textStyle: theme.textTheme.headlineSmall,
                    ),
                    onPressed: pts.isEmpty ? null : widget.onDone,
                    child: const Text('Done'),
                  ),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

/// A free (both axes) drag that claims the gesture after the same distance
/// as the map's own axis-wise recognisers. A stock [PanGestureRecognizer]
/// needs twice that and so always loses to the map pan. Set
/// [gestureSettings] from the [MediaQuery], as the map does: a phone's own
/// touch slop is shorter than [kTouchSlop].
class PointDragRecognizer extends PanGestureRecognizer {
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
    return d != null &&
        l != null &&
        (l - d).distance > (deviceTouchSlop ?? kTouchSlop);
  }
}
