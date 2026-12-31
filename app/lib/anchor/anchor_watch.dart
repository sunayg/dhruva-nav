// SPDX-License-Identifier: GPL-3.0-or-later

/// The app-wide anchor watch: follows the engine's anchor state, runs the
/// background service while armed and sounds the alarm. The engine decides
/// every alarm; this only shows and sounds what it decided.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:latlong2/latlong.dart';

import '../engine/engine_api.dart';
import '../alarm/alarm_hub.dart';
import '../widgets/wrong_text.dart';

export '../alarm/alarm_hub.dart'
    show playerCallTimeout, serviceCallTimeout, serviceStartTimeoutText;

/// Radius the anchor sheet starts at, and its limits, in metres.
const defaultRadiusM = 40.0;
const minRadiusM = 10.0;
const maxRadiusM = 300.0;

/// After a Stop whose disarm failed, the alarm sounds again after this
/// long if the watch is still in alarm.
const resoundAfter = Duration(minutes: 2);

/// Told on the alarm screen when stopping the sound failed.
const soundMayBeOnText = 'Sound may still be on — tap Stop again.';

/// The chart strip after the alarm screen was closed with the sound
/// maybe still on.
const soundMayBeOnStripText = 'SOUND MAY STILL BE ON';

const monitorLostText =
    "ANCHOR WATCH NOT MONITORED — Dhruva's engine stopped sending updates. "
    'Restart Dhruva.';

/// A watch saved by an older Dhruva came back on a phone or tablet, which
/// never runs the anchor watch (#86).
const notOnThisDeviceText =
    "NOT WATCHING THE ANCHOR — a phone or tablet can't run the anchor watch";

const _disarmed = AnchorStateDto(
  kind: AnchorStateKind.disarmed,
  isAlarm: false,
);

/// Stops that failed in a row before the alarm screen also offers Close,
/// so a player that cannot be stopped never traps the user on it.
const closeAfterFailedStops = 3;

/// Why the alarm sounds, in capitals so it reads from across a cabin.
///
/// [outsideM]: the engine holds GpsLost or PoorAccuracy until a good fix
/// inside the circle, so fixes may be back while it still says so. When
/// a good fix since then was outside the circle, this is its distance and
/// the reason says the boat is outside.
String alarmReason(AnchorStateDto s, {double? outsideM}) => switch (s.kind) {
  AnchorStateKind.dragging =>
    'ANCHOR DRAGGING — boat ${_metres(s.distanceM)} from the anchor',
  AnchorStateKind.gpsLost when outsideM != null =>
    'OUTSIDE ANCHOR CIRCLE — GPS was lost; boat ${_metres(outsideM)} '
        'from the anchor',
  AnchorStateKind.gpsLost => 'GPS LOST — no position for 30 seconds',
  AnchorStateKind.poorAccuracy when outsideM != null =>
    'OUTSIDE ANCHOR CIRCLE — GPS accuracy was poor; boat '
        '${_metres(outsideM)} from the anchor',
  AnchorStateKind.poorAccuracy =>
    'POOR GPS ACCURACY — ${_accuracy(s.accuracyM)}, '
        'too poor to watch the anchor',
  AnchorStateKind.notOnThisDevice => notOnThisDeviceText,
  // Not alarms; here so the switch is complete.
  AnchorStateKind.watching => 'Anchor watch on',
  AnchorStateKind.disarmed => 'Anchor watch off',
};

/// The alarm screen's title: what is wrong, in a few words. The figures
/// are on the screen; [alarmReason] says it all in one line for the
/// notification. [outsideM] as there.
String alarmTitle(AnchorStateDto s, {double? outsideM}) => switch (s.kind) {
  AnchorStateKind.dragging => 'ANCHOR DRAGGING',
  AnchorStateKind.gpsLost ||
  AnchorStateKind.poorAccuracy when outsideM != null => 'OUTSIDE ANCHOR CIRCLE',
  AnchorStateKind.gpsLost => 'GPS LOST',
  AnchorStateKind.poorAccuracy => 'POOR GPS ACCURACY',
  _ => alarmReason(s),
};

/// The line under [alarmTitle], or null when the title says it all.
String? alarmDetail(AnchorStateDto s, {double? outsideM}) => switch (s.kind) {
  AnchorStateKind.gpsLost when outsideM != null => 'GPS was lost',
  AnchorStateKind.gpsLost => 'No position for 30 seconds',
  AnchorStateKind.poorAccuracy when outsideM != null => 'GPS accuracy was poor',
  AnchorStateKind.poorAccuracy =>
    '${_accuracy(s.accuracyM)}, too poor to watch the anchor',
  _ => null,
};

const _directions = [
  'north',
  'north-east',
  'east',
  'south-east',
  'south',
  'south-west',
  'west',
  'north-west',
];

/// The eighth of the compass that [deg] (true) falls in.
String anchorDirection(double deg) => _directions[(deg / 45).round() % 8];

/// A value that is not a number is as good as none (and cannot be rounded).
String _metres(double? m) =>
    m == null || !m.isFinite ? '? m' : '${m.round()} m';

/// The engine sends no accuracy when the GPS reported none usable.
String _accuracy(double? m) =>
    m == null || !m.isFinite ? 'accuracy unknown' : '±${_metres(m)}';

String _bearing(double? deg) => deg == null || !deg.isFinite
    ? ''
    : ', bearing ${deg.round().remainder(360).toString().padLeft(3, '0')}°';

/// The clear message for a failed arm (amendment item 1).
String armErrorText(BridgeError e) => switch (e.kind) {
  BridgeErrorKind.notBoatGps =>
    'This device is not the Boat GPS. Set it in Settings, GPS.',
  BridgeErrorKind.noFix =>
    'No GPS position yet. Wait for a position, then drop anchor.',
  BridgeErrorKind.invalidInput =>
    'The anchor radius or position is not valid'
        '${e.message.isEmpty ? '' : ': ${e.message}'}.',
  _ =>
    'Could not set the anchor alarm'
        '${e.message.isEmpty ? ' (${e.kind.name})' : ': ${e.message}'}.',
};

/// A failed engine call in the engine's own words, or null. Not only
/// [BridgeError] can be thrown (a Rust panic arrives as
/// flutter_rust_bridge's PanicException): any other exception goes to the
/// log, never on screen.
String? _errorText(Object e) {
  debugPrint('Anchor watch: ${e is BridgeError ? '${e.kind.name}: ' : ''}$e');
  return switch (e) {
    BridgeError(message: '') => null,
    BridgeError() => e.message,
    _ => null,
  };
}

/// ": why" after what failed, or nothing (see [_errorText]).
String _why(Object e) => switch (_errorText(e)) {
  null => '',
  final why => ': $why',
};

/// The whole line when the anchor watch could not be read.
String _unread(Object e) =>
    'Could not read the anchor watch${_why(e)}'
    '${isWordlessError(e) ? '.' : ''}${wrongTail(e)}';

class AnchorWatch extends ChangeNotifier {
  AnchorWatch({required this.api, required this.hub});

  final EngineApi api;

  /// Owns the background service and the sound, shared with the MOB watch.
  /// Not disposed here: the app disposes it.
  final AlarmHub hub;

  StreamSubscription<EngineEventDto>? _sub;
  StreamSubscription<void>? _playerSub;
  StreamSubscription<void>? _recoveredSub;
  StreamSubscription<AlarmKind>? _stopTapSub;

  /// The engine's latest anchor state.
  AnchorStateDto state = _disarmed;

  /// Anchor position and radius while armed.
  AnchorConfigDto? config;

  /// Why the saved watch could not be restored at start-up, until the user
  /// arms or dismisses it.
  String? restoreError;

  /// The engine's restore error as last read. The engine can set, change
  /// or clear it after start-up; it is read again on every Anchor event,
  /// and a change replaces [restoreError] (even one the crew dismissed).
  String? _engineRestoreError;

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
  String? get notificationWarning => hub.notificationWarning;

  /// Why the alarm sound cannot play (no sound player), or null.
  String? get soundPlayerWarning => hub.soundPlayerWarning;

  /// Shown after Stop alarm: the watch is off, offer to re-arm.
  bool offerRearm = false;

  /// The watch that was on when the alarm was stopped, for "re-arm at the
  /// same spot".
  AnchorConfigDto? stoppedConfig;

  /// Why the background service could not start, told on the anchor sheet
  /// and chart.
  String? get serviceError => hub.serviceError;

  /// Problems told on the alarm screen or anchor sheet until resolved.
  String? soundError;
  String? alarmScreenError;

  /// Stopping the sound failed or did not answer: it may still be on. The
  /// alarm screen stays up with a Stop button that tries again.
  bool stopFailed = false;

  /// Stops that failed in a row (reset by one that works, or a new alarm).
  int failedStops = 0;

  /// A Stop is in flight: the alarm screen says "Stopping…".
  bool stopping = false;

  /// The alarm screen was closed although stopping the sound had failed:
  /// the chart shows a strip with a Stop that only silences (never
  /// disarms). Cleared only by a stop that works. Not kept across a
  /// restart of the app (process death ends the sound too).
  bool soundMayBeOn = false;

  /// A strip Stop is in flight.
  bool silencing = false;

  /// Stop was tapped for a new alarm while an earlier stop was in flight.
  bool _stopAgain = false;

  /// While the engine holds GpsLost or PoorAccuracy: the distance of the
  /// latest good fix since, if it was outside the circle (see
  /// [alarmReason]). Cleared by every anchor state change, except a new
  /// distance or bearing of the same held alarm.
  double? outsideM;

  bool get armed => state.kind != AnchorStateKind.disarmed;

  /// Whether this device may run the anchor watch: false on a phone or
  /// tablet, whose own GPS is carried. The engine decides, and refuses to
  /// arm there whatever the screen shows; an engine error counts as
  /// allowed so a glitch never hides the watch where it works.
  bool get allowedHere {
    try {
      return api.anchorAllowed();
    } catch (_) {
      return true;
    }
  }

  /// The full-screen alarm is up.
  bool get showAlarmScreen =>
      sounding ||
      stopping ||
      stopFailed ||
      offerRearm ||
      alarmScreenError != null;

  /// The last position is too old to be where the boat is now. An engine
  /// error counts as old: an old place is never shown as the current one.
  bool get positionOld {
    try {
      return api.positionIsOld();
    } catch (_) {
      return true;
    }
  }

  /// There is a position, and it is current.
  bool get hasPosition {
    try {
      return api.lastFix() != null && !api.positionIsOld();
    } catch (_) {
      return false;
    }
  }

  /// How far the boat is now from the anchor of the stopped watch, or null
  /// when there is no current position good enough to say (the engine's
  /// "good fix" rule). Display only.
  double? get boatFromStoppedM {
    final cfg = stoppedConfig;
    if (cfg == null || !hasPosition) return null;
    final f = api.lastFix()!;
    final acc = f.accuracyM;
    if (acc != null && !(acc <= cfg.radiusM / 2)) return null;
    return _metresFrom(cfg.anchor, f.pos);
  }

  static double _metresFrom(LatLonDto a, LatLonDto b) => const Distance().as(
    LengthUnit.Meter,
    LatLng(a.lat, a.lon),
    LatLng(b.lat, b.lon),
  );

  /// The alarm screen may offer Close although the sound may be on.
  bool get mayCloseAnyway => stopFailed && failedStops >= closeAfterFailedStops;

  String _reason(AnchorStateDto s) =>
      alarmReason(s, outsideM: s == state ? outsideM : null);

  /// One line for the sheet and the chart: never "OK" in an alarm state and
  /// no distance until the engine has had a good fix since arming (it then
  /// sends one, also 0 m).
  String get statusText {
    if (state.isAlarm) return _reason(state);
    return switch (state.kind) {
      AnchorStateKind.disarmed => 'Anchor watch off',
      _ when state.distanceM == null => 'Waiting for GPS…',
      _ => _watchingLine(),
    };
  }

  /// On the anchor itself there is no direction to it.
  String _watchingLine() {
    final distance = _metres(state.distanceM);
    final bearing = distance == '0 m' ? '' : _bearing(state.bearingDeg);
    return 'Watching — boat $distance from anchor$bearing';
  }

  /// The distance as a figure: "12 m", or "—" before the first good fix.
  String get distanceText {
    final m = state.distanceM;
    return m == null || !m.isFinite ? '—' : _metres(m);
  }

  /// Subscribe to engine events FIRST, then read the state (there is no
  /// initial Anchor event), as on the chart screen.
  ///
  /// Never throws: any engine failure (a BridgeError, or a Rust panic) is
  /// told on the chart instead.
  /// [start] read the engine's anchor state: whether it is armed is known.
  bool stateRead = false;

  void start() {
    try {
      _sub = api.events().listen(_onEvent, onDone: _onEventsDone);
    } catch (e) {
      debugPrint('Anchor watch: no engine events: $e');
      // Treated as an event stream that ended at once.
      scheduleMicrotask(_onEventsDone);
    }
    hub.addListener(_onHubChanged);
    _playerSub = hub.interrupted.listen((_) => _onPlayerInterrupted());
    // Stop on the alarm notification: the same as the screen's Stop. A
    // tap on a notification left from an alarm already stopped does
    // nothing (it must not disarm a quiet watch).
    _stopTapSub = hub.stopTaps.listen((kind) {
      if (kind != AlarmKind.anchor || _disposed) return;
      if (sounding || stopFailed) unawaited(stopAlarm());
    });
    _recoveredSub = hub.recovered.listen((_) {
      if (soundError == null) return;
      soundError = null;
      notifyListeners();
    });
    try {
      restoreError = _engineRestoreError = api.anchorRestoreError();
    } catch (e) {
      restoreError = _errorText(e) ?? _unread(e);
    }
    try {
      _apply(api.anchorState());
      stateRead = true;
    } catch (e) {
      final why = _unread(e);
      hub.serviceError = why;
      // Shown on the chart until dismissed: the watch may be armed.
      restoreError ??= why;
    }
  }

  @override
  void dispose() {
    _disposed = true;
    hub.removeListener(_onHubChanged);
    _sub?.cancel();
    _playerSub?.cancel();
    _recoveredSub?.cancel();
    _stopTapSub?.cancel();
    _resound?.cancel();
    super.dispose();
  }

  /// The service or notification state changed.
  void _onHubChanged() => _notify();

  void _rereadRestoreError() {
    final String? now;
    try {
      now = api.anchorRestoreError();
    } catch (e) {
      debugPrint('Anchor watch: could not re-read the restore error: $e');
      return;
    }
    if (now == _engineRestoreError) return;
    _engineRestoreError = now;
    restoreError = now;
    notifyListeners();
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
    if (a != null && a.isAlarm) return _reason(a);
    if (monitorLost) return monitorLostText;
    return a == null ? 'ANCHOR ALARM' : _reason(a);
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
      await hub.sound(AlarmKind.anchor, alarmText);
      if (soundError != null && sounding) {
        soundError = null;
        notifyListeners();
      }
    } catch (e) {
      debugPrint('Anchor watch: the alarm sound did not start: $e');
      if (!sounding) return;
      soundError = noAlarmSoundText;
      notifyListeners();
    }
  }

  void _onEvent(EngineEventDto e) {
    switch (e.kind) {
      case EngineEventKind.anchor:
        _rereadRestoreError();
        final s = e.anchor;
        if (s != null) _apply(s);
      case EngineEventKind.fix:
        final f = e.fix;
        // The alarm screen shows where the boat is, also once disarmed.
        if (showAlarmScreen) notifyListeners();
        if (f == null || !armed || _awaitArmEvent) return;
        // Simulator fixes stop reaching the watch once a device fix has
        // (engine latch): one cannot say where the boat is.
        if (f.source == FixSourceDto.simulator) return;
        // Display only; mirrors the engine's "good fix" rule.
        final r = config?.radiusM;
        final acc = f.accuracyM;
        if (acc != null && r != null && !(acc <= r / 2)) return;
        if (_heldOutside(f) case final m when m != outsideM) {
          final nowOutside = outsideM == null && m != null;
          outsideM = m;
          // The notification says the same as the screen; updated once,
          // not on every fix (each update would alert again).
          if (nowOutside && sounding && alarm == state) {
            hub.updateAlarm(AlarmKind.anchor, alarmText);
          }
          notifyListeners();
        }
      case EngineEventKind.follow:
      case EngineEventKind.chartsChanged:
      case EngineEventKind.dataChanged:
      case EngineEventKind.dataStore:
      case EngineEventKind.tidesChanged:
      // Plugin events are nothing for the anchor watch.
      case EngineEventKind.plugins:
      // Import progress belongs to the import screen (Task 7).
      case EngineEventKind.importProgress:
      case EngineEventKind.importEnded:
      // The MOB alarm is not the anchor watch's; the MOB screens use it.
      case EngineEventKind.mob:
      // Chart downloads never touch the anchor watch.
      case EngineEventKind.download:
      // The GPS source applies the request, not the anchor watch.
      case EngineEventKind.gpsRequest:
        break;
      // The engine's own GpsLost alarm covers a quiet GPS; the alarm screen
      // stops showing the old place as the current one.
      case EngineEventKind.positionOld:
        if (showAlarmScreen) notifyListeners();
    }
  }

  /// The distance of good fix [f] from the anchor, if the engine holds a
  /// GpsLost or PoorAccuracy alarm and [f] is outside the circle.
  double? _heldOutside(PositionFixDto f) {
    final cfg = config;
    if (cfg == null ||
        (state.kind != AnchorStateKind.gpsLost &&
            state.kind != AnchorStateKind.poorAccuracy)) {
      return null;
    }
    final m = _metresFrom(cfg.anchor, f.pos);
    return m > cfg.radiusM ? m : null;
  }

  void _apply(AnchorStateDto s) {
    if (s.kind != state.kind ||
        s.sinceMs != state.sinceMs ||
        s.accuracyM != state.accuracyM) {
      outsideM = null;
    }
    state = s;
    if (s.kind == AnchorStateKind.disarmed) {
      _awaitArmEvent = false;
      config = null;
    } else {
      _awaitArmEvent = false;
      if (config == null) {
        try {
          config = api.anchorConfig();
        } catch (_) {
          config = null;
        }
      }
    }
    hub.setActive(AlarmKind.anchor, armed);
    if (s.isAlarm) {
      if (sounding) {
        if (alarm?.kind != s.kind) {
          hub.updateAlarm(AlarmKind.anchor, alarmReason(s));
        }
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

  bool _disposed = false;

  void _notify() {
    if (!_disposed) notifyListeners();
  }

  Future<void> _startSound(AnchorStateDto s) async {
    sounding = true;
    stopFailed = false;
    failedStops = 0;
    alarm = s;
    soundError = null;
    offerRearm = false;
    alarmScreenError = null;
    notifyListeners();
    _setOverLockScreen(true);
    await _play();
  }

  /// Arm at [at], or at the boat when null. Null on success, else the
  /// message to show.
  String? arm({LatLonDto? at, required double radiusM}) {
    try {
      api.armAnchor(at, radiusM);
    } on BridgeError catch (e) {
      return armErrorText(e);
    } catch (e) {
      return 'Could not set the anchor alarm${_why(e)}.';
    }
    restoreError = null;
    _awaitArmEvent = true;
    _clearAck();
    offerRearm = false;
    alarmScreenError = null;
    try {
      config = api.anchorConfig();
    } catch (_) {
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
    } catch (e) {
      return 'Could not turn the anchor watch off${_why(e)}. '
          'It is still on.${wrongTail(e)}';
    }
  }

  /// The big Stop button: silence, then disarm (the brief), then offer to
  /// re-arm. After a stop that failed, the same button only tries to
  /// silence the sound again.
  Future<void> stopAlarm() async {
    // One Stop at a time: a second tap must not disarm twice. A tap for a
    // new alarm that came during the stop is kept and done right after.
    if (stopping) {
      if (sounding) _stopAgain = true;
      return;
    }
    final retry = !sounding && stopFailed;
    if (!retry) stoppedConfig = config ?? stoppedConfig;
    sounding = false;
    stopping = true;
    notifyListeners();
    try {
      await _stopSound();
    } finally {
      stopping = false;
    }
    if (sounding) {
      // A new alarm came while stopping: it sounds now, and is not
      // disarmed unseen. The next Stop deals with it (at once if it was
      // tapped meanwhile).
      notifyListeners();
      if (_stopAgain) {
        _stopAgain = false;
        await stopAlarm();
      }
      return;
    }
    _stopAgain = false;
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
      } catch (_) {
        // The Disarmed event will follow.
      }
    } catch (e) {
      // Still armed and maybe still in alarm: quiet for now, but sound
      // again after [resoundAfter], or at once if the alarm changes. Say so
      // plainly and keep the service.
      _acked = true;
      _ackedKind = state.kind;
      _resound?.cancel();
      _resound = Timer(resoundAfter, _resoundIfStillAlarm);
      alarmScreenError =
          'Could not turn the anchor watch off${_why(e)}. '
          'It is still on.${wrongTail(e)}';
    }
    notifyListeners();
  }

  /// Stop the sound. If that fails or does not answer, say so and keep the
  /// alarm screen (over the lock screen too) until a Stop works.
  Future<void> _stopSound() async {
    try {
      // Bounded by the hub: a stop that never answers must not block the
      // disarm.
      await hub.silence(AlarmKind.anchor);
      stopFailed = false;
      failedStops = 0;
      soundMayBeOn = false;
      // A new alarm may have started while this stop was in flight: leave
      // its screen and its sound error alone.
      if (!sounding) {
        soundError = null;
        _setOverLockScreen(false);
      }
    } catch (e) {
      debugPrint('Anchor watch: the alarm sound did not stop: $e');
      if (sounding) return; // a new alarm took over; its Stop will retry
      stopFailed = true;
      failedStops++;
      soundError = soundMayBeOnText;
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
    unawaited(hub.showOverLockScreen(AlarmKind.anchor, on));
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

  /// Close the alarm screen after Stop, leaving the watch as it is. After
  /// [closeAfterFailedStops] failed stops this closes it although the
  /// sound may still be on (one more quiet try to stop it).
  void closeAlarmScreen() {
    if (stopFailed) {
      if (!mayCloseAnyway) return;
      stopFailed = false;
      failedStops = 0;
      soundError = null;
      _setOverLockScreen(false);
      // The chart keeps a Stop for it until a stop works.
      soundMayBeOn = true;
      unawaited(silenceSound());
    }
    offerRearm = false;
    alarmScreenError = null;
    notifyListeners();
  }

  /// The chart strip's Stop after Close anyway: stop the player only (no
  /// disarm: the watch may have been re-armed since). The strip goes only
  /// when a stop works.
  Future<void> silenceSound() async {
    // A new alarm is sounding: its own screen and Stop deal with it.
    if (silencing || sounding) return;
    silencing = true;
    _notify();
    try {
      await hub.silence(AlarmKind.anchor);
      soundMayBeOn = false;
    } catch (e) {
      debugPrint('Alarm stop from the chart strip failed: $e');
    } finally {
      silencing = false;
      _notify();
    }
  }

  /// Back while armed: keep running in the background.
  void moveToBackground() => unawaited(hub.moveToBackground());

  void dismissRestoreError() {
    restoreError = null;
    notifyListeners();
  }
}
