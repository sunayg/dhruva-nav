// SPDX-License-Identifier: GPL-3.0-or-later

/// The app-wide anchor watch: follows the engine's anchor state, runs the
/// background service while armed and sounds the alarm. The engine decides
/// every alarm; this only shows and sounds what it decided.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';

import '../engine/engine_api.dart';
import 'alarm_service.dart';

/// Radius the anchor sheet starts at, and its limits, in metres.
const defaultRadiusM = 40.0;
const minRadiusM = 10.0;
const maxRadiusM = 300.0;

/// After a Stop whose disarm failed, the alarm sounds again after this
/// long if the watch is still in alarm.
const resoundAfter = Duration(minutes: 2);

/// The longest the watch waits for the alarm player to stop. The player
/// bounds its own stop the same way and throws; either way the failure is
/// told.
const playerCallTimeout = Duration(seconds: 10);

/// Told on the alarm screen when stopping the sound failed.
const soundMayBeOnText = 'Sound may still be on — tap Stop again.';

const monitorLostText =
    "ANCHOR WATCH NOT MONITORED — Dhruva's engine stopped sending updates. "
    'Restart Dhruva.';

const _disarmed = AnchorStateDto(
  kind: AnchorStateKind.disarmed,
  isAlarm: false,
);

/// Why the alarm sounds, in capitals so it reads from across a cabin.
String alarmReason(AnchorStateDto s) => switch (s.kind) {
  AnchorStateKind.dragging =>
    'ANCHOR DRAGGING — boat ${_metres(s.distanceM)} from the anchor',
  AnchorStateKind.gpsLost => 'GPS LOST — no position for 30 seconds',
  AnchorStateKind.poorAccuracy =>
    'POOR GPS ACCURACY — ${_accuracy(s.accuracyM)}, '
        'too poor to watch the anchor',
  // Not alarms; here so the switch is complete.
  AnchorStateKind.watching => 'Anchor watch on',
  AnchorStateKind.disarmed => 'Anchor watch off',
};

String _metres(double? m) => m == null ? '? m' : '${m.round()} m';

/// The engine sends no accuracy when the GPS reported none usable.
String _accuracy(double? m) =>
    m == null || !m.isFinite ? 'accuracy unknown' : '±${_metres(m)}';

String _bearing(double? deg) => deg == null
    ? ''
    : ', bearing ${deg.round().remainder(360).toString().padLeft(3, '0')}°';

/// The clear message for a failed arm (amendment item 1).
String armErrorText(BridgeError e) => switch (e.kind) {
  BridgeErrorKind.notBoatGps =>
    'This device is not marked as fixed on the boat, so the anchor alarm '
        "can't use it.",
  BridgeErrorKind.noFix =>
    'No GPS position yet. Wait for a position, then drop anchor.',
  BridgeErrorKind.invalidInput =>
    'The anchor radius or position is not valid'
        '${e.message.isEmpty ? '' : ': ${e.message}'}.',
  _ =>
    'Could not set the anchor alarm'
        '${e.message.isEmpty ? ' (${e.kind.name})' : ': ${e.message}'}.',
};

String _bridgeText(BridgeError e) =>
    e.message.isEmpty ? 'engine error: ${e.kind.name}' : e.message;

class AnchorWatch extends ChangeNotifier {
  AnchorWatch({required this.api, required this.service, required this.player});

  final EngineApi api;
  final AlarmService service;
  final AlarmPlayer player;

  StreamSubscription<EngineEventDto>? _sub;
  StreamSubscription<void>? _playerSub;
  StreamSubscription<void>? _recoveredSub;

  /// The engine's latest anchor state.
  AnchorStateDto state = _disarmed;

  /// Anchor position and radius while armed.
  AnchorConfigDto? config;

  /// Why the saved watch could not be restored at start-up, until the user
  /// arms or dismisses it.
  String? restoreError;

  /// A fix has reached the watch since it was armed. Until then the
  /// engine's distance is a placeholder 0 m.
  bool hasFix = false;

  /// After an arm, fixes are ignored until the arm's own Anchor event: any
  /// fix before it in the (ordered) event stream predates the arm.
  bool _awaitArmEvent = false;

  /// The alarm sound is on. Latched until [stopAlarm]: an alarm that clears
  /// by itself (GPS back) still needs the crew to acknowledge it.
  bool sounding = false;

  /// The alarm state that set the sound off (the latest one if it changed).
  AnchorStateDto? alarm;

  /// The user stopped this alarm but the watch could not be disarmed: do
  /// not start the sound again for the same alarm kind until
  /// [resoundAfter] has passed.
  bool _acked = false;
  AnchorStateKind? _ackedKind;
  Timer? _resound;

  /// The app is allowed over the lock screen (only while sounding).
  bool _overLockScreen = false;

  /// The engine's event stream ended: nothing updates the watch any more.
  bool monitorLost = false;

  /// Why the alarm cannot show as a notification (e.g. notifications off).
  String? notificationWarning;

  /// Shown after Stop alarm: the watch is off, offer to re-arm.
  bool offerRearm = false;

  /// The watch that was on when the alarm was stopped, for "re-arm at the
  /// same spot".
  AnchorConfigDto? stoppedConfig;

  /// Problems told on the alarm screen or anchor sheet until resolved.
  String? serviceError;
  String? soundError;
  String? alarmScreenError;

  bool _serviceOn = false;

  /// Stopping the sound failed or did not answer: it may still be on. The
  /// alarm screen stays up with a Stop button that tries again.
  bool stopFailed = false;

  bool get armed => state.kind != AnchorStateKind.disarmed;

  /// The full-screen alarm is up.
  bool get showAlarmScreen =>
      sounding || stopFailed || offerRearm || alarmScreenError != null;

  /// One line for the sheet and the chart: never "OK" in an alarm state and
  /// never a placeholder distance before a fix.
  String get statusText {
    if (state.isAlarm) return alarmReason(state);
    return switch (state.kind) {
      AnchorStateKind.disarmed => 'Anchor watch off',
      _ when !hasFix => 'Waiting for GPS…',
      _ =>
        'Watching — boat ${_metres(state.distanceM)} from anchor'
            '${_bearing(state.bearingDeg)}',
    };
  }

  /// Subscribe to engine events FIRST, then read the state (there is no
  /// initial Anchor event), as on the chart screen.
  void start() {
    _sub = api.events().listen(_onEvent, onDone: _onEventsDone);
    _playerSub = player.interrupted.listen((_) => _onPlayerInterrupted());
    _recoveredSub = player.recovered.listen((_) {
      if (soundError == null) return;
      soundError = null;
      notifyListeners();
    });
    try {
      restoreError = api.anchorRestoreError();
    } on BridgeError catch (e) {
      restoreError = _bridgeText(e);
    }
    try {
      _apply(api.anchorState());
    } on BridgeError catch (e) {
      serviceError = 'Could not read the anchor watch: ${_bridgeText(e)}';
    }
  }

  @override
  void dispose() {
    _sub?.cancel();
    _playerSub?.cancel();
    _recoveredSub?.cancel();
    _resound?.cancel();
    super.dispose();
  }

  void _onEventsDone() {
    debugPrint('Anchor watch: engine events ended; the watch is unmonitored');
    monitorLost = true;
    // Nothing tells the watch about a drag or GPS loss any more: wake the
    // crew rather than show a banner nobody sees.
    if (armed && !sounding) {
      _clearAck();
      unawaited(_startSound(state));
    }
    notifyListeners();
  }

  /// What the alarm screen says: the alarm state's reason, or that the
  /// watch is no longer monitored.
  String get alarmText {
    final a = alarm;
    if (a != null && a.isAlarm) return alarmReason(a);
    if (monitorLost) return monitorLostText;
    return a == null ? 'ANCHOR ALARM' : alarmReason(a);
  }

  /// The sound stopped by itself (audio focus, a player error): while the
  /// alarm is on, start it again; if that fails, say so on the alarm screen.
  Future<void> _onPlayerInterrupted() async {
    if (!sounding) return;
    await _play();
  }

  /// Play, and tell the alarm screen whether it worked.
  Future<void> _play() async {
    try {
      await player.play();
      if (soundError != null && sounding) {
        soundError = null;
        notifyListeners();
      }
    } catch (e) {
      if (!sounding) return;
      soundError = 'THE ALARM SOUND FAILED ($e). Stay on watch.';
      notifyListeners();
    }
  }

  void _onEvent(EngineEventDto e) {
    switch (e.kind) {
      case EngineEventKind.anchor:
        final s = e.anchor;
        if (s != null) _apply(s);
      case EngineEventKind.fix:
        final f = e.fix;
        if (f == null || !armed || _awaitArmEvent || hasFix) return;
        // Simulator fixes stop reaching the watch once a device fix has
        // (engine latch); they count only through a Watching distance.
        if (f.source == FixSourceDto.simulator) return;
        // Display only; mirrors the engine's "good fix" rule.
        final r = config?.radiusM;
        final acc = f.accuracyM;
        if (acc != null && r != null && !(acc <= r / 2)) return;
        hasFix = true;
        notifyListeners();
      case EngineEventKind.follow:
      case EngineEventKind.chartsChanged:
        break;
    }
  }

  void _apply(AnchorStateDto s) {
    state = s;
    if (s.kind == AnchorStateKind.disarmed) {
      hasFix = false;
      _awaitArmEvent = false;
      config = null;
      if (_serviceOn) unawaited(_stopService());
    } else {
      _awaitArmEvent = false;
      if (config == null) {
        try {
          config = api.anchorConfig();
        } on BridgeError {
          config = null;
        }
      }
      // A distance or bearing other than the placeholder means a good fix.
      if (s.kind == AnchorStateKind.watching &&
          ((s.distanceM ?? 0) != 0 || (s.bearingDeg ?? 0) != 0)) {
        hasFix = true;
      }
      if (!_serviceOn) unawaited(_startService());
    }
    if (s.isAlarm) {
      if (sounding) {
        if (alarm?.kind != s.kind) unawaited(service.showAlarm(alarmReason(s)));
        alarm = s;
      } else if (!_acked || s.kind != _ackedKind) {
        _clearAck();
        alarm = s;
        unawaited(_startSound(s));
      }
    } else if (!sounding) {
      _clearAck();
    }
    notifyListeners();
  }

  Future<void> _startService() async {
    _serviceOn = true;
    final err = await service.start();
    final warning = await service.notificationProblem();
    if (err != serviceError || warning != notificationWarning) {
      serviceError = err;
      notificationWarning = warning;
      notifyListeners();
    }
  }

  Future<void> _stopService() async {
    _serviceOn = false;
    serviceError = null;
    await service.stop();
    notifyListeners();
  }

  Future<void> _startSound(AnchorStateDto s) async {
    sounding = true;
    stopFailed = false;
    alarm = s;
    soundError = null;
    offerRearm = false;
    alarmScreenError = null;
    notifyListeners();
    _setOverLockScreen(true);
    unawaited(service.showAlarm(alarmText));
    await _play();
  }

  /// Arm at [at], or at the boat when null. Null on success, else the
  /// message to show.
  String? arm({LatLonDto? at, required double radiusM}) {
    try {
      api.armAnchor(at, radiusM);
    } on BridgeError catch (e) {
      return armErrorText(e);
    }
    restoreError = null;
    hasFix = false;
    _awaitArmEvent = true;
    _clearAck();
    offerRearm = false;
    alarmScreenError = null;
    try {
      config = api.anchorConfig();
    } on BridgeError {
      config = null;
    }
    notifyListeners();
    return null;
  }

  /// Turn the watch off by choice (not from the alarm). Null on success.
  String? disarm() {
    try {
      api.disarmAnchor();
      return null;
    } on BridgeError catch (e) {
      return 'Could not turn the anchor watch off: ${_bridgeText(e)}. '
          'It is still on.';
    }
  }

  /// The big Stop button: silence, then disarm (the brief), then offer to
  /// re-arm. After a stop that failed, the same button only tries to
  /// silence the sound again.
  Future<void> stopAlarm() async {
    final retry = !sounding && stopFailed;
    if (!retry) stoppedConfig = config ?? stoppedConfig;
    sounding = false;
    notifyListeners();
    await _stopSound();
    unawaited(service.clearAlarm());
    if (retry) {
      notifyListeners();
      return;
    }
    try {
      api.disarmAnchor();
      offerRearm = true;
      alarmScreenError = null;
      // Read back rather than wait for the event, which may never come if
      // the engine's event stream has ended.
      try {
        _apply(api.anchorState());
      } on BridgeError {
        // The Disarmed event will follow.
      }
    } on BridgeError catch (e) {
      // Still armed and maybe still in alarm: quiet for now, but sound
      // again after [resoundAfter], or at once if the alarm changes. Say so
      // plainly and keep the service.
      _acked = true;
      _ackedKind = state.kind;
      _resound?.cancel();
      _resound = Timer(resoundAfter, _resoundIfStillAlarm);
      alarmScreenError =
          'Could not turn the anchor watch off: ${_bridgeText(e)}. '
          'It is still on.';
    }
    notifyListeners();
  }

  /// Stop the sound. If that fails or does not answer, say so and keep the
  /// alarm screen (over the lock screen too) until a Stop works.
  Future<void> _stopSound() async {
    try {
      // Bounded: a stop that never answers must not block the disarm.
      await player.stop().timeout(playerCallTimeout);
      stopFailed = false;
      soundError = null;
      _setOverLockScreen(false);
    } catch (e) {
      stopFailed = true;
      soundError =
          'The alarm sound could not be stopped ($e). $soundMayBeOnText';
    }
  }

  void _clearAck() {
    _acked = false;
    _ackedKind = null;
    _resound?.cancel();
    _resound = null;
  }

  void _resoundIfStillAlarm() {
    _resound = null;
    if (!armed || !(state.isAlarm || monitorLost) || sounding) return;
    _clearAck();
    alarm = state;
    unawaited(_startSound(state));
  }

  void _setOverLockScreen(bool on) {
    if (_overLockScreen == on) return;
    _overLockScreen = on;
    unawaited(service.showOverLockScreen(on));
  }

  /// After Stop: arm again with the same radius, at the boat.
  void rearmHere() => _rearm(null);

  /// After Stop: arm again at the anchor that was set before.
  void rearmSameSpot() => _rearm(stoppedConfig?.anchor);

  void _rearm(LatLonDto? at) {
    final err = arm(at: at, radiusM: stoppedConfig?.radiusM ?? defaultRadiusM);
    alarmScreenError = err;
    if (err != null) notifyListeners();
  }

  /// Close the alarm screen after Stop, leaving the watch as it is.
  void closeAlarmScreen() {
    offerRearm = false;
    alarmScreenError = null;
    notifyListeners();
  }

  /// Back while armed: keep running in the background.
  void moveToBackground() => unawaited(service.moveToBackground());

  void dismissRestoreError() {
    restoreError = null;
    notifyListeners();
  }
}
