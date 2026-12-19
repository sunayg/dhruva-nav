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

String _accuracy(double? m) =>
    m == null || !m.isFinite || m > 1e6 ? 'accuracy unknown' : '±${_metres(m)}';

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
  /// not start the sound again for the same alarm.
  bool _acked = false;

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

  bool get armed => state.kind != AnchorStateKind.disarmed;

  /// The full-screen alarm is up.
  bool get showAlarmScreen =>
      sounding || offerRearm || alarmScreenError != null;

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
    _sub = api.events().listen(_onEvent);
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
    super.dispose();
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
      } else if (!_acked) {
        alarm = s;
        unawaited(_startSound(s));
      }
    } else if (!sounding) {
      _acked = false;
    }
    notifyListeners();
  }

  Future<void> _startService() async {
    _serviceOn = true;
    final err = await service.start();
    if (err != serviceError) {
      serviceError = err;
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
    soundError = null;
    offerRearm = false;
    alarmScreenError = null;
    notifyListeners();
    unawaited(service.showAlarm(alarmReason(s)));
    try {
      await player.play();
    } catch (e) {
      soundError = 'THE ALARM SOUND FAILED ($e). Stay on watch.';
      notifyListeners();
    }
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
    _acked = false;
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
  /// re-arm.
  Future<void> stopAlarm() async {
    stoppedConfig = config ?? stoppedConfig;
    sounding = false;
    notifyListeners();
    try {
      await player.stop();
    } catch (e) {
      soundError = 'The alarm sound could not be stopped: $e';
    }
    unawaited(service.clearAlarm());
    try {
      api.disarmAnchor();
      offerRearm = true;
      alarmScreenError = null;
    } on BridgeError catch (e) {
      // Still armed and maybe still in alarm: do not sound again for this
      // alarm, but say so plainly and keep the service.
      _acked = true;
      alarmScreenError =
          'Could not turn the anchor watch off: ${_bridgeText(e)}. '
          'It is still on.';
    }
    notifyListeners();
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
