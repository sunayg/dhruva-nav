// SPDX-License-Identifier: GPL-3.0-or-later

/// Text for bearings and magnetic variation. A true bearing is shown as
/// is; a magnetic one only when the engine could work one out.
library;

import 'package:latlong2/latlong.dart' show Distance, LatLng, LengthUnit;

import '../engine/engine_api.dart';
import '../settings/ui_prefs.dart';

String _deg(double d) {
  final r = d.round() % 360;
  return '${r < 0 ? r + 360 : r}°';
}

/// A bearing in the chosen mode: "247°T", "251°M" or "247°T / 251°M".
/// A magnetic bearing the engine could not work out (`magDeg` null, as in
/// the blackout zone) shows as "—°M".
String bearingLabel(double trueDeg, double? magDeg, BearingMode mode) {
  final t = '${_deg(trueDeg)}T';
  final m = magDeg == null ? '—°M' : '${_deg(magDeg)}M';
  return switch (mode) {
    BearingMode.trueOnly => t,
    BearingMode.magnetic => m,
    BearingMode.both => '$t / $m',
  };
}

/// Distance in nautical miles and initial true bearing (0 to 360) from [a]
/// to [b], for read-outs only. No alarm or route logic uses these.
double rangeNm(LatLonDto a, LatLonDto b) =>
    const Distance().as(
      LengthUnit.Meter,
      LatLng(a.lat, a.lon),
      LatLng(b.lat, b.lon),
    ) /
    1852;

double trueBearingDeg(LatLonDto a, LatLonDto b) {
  final d = const Distance().bearing(
    LatLng(a.lat, a.lon),
    LatLng(b.lat, b.lon),
  );
  return (d % 360 + 360) % 360;
}

/// Variation as degrees and minutes with E or W: "1°12′ W".
String formatVariation(double varDeg) {
  final minutes = (varDeg.abs() * 60).round();
  final mm = (minutes % 60).toString().padLeft(2, '0');
  return '${minutes ~/ 60}°$mm′ ${varDeg < 0 ? 'W' : 'E'}';
}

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

const _months = [
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'May',
  'Jun',
  'Jul',
  'Aug',
  'Sep',
  'Oct',
  'Nov',
  'Dec',
];

/// The last day a model is valid, from its decimal year ("31 Dec 2029" for
/// 2030.0).
String validToText(double validToYear) {
  final year = validToYear.floor();
  final days = DateTime.utc(year + 1).difference(DateTime.utc(year)).inDays;
  final end = DateTime.utc(year)
      .add(Duration(days: ((validToYear - year) * days).round() - 1));
  return '${end.day} ${_months[end.month - 1]} ${end.year}';
}

/// The note to show beside a magnetic value, or null when none applies.
/// When several apply, the one that matters most for safety comes first:
/// blackout, out of date, wrong date, manual, caution.
///
/// [model] gives the dates of the model for the out-of-date note. Without
/// it the dates are worked out from a name like "WMM-2025" (five years
/// from the year in the name).
String? magneticNote(VariationDto v, {ModelInfoDto? model}) {
  if (v.zone == MagZoneDto.blackout && !v.manual) {
    return 'Compass unreliable near the magnetic pole';
  }
  if (v.expired) {
    final name = model?.name ?? v.modelName;
    final validTo =
        model?.validToYear ??
        switch (RegExp(r'(\d{4})').firstMatch(v.modelName)) {
          final m? => int.parse(m.group(1)!) + 5.0,
          _ => null,
        };
    final detail = validTo == null
        ? name
        : '$name, valid to ${validToText(validTo)}';
    return 'Magnetic model out of date ($detail). '
        'Add a newer WMM.COF in Settings.';
  }
  if (v.dateSuspect) {
    return 'Device date looks wrong — magnetic values may be off';
  }
  if (v.manual) return 'Manual variation';
  if (v.zone == MagZoneDto.caution) return '⚠ Compass may be unreliable here';
  return null;
}
