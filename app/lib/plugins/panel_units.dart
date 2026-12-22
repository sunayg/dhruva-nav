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

  /// "2026-12-23 17:30", with " UTC" after it when the user chose UTC.
  String dateTime(int utcMs) {
    final t = DateTime.fromMillisecondsSinceEpoch(utcMs, isUtc: true);
    final s = t.add(offsetAt(t));
    return '${s.year}-${_two(s.month)}-${_two(s.day)} '
        '${_two(s.hour)}:${_two(s.minute)}${utc ? ' UTC' : ''}';
  }

  /// "17:30", with " UTC" after it when the user chose UTC.
  String timeOfDay(int utcMs) {
    final t = DateTime.fromMillisecondsSinceEpoch(utcMs, isUtc: true);
    final s = t.add(offsetAt(t));
    return '${_two(s.hour)}:${_two(s.minute)}${utc ? ' UTC' : ''}';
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
