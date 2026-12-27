// SPDX-License-Identifier: GPL-3.0-or-later

import '../engine/engine_api.dart';

/// The smallest box round [points]. Longitude takes the shorter way round:
/// a box over the date line has west > east (the chart fits it that way).
/// Needs at least one point.
BoundsDto boundsOfPoints(Iterable<LatLonDto> points) {
  var south = double.infinity, north = -double.infinity;
  final lons = <double>[];
  for (final p in points) {
    if (p.lat < south) south = p.lat;
    if (p.lat > north) north = p.lat;
    lons.add(p.lon);
  }
  lons.sort();
  // The box leaves out the widest empty gap between neighbours on the circle.
  var gap = lons.first + 360 - lons.last;
  var west = lons.first, east = lons.last;
  for (var i = 0; i + 1 < lons.length; i++) {
    final g = lons[i + 1] - lons[i];
    if (g > gap) {
      gap = g;
      west = lons[i + 1];
      east = lons[i];
    }
  }
  return BoundsDto(south: south, west: west, north: north, east: east);
}
