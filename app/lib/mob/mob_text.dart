// SPDX-License-Identifier: GPL-3.0-or-later

/// What the MOB screen and the MOB strip say, worked out from the engine's
/// state alone. Never reads the wall clock (a tablet's clock may read 1970
/// or step back): every time shown is an elapsed time the engine gave.
library;

import '../gps/gps_off.dart';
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
const mobGpsLostText = 'GPS LOST. Old position.';

/// Said instead of [mobGpsLostText] when there is no old position to speak of.
const mobNoGpsNoPositionText = 'NO GPS. No position yet.';
const mobPoorAccuracyText = 'POOR GPS ACCURACY — numbers may be wrong';
const mobNoPositionText = 'No position — place the mark by hand';

/// Why the MOB alarm sounds. The order is the priority: the first cause
/// that applies is the one the screen and the notification name.
enum MobAlarmCause {
  monitorLost,
  stateLost,
  gpsLost,
  poorAccuracy,
  secondMark,
  press,
}

/// The cause from the engine's state alone (not the monitor), or null when
/// the engine is not sounding. Sounding with no unacknowledged cause is
/// still a press: the screen never shows a silenced layout then.
MobAlarmCause? mobStateCause(MobStateDto s) {
  if (!s.active || !s.sounding) return null;
  bool has(MobCauseKind k) =>
      s.causes.any((c) => c.kind == k && !c.acknowledged);
  if (has(MobCauseKind.stateLost)) return MobAlarmCause.stateLost;
  if (has(MobCauseKind.gpsLost)) return MobAlarmCause.gpsLost;
  if (has(MobCauseKind.poorAccuracy)) return MobAlarmCause.poorAccuracy;
  return s.marks.length > 1 ? MobAlarmCause.secondMark : MobAlarmCause.press;
}

/// Why the alarm sounds now, or null when nothing sounds (silenced).
MobAlarmCause? mobAlarmCause(MobWatch mob) {
  if (!mob.alarmSounding) return null;
  if (mob.monitorLostSounding) return MobAlarmCause.monitorLost;
  return mobStateCause(mob.state);
}

double? _accuracyM(MobStateDto s) => s.causes
    .where((c) => c.kind == MobCauseKind.poorAccuracy)
    .map((c) => c.accuracyM)
    .nonNulls
    .firstOrNull;

String _poorLine(MobStateDto s) {
  final m = _accuracyM(s);
  return m == null
      ? 'Numbers may be wrong.'
      : 'Numbers may be off by about ${m.round()} m.';
}

int _targetNumber(MobStateDto s) => mobTarget(s)?.number ?? 1;

/// The block when nothing sounds by cause but the sound may still be on
/// (the player's stop failed).
const mobSoundMayBeOnBlock = (
  title: 'ALARM MAY STILL BE ON',
  line: 'Tap Silence to try again.',
);

/// The notice that only repeats what the alarm block says for [c].
String? mobCauseNotice(MobAlarmCause? c, MobStateDto s) => switch (c) {
  MobAlarmCause.gpsLost => mobGpsLostNotice(s),
  MobAlarmCause.poorAccuracy => mobPoorAccuracyText,
  MobAlarmCause.stateLost => mobStateLostText,
  MobAlarmCause.monitorLost => mobMonitorLostText,
  _ => null,
};

/// The alarm block's title and line on the MOB screen. A null cause is the
/// failed-stop block. With no position there is no arrow and no number, so
/// no line speaks of one.
({String title, String line}) mobCauseText(
  MobAlarmCause? c,
  MobStateDto s,
) => switch (c) {
  null => mobSoundMayBeOnBlock,
  MobAlarmCause.press || MobAlarmCause.secondMark when mobNeedsPlacing(s) => (
    title: 'MOB ${_targetNumber(s)}, NO POSITION',
    line: 'Keep pointing at them.',
  ),
  MobAlarmCause.press => (title: 'MOB MARKED', line: 'Keep pointing at them.'),
  MobAlarmCause.secondMark => (
    title: 'MOB ${_targetNumber(s)} MARKED',
    line: 'The arrow now points to MOB ${_targetNumber(s)}.',
  ),
  MobAlarmCause.gpsLost => (
    title: 'GPS LOST',
    line: mobNeedsPlacing(s)
        ? 'MOB ${_targetNumber(s)} has no position yet.'
        : 'Arrow and numbers are from the last fix.',
  ),
  MobAlarmCause.poorAccuracy => (title: 'GPS POOR', line: _poorLine(s)),
  MobAlarmCause.stateLost => (
    title: 'SAVED MOB LOST',
    line: 'Mark again if still needed.',
  ),
  MobAlarmCause.monitorLost => (
    title: 'MOB NOT MONITORED',
    line: 'Restart Dhruva.',
  ),
};

/// The notification's title and body.
({String title, String body}) mobNotificationText(
  MobAlarmCause c,
  MobStateDto s,
) => switch (c) {
  MobAlarmCause.press => (
    title: 'MAN OVERBOARD',
    body: 'MOB ${_targetNumber(s)} marked. Tap to open.',
  ),
  MobAlarmCause.secondMark => (
    title: 'MAN OVERBOARD — MOB ${_targetNumber(s)}',
    body: 'Second mark made. Tap to open.',
  ),
  MobAlarmCause.gpsLost => (
    title: 'MAN OVERBOARD — GPS LOST',
    body: 'Numbers are from the last fix. Tap to open.',
  ),
  MobAlarmCause.poorAccuracy => (
    title: 'MAN OVERBOARD — GPS POOR',
    body: '${_poorLine(s)} Tap to open.',
  ),
  MobAlarmCause.stateLost => (
    title: 'MAN OVERBOARD — SAVED MOB LOST',
    body: 'Mark again if still needed. Tap to open.',
  ),
  MobAlarmCause.monitorLost => (
    title: 'MAN OVERBOARD — NOT MONITORED',
    body: 'Restart Dhruva. Tap to open.',
  ),
};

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

/// The position on two lines, for a narrow column.
String mobPositionLines(LatLonDto p) =>
    '${formatLat(p.lat, decimals: 3)}\n${formatLon(p.lon, decimals: 3)}';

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

/// GPS is lost and the target has neither a position nor a last known one.
/// One notice then says both things.
bool mobGpsLostWithNoPosition(MobStateDto s) {
  final target = mobTarget(s);
  return mobGpsLost(s) && target != null && mobShownPosition(target) == null;
}

/// What the GPS lost notice says.
String mobGpsLostNotice(MobStateDto s) =>
    mobGpsLostWithNoPosition(s) ? mobNoGpsNoPositionText : mobGpsLostText;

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
    if (mobGpsLost(s)) mobGpsLostNotice(s),
    if (s.causes.any((c) => c.kind == MobCauseKind.poorAccuracy))
      mobPoorAccuracyText,
  ];
}

/// The other notes about the MOB, after the numbers. With [onScreen], the
/// ones the MOB screen already says in its figures (placed or moved by hand,
/// no position, the last known one) are left out.
List<String> mobOtherNotices(MobWatch mob, {bool onScreen = false}) {
  final s = mob.state;
  final target = mobTarget(s);
  final placed = target != null && target.placedByHand;
  return [
    if (s.simulatorNote) mobSimulatorText,
    if (s.restored) mobRestoredText,
    if (target != null && target.simulated) mobSimulatedText,
    if (target != null && target.pos == null) ...[
      if (!onScreen) ...[
        if (mobMarkAgeS(s, target) >= mobGiveUpAfterS)
          mobNoPositionText
        else
          mobPendingText,
        if (target.lastKnown != null) mobLastKnownText(s, target),
      ],
    ] else if (s.guidance == null && target != null)
      mobWaitingForGpsText,
    if (placed) ...[
      if (!onScreen) mobPlacedByHandText,
    ] else if (target != null && target.movedByHand) ...[
      if (!onScreen) mobMovedByHandText,
    ] else if (target != null && (target.filledLateS ?? 0) > 0)
      'Marked ${_lateMinutes(target.filledLateS!)} min after the press',
  ];
}

/// The notes the MOB screen shows, most urgent first.
List<String> mobScreenNotices(MobWatch mob) => [
  ...mobUrgentNotices(mob),
  ...mobOtherNotices(mob, onScreen: true),
];

/// "Last known position, 6 min old": its age now, not at the press.
String mobLastKnownText(MobStateDto s, MobMarkDto m) =>
    'Last known position, '
    '${_minutes((m.lastKnownAgeS ?? 0) + mobMarkAgeS(s, m))} min old';

int _lateMinutes(int seconds) {
  final m = _minutes(seconds);
  return m < 1 ? 1 : m;
}

/// Where the arrow points, in words: eight sectors of 45°, each centred on
/// its direction. Relative to the course, or with [northUp] to the compass.
String mobDirectionWords(double angleDeg, {required bool northUp}) {
  const relative = [
    'Ahead',
    'Ahead, to starboard',
    'To starboard',
    'Behind, to starboard',
    'Behind',
    'Behind, to port',
    'To port',
    'Ahead, to port',
  ];
  const compass = [
    'north',
    'north-east',
    'east',
    'south-east',
    'south',
    'south-west',
    'west',
    'north-west',
  ];
  final i = (((angleDeg % 360 + 360) % 360 + 22.5) ~/ 45) % 8;
  return northUp ? 'To the ${compass[i]}' : relative[i];
}

/// This close to the mark there is no direction to give.
const mobAtMarkM = 10;

/// The boat is at the mark: within [mobAtMarkM] by a live fix of good
/// accuracy. Never with GPS lost or poor, silenced or not, nor when the
/// numbers are [stale] (location off, the engine gone quiet).
bool mobAtMark(MobStateDto s, {bool stale = false}) {
  final g = s.guidance;
  if (g == null || stale) return false;
  final doubtful = s.causes.any(
    (c) =>
        c.kind == MobCauseKind.gpsLost || c.kind == MobCauseKind.poorAccuracy,
  );
  return !doubtful && g.distanceNm * _mPerNm <= mobAtMarkM;
}

/// Why there is no bearing to a mark that has a position: why the device
/// GPS is off, else that it is still looking.
String mobNoGpsText(GpsOff? gpsOff) =>
    gpsOff == null ? mobWaitingForGpsText : gpsOffSentence(gpsOff);

/// Why the mark has no position, with the reason only when [gpsOff] says so.
String mobNoPositionReason(GpsOff? gpsOff, int ageS) {
  if (gpsOff != null) return 'No position. ${gpsOffSentence(gpsOff)}';
  return ageS >= mobGiveUpAfterS
      ? 'No position.'
      : 'No position yet. Looking for GPS.';
}

/// The question before a clear, which clears every mark.
({String title, String body}) mobClearQuestion(List<MobMarkDto> marks) {
  if (marks.isEmpty) return (title: 'Clear MOB?', body: 'The alarm stops.');
  final lost = [
    for (final m in marks)
      if (m.pos == null) m.number,
  ];
  final kept = marks.length - lost.length;
  return (
    title: marks.length == 1
        ? 'Clear MOB ${marks.single.number}?'
        : 'Clear all MOBs?',
    body: [
      'The alarm and the arrow stop.',
      if (kept == 1) 'The place is kept in Marks.',
      if (kept > 1) 'The places are kept in Marks.',
      if (lost.length == 1)
        'MOB ${lost.single} has no position, so it is not kept.',
      if (lost.length > 1)
        'MOB ${lost.join(', ')} have no position, so they are not kept.',
    ].join(' '),
  );
}
