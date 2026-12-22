// SPDX-License-Identifier: GPL-3.0-or-later

/// Where the chart is looking: the last viewed place, kept across
/// launches, and the places the chart and the simulator start from.
library;

import 'dart:math' as math;

/// A chart centre and zoom. Web Mercator, so the latitude stops at 85.05°.
class ChartView {
  const ChartView(this.lat, this.lon, this.zoom);

  final double lat;
  final double lon;
  final double zoom;

  static const minZoom = 2.0;
  static const maxZoom = 20.0;
  static const maxLat = 85.05;

  /// The first run: the whole world, centred on the Gulf of Guinea (open
  /// sea, so a simulator started here is afloat).
  static const world = ChartView(0, 0, minZoom);

  /// The saved text, `lat,lon,zoom`.
  String encode() => '$lat,$lon,$zoom';

  /// The view saved as [text]; null for anything missing, malformed or out
  /// of range. Never throws.
  static ChartView? parse(String? text) {
    if (text == null) return null;
    final parts = text.trim().split(',');
    if (parts.length != 3) return null;
    final v = [for (final p in parts) double.tryParse(p.trim())];
    if (v.any((n) => n == null || !n.isFinite)) return null;
    final lat = v[0]!, lon = v[1]!, zoom = v[2]!;
    if (lat.abs() > maxLat || lon.abs() > 180) return null;
    if (zoom < minZoom || zoom > maxZoom) return null;
    return ChartView(lat, lon, zoom);
  }

  @override
  bool operator ==(Object other) =>
      other is ChartView &&
      other.lat == lat &&
      other.lon == lon &&
      other.zoom == zoom;

  @override
  int get hashCode => Object.hash(lat, lon, zoom);

  @override
  String toString() => 'ChartView($lat, $lon, z$zoom)';
}

/// Where `DHRUVA_SIM` starts the simulator, or null when it was not
/// asked for. `1` (or `true`) starts at the chart's centre: the last
/// viewed place, else the world view's centre. `lat,lon` starts there.
/// Anything else is not a request.
({double lat, double lon})? simStartFromSwitch(
  String? value,
  ChartView? lastView,
) {
  final v = value?.trim();
  if (v == null || v.isEmpty) return null;
  if (v == '1' || v == 'true') {
    final at = lastView ?? ChartView.world;
    return (lat: at.lat, lon: at.lon);
  }
  final parts = v.split(',');
  if (parts.length != 2) return null;
  final lat = double.tryParse(parts[0].trim());
  final lon = double.tryParse(parts[1].trim());
  if (lat == null || lon == null) return null;
  if (!lat.isFinite || !lon.isFinite) return null;
  if (math.max(lat.abs() - 90, lon.abs() - 180) > 0) return null;
  return (lat: lat, lon: lon);
}
