// SPDX-License-Identifier: GPL-3.0-or-later

/// The ring and dot on the spot a sheet is about.
library;

import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';

/// A tapped spot. Each tap makes its own, so an older sheet closing cannot
/// take a newer marker away.
class TapSpot {
  TapSpot(this.at, {this.ringed = true});
  final LatLng at;

  /// Whether the chart draws the ring here.
  final bool ringed;

  /// The chart stopped following the boat to uncover this spot.
  bool wasFollowing = false;

  /// The chart was moved by hand since: it is not moved to show this again.
  bool moved = false;
}

/// A ring with a dot, in the ink of the wind barbs over their outline, so it
/// shows on any layer in every colour mode.
class TapMarker extends StatelessWidget {
  const TapMarker({super.key, required this.api, required this.mode});

  final EngineApi api;
  final ColourModeDto mode;

  static double sizeOf(DhruvaSizes sizes) => sizes.tapFloor;

  /// The marks' ink and outline, after the plugin palette's 16 (RGBA each).
  static const _ink = 16, _outline = 17;

  @override
  Widget build(BuildContext context) {
    final palette = api.fieldPalette(mode);
    Color colour(int i) => Color.fromARGB(
      palette[i * 4 + 3],
      palette[i * 4],
      palette[i * 4 + 1],
      palette[i * 4 + 2],
    );
    return IgnorePointer(
      child: CustomPaint(
        painter: _Ring(
          colour(_ink),
          colour(_outline),
          DhruvaSizes.of(context).outlineWidth,
        ),
      ),
    );
  }
}

class _Ring extends CustomPainter {
  const _Ring(this.ink, this.outline, this.width);

  final Color ink;
  final Color outline;
  final double width;

  @override
  void paint(Canvas canvas, Size size) {
    final centre = size.center(Offset.zero);
    final radius = size.shortestSide / 2 - width;
    final ring = Paint()..style = PaintingStyle.stroke;
    canvas
      ..drawCircle(
        centre,
        radius,
        ring
          ..color = outline
          ..strokeWidth = width * 2,
      )
      ..drawCircle(
        centre,
        radius,
        ring
          ..color = ink
          ..strokeWidth = width,
      )
      ..drawCircle(centre, width * 2, Paint()..color = outline)
      ..drawCircle(centre, width, Paint()..color = ink);
  }

  @override
  bool shouldRepaint(_Ring old) =>
      old.ink != ink || old.outline != outline || old.width != width;
}
