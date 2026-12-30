// SPDX-License-Identifier: GPL-3.0-or-later

import '../engine/engine_api.dart';
import '../gps/gps_off.dart';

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

/// The time in the name of a new mark, route or track: "25 Dec 14:32", from
/// the device's local time.
String stampText(DateTime local) {
  String two(int n) => n.toString().padLeft(2, '0');
  return '${local.day} ${_months[local.month - 1]} '
      '${two(local.hour)}:${two(local.minute)}';
}

/// The name of a mark dropped on the boat.
String markHereName(DateTime local) => 'Mark ${stampText(local)}';

/// Why a mark cannot go where the boat is, or null when it can. [gpsOff] is why
/// the device GPS is off (non-null while that strip shows). While
/// [simulating], fixes come from the simulator and are used exactly like a
/// device fix, so a device GPS that is off does not block them. [old] is the
/// engine's word that no fix has come for too long.
///
/// With a fix, a reason means that position is old: the chart shows it so.
String? markHereBlockedReason({
  required PositionFixDto? fix,
  required GpsOff? gpsOff,
  bool simulating = false,
  bool old = false,
}) {
  if (fix == null) return 'No GPS position';
  if (old || (gpsOff != null && !simulating)) {
    return 'GPS position is out of date';
  }
  return null;
}
