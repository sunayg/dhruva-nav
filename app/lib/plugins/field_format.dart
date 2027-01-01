// SPDX-License-Identifier: GPL-3.0-or-later

/// How field values are written for a sailor: wind and current in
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

/// "Sun 10 Jan 05:30" in the user's zone.
String dayDateTime(int utcMs, PanelUnits units) {
  if (!PanelUnits.canShow(utcMs)) return PanelUnits.noTime;
  final s = units.wallTime(utcMs);
  return '${_days[s.weekday - 1]} ${s.day} ${_months[s.month - 1]} '
      '${units.timeOfDay(utcMs)}';
}

const _months = [
  'Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', //
  'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec',
];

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

/// Each whole multiple of [step] (a day or less) on a clock in the user's
/// zone, from [fromMs] to [toMs], as UTC milliseconds. A time the clocks
/// show twice is there twice.
List<int> clockTimes(int fromMs, int toMs, int step, PanelUnits units) {
  if (!PanelUnits.canShow(fromMs) || !PanelUnits.canShow(toMs)) return const [];
  int offsetAt(int ms) => units
      .offsetAt(DateTime.fromMillisecondsSinceEpoch(ms, isUtc: true))
      .inMilliseconds;
  // The zone's offsets in the span: looked up by the day, or more rarely in
  // a span of years.
  final stride = math.max(86400000, (toMs - fromMs) ~/ 400);
  final offsets = {
    for (var t = fromMs; t < toMs; t += stride) offsetAt(t),
    offsetAt(toMs),
  };
  final out = <int>{};
  for (final o in offsets) {
    var t = ((fromMs + o) / step).ceil() * step - o;
    for (; t <= toMs; t += step) {
      if (offsetAt(t) == o) out.add(t);
    }
  }
  return out.toList()..sort();
}

/// The ticks of a time bar that runs along a range: the moment, its name, and
/// its rank (0 midnight, named by its weekday; 1 noon; 2 another hour). The
/// smallest step that makes at most 12; a span too long for that has
/// [dayTicks].
List<(int, String, int)> rangeTicks(int fromMs, int toMs, PanelUnits units) {
  const minute = 60000;
  for (final m in const [15, 60, 180, 360, 1440]) {
    final step = m * minute;
    // Far too many: not worth listing them.
    if ((toMs - fromMs) / step > 14) continue;
    final times = clockTimes(fromMs, toMs, step, units);
    if (times.length > 12) continue;
    return [for (final ms in times) _tick(ms, units.wallTime(ms))];
  }
  return [for (final (ms, day) in dayTicks(fromMs, toMs, units)) (ms, day, 0)];
}

(int, String, int) _tick(int ms, DateTime s) => s.hour == 0 && s.minute == 0
    ? (ms, _days[s.weekday - 1], 0)
    : (
        ms,
        '${_two(s.hour)}:${_two(s.minute)}',
        s.hour == 12 && s.minute == 0 ? 1 : 2,
      );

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

/// "3 min old", "6 h old", "2 days old"; "just now" under a minute.
String ageText(int sinceMs, int nowMs) {
  final min = ((nowMs - sinceMs) / 60000).floor();
  if (min < 1) return 'just now';
  if (min < 60) return '$min min old';
  final h = min ~/ 60;
  if (h < 48) return '$h h old';
  return '${h ~/ 24} days old';
}

/// Does [t] fall within the steps of a field? (Outside, nothing is drawn.)
/// The chart time moves while the layer list is read less often, so this is
/// worked out here, not taken from the last read.
bool fieldInRange(FieldLayerDto l, int t) {
  final v = l.validTimes.inner;
  return v.isNotEmpty && t >= v.first && t <= v.last;
}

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

double _speedKn(PointValueDto v) => math.sqrt(v.a * v.a + v.b * v.b) / knotMps;

/// The direction a vector points to, degrees true.
double _towardDeg(double u, double v) => math.atan2(u, v) * 180 / math.pi;

/// The direction the wind comes from, degrees true.
double _fromDeg(double u, double v) => _towardDeg(-u, -v);

/// One line of what a tap reads.
class FieldLine {
  const FieldLine(this.label, this.value);
  final String label;
  final String value;
}

/// What a tap reads from one plugin's fields.
class FieldBlock {
  const FieldBlock(
    this.plugin,
    this.lines,
    this.footers, {
    this.sources = const [],
  });

  /// The id of the plugin that publishes the fields.
  final String plugin;
  final List<FieldLine> lines;

  /// "GFS 0.25°, run 06Z, +8 h · Wed 02:00", one for each model read.
  final List<String> footers;

  /// The same in few words, "GFS 0.25° · Wed 02:00"; the whole of it goes
  /// under Details.
  final List<String> sources;
}

String _offsetH(double h) {
  final s = plainNumber(h.abs());
  return '${h < 0 ? '-' : '+'}$s h';
}

/// One block for each plugin with something to say, in the order of
/// [values].
List<FieldBlock> fieldBlocks(List<PointValueDto> values, PanelUnits units) {
  final byPlugin = <String, List<PointValueDto>>{};
  for (final v in values) {
    byPlugin.putIfAbsent(v.plugin, () => []).add(v);
  }
  return [
    for (final MapEntry(:key, :value) in byPlugin.entries)
      if (_block(key, value, units) case final b when b.lines.isNotEmpty) b,
  ];
}

/// Dhruva's own name for a quantity; none for one it has no name for.
String quantityName(FieldQuantityDto q) => switch (q) {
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

/// The value of a field at one place, as a cell writes it.
String hereText(FieldHereDto h, PanelUnits units) =>
    _valueText(quantityName(h.quantity), [
      PointValueDto(
        plugin: '',
        quantity: h.quantity,
        vector: h.vector,
        a: h.a,
        b: h.b,
        source: '',
        runMs: 0,
        validMs: 0,
        stepOffsetH: 0,
      ),
    ], units) ??
    PanelUnits.noTime;

/// The lines of one plugin (the engine's order: wind, gust, pressure, waves,
/// rain, current). Waves are one line: height, where from, period. With two
/// models for one thing, each gets its line, with the model in brackets.
FieldBlock _block(String plugin, List<PointValueDto> values, PanelUnits units) {
  // (kind, source) in first-seen order.
  final order = <(String, String)>[];
  final byKey = <(String, String), List<PointValueDto>>{};
  for (final v in values) {
    final kind = quantityName(v.quantity);
    if (kind.isEmpty) continue;
    final k = (kind, v.source);
    if (!byKey.containsKey(k)) order.add(k);
    byKey.putIfAbsent(k, () => []).add(v);
  }
  final kindCount = <String, int>{};
  for (final k in order) {
    kindCount[k.$1] = (kindCount[k.$1] ?? 0) + 1;
  }
  final lines = <FieldLine>[];
  final footers = <String>[];
  final sources = <String>{};
  final seenFooter = <(String, int)>{};
  for (final k in order) {
    final vs = byKey[k]!;
    final text = _valueText(k.$1, vs, units);
    if (text == null) continue;
    final label = (kindCount[k.$1] ?? 1) > 1
        ? '${k.$1} (${modelOf(k.$2)})'
        : k.$1;
    lines.add(FieldLine(label, text));
    final first = vs.first;
    sources.add('${modelOf(first.source)} · ${dayTime(first.validMs, units)}');
    if (seenFooter.add((first.source, first.runMs))) {
      footers.add(
        '${modelOf(first.source)}, run ${runText(first.runMs)}, '
        '${_offsetH(first.stepOffsetH)} · ${dayTime(first.validMs, units)}',
      );
    }
  }
  return FieldBlock(plugin, lines, footers, sources: sources.toList());
}

String? _valueText(String kind, List<PointValueDto> vs, PanelUnits units) {
  PointValueDto? of(FieldQuantityDto q) {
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
