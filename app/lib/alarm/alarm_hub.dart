// SPDX-License-Identifier: GPL-3.0-or-later

/// The one owner of the background alarm service and the alarm sound, for
/// the anchor watch and the man-overboard (MOB) watch.
///
/// Each kind keeps its own state: whether it needs the service ([setActive])
/// and whether it holds the sound ([sound], [silence]). The service runs
/// while any kind is active; the player stops only when no kind holds the
/// sound. So one watch ending or being stopped never takes the service or
/// the sound from the other.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';

import '../anchor/alarm_service.dart';

enum AlarmKind { anchor, mob }

/// Told by both watches when the alarm sound did not start. What went
/// wrong is in the log only: it is no help to a person in an emergency.
const noAlarmSoundText = 'NO ALARM SOUND. Stay on watch.';

/// The longest the hub waits for the alarm player to stop. The player
/// bounds its own stop the same way and throws; either way the failure is
/// told.
const playerCallTimeout = Duration(seconds: 10);

/// The longest the hub waits for one service start, stop or check.
const serviceCallTimeout = Duration(seconds: 10);

/// Told on the anchor page and chart when the service did not start in
/// time.
const serviceStartTimeoutText =
    'The alarm service did not start in time. '
    'Keep Dhruva open with the screen on.';

class AlarmHub extends ChangeNotifier {
  AlarmHub({required this.service, required this.player}) {
    _playerSub = player.interrupted.listen(_interrupted.add);
  }

  final AlarmService service;
  final AlarmPlayer player;

  StreamSubscription<void>? _playerSub;
  final _interrupted = StreamController<void>.broadcast();

  /// The sound stopped by itself (audio focus, a player error). Each
  /// holder decides whether to sound again.
  Stream<void> get interrupted => _interrupted.stream;

  /// The sound is going again after failures.
  Stream<void> get recovered => player.recovered;

  /// Why the background service could not start, until it can.
  String? serviceError;

  /// Why the alarm cannot show as a notification (e.g. notifications off).
  String? notificationWarning;

  /// The crew tapped Stop on [AlarmKind]'s alarm notification.
  Stream<AlarmKind> get stopTaps => service.stopTaps;

  /// Tell the service what is watched now, even if that did not change
  /// (nothing, at start-up). The platform keeps a copy to sound by when
  /// the app is gone; this replaces a copy left from an earlier run.
  void confirmWatching() {
    _tellService();
  }

  /// Why the alarm sound cannot play (no sound player on Linux), checked
  /// when a watch is armed and at start-up while one is armed. Null when
  /// it can, or while nothing is armed.
  String? soundPlayerWarning;

  // The service.

  final _active = <AlarmKind>{};

  /// The service was last asked to start (true) or stop (false). Set
  /// when asked, not on success, so a failed start is not retried on
  /// every state change.
  bool _serviceOn = false;

  /// Starts and stops of the service run one after another on this chain.
  Future<void> _serviceChain = Future<void>.value();

  bool _disposed = false;

  /// A track is recorded or a route followed (the engine says so, through
  /// [setKeepGps]): the GPS must keep running with the screen off.
  bool _recording = false;
  bool _following = false;

  /// The kinds the service is told about: those active, and those that
  /// hold the sound (an alarm that sounds is watched too).
  Set<AlarmKind> get _watched => {..._active, ..._holds.keys};

  /// The service runs while any kind is active or holds the sound (an
  /// alarm that sounds must keep the process alive), or while the GPS must
  /// keep running. It is one service for all of these, never two.
  bool get _anyActive =>
      _active.isNotEmpty || _holds.isNotEmpty || _recording || _following;

  /// The service's own words for the last settings change it could not
  /// make, while it is shown in [serviceError].
  String? _changeError;

  /// Tell the service what it is for now. A settings change it cannot make
  /// is shown as [serviceError] until a later call works.
  void _tellService() {
    unawaited(
      service
          .setWatching(_watched, recording: _recording, following: _following)
          .then(
            (_) {
              final failed = _changeError;
              if (failed == null) return;
              _changeError = null;
              if (serviceError == failed) {
                serviceError = null;
                _notify();
              }
            },
            onError: (Object e) {
              debugPrint('Alarm hub: telling the service what it watches: $e');
              if (e is! ServiceChangeFailed) return;
              _changeError = e.message;
              if (serviceError != e.message) {
                serviceError = e.message;
                _notify();
              }
            },
          ),
    );
  }

  /// Keep the GPS running with the screen off while a track records or a
  /// route is followed (the engine's request). The alarm kinds share the
  /// same service: it stays on while either needs it.
  void setKeepGps({required bool recording, required bool following}) {
    if (recording == _recording && following == _following) return;
    _recording = recording;
    _following = following;
    _tellService();
    _syncService();
  }

  /// The background service runs while any kind is active.
  void setActive(AlarmKind kind, bool active) {
    final changed = active ? _active.add(kind) : _active.remove(kind);
    if (changed) {
      _tellService();
    }
    _syncService();
  }

  /// Bring the service in line with whether any kind is active, after any
  /// start or stop already under way. Without the chain a stop still in
  /// flight could land after a quick re-arm's start, leaving the watch on
  /// with no service (no wake lock, no watchdog).
  void _syncService() {
    if (_serviceOn == _anyActive) return;
    _serviceChain = _serviceChain.then((_) => _reconcileService());
  }

  /// Checks [_anyActive] again after every await: it may have changed
  /// since. Every step is bounded by [serviceCallTimeout], so a hung
  /// platform call never holds up the steps behind it (e.g. a quick
  /// re-arm's start behind a stop that never answers).
  Future<void> _reconcileService() async {
    while (!_disposed && _serviceOn != _anyActive) {
      if (_anyActive) {
        _serviceOn = true;
        // Outside the chain: a permission dialog may never be answered.
        unawaited(_askNotifications());
        String? err;
        final start = service.start();
        try {
          err = await start.timeout(serviceCallTimeout);
        } on TimeoutException {
          err = serviceStartTimeoutText;
          // It may still land: after everything stopped (stop it again) or
          // while still active (then it did start).
          unawaited(start.then(_afterLateStart, onError: (_) {}));
        } catch (e) {
          debugPrint('Alarm hub: the service did not start: $e');
          err = serviceCouldNotStartText;
        }
        String? warning;
        try {
          warning = await service.notificationProblem().timeout(
            serviceCallTimeout,
          );
        } catch (e) {
          debugPrint('Alarm hub: notification check failed: $e');
          warning = notificationWarning;
        }
        // At every start, GPS only too: an alarm kind may join this running
        // service later, and the checks run only here.
        final sound = await _soundCheck();
        if (!_anyActive) continue; // stopped meanwhile: the stop clears these
        if (err == null) {
          // A restarted service keeps its old notification: say again what
          // it is for now.
          _tellService();
        }
        if (err != serviceError ||
            warning != notificationWarning ||
            sound != soundPlayerWarning) {
          serviceError = err;
          notificationWarning = warning;
          soundPlayerWarning = sound;
          _notify();
        }
      } else {
        _serviceOn = false;
        serviceError = null;
        soundPlayerWarning = null;
        _notify();
        final stop = service.stop();
        try {
          await stop.timeout(serviceCallTimeout);
        } catch (e) {
          debugPrint('Alarm hub: service stop failed or hung: $e');
          // A stop that lands late may end the service a new start has
          // made since: then start it again.
          unawaited(stop.then((_) => _afterLateStop(), onError: (_) {}));
        }
      }
    }
  }

  /// Whether the alarm sound can play. A check that fails, hangs or throws
  /// is a warning, never silence.
  Future<String?> _soundCheck() async {
    try {
      return await player.soundProblem().timeout(serviceCallTimeout);
    } catch (e) {
      debugPrint('Alarm hub: sound player check failed: $e');
      return soundCheckFailedText;
    }
  }

  /// Check again what the alarm can show, e.g. when the app comes back
  /// from the system settings, and start the service again if it could
  /// not start before (Android refuses a location service started while
  /// the app is not in front). Does nothing while no watch is on.
  Future<void> recheckWarnings() async {
    if (_disposed || !_anyActive) return;
    if (serviceError != null && _serviceOn) {
      _serviceOn = false;
      _syncService();
      await _serviceChain;
      return; // the start checks the warnings too
    }
    String? notes;
    try {
      notes = await service.notificationProblem().timeout(serviceCallTimeout);
    } catch (e) {
      debugPrint('Alarm hub: notification check failed: $e');
      notes = notificationWarning;
    }
    if (_disposed || !_anyActive || notes == notificationWarning) return;
    notificationWarning = notes;
    _notify();
  }

  void _afterLateStart(String? err) {
    if (_disposed) return;
    if (!_anyActive) {
      // Stopped since: the stop may have run before this start landed,
      // leaving the service (and its notification) on. Stop it again.
      debugPrint('Alarm hub: a late service start landed with nothing on');
      _serviceOn = true;
      _syncService();
      return;
    }
    if (!_serviceOn || serviceError != serviceStartTimeoutText) return;
    serviceError = err;
    _notify();
  }

  void _afterLateStop() {
    if (_disposed || !_anyActive || !_serviceOn) return;
    debugPrint('Alarm hub: a late service stop landed while a watch is on');
    _serviceOn = false;
    _syncService();
  }

  /// Ask for notification permission, then check again what the alarm
  /// can show. Never awaited by the service chain.
  Future<void> _askNotifications() async {
    try {
      await service.requestNotificationPermission();
    } catch (e) {
      debugPrint('Alarm hub: notification permission request failed: $e');
    }
    if (_disposed || !_anyActive) return;
    try {
      final warning = await service.notificationProblem().timeout(
        serviceCallTimeout,
      );
      if (_disposed || !_anyActive || warning == notificationWarning) return;
      notificationWarning = warning;
      _notify();
    } catch (e) {
      debugPrint('Alarm hub: notification check failed: $e');
    }
  }

  void _notify() {
    if (!_disposed) notifyListeners();
  }

  // The sound.

  /// Each kind that wants the sound, with the reason its notification
  /// shows.
  final _holds = <AlarmKind, String>{};

  bool holds(AlarmKind kind) => _holds.containsKey(kind);

  /// Start (or keep) the sound for [kind] and show its notification. The
  /// notification is shown once per reason; the player is asked every time
  /// (so a sound that failed to stop, or was interrupted, plays again).
  /// Throws if the sound cannot be started; [kind] still holds it then.
  Future<void> sound(AlarmKind kind, String reason) async {
    final before = _holds[kind];
    _holds[kind] = reason;
    _syncService();
    // The sound first: nothing the notification does may skip it.
    final playing = Future<void>.sync(player.play);
    if (before != reason) _show(kind, reason);
    await playing;
  }

  /// Change the reason on [kind]'s notification while it holds the sound.
  void updateAlarm(AlarmKind kind, String reason) {
    if (_holds[kind] == null || _holds[kind] == reason) return;
    _holds[kind] = reason;
    _show(kind, reason);
  }

  void _show(AlarmKind kind, String reason) {
    try {
      unawaited(
        service.showAlarm(kind, reason).catchError((Object e) {
          debugPrint('Alarm hub: showing the alarm failed: $e');
        }),
      );
    } catch (e) {
      debugPrint('Alarm hub: showing the alarm failed: $e');
    }
  }

  /// Drop [kind]'s hold and clear its notification. The player stops only
  /// when no kind holds the sound; this returns normally when [kind] no
  /// longer needs it, even if another kind keeps it on. Throws when a stop
  /// that was needed failed or did not answer.
  ///
  /// With nothing held it still stops the player: that is how a Stop that
  /// failed earlier (the sound may be on) is tried again.
  Future<void> silence(AlarmKind kind) async {
    _holds.remove(kind);
    try {
      // No await between the check and the call: a [sound] that follows
      // calls the player after this stop, so its play is never undone.
      if (_holds.isNotEmpty) return;
      try {
        await player.stop().timeout(playerCallTimeout);
      } catch (_) {
        // Another kind took the sound while this stop was in flight: the
        // stop was not needed after all, and that kind has played it again.
        if (_holds.isNotEmpty) return;
        rethrow;
      }
    } finally {
      // Not if the kind sounded again meanwhile: its notification is new.
      if (!holds(kind)) unawaited(service.clearAlarm(kind));
      // A kind that only held the sound was watched through it.
      if (!holds(kind) && !_active.contains(kind)) _tellService();
      _syncService(); // nothing holds the sound now: the service may stop
    }
  }

  Future<void> moveToBackground() => service.moveToBackground();

  /// The kinds that want the app over the lock screen.
  final _lockScreen = <AlarmKind>{};

  /// The platform setting is one flag: on while any kind wants it, off only
  /// when none does. One kind's Stop never takes the other off the screen.
  Future<void> showOverLockScreen(AlarmKind kind, bool on) async {
    final was = _lockScreen.isNotEmpty;
    final hadKind = _lockScreen.contains(kind);
    if (on) {
      _lockScreen.add(kind);
    } else {
      _lockScreen.remove(kind);
    }
    final now = _lockScreen.isNotEmpty;
    if (now == was) return;
    try {
      await service.showOverLockScreen(now);
    } catch (_) {
      // The setting did not change: let the next call try again.
      if (hadKind) {
        _lockScreen.add(kind);
      } else {
        _lockScreen.remove(kind);
      }
      rethrow;
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _playerSub?.cancel();
    _interrupted.close();
    super.dispose();
  }
}
