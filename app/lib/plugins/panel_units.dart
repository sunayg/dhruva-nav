// SPDX-License-Identifier: GPL-3.0-or-later

/// The user's units for what a plugin panel shows. They are the ones the
/// app already has: the height unit and the time zone of the tide settings,
/// knots for speed, nautical miles for distance, and degrees and minutes for
/// positions. A plugin sends numbers and says what they are; it never picks
/// a unit.
library;

import 'package:flutter/foundation.dart';

import '../tides/tide_prefs.dart';

@immutable
class PanelUnits {
  const PanelUnits({
    this.height = HeightUnit.metres,
    this.zone = TideTimeZone.device,
    this.deviceOffset,
  });

  /// From the tide settings, which hold the user's height unit and zone.
  PanelUnits.fromPrefs(TidePrefs p, {this.deviceOffset})
    : height = p.unit,
      zone = p.zone;

  /// For wave and other heights.
  final HeightUnit height;

  /// Device or UTC. A panel has no station, so "station" is the device zone.
  final TideTimeZone zone;

  /// The device zone's offset at a UTC time; tests set it.
  final Duration Function(DateTime utc)? deviceOffset;

  bool get utc => zone == TideTimeZone.utc;

  /// The offset to add to a UTC time to show it in the user's zone.
  Duration offsetAt(DateTime utc) {
    if (this.utc) return Duration.zero;
    return deviceOffset?.call(utc) ?? utc.toLocal().timeZoneOffset;
  }

  /// What a clock in the user's zone reads at [utcMs], as a UTC-flagged
  /// `DateTime` so that days can be counted on it without the device's zone.
  /// [utcMs] must be one [canShow] accepts.
  DateTime wallTime(int utcMs) {
    final t = DateTime.fromMillisecondsSinceEpoch(utcMs, isUtc: true);
    return t.add(offsetAt(t));
  }

  /// The moment a clock in the user's zone reads this: the one way from a
  /// clock time to a moment. Days past a month's end run on. A time the day
  /// does not have (the clocks went forward) moves on by what was skipped;
  /// one it has twice is the first.
  int toUtcMs(int year, int month, int day, int hour, int minute) {
    final wall = DateTime.utc(year, month, day, hour, minute);
    if (utc) return wall.millisecondsSinceEpoch;
    const oneDay = Duration(days: 1);
    // The zone's offsets either side of any change near this time.
    final before = offsetAt(wall.subtract(oneDay));
    final after = offsetAt(wall.add(oneDay));
    for (final offset in [before, after]) {
      final t = wall.subtract(offset);
      if (offsetAt(t) == offset) return t.millisecondsSinceEpoch;
    }
    return wall.subtract(before).millisecondsSinceEpoch;
  }

  /// What shows for a time that cannot be shown.
  static const String noTime = '—';

  /// Dart's `DateTime` holds 8.64e15 ms either side of 1970; a plugin may
  /// send more, or a number that is not finite. A day is kept back at each
  /// end so adding a zone's offset cannot leave the range either.
  static const int maxMs = 8640000000000000 - 86400000;

  /// Whether [utcMs] can be a `DateTime`.
  static bool canShow(int utcMs) => utcMs >= -maxMs && utcMs <= maxMs;

  /// The whole milliseconds of [ms], or null if it is not finite or not a
  /// time `DateTime` can hold. (`round()` of NaN or infinity throws.)
  static int? wholeMs(double ms) {
    if (!ms.isFinite || ms.abs() > maxMs) return null;
    return ms.round();
  }

  /// "2026-12-23 17:30", with " UTC" after it when the user chose UTC; "—"
  /// for a time that cannot be shown.
  String dateTime(int utcMs) {
    if (!canShow(utcMs)) return noTime;
    final s = wallTime(utcMs);
    return '${s.year}-${_two(s.month)}-${_two(s.day)} '
        '${_two(s.hour)}:${_two(s.minute)}${utc ? ' UTC' : ''}';
  }

  /// "17:30", with " UTC" after it when the user chose UTC; "—" for a time
  /// that cannot be shown.
  String timeOfDay(int utcMs) {
    if (!canShow(utcMs)) return noTime;
    final s = wallTime(utcMs);
    return '${_two(s.hour)}:${_two(s.minute)}${utc ? ' UTC' : ''}';
  }

  /// [timeOfDay] of a number of milliseconds a plugin sent.
  String timeOfDayOf(double ms) {
    final w = wholeMs(ms);
    return w == null ? noTime : timeOfDay(w);
  }

  @override
  bool operator ==(Object other) =>
      other is PanelUnits &&
      other.height == height &&
      other.zone == zone &&
      other.deviceOffset == deviceOffset;

  @override
  int get hashCode => Object.hash(height, zone, deviceOffset);
}

String _two(int v) => v.toString().padLeft(2, '0');
