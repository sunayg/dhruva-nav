// SPDX-License-Identifier: GPL-3.0-or-later

/// How the weather fields are written for a sailor: wind and current in
/// knots, pressure in hPa, waves in the user's height unit, rain in mm/h,
/// directions in degrees true, times in the user's zone. The engine sends SI
/// numbers; this is only text.
library;

import 'dart:math' as math;

import '../engine/engine_api.dart';
import '../tides/tide_prefs.dart';
import 'panel_units.dart';

/// One knot in m/s.
const double knotMps = 1852 / 3600;

const double _feetPerMetre = 3.28084;

const _days = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];

String _two(int v) => v.toString().padLeft(2, '0');

/// "Wed 02:00" in the user's zone ("Wed 02:00 UTC" when they chose UTC).
String dayTime(int utcMs, PanelUnits units) {
  if (!PanelUnits.canShow(utcMs)) return PanelUnits.noTime;
  final t = DateTime.fromMillisecondsSinceEpoch(utcMs, isUtc: true);
  final s = t.add(units.offsetAt(t));
  return '${_days[s.weekday - 1]} ${_two(s.hour)}:${_two(s.minute)}'
      '${units.utc ? ' UTC' : ''}';
}

/// The zone's midnights between [fromMs] and [toMs], UTC milliseconds, with
/// the weekday of each: the day ticks of the time bar.
List<(int, String)> dayTicks(int fromMs, int toMs, PanelUnits units) {
  if (!PanelUnits.canShow(fromMs) || !PanelUnits.canShow(toMs)) return const [];
  if (toMs <= fromMs || toMs - fromMs > 400 * 86400000) return const [];
  final first = DateTime.fromMillisecondsSinceEpoch(fromMs, isUtc: true);
  final local = first.add(units.offsetAt(first));
  var day = DateTime.utc(local.year, local.month, local.day);
  final out = <(int, String)>[];
  for (var i = 0; i < 400; i++) {
    day = DateTime.utc(day.year, day.month, day.day + 1);
    // The zone's midnight as UTC: take its offset off (at that moment).
    final guess = day.subtract(units.offsetAt(day));
    final ms = guess.millisecondsSinceEpoch;
    if (ms > toMs) break;
    if (ms > fromMs) out.add((ms, _days[day.weekday - 1]));
  }
  return out;
}

/// "+12 h" or "-3 h": whole hours from now.
String hoursFromNow(int chartMs, int nowMs) {
  final h = ((chartMs - nowMs) / 3600000).round();
  return '${h < 0 ? '-' : '+'}${h.abs()} h';
}

/// The model in a source text: "GFS 0.25° · NOAA" is "GFS 0.25°".
String modelOf(String source) {
  final m = source.split(' · ').first.trim();
  return m.isEmpty ? source : m;
}

/// "06Z": the run's hour, UTC.
String runText(int runMs) {
  if (!PanelUnits.canShow(runMs)) return PanelUnits.noTime;
  final t = DateTime.fromMillisecondsSinceEpoch(runMs, isUtc: true);
  return '${_two(t.hour)}Z';
}

/// "9 h ago", "30 h ago"; "just now" under an hour.
String ageText(int runMs, int nowMs) {
  final h = ((nowMs - runMs) / 3600000).floor();
  if (h < 1) return 'just now';
  return '$h h ago';
}

/// Does [t] fall within the steps of a field? (Outside, nothing is drawn.)
/// The chart time moves while the layer list is read less often, so this is
/// worked out here, not taken from the last read.
bool fieldInRange(FieldLayerDto l, int t) {
  final v = l.validTimes.inner;
  return v.isNotEmpty && t >= v.first && t <= v.last;
}

/// How many hours [t] is from the nearest step of a field.
double hoursFromNearestStep(FieldLayerDto l, int t) {
  var best = double.infinity;
  for (final s in l.validTimes.inner) {
    best = math.min(best, (s - t).abs() / 3600000);
  }
  return best;
}

/// The most hours a run may be old before the row says so.
const int staleRunHours = 24;

/// The most hours the chart time may be from any step.
const int farFromStepHours = 3;

/// What a quantity is called in a row.
String quantityName(FieldQuantityDto q) => switch (q) {
  FieldQuantityDto.wind => 'Wind',
  FieldQuantityDto.gust => 'Gust',
  FieldQuantityDto.pressure => 'Pressure',
  FieldQuantityDto.waveHeight => 'Wave height',
  FieldQuantityDto.waveDirection => 'Wave direction',
  FieldQuantityDto.wavePeriod => 'Wave period',
  FieldQuantityDto.rain => 'Rain',
  FieldQuantityDto.current => 'Current',
  FieldQuantityDto.other => 'Other',
};

String lookName(FieldLookDto l) => switch (l) {
  FieldLookDto.barbs => 'Barbs',
  FieldLookDto.arrows => 'Arrows',
  FieldLookDto.isolines => 'Lines',
  FieldLookDto.isolinesFine => 'Fine lines',
  FieldLookDto.shading => 'Shading',
  FieldLookDto.numbers => 'Numbers',
};

/// The unit a shaded layer's legend is in.
String legendUnit(FieldQuantityDto q, HeightUnit height) => switch (q) {
  FieldQuantityDto.wind ||
  FieldQuantityDto.gust ||
  FieldQuantityDto.current => 'kn',
  FieldQuantityDto.pressure => 'hPa',
  FieldQuantityDto.waveHeight => height == HeightUnit.feet ? 'ft' : 'm',
  FieldQuantityDto.rain => 'mm/h',
  _ => '',
};

/// A legend step's start in the legend's unit (wave heights follow the
/// user's height unit).
double legendValue(FieldQuantityDto q, double lo, HeightUnit height) =>
    q == FieldQuantityDto.waveHeight && height == HeightUnit.feet
    ? lo * _feetPerMetre
    : lo;

/// "0", "0.5", "1", "12": no more digits than the number needs.
String plainNumber(double v) {
  final r = (v * 10).round() / 10;
  return r == r.roundToDouble() ? r.round().toString() : r.toString();
}

String _deg(double d) {
  final r = ((d % 360) + 360) % 360;
  var n = r.round() % 360;
  if (n == 0 && r > 0) n = 360;
  return '${n.toString().padLeft(3, '0')}°';
}

double _speedKn(WeatherValueDto v) =>
    math.sqrt(v.a * v.a + v.b * v.b) / knotMps;

/// The direction a vector points to, degrees true.
double _towardDeg(double u, double v) => math.atan2(u, v) * 180 / math.pi;

/// The direction the wind comes from, degrees true.
double _fromDeg(double u, double v) => _towardDeg(-u, -v);

/// One line of "Weather here".
class WeatherLine {
  const WeatherLine(this.label, this.value);
  final String label;
  final String value;
}

/// What the lines of "Weather here" and the last line say.
class WeatherBlock {
  const WeatherBlock(this.lines, this.footers);
  final List<WeatherLine> lines;

  /// "GFS 0.25°, run 06Z, +8 h · Wed 02:00", one for each model read.
  final List<String> footers;
  bool get isEmpty => lines.isEmpty;
}

String _offsetH(double h) {
  final s = plainNumber(h.abs());
  return '${h < 0 ? '-' : '+'}$s h';
}

/// The lines for [values] (the engine's order: wind, gust, pressure, waves,
/// rain, current). Waves are one line: height, where from, period. With two
/// models for one thing, each gets its line, with the model in brackets.
WeatherBlock weatherBlock(List<WeatherValueDto> values, PanelUnits units) {
  // (kind, source) in first-seen order.
  final order = <(String, String)>[];
  final byKey = <(String, String), List<WeatherValueDto>>{};
  String kindOf(FieldQuantityDto q) => switch (q) {
    FieldQuantityDto.wind => 'Wind',
    FieldQuantityDto.gust => 'Gust',
    FieldQuantityDto.pressure => 'Pressure',
    FieldQuantityDto.waveHeight ||
    FieldQuantityDto.waveDirection ||
    FieldQuantityDto.wavePeriod => 'Waves',
    FieldQuantityDto.rain => 'Rain',
    FieldQuantityDto.current => 'Current',
    FieldQuantityDto.other => '',
  };
  for (final v in values) {
    final kind = kindOf(v.quantity);
    if (kind.isEmpty) continue;
    final k = (kind, v.source);
    if (!byKey.containsKey(k)) order.add(k);
    byKey.putIfAbsent(k, () => []).add(v);
  }
  final kindCount = <String, int>{};
  for (final k in order) {
    kindCount[k.$1] = (kindCount[k.$1] ?? 0) + 1;
  }
  final lines = <WeatherLine>[];
  final footers = <String>[];
  final seenFooter = <(String, int)>{};
  for (final k in order) {
    final vs = byKey[k]!;
    final text = _valueText(k.$1, vs, units);
    if (text == null) continue;
    final label = (kindCount[k.$1] ?? 1) > 1
        ? '${k.$1} (${modelOf(k.$2)})'
        : k.$1;
    lines.add(WeatherLine(label, text));
    final first = vs.first;
    if (seenFooter.add((first.source, first.runMs))) {
      footers.add(
        '${modelOf(first.source)}, run ${runText(first.runMs)}, '
        '${_offsetH(first.stepOffsetH)} · ${dayTime(first.validMs, units)}',
      );
    }
  }
  return WeatherBlock(lines, footers);
}

String? _valueText(String kind, List<WeatherValueDto> vs, PanelUnits units) {
  WeatherValueDto? of(FieldQuantityDto q) {
    for (final v in vs) {
      if (v.quantity == q) return v;
    }
    return null;
  }

  switch (kind) {
    case 'Wind':
      final v = vs.first;
      if (!v.vector) return null;
      final kn = _speedKn(v);
      // Under half a knot the wind has no direction worth a number (and
      // a zero vector has none at all).
      if (kn < 0.5) return 'calm';
      return '${kn.round()} kn from ${_deg(_fromDeg(v.a, v.b))}';
    case 'Current':
      final v = vs.first;
      if (!v.vector) return null;
      final kn = plainNumber(_speedKn(v));
      if (kn == '0') return '0 kn';
      return '$kn kn to ${_deg(_towardDeg(v.a, v.b))}';
    case 'Gust':
      return '${(vs.first.a / knotMps).round()} kn';
    case 'Pressure':
      return '${(vs.first.a / 100).round()} hPa';
    case 'Rain':
      return '${plainNumber(vs.first.a * 3600)} mm/h';
    case 'Waves':
      final h = of(FieldQuantityDto.waveHeight);
      final d = of(FieldQuantityDto.waveDirection);
      final p = of(FieldQuantityDto.wavePeriod);
      final feet = units.height == HeightUnit.feet;
      final parts = <String>[
        if (h != null)
          '${plainNumber(feet ? h.a * _feetPerMetre : h.a)} ${feet ? 'ft' : 'm'}',
        if (d != null) 'from ${_deg(d.a)}',
      ];
      var s = parts.join(' ');
      if (p != null) {
        s = s.isEmpty ? '${plainNumber(p.a)} s' : '$s, ${plainNumber(p.a)} s';
      }
      return s.isEmpty ? null : s;
  }
  return null;
}
