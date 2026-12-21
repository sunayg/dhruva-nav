// SPDX-License-Identifier: GPL-3.0-or-later

/// Text for bearings and magnetic variation. A true bearing is shown as
/// is; a magnetic one only when the engine could work one out.
library;

import '../engine/engine_api.dart';
import '../settings/ui_prefs.dart';

String _deg(double d) {
  final r = d.round() % 360;
  return '${(r < 0 ? r + 360 : r).toString().padLeft(3, '0')}°';
}

/// A bearing in the chosen mode: "247°T", "251°M" or "247°T / 251°M",
/// always three digits ("045°T").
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

/// Variation as degrees and minutes with E or W: "1°12′ W".
String formatVariation(double varDeg) {
  final minutes = (varDeg.abs() * 60).round();
  final mm = (minutes % 60).toString().padLeft(2, '0');
  return '${minutes ~/ 60}°$mm′ ${varDeg < 0 ? 'W' : 'E'}';
}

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
