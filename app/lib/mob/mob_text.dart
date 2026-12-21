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
const mobWaitingForGpsText = 'Waiting for GPS';
const mobPlacedByHandText = 'Placed by hand';
const mobMovedByHandText = 'Moved by hand';
const mobGpsLostText = 'GPS LOST — numbers are from the last fix';
const mobPoorAccuracyText = 'POOR GPS ACCURACY — numbers may be wrong';
const mobNoPositionText = 'No position — place the mark by hand';

/// A pending position is given up on this long after the press.
const mobGiveUpAfterS = 600;

/// Opacity of the numbers and the arrow while GPS is lost.
const mobDimOpacity = 0.45;

/// At or above this speed the arrow turns with the boat's course.
const mobMovingKn = 0.5;

const _mPerNm = 1852;

/// The mark the guidance points at: the engine's target, else the newest.
MobMarkDto? mobTarget(MobStateDto s) {
  if (s.marks.isEmpty) return null;
  return s.marks.where((m) => m.id == s.targetId).firstOrNull ?? s.marks.last;
}

/// Seconds since [mark] was pressed. The engine's `elapsedS` runs from the
/// target's press, so another mark's age is shifted by the difference of
/// the two press times (only a difference of receive times is used).
int mobMarkAgeS(MobStateDto s, MobMarkDto mark) {
  final target = mobTarget(s);
  final shift = target == null
      ? 0
      : (target.pressedAtMs - mark.pressedAtMs) ~/ 1000;
  final age = s.elapsedS + shift;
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

/// GPS is lost: the numbers are from the last fix. Raised even after the
/// alarm was silenced.
bool mobGpsLost(MobStateDto s) =>
    s.causes.any((c) => c.kind == MobCauseKind.gpsLost);

/// The target has no position yet: it can be placed by hand.
bool mobNeedsPlacing(MobStateDto s) =>
    mobTarget(s)?.pos == null && mobTarget(s) != null;

/// The notes that must come first, before the label and the numbers, so a
/// capped strip never scrolls them away: why a place-by-hand did nothing,
/// state lost, monitor lost, the sound error, MOB NOT SAVED, GPS lost or poor
/// accuracy. (The press error is shown just above them.)
List<String> mobUrgentNotices(MobWatch mob) {
  final s = mob.state;
  return [
    if (mob.placeNotice != null) mob.placeNotice!,
    if (s.causes.any((c) => c.kind == MobCauseKind.stateLost) ||
        mob.restoreError != null)
      mobStateLostText,
    if (mob.monitorLost) mobMonitorLostText,
    if (mob.soundError != null) mob.soundError!,
    if (s.saveError != null) mobSavedErrorText,
    if (mobGpsLost(s)) mobGpsLostText,
    if (s.causes.any((c) => c.kind == MobCauseKind.poorAccuracy))
      mobPoorAccuracyText,
  ];
}

/// The other notes about the MOB, after the numbers.
List<String> mobOtherNotices(MobWatch mob) {
  final s = mob.state;
  final target = mobTarget(s);
  final placed = target != null && target.placedByHand;
  return [
    if (s.simulatorNote) mobSimulatorText,
    if (s.restored) mobRestoredText,
    if (target != null && target.simulated) mobSimulatedText,
    if (target != null && target.pos == null) ...[
      if (mobMarkAgeS(s, target) >= mobGiveUpAfterS)
        mobNoPositionText
      else
        mobPendingText,
      if (target.lastKnown != null)
        'Last known position, '
            '${_minutes((target.lastKnownAgeS ?? 0) + mobMarkAgeS(s, target))}'
            ' min old',
    ] else if (s.guidance == null && target != null)
      mobWaitingForGpsText,
    if (placed)
      mobPlacedByHandText
    else if (target != null && target.movedByHand)
      mobMovedByHandText
    else if (target != null && (target.filledLateS ?? 0) > 0)
      'Marked ${_lateMinutes(target.filledLateS!)} min after the press',
  ];
}

/// Every note about the MOB that must be read, most urgent first. The
/// screen shows them in one list.
List<String> mobNotices(MobWatch mob) => [
  ...mobUrgentNotices(mob),
  ...mobOtherNotices(mob),
];

int _lateMinutes(int seconds) {
  final m = _minutes(seconds);
  return m < 1 ? 1 : m;
}
