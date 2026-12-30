// SPDX-License-Identifier: GPL-3.0-or-later

/// A dotted line round what each plugin draws from a field, so the edge of
/// the data is never taken for calm.
library;

import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import 'time_bar.dart';

/// Whether [lat], [lon] is in [box]. [lon] may be from a wrapped map.
bool boxHolds(GeoBoxDto box, double lat, double lon) {
  final l = (lon + 180) % 360 - 180;
  return lat >= box.south &&
      lat <= box.north &&
      (l >= box.west && l <= box.east || l == -180 && box.east >= 180);
}

/// The sides of a box as lines. A side on the date line is left out: a box
/// that reaches it goes on at the other side.
List<List<LatLng>> boxSides(GeoBoxDto b) {
  final sw = LatLng(b.south, b.west), se = LatLng(b.south, b.east);
  final nw = LatLng(b.north, b.west), ne = LatLng(b.north, b.east);
  return [
    [sw, se],
    [nw, ne],
    if (b.west > -180) [sw, nw],
    if (b.east < 180) [se, ne],
  ];
}

class FieldEdge extends StatelessWidget {
  const FieldEdge({super.key, required this.api, required this.controller});

  final EngineApi api;
  final ChartTimeController controller;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: controller,
    builder: (context, _) {
      final sizes = DhruvaSizes.of(context);
      final color = Theme.of(context).colorScheme.primary;
      final plugins = {
        for (final f in controller.fields)
          if (f.on_) f.plugin,
      };
      final lines = [
        for (final p in plugins)
          for (final box in api.shownAreas(p))
            for (final side in boxSides(box))
              Polyline(
                points: side,
                strokeWidth: sizes.outlineWidth / 2,
                color: color,
                pattern: const StrokePattern.dotted(),
              ),
      ];
      if (lines.isEmpty) return const SizedBox.shrink();
      return PolylineLayer(key: const Key('fieldEdge'), polylines: lines);
    },
  );
}
