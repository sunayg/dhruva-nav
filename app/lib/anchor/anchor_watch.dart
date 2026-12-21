// SPDX-License-Identifier: GPL-3.0-or-later

/// The app-wide anchor watch: follows the engine's anchor state, runs the
/// background service while armed and sounds the alarm. The engine decides
/// every alarm; this only shows and sounds what it decided.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:latlong2/latlong.dart';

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

/// The longest the watch waits for one service start, stop or check.
const serviceCallTimeout = Duration(seconds: 10);

/// Told on the anchor page and chart when the service did not start in
/// time.
const serviceStartTimeoutText =
    'The background anchor watch did not start in time. '
    'Keep Dhruva open with the screen on.';

/// Told on the alarm screen when stopping the sound failed.
const soundMayBeOnText = 'Sound may still be on — tap Stop again.';

/// The chart strip after the alarm screen was closed with the sound
/// maybe still on.
const soundMayBeOnStripText = 'SOUND MAY STILL BE ON';

const monitorLostText =
    "ANCHOR WATCH NOT MONITORED — Dhruva's engine stopped sending updates. "
    'Restart Dhruva.';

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

/// A failed engine call in words. Not only [BridgeError]: a Rust panic
/// arrives as flutter_rust_bridge's PanicException.
String _errorText(Object e) => switch (e) {
  BridgeError(message: '') => 'engine error: ${e.kind.name}',
  BridgeError() => e.message,
  _ => '$e',
};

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

  /// The service was last asked to start (true) or stop (false). Set
  /// when asked, not on success, so a failed start is not retried on
  /// every state change.
  bool _serviceOn = false;

  /// Starts and stops of the service run one after another on this chain.
  Future<void> _serviceChain = Future<void>.value();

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
  /// [alarmReason]). Cleared by every anchor state change.
  double? outsideM;

  bool get armed => state.kind != AnchorStateKind.disarmed;

  /// The full-screen alarm is up.
  bool get showAlarmScreen =>
      sounding ||
      stopping ||
      stopFailed ||
      offerRearm ||
      alarmScreenError != null;

  /// The alarm screen may offer Close although the sound may be on.
  bool get mayCloseAnyway => stopFailed && failedStops >= closeAfterFailedStops;

  String _reason(AnchorStateDto s) =>
      alarmReason(s, outsideM: s == state ? outsideM : null);

  /// One line for the sheet and the chart: never "OK" in an alarm state and
  /// never a placeholder distance before a fix.
  String get statusText {
    if (state.isAlarm) return _reason(state);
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
  ///
  /// Never throws: any engine failure (a BridgeError, or a Rust panic) is
  /// told on the chart instead.
  void start() {
    try {
      _sub = api.events().listen(_onEvent, onDone: _onEventsDone);
    } catch (e) {
      debugPrint('Anchor watch: no engine events: $e');
      // Treated as an event stream that ended at once.
      scheduleMicrotask(_onEventsDone);
    }
    _playerSub = player.interrupted.listen((_) => _onPlayerInterrupted());
    _recoveredSub = player.recovered.listen((_) {
      if (soundError == null) return;
      soundError = null;
      notifyListeners();
    });
    try {
      restoreError = api.anchorRestoreError();
    } catch (e) {
      restoreError = _errorText(e);
    }
    try {
      _apply(api.anchorState());
    } catch (e) {
      final why = 'Could not read the anchor watch: ${_errorText(e)}';
      serviceError = why;
      // Shown on the chart until dismissed: the watch may be armed.
      restoreError ??= why;
    }
  }

  @override
  void dispose() {
    _disposed = true;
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
        if (f == null || !armed || _awaitArmEvent) return;
        // Simulator fixes stop reaching the watch once a device fix has
        // (engine latch); they count only through a Watching distance.
        if (f.source == FixSourceDto.simulator) return;
        // Display only; mirrors the engine's "good fix" rule.
        final r = config?.radiusM;
        final acc = f.accuracyM;
        if (acc != null && r != null && !(acc <= r / 2)) return;
        var changed = !hasFix;
        hasFix = true;
        if (_heldOutside(f) case final m when m != outsideM) {
          final nowOutside = outsideM == null && m != null;
          outsideM = m;
          changed = true;
          // The notification says the same as the screen; updated once,
          // not on every fix (each update would alert again).
          if (nowOutside && sounding && alarm == state) {
            unawaited(service.showAlarm(alarmText));
          }
        }
        if (changed) notifyListeners();
      case EngineEventKind.follow:
      case EngineEventKind.chartsChanged:
      // The MOB alarm is not the anchor watch's; the MOB screens use it.
      case EngineEventKind.mob:
        break;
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
    final m = const Distance().as(
      LengthUnit.Meter,
      LatLng(cfg.anchor.lat, cfg.anchor.lon),
      LatLng(f.pos.lat, f.pos.lon),
    );
    return m > cfg.radiusM ? m : null;
  }

  void _apply(AnchorStateDto s) {
    if (s != state) outsideM = null;
    state = s;
    if (s.kind == AnchorStateKind.disarmed) {
      hasFix = false;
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
      // A distance or bearing other than the placeholder means a good fix.
      if (s.kind == AnchorStateKind.watching &&
          ((s.distanceM ?? 0) != 0 || (s.bearingDeg ?? 0) != 0)) {
        hasFix = true;
      }
    }
    _syncService();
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

  /// Bring the service in line with [armed], after any start or stop
  /// already under way. Without the chain a stop still in flight from
  /// Stop could land after a quick re-arm's start, leaving the watch armed
  /// with no service (no wake lock, no watchdog).
  void _syncService() {
    if (_serviceOn == armed) return;
    _serviceChain = _serviceChain.then((_) => _reconcileService());
  }

  /// Checks [armed] again after every await: it may have changed since.
  /// Every step is bounded by [serviceCallTimeout], so a hung platform
  /// call never holds up the steps behind it (e.g. a quick re-arm's start
  /// behind a stop that never answers).
  Future<void> _reconcileService() async {
    while (!_disposed && _serviceOn != armed) {
      if (armed) {
        _serviceOn = true;
        // Outside the chain: a permission dialog may never be answered.
        unawaited(_askNotifications());
        String? err;
        final start = service.start();
        try {
          err = await start.timeout(serviceCallTimeout);
        } on TimeoutException {
          err = serviceStartTimeoutText;
          // It may still land: after a disarm (stop it again) or while
          // still armed (then it did start).
          unawaited(start.then(_afterLateStart, onError: (_) {}));
        } catch (e) {
          err =
              'The background anchor watch could not start ($e). '
              'Keep Dhruva open with the screen on.';
        }
        String? warning;
        try {
          warning = await service.notificationProblem().timeout(
            serviceCallTimeout,
          );
        } catch (e) {
          debugPrint('Anchor watch: notification check failed: $e');
          warning = notificationWarning;
        }
        if (!armed) continue; // disarmed meanwhile: the stop clears these
        if (err != serviceError || warning != notificationWarning) {
          serviceError = err;
          notificationWarning = warning;
          _notify();
        }
      } else {
        _serviceOn = false;
        serviceError = null;
        _notify();
        final stop = service.stop();
        try {
          await stop.timeout(serviceCallTimeout);
        } catch (e) {
          debugPrint('Anchor watch: service stop failed or hung: $e');
          // A stop that lands late may end the service a re-arm has
          // started since: then start it again.
          unawaited(stop.then((_) => _afterLateStop(), onError: (_) {}));
        }
      }
    }
  }

  void _afterLateStart(String? err) {
    if (_disposed) return;
    if (!armed) {
      // Disarmed since: the stop may have run before this start landed,
      // leaving the service (and its notification) on. Stop it again.
      debugPrint('Anchor watch: a late service start landed while disarmed');
      _serviceOn = true;
      _syncService();
      return;
    }
    if (!_serviceOn || serviceError != serviceStartTimeoutText) return;
    serviceError = err;
    _notify();
  }

  void _afterLateStop() {
    if (_disposed || !armed || !_serviceOn) return;
    debugPrint('Anchor watch: a late service stop landed while armed');
    _serviceOn = false;
    _syncService();
  }

  /// Ask for notification permission, then check again what the alarm
  /// can show. Never awaited by the service chain.
  Future<void> _askNotifications() async {
    try {
      await service.requestNotificationPermission();
    } catch (e) {
      debugPrint('Anchor watch: notification permission request failed: $e');
    }
    if (_disposed || !armed) return;
    try {
      final warning = await service.notificationProblem().timeout(
        serviceCallTimeout,
      );
      if (_disposed || !armed || warning == notificationWarning) return;
      notificationWarning = warning;
      _notify();
    } catch (e) {
      debugPrint('Anchor watch: notification check failed: $e');
    }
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
    } catch (e) {
      return 'Could not set the anchor alarm: $e.';
    }
    restoreError = null;
    hasFix = false;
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
      return 'Could not turn the anchor watch off: ${_errorText(e)}. '
          'It is still on.';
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
          'Could not turn the anchor watch off: ${_errorText(e)}. '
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
      failedStops = 0;
      soundMayBeOn = false;
      // A new alarm may have started while this stop was in flight: leave
      // its screen and its sound error alone.
      if (!sounding) {
        soundError = null;
        _setOverLockScreen(false);
      }
    } catch (e) {
      if (sounding) return; // a new alarm took over; its Stop will retry
      stopFailed = true;
      failedStops++;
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
      await player.stop().timeout(playerCallTimeout);
      soundMayBeOn = false;
    } catch (e) {
      debugPrint('Alarm stop from the chart strip failed: $e');
    } finally {
      silencing = false;
      _notify();
    }
  }

  /// Back while armed: keep running in the background.
  void moveToBackground() => unawaited(service.moveToBackground());

  void dismissRestoreError() {
    restoreError = null;
    notifyListeners();
  }
}
