// SPDX-License-Identifier: GPL-3.0-or-later

/// What the MOB screen and the MOB strip say, worked out from the engine's
/// state alone. Never reads the wall clock (a tablet's clock may read 1970
/// or step back): every time shown is an elapsed time the engine gave.
library;

import '../engine/engine_api.dart';
import '../settings/ui_prefs.dart';
import '../widgets/bearing_text.dart';
import '../widgets/position_text.dart';
import 'mob_watch.dart';

const mobSavedErrorText = 'MOB NOT SAVED — will be lost if Dhruva closes';
const mobStateLostText =
    'MOB STATE LOST ON RESTART — mark again if still needed';
const mobSimulatorText = 'SIMULATOR ON — MOB uses the device GPS';
const mobRestoredText = 'Restored after restart';
const mobSimulatedText = 'SIMULATED';
const mobPendingText = 'Position pending';
const mobNoPositionText = 'No position — place the mark by hand';

/// A pending position is given up on this long after the press.
const mobGiveUpAfterS = 600;

/// At or above this speed the arrow turns with the boat's course.
const mobMovingKn = 0.5;

const _mPerNm = 1852;

/// The mark the guidance points at: the engine's target, else the newest.
MobMarkDto? mobTarget(MobStateDto s) {
  if (s.marks.isEmpty) return null;
  return s.marks.where((m) => m.id == s.targetId).firstOrNull ?? s.marks.last;
}

/// Whole seconds from the first press to [mark]'s press, never negative.
/// Only a difference of two receive times: the clock's own value is not
/// used.
int _sinceFirstPressS(MobStateDto s, MobMarkDto mark) {
  final first = s.marks
      .map((m) => m.pressedAtMs)
      .reduce((a, b) => a < b ? a : b);
  final d = (mark.pressedAtMs - first) ~/ 1000;
  return d < 0 ? 0 : d;
}

/// Seconds since [mark] was pressed, from the engine's elapsed time.
int mobMarkAgeS(MobStateDto s, MobMarkDto mark) {
  final age = s.elapsedS - _sinceFirstPressS(s, mark);
  return age < 0 ? 0 : age;
}

/// "02:05", or "1:02:05" from an hour.
String mobElapsedText(int seconds) {
  final s = seconds < 0 ? 0 : seconds;
  final h = s ~/ 3600;
  final m = (s % 3600) ~/ 60;
  final mm = m.toString().padLeft(2, '0');
  final ss = (s % 60).toString().padLeft(2, '0');
  return h > 0 ? '$h:$mm:$ss' : '$mm:$ss';
}

/// "0.42 nm", or metres inside 0.1 nm ("85 m").
String mobDistanceText(double nm) {
  if (nm < 0.1) return '${(nm * _mPerNm).round()} m';
  return '${nm.toStringAsFixed(2)} nm';
}

/// "12°34.567′ N 045°01.234′ W".
String mobPositionText(LatLonDto p) =>
    '${formatLat(p.lat, decimals: 3)} ${formatLon(p.lon, decimals: 3)}';

/// The bearing lines to show: one for True or Magnetic, two for Both. The
/// magnetic value is the engine's (`bearingMagDeg`); null shows "—°M".
List<String> mobBearingLines(MobGuidanceDto g, BearingMode mode) => [
  if (mode != BearingMode.magnetic)
    bearingLabel(g.bearingDeg, g.bearingMagDeg, BearingMode.trueOnly),
  if (mode != BearingMode.trueOnly)
    bearingLabel(g.bearingDeg, g.bearingMagDeg, BearingMode.magnetic),
];

/// Where the arrow points, clockwise from straight up: relative to the
/// course when moving and the course is known, else north-up. Null without
/// guidance: no arrow, never a stale one.
({double angleDeg, bool northUp})? mobArrow(MobGuidanceDto? g) {
  if (g == null) return null;
  final cog = g.cogDeg;
  final moving = (g.sogKn ?? 0) >= mobMovingKn && cog != null;
  final a = moving ? g.bearingDeg - cog : g.bearingDeg;
  return (angleDeg: (a % 360 + 360) % 360, northUp: !moving);
}

/// The position to show for the target: the mark, or (for a pending mark)
/// the last known one, which is never the mark itself.
LatLonDto? mobShownPosition(MobMarkDto? m) => m?.pos ?? m?.lastKnown;

int _minutes(int seconds) => (seconds / 60).round();

/// Every note about the MOB that must be read, most urgent first. The
/// screen and the strip show the same lines.
List<String> mobNotices(MobWatch mob) {
  final s = mob.state;
  final target = mobTarget(s);
  return [
    if (s.saveError != null) mobSavedErrorText,
    if (s.causes.any((c) => c.kind == MobCauseKind.stateLost) ||
        mob.restoreError != null)
      mobStateLostText,
    if (mob.monitorLost) mobMonitorLostText,
    if (mob.soundError != null) mob.soundError!,
    if (s.simulatorNote) mobSimulatorText,
    if (s.restored) mobRestoredText,
    if (target != null && target.simulated) mobSimulatedText,
    if (target != null && target.pos == null) ...[
      if (mobMarkAgeS(s, target) >= mobGiveUpAfterS)
        mobNoPositionText
      else
        mobPendingText,
      if (target.lastKnown != null)
        'Last known position, ${_minutes(target.lastKnownAgeS ?? 0)} min old',
    ] else if (s.guidance == null && target != null)
      mobPendingText,
    if (target != null && (target.filledLateS ?? 0) > 0)
      'Marked ${_lateMinutes(target.filledLateS!)} min after the press',
  ];
}

int _lateMinutes(int seconds) {
  final m = _minutes(seconds);
  return m < 1 ? 1 : m;
}
