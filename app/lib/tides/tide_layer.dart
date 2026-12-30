// SPDX-License-Identifier: GPL-3.0-or-later

/// Tide and current station markers on the chart. The layer reads only the
/// controller's `enabled` (the Tides preference) and its stations, so the
/// switch can live anywhere.
library;

import 'dart:math' as math;

import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart' hide Path;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import 'tide_prefs.dart';
import 'tide_refresh.dart';

/// Speed text under a current marker shows from this map zoom.
const tideSpeedTextZoom = 12.0;

/// From this map zoom up, markers are full size and thinned by their tap box
/// only. Zoomed out below it they get smaller and fewer.
const tideFullZoom = 12.0;

/// How many zoom levels below [tideFullZoom] they keep shrinking.
const tideShrinkZooms = 3.0;

/// How much of its size a painted marker loses when fully shrunk. The tap
/// box does not shrink.
const tideShrink = 0.45;

/// Fully shrunk, markers are kept this much further apart: 1 is twice as far.
const tideExtraGap = 1.0;

const _ftPerM = 1 / 0.3048;

/// "1.23 m" or "4.0 ft".
String formatHeight(double m, HeightUnit u) => switch (u) {
  HeightUnit.metres => '${m.toStringAsFixed(2)} m',
  HeightUnit.feet => '${(m * _ftPerM).toStringAsFixed(1)} ft',
};

/// What a height in metres is multiplied by for [u] (the height scale).
double heightFactor(HeightUnit u) => u == HeightUnit.feet ? _ftPerM : 1;

/// Drops every station closer than [minPx] (on screen) to one already kept;
/// the earlier station in the list wins.
List<TideStationStateDto> thinStations(
  List<TideStationStateDto> stations,
  Offset Function(double lat, double lon) toScreen,
  double minPx,
) {
  final kept = <TideStationStateDto>[];
  final at = <Offset>[];
  for (final s in stations) {
    final p = toScreen(s.info.lat, s.info.lon);
    var clear = true;
    for (final q in at) {
      if ((p - q).distance < minPx) {
        clear = false;
        break;
      }
    }
    if (clear) {
      kept.add(s);
      at.add(p);
    }
  }
  return kept;
}

class TideStationsLayer extends StatelessWidget {
  const TideStationsLayer({
    super.key,
    required this.controller,
    required this.onTap,
  });

  final TideStationsController controller;

  /// Called with the station id when a marker is tapped.
  final ValueChanged<String> onTap;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: controller,
    builder: (context, _) {
      final camera = MapCamera.of(context);
      if (!controller.enabled || camera.zoom < tideMinZoom) {
        return const SizedBox.shrink();
      }
      final sizes = DhruvaSizes.of(context);
      // 0 from tideFullZoom up, 1 when fully zoomed out.
      final out = ((tideFullZoom - camera.zoom) / tideShrinkZooms).clamp(
        0.0,
        1.0,
      );
      final shown = thinStations(
        controller.stations,
        (lat, lon) => camera.latLngToScreenOffset(LatLng(lat, lon)),
        sizes.tideMarker * (1 + tideExtraGap * out),
      );
      return MarkerLayer(
        markers: [
          for (final s in shown)
            Marker(
              point: LatLng(s.info.lat, s.info.lon),
              width: sizes.tideMarker,
              height: sizes.tideMarker,
              child: _TideMarker(
                station: s,
                paintedSize: sizes.tideMarker * (1 - tideShrink * out),
                showSpeed: camera.zoom >= tideSpeedTextZoom,
                onTap: () => onTap(s.info.id),
              ),
            ),
        ],
      );
    },
  );
}

class _TideMarker extends StatelessWidget {
  const _TideMarker({
    required this.station,
    required this.paintedSize,
    required this.showSpeed,
    required this.onTap,
  });

  final TideStationStateDto station;

  /// The side of the painted marker, centred in the tap box.
  final double paintedSize;
  final bool showSpeed;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    final s = station;
    final isCurrent = s.info.kind == TideStationKindDto.current;
    return GestureDetector(
      key: Key('tide_${s.info.id}'),
      behavior: HitTestBehavior.opaque,
      onTap: onTap,
      child: Stack(
        clipBehavior: Clip.none,
        alignment: Alignment.center,
        children: [
          Positioned.fill(
            child: Center(
              child: SizedBox.square(
                dimension: paintedSize,
                child: CustomPaint(
                  painter: TideMarkerPainter(station: s, colors: colors),
                ),
              ),
            ),
          ),
          if (isCurrent &&
              showSpeed &&
              !s.slack &&
              s.error == null &&
              s.value.isFinite)
            Positioned(
              top: DhruvaSizes.of(context).tideMarker,
              left: 0,
              right: 0,
              child: Center(
                child: Text(
                  '${s.value.abs().toStringAsFixed(1)} kn',
                  key: Key('tide_speed_${s.info.id}'),
                  maxLines: 1,
                  style: Theme.of(context).textTheme.labelLarge?.copyWith(
                    color: colors.currentMarker,
                    fontWeight: FontWeight.w700,
                    backgroundColor: colors.panel,
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

/// Draws one marker: a tide as a bar filled to its level with an up or down
/// mark; a current as an arrow along its direction, longer when faster, or
/// a dot at slack or with no direction.
class TideMarkerPainter extends CustomPainter {
  TideMarkerPainter({required this.station, required this.colors});

  final TideStationStateDto station;
  final DhruvaColors colors;

  bool get _isCurrent => station.info.kind == TideStationKindDto.current;

  Color get _fill => _isCurrent ? colors.currentMarker : colors.tideMarker;
  Color get _outline => colors.tideMarkerOutline;

  /// Every colour this painter uses: paint() takes its colours from the
  /// same two getters (for the Night check).
  List<Color> get colours => [_fill, _outline];

  /// The station could not be predicted: a dot, whatever its kind.
  bool get hasError => station.error != null;

  /// A current is drawn as a dot at slack or when direction or speed is
  /// missing or not a number.
  bool get drawsDot {
    final dir = station.directionDeg;
    return hasError ||
        station.slack ||
        dir == null ||
        dir.isNaN ||
        station.value.isNaN;
  }

  /// A level fraction safe to draw: NaN is empty, the rest clamped.
  static double safeLevel(double raw) => raw.isNaN ? 0.0 : raw.clamp(0.0, 1.0);

  /// Arrow length as a fraction of the half box: log scale, capped.
  static double arrowFraction(double speedKn) {
    if (speedKn.isNaN) return 0.35;
    final f = math.log(1 + speedKn.abs()) / math.log(1 + 5);
    return f.clamp(0.35, 1.0);
  }

  @override
  void paint(Canvas canvas, Size size) {
    final c = size.center(Offset.zero);
    final unit = size.shortestSide;
    final outline = Paint()
      ..color = _outline
      ..style = PaintingStyle.stroke
      ..strokeWidth = unit * 0.14
      ..strokeJoin = StrokeJoin.round
      ..strokeCap = StrokeCap.round;
    if (hasError) {
      _paintDot(canvas, c, unit, outline);
    } else if (_isCurrent) {
      _paintCurrent(canvas, c, unit, outline);
    } else {
      _paintTide(canvas, c, unit, outline);
    }
  }

  void _paintTide(Canvas canvas, Offset c, double unit, Paint outline) {
    final fill = Paint()..color = _fill;
    final w = unit * 0.28;
    final h = unit * 0.62;
    final bar = Rect.fromCenter(center: c, width: w, height: h);
    canvas.drawRect(bar, outline);
    final level = safeLevel(station.levelFraction);
    canvas.drawRect(
      Rect.fromLTRB(bar.left, bar.bottom - h * level, bar.right, bar.bottom),
      fill,
    );
    canvas.drawRect(
      bar,
      Paint()
        ..color = _fill
        ..style = PaintingStyle.stroke
        ..strokeWidth = unit * 0.05,
    );
    // Up or down mark beside the bar.
    final x = bar.right + unit * 0.12;
    final dir = station.rising ? -1.0 : 1.0;
    final tip = Offset(x + unit * 0.09, c.dy + dir * unit * 0.14);
    final tri = Path()
      ..moveTo(tip.dx, tip.dy)
      ..lineTo(x, c.dy - dir * unit * 0.1)
      ..lineTo(x + unit * 0.18, c.dy - dir * unit * 0.1)
      ..close();
    canvas.drawPath(tri, outline);
    canvas.drawPath(tri, fill);
  }

  void _paintDot(Canvas canvas, Offset c, double unit, Paint outline) {
    canvas.drawCircle(c, unit * 0.14, outline);
    canvas.drawCircle(c, unit * 0.14, Paint()..color = _fill);
  }

  void _paintCurrent(Canvas canvas, Offset c, double unit, Paint outline) {
    final dir = station.directionDeg;
    if (drawsDot || dir == null) {
      _paintDot(canvas, c, unit, outline);
      return;
    }
    final a = dir * math.pi / 180;
    final d = Offset(math.sin(a), -math.cos(a));
    final half = unit * 0.45 * arrowFraction(station.value);
    final tip = c + d * half;
    final tail = c - d * half;
    final side = Offset(-d.dy, d.dx);
    final head = unit * 0.22;
    final path = Path()
      ..moveTo(tail.dx, tail.dy)
      ..lineTo(tip.dx, tip.dy)
      ..moveTo(tip.dx, tip.dy)
      ..lineTo(
        (tip - d * head + side * head * 0.6).dx,
        (tip - d * head + side * head * 0.6).dy,
      )
      ..moveTo(tip.dx, tip.dy)
      ..lineTo(
        (tip - d * head - side * head * 0.6).dx,
        (tip - d * head - side * head * 0.6).dy,
      );
    canvas.drawPath(path, outline..strokeWidth = unit * 0.2);
    canvas.drawPath(
      path,
      Paint()
        ..color = _fill
        ..style = PaintingStyle.stroke
        ..strokeWidth = unit * 0.08
        ..strokeCap = StrokeCap.round,
    );
  }

  @override
  bool shouldRepaint(TideMarkerPainter old) =>
      old.station != station || old.colors != colors;
}
