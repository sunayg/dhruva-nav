// SPDX-License-Identifier: GPL-3.0-or-later

/// The area picker (plan Task 21): a box a plugin asks for. The person draws
/// it on the chart (two corners to drag, as route points are) or types its
/// four edges. Latitude is ±90, longitude −180…180, and a box whose west is
/// above its east crosses 180°.
library;

import 'dart:math' as math;

import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../routes/route_edit_mode.dart' show PointDragRecognizer;
import '../theme.dart';
import '../widgets/position_text.dart';

/// A longitude brought into −180…180.
double wrapLon(double lon) {
  if (lon.abs() <= 180) return lon;
  return ((lon + 180) % 360 + 360) % 360 - 180;
}

/// [lon] moved by whole turns to within 180° of [near].
double lonNear(double lon, double near) =>
    lon + 360 * ((near - lon) / 360).round();

/// A number typed by a person: a comma may stand for the point. Null when it
/// is not a finite number.
double? parseDegrees(String s) {
  final v = double.tryParse(s.trim().replaceAll(',', '.'));
  return v != null && v.isFinite ? v : null;
}

/// What is wrong with these edges, in plain words, or null when they are
/// fine. West above east is fine: the box crosses 180°.
String? areaProblem(double south, double north, double west, double east) {
  if (south.abs() > 90 || north.abs() > 90) {
    return 'Latitude is from −90 to 90';
  }
  if (west.abs() > 180 || east.abs() > 180) {
    return 'Longitude is from −180 to 180';
  }
  if (south > north) return 'South must be below north';
  return null;
}

bool boxCrosses180(GeoBoxDto b) => b.west > b.east;

/// "18°30.00′ N to 19°00.00′ N, 072°30.00′ E to 073°00.00′ E".
String boxText(GeoBoxDto b) =>
    '${formatLat(b.south)} to ${formatLat(b.north)}, '
    '${formatLon(b.west)} to ${formatLon(b.east)}'
    '${boxCrosses180(b) ? ' (crosses 180°)' : ''}';

/// How big a box is, "90 × 120 nm": east to west at its middle latitude,
/// then north to south.
String boxSize(GeoBoxDto b) {
  final lon = (boxCrosses180(b) ? 360 : 0) + b.east - b.west;
  final mid = (b.south + b.north) / 2 * math.pi / 180;
  String nm(double v) => v < 10 ? v.toStringAsFixed(1) : '${v.round()}';
  return '${nm(lon * 60 * math.cos(mid))} × ${nm((b.north - b.south) * 60)} nm';
}

/// The box being drawn: two opposite corners. Longitudes are kept unwrapped
/// while drawing (179 and 181 are a box over the date line), and wrapped in
/// [box].
class AreaEdit extends ChangeNotifier {
  AreaEdit(LatLonDto a, LatLonDto b) : _a = a, _b = b;

  factory AreaEdit.fromBox(GeoBoxDto b) => AreaEdit(
    LatLonDto(lat: b.south, lon: b.west),
    LatLonDto(lat: b.north, lon: b.east < b.west ? b.east + 360 : b.east),
  );

  LatLonDto _a, _b;

  LatLonDto corner(int i) => i == 0 ? _a : _b;

  void moveCorner(int i, LatLonDto to) {
    final c = LatLonDto(lat: to.lat.clamp(-90.0, 90.0), lon: to.lon);
    if (i == 0) {
      _a = c;
    } else {
      _b = c;
    }
    notifyListeners();
  }

  GeoBoxDto get box {
    final lo = math.min(_a.lon, _b.lon), hi = math.max(_a.lon, _b.lon);
    final wide = hi - lo >= 360;
    return GeoBoxDto(
      south: math.min(_a.lat, _b.lat),
      north: math.max(_a.lat, _b.lat),
      west: wide ? -180 : wrapLon(lo),
      east: wide ? 180 : wrapLon(hi),
    );
  }
}

/// The box and its two corner handles, each a tap-floor-sized target that
/// drags like a route point.
class AreaEditLayer extends StatelessWidget {
  const AreaEditLayer({super.key, required this.edit});

  final AreaEdit edit;

  void _drag(MapCamera camera, int i, Offset by) {
    final c = edit.corner(i);
    // The corner as the screen has it, and the answer kept on its own turn
    // of the world: a drag over 180° must not flip the box the long way.
    final from = camera.latLngToScreenOffset(
      LatLng(c.lat, lonNear(c.lon, camera.center.longitude)),
    );
    final to = camera.screenOffsetToLatLng(from + by);
    edit.moveCorner(
      i,
      LatLonDto(lat: to.latitude, lon: lonNear(to.longitude, c.lon)),
    );
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final floor = DhruvaSizes.of(context).tapFloor;
    final camera = MapCamera.of(context);
    final gestures = MediaQuery.maybeGestureSettingsOf(context);
    return ListenableBuilder(
      listenable: edit,
      builder: (context, _) {
        final a = edit.corner(0), b = edit.corner(1);
        return Stack(
          children: [
            // Painted here: a PolygonLayer can't have longitudes past 180°.
            IgnorePointer(
              child: CustomPaint(
                size: Size.infinite,
                painter: _BoxPainter(camera, a, b, scheme.primary),
              ),
            ),
            MarkerLayer(
              markers: [
                for (var i = 0; i < 2; i++)
                  Marker(
                    point: LatLng(
                      edit.corner(i).lat,
                      wrapLon(edit.corner(i).lon),
                    ),
                    width: floor,
                    height: floor,
                    child: RawGestureDetector(
                      key: Key('areaCorner$i'),
                      behavior: HitTestBehavior.opaque,
                      gestures: {
                        PointDragRecognizer:
                            GestureRecognizerFactoryWithHandlers<
                              PointDragRecognizer
                            >(PointDragRecognizer.new, (r) {
                              r
                                ..gestureSettings = gestures
                                ..onUpdate = (d) => _drag(camera, i, d.delta);
                            }),
                      },
                      child: Center(
                        child: Container(
                          width: floor * 0.6,
                          height: floor * 0.6,
                          decoration: BoxDecoration(
                            color: scheme.surface,
                            border: Border.all(color: scheme.primary, width: 3),
                          ),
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
}

/// The box between two corners, on the turn of the world nearest the screen.
class _BoxPainter extends CustomPainter {
  _BoxPainter(this.camera, this.a, this.b, this.colour);

  final MapCamera camera;
  final LatLonDto a, b;
  final Color colour;

  @override
  void paint(Canvas canvas, Size size) {
    final middle = (a.lon + b.lon) / 2;
    final turn = lonNear(middle, camera.center.longitude) - middle;
    Offset at(double lat, double lon) =>
        camera.latLngToScreenOffset(LatLng(lat, lon + turn));
    final path = Path()
      ..addPolygon([
        at(a.lat, a.lon),
        at(a.lat, b.lon),
        at(b.lat, b.lon),
        at(b.lat, a.lon),
      ], true);
    canvas.drawPath(path, Paint()..color = colour.withValues(alpha: 0.2));
    canvas.drawPath(
      path,
      Paint()
        ..color = colour
        ..style = PaintingStyle.stroke
        ..strokeWidth = 3,
    );
  }

  @override
  bool shouldRepaint(_BoxPainter old) =>
      old.camera != camera || old.a != a || old.b != b || old.colour != colour;
}

/// The bar at the bottom while the box is drawn: Cancel, the corners, Done.
class AreaEditBar extends StatelessWidget {
  const AreaEditBar({
    super.key,
    required this.edit,
    required this.onDone,
    required this.onCancel,
  });

  final AreaEdit edit;
  final VoidCallback onDone;
  final VoidCallback onCancel;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    return ListenableBuilder(
      listenable: edit,
      builder: (context, _) => Material(
        color: theme.scaffoldBackgroundColor,
        child: SafeArea(
          top: false,
          child: Padding(
            padding: EdgeInsets.all(sizes.gap),
            child: Row(
              children: [
                OutlinedButton(
                  key: const Key('areaCancelButton'),
                  style: OutlinedButton.styleFrom(
                    minimumSize: Size(sizes.buttonMinWidth, sizes.button),
                  ),
                  onPressed: onCancel,
                  child: const Text('Cancel'),
                ),
                Expanded(
                  child: Padding(
                    padding: EdgeInsets.symmetric(horizontal: sizes.gapSmall),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Text(
                          'Drag the two corners',
                          textAlign: TextAlign.center,
                          style: theme.textTheme.titleMedium,
                        ),
                        Text(
                          boxText(edit.box),
                          key: const Key('areaEditCorners'),
                          textAlign: TextAlign.center,
                          style: theme.textTheme.bodySmall,
                        ),
                      ],
                    ),
                  ),
                ),
                FilledButton(
                  key: const Key('areaDoneButton'),
                  style: FilledButton.styleFrom(
                    minimumSize: Size(sizes.buttonMinWidth, sizes.bigButton),
                  ),
                  onPressed: onDone,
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

/// The area node of a panel: the box as words, "Draw on chart" when the
/// chart can be drawn on, and the four edges to type.
class AreaNode extends StatefulWidget {
  const AreaNode({
    super.key,
    required this.id,
    required this.label,
    required this.area,
    required this.pick,
    required this.set,
    this.enabled = true,
  });

  final String id;
  final String label;
  final GeoBoxDto? area;

  /// Draw on the chart, starting from the given box; null: not possible
  /// here.
  final Future<GeoBoxDto?> Function(GeoBoxDto? initial)? pick;

  /// The person chose this box.
  final void Function(GeoBoxDto box) set;

  /// False: greyed out by the plugin.
  final bool enabled;

  @override
  State<AreaNode> createState() => _AreaNodeState();
}

class _AreaNodeState extends State<AreaNode> {
  bool _typing = false;
  String? _error;
  final _south = TextEditingController();
  final _north = TextEditingController();
  final _west = TextEditingController();
  final _east = TextEditingController();

  @override
  void dispose() {
    for (final c in [_south, _north, _west, _east]) {
      c.dispose();
    }
    super.dispose();
  }

  static String _plain(double v) =>
      v == v.roundToDouble() ? '${v.round()}' : '$v';

  void _open() {
    final a = widget.area;
    if (!_typing && a != null) {
      _south.text = _plain(a.south);
      _north.text = _plain(a.north);
      _west.text = _plain(a.west);
      _east.text = _plain(a.east);
    }
    setState(() => _typing = true);
  }

  void _apply() {
    final s = parseDegrees(_south.text), n = parseDegrees(_north.text);
    final w = parseDegrees(_west.text), e = parseDegrees(_east.text);
    if (s == null || n == null || w == null || e == null) {
      setState(() => _error = 'Type all four as numbers, like 50.5 or -3.25');
      return;
    }
    final problem = areaProblem(s, n, w, e);
    if (problem != null) {
      setState(() => _error = problem);
      return;
    }
    setState(() {
      _error = null;
      _typing = false;
    });
    widget.set(GeoBoxDto(south: s, west: w, north: n, east: e));
  }

  Future<void> _draw() async {
    final pick = widget.pick;
    if (pick == null) return;
    final box = await pick(widget.area);
    if (box != null) widget.set(box);
  }

  Widget _field(String label, TextEditingController c, String keySuffix) =>
      SizedBox(
        width: DhruvaSizes.of(context).tile * 2.2,
        child: TextField(
          key: Key('area${keySuffix}_${widget.id}'),
          controller: c,
          keyboardType: const TextInputType.numberWithOptions(
            decimal: true,
            signed: true,
          ),
          textInputAction: TextInputAction.next,
          decoration: InputDecoration(labelText: label, suffixText: '°'),
        ),
      );

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final a = widget.area;
    final button = Size(sizes.buttonMinWidth, sizes.smallButton);
    return Padding(
      padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(widget.label, style: sizes.rowDetail(theme.textTheme)),
          Text(
            a == null ? 'Not set' : boxText(a),
            key: Key('areaBox_${widget.id}'),
            style: theme.textTheme.titleMedium?.copyWith(
              fontWeight: FontWeight.w800,
            ),
          ),
          SizedBox(height: sizes.gapSmall),
          Wrap(
            spacing: sizes.gap,
            runSpacing: sizes.gapSmall,
            children: [
              if (widget.pick != null)
                OutlinedButton(
                  key: Key('areaDraw_${widget.id}'),
                  style: OutlinedButton.styleFrom(minimumSize: button),
                  onPressed: widget.enabled ? _draw : null,
                  child: const Text('Draw on chart'),
                ),
              OutlinedButton(
                key: Key('areaTypeButton_${widget.id}'),
                style: OutlinedButton.styleFrom(minimumSize: button),
                onPressed: widget.enabled ? _open : null,
                child: const Text('Type corners'),
              ),
            ],
          ),
          if (_typing && widget.enabled) ...[
            SizedBox(height: sizes.gapSmall),
            Wrap(
              spacing: sizes.gap,
              runSpacing: sizes.gapSmall,
              children: [
                _field('South', _south, 'South'),
                _field('North', _north, 'North'),
                _field('West', _west, 'West'),
                _field('East', _east, 'East'),
              ],
            ),
            if (_error != null)
              Padding(
                padding: EdgeInsets.only(top: sizes.gapSmall),
                child: Text(
                  _error!,
                  key: Key('areaError_${widget.id}'),
                  style: theme.textTheme.bodyMedium?.copyWith(
                    color: theme.extension<DhruvaColors>()!.warning,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
            Padding(
              padding: EdgeInsets.only(top: sizes.gapSmall),
              child: FilledButton(
                key: Key('areaApply_${widget.id}'),
                style: FilledButton.styleFrom(minimumSize: button),
                onPressed: _apply,
                child: const Text('Set area'),
              ),
            ),
          ],
        ],
      ),
    );
  }
}
