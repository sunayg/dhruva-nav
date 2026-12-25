// SPDX-License-Identifier: GPL-3.0-or-later

import '../engine/engine_api.dart';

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

/// The name of a "Mark here" mark: "Mark 25 Dec 14:32", from the device's
/// local time.
String markHereName(DateTime local) {
  String two(int n) => n.toString().padLeft(2, '0');
  return 'Mark ${local.day} ${_months[local.month - 1]} '
      '${two(local.hour)}:${two(local.minute)}';
}

/// Why "Mark here" is off, or null when it can drop a mark. [gpsOff] is the
/// GPS-off strip's text (non-null while that strip shows). While
/// [simulating], fixes come from the simulator and are used exactly like a
/// device fix, so a device GPS that is off does not block them.
String? markHereBlockedReason({
  required PositionFixDto? fix,
  required String? gpsOff,
  bool simulating = false,
}) {
  if (fix == null) return 'No GPS position';
  if (gpsOff != null && !simulating) return 'GPS position is out of date';
  return null;
}
