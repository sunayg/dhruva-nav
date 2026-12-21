// SPDX-License-Identifier: GPL-3.0-or-later

/// Latitude and longitude as text.
library;

String _dm(double v, String pos, String neg, int degDigits) {
  final minutes = (v.abs() * 60 * 100).round() / 100;
  var d = minutes ~/ 60;
  var m = minutes - d * 60;
  if (m >= 59.995) {
    d += 1;
    m = 0;
  }
  final dd = d.toString().padLeft(degDigits, '0');
  final mm = m.toStringAsFixed(2).padLeft(5, '0');
  return "$dd°$mm′ ${v < 0 ? neg : pos}";
}

/// Latitude as degrees and minutes: "18°55.20′ N".
String formatLat(double lat) => _dm(lat, 'N', 'S', 2);

/// Longitude as degrees and minutes: "072°49.80′ E".
String formatLon(double lon) => _dm(lon, 'E', 'W', 3);
