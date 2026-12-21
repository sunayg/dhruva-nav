// SPDX-License-Identifier: GPL-3.0-or-later

import '../engine/engine_api.dart';
import '../settings/ui_prefs.dart';
import '../widgets/bearing_text.dart';

/// One route leg for display: its bearing in the chosen mode and its
/// length. Range and true bearing come from the engine. The magnetic value
/// uses the variation at the leg's start point, also from the engine; null
/// there (blackout) shows as "—°M".
({String label, double distanceNm}) legInfo(
  EngineApi api,
  LatLonDto from,
  LatLonDto to,
  BearingMode mode,
) {
  final rb = api.rangeBearing(from, to);
  double? m;
  if (mode != BearingMode.trueOnly) {
    m = api.magneticBearing(from.lat, from.lon, rb.bearingDeg);
  }
  return (
    label: bearingLabel(rb.bearingDeg, m, mode),
    distanceNm: rb.distanceNm,
  );
}
