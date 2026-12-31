// SPDX-License-Identifier: GPL-3.0-or-later

/// Latitude and longitude as text.
library;

import 'dart:math' as math;

String _dm(double v, String pos, String neg, int degDigits, int decimals) {
  final scale = math.pow(10, decimals);
  final minutes = (v.abs() * 60 * scale).round() / scale;
  var d = minutes ~/ 60;
  var m = minutes - d * 60;
  if (m >= 60 - 0.5 / scale) {
    d += 1;
    m = 0;
  }
  final dd = d.toString().padLeft(degDigits, '0');
  // Two digits of minutes, then the point and the decimals if any.
  final width = decimals == 0 ? 2 : 3 + decimals;
  final mm = m.toStringAsFixed(decimals).padLeft(width, '0');
  return "$dd°$mm′ ${v < 0 ? neg : pos}";
}

/// Latitude as degrees and minutes: "18°55.20′ N". [decimals] is the
/// number of decimals of a minute (3 for a MOB mark: "12°34.567′ N").
String formatLat(double lat, {int decimals = 2}) =>
    _dm(lat, 'N', 'S', 2, decimals);

/// Longitude as degrees and minutes: "072°49.80′ E".
String formatLon(double lon, {int decimals = 2}) =>
    _dm(lon, 'E', 'W', 3, decimals);

/// Both on a line, "18°55.20′ N 072°49.80′ E": it wraps only between
/// latitude and longitude, never inside one, so no letter stands alone.
String positionText(double lat, double lon) {
  String whole(String s) => s.replaceAll(' ', '\u00a0');
  return '${whole(formatLat(lat))} ${whole(formatLon(lon))}';
}

/// The local time of [ms] (UTC milliseconds) as "14:32": when the last
/// position came, for one that is old.
String formatFixTime(int ms) {
  final t = DateTime.fromMillisecondsSinceEpoch(ms);
  String two(int n) => n.toString().padLeft(2, '0');
  return '${two(t.hour)}:${two(t.minute)}';
}
