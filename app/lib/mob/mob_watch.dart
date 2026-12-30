// SPDX-License-Identifier: GPL-3.0-or-later

/// The app-wide man-overboard (MOB) watch: follows the engine's MOB state
/// and drives the shared [AlarmHub] (service, sound, lock screen). The
/// engine decides every alarm; this only shows and sounds what it decided.
///
/// Pressing MOB is never refused and never throws. Nothing here may let a
/// failure (the engine, the sound, the service) stop the next press.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../alarm/alarm_hub.dart';
import '../engine/engine_api.dart';
import '../widgets/wrong_text.dart';
import 'mob_text.dart';

/// How long the MOB button is held before it marks.
const mobHoldDuration = Duration(seconds: 1);

/// The engine sends a MOB event every tick (1 s) while a MOB is active, and
/// each one moves `tickSeq` on. This long without such an event, the
/// engine's MOB stage is stuck. Longer than the 5 s database busy timeout,
/// so one slow write is not taken for a stuck engine.
const mobSilenceLimit = Duration(seconds: 10);

/// After the crew silenced the "not monitored" alarm, it sounds again after
/// this long if the MOB is still not monitored.
const resoundMobAfter = Duration(minutes: 2);

const mobMonitorLostText =
    "MOB NOT MONITORED — Dhruva's engine stopped sending updates. "
    'Restart Dhruva.';

/// Told when stopping the sound failed.
const mobSoundMayBeOnText = 'Sound may still be on — tap Silence again.';

const _inactive = MobStateDto(
  active: false,
  marks: [],
  causes: [],
  sounding: false,
  elapsedS: 0,
  tickSeq: 0,
  restored: false,
  simulatorNote: false,
);

/// ": why" after what failed, only in the engine's own words. Any other
/// exception (a panic, a platform error) goes to the log, never on screen.
String _why(Object e) {
  debugPrint('MOB watch: ${e is BridgeError ? '${e.kind.name}: ' : ''}$e');
  return switch (e) {
    BridgeError(message: '') => '',
    BridgeError() => ': ${e.message}',
    _ => '',
  };
}

/// The whole line when the MOB state could not be read.
String _unread(Object e) =>
    'Could not read the MOB state${_why(e)}'
    '${isWordlessError(e) ? '.' : ''}${wrongTail(e)}';

/// The alarm's words for the lock screen and the notification, as
/// "title\nbody". The cause is the engine's; this only picks the words.
String mobReason(MobStateDto s) =>
    _reasonText(mobStateCause(s) ?? MobAlarmCause.press, s);

String _reasonText(MobAlarmCause c, MobStateDto s) {
  final n = mobNotificationText(c, s);
  return '${n.title}\n${n.body}';
}

class MobWatch extends ChangeNotifier {
  MobWatch({
    required this.api,
    required this.hub,
    this.anchorAlarmUp,
    this.onPressed,
    this.utcOffset = _deviceUtcOffset,
  });

  /// The device's offset from UTC now, for the saved marks' names.
  final Duration Function() utcOffset;

  static Duration _deviceUtcOffset() => DateTime.now().timeZoneOffset;

  /// Called after every press, once the mark is made (or failed).
  final VoidCallback? onPressed;

  /// Whether the anchor alarm screen is up. Silencing MOB then leaves the
  /// MOB full screen for it, so the anchor's Stop is not hidden.
  final bool Function()? anchorAlarmUp;

  final EngineApi api;

  /// Owns the background service and the sound, shared with the anchor
  /// watch. Not disposed here.
  final AlarmHub hub;

  StreamSubscription<EngineEventDto>? _sub;
  StreamSubscription<void>? _playerSub;
  StreamSubscription<void>? _recoveredSub;
  StreamSubscription<AlarmKind>? _stopTapSub;

  /// The engine's latest MOB state.
  MobStateDto state = _inactive;

  /// Why the saved MOB could not be restored at start-up.
  String? restoreError;

  /// The engine's restore error as last read; it can change after
  /// start-up and is read again on every MOB event.
  String? _engineRestoreError;

  /// The last failed call (press, silence, clear, move, target), until the
  /// next one works.
  String? error;

  /// A problem with the alarm sound, until the sound works: it failed to
  /// start (stay on watch) or to stop (it may still be on).
  String? soundError;

  /// The MOB screen is up. True on a new press, a restored MOB, or a new
  /// unacknowledged cause (but not while a mark is being placed);
  /// [showChart] shrinks it to the strip.
  bool showFullScreen = false;

  /// Counts [showChart] calls, so the chart can show the target each time
  /// the MOB screen gives way to it.
  int chartAsked = 0;

  /// Stopping the sound failed: it may still be on.
  bool soundMayBeOn = false;

  /// The mark whose position the crew is picking on the chart, or null.
  /// The chart shows a crosshair and "Place here" while it is set.
  String? placingId;

  /// Why "Place mark by hand" could not start (a dialog or the anchor alarm
  /// is in the way). Shown with the strip's urgent lines, for a while.
  String? placeNotice;
  Timer? _placeNoticeTimer;

  /// Tell the crew why a place-by-hand request did nothing.
  void sayPlaceBlocked(String why) {
    placeNotice = why;
    _placeNoticeTimer?.cancel();
    _placeNoticeTimer = Timer(const Duration(seconds: 8), () {
      placeNotice = null;
      _notify();
    });
    _notify();
  }

  void _clearPlaceNotice() {
    _placeNoticeTimer?.cancel();
    _placeNoticeTimer = null;
    placeNotice = null;
  }

  /// Ask the chart to pick a point for mark [id].
  void startPlacing(String id) {
    _clearPlaceNotice();
    placingId = id;
    _notify();
  }

  void cancelPlacing() {
    if (placingId == null) return;
    placingId = null;
    _notify();
  }

  bool get active => state.active;
  bool get sounding => state.sounding;

  /// The MOB strip shows: a MOB is active and the screen is shrunk.
  bool get stripShown => state.active && !showFullScreen;

  /// Why the background service could not start.
  String? get serviceError => hub.serviceError;
  String? get notificationWarning => hub.notificationWarning;

  /// The engine's event stream ended.
  bool _eventsDone = false;

  /// No tick (a MOB event with a higher `tickSeq`) for [mobSilenceLimit]
  /// while a MOB is active. Action events (a silence, a move) are not ticks.
  bool _silent = false;
  Timer? _watchdog;

  /// The crew silenced the "not monitored" alarm.
  bool _lostAcked = false;
  Timer? _resound;

  /// The alarm sounds: the engine says so, or the monitor is lost and the
  /// crew has not silenced that.
  bool get alarmSounding =>
      state.active && (state.sounding || monitorLostSounding);

  /// The "not monitored" alarm sounds (not silenced).
  bool get monitorLostSounding => monitorLost && !_lostAcked;

  /// The engine's events no longer reach the watch while a MOB is active.
  bool get monitorLost => state.active && (_eventsDone || _silent);

  /// The sound is wanted on (set when asked, so a failed play is retried).
  bool _soundOn = false;
  String _soundReason = '';
  bool _overLock = false;
  bool _lockBusy = false;
  bool _disposed = false;

  /// Subscribe to engine events FIRST, then read the state, as the anchor
  /// watch does. Never throws.
  /// [start] read the engine's MOB state: whether one is active is known.
  bool stateRead = false;

  void start() {
    try {
      _sub = api.events().listen(
        _onEvent,
        onError: _onStreamError,
        onDone: _onEventsDone,
      );
    } catch (e) {
      debugPrint('MOB watch: no engine events: $e');
      scheduleMicrotask(_onEventsDone);
    }
    hub.addListener(_notify);
    _playerSub = hub.interrupted.listen((_) => _onPlayerInterrupted());
    // Stop on the MOB alarm notification: the same as the screen's
    // Silence. The MOB stays active.
    _stopTapSub = hub.stopTaps.listen((kind) {
      if (kind == AlarmKind.mob && !_disposed && state.active) silence();
    });
    _recoveredSub = hub.recovered.listen((_) {
      if (soundError == null || !_soundOn) return;
      soundError = null;
      _notify();
    });
    try {
      restoreError = _engineRestoreError = api.mobRestoreError();
    } catch (e) {
      restoreError = _unread(e);
    }
    try {
      _apply(api.mobState(), heard: true);
      stateRead = true;
    } catch (e) {
      // The MOB may be active but unseen: say so where the crew will see it.
      final why = _unread(e);
      restoreError ??= why;
      _notify();
    }
  }

  @override
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    hub.removeListener(_notify);
    _sub?.cancel();
    _playerSub?.cancel();
    _recoveredSub?.cancel();
    _stopTapSub?.cancel();
    _watchdog?.cancel();
    _resound?.cancel();
    _placeNoticeTimer?.cancel();
    super.dispose();
  }

  void _notify() {
    if (!_disposed) notifyListeners();
  }

  // Engine events.

  void _onEvent(EngineEventDto e) {
    if (e.kind != EngineEventKind.mob) return;
    final s = e.mob;
    if (s == null) return;
    _rereadRestoreError();
    try {
      _apply(s, heard: true);
    } catch (err, st) {
      debugPrint('MOB watch: applying a state failed: $err\n$st');
    }
  }

  void _rereadRestoreError() {
    final String? now;
    try {
      now = api.mobRestoreError();
    } catch (e) {
      debugPrint('MOB watch: could not re-read the restore error: $e');
      return;
    }
    if (now == _engineRestoreError) return;
    _engineRestoreError = now;
    restoreError = now;
    _notify();
  }

  void _onStreamError(Object e) =>
      debugPrint('MOB watch: engine event error: $e');

  void _onEventsDone() {
    debugPrint('MOB watch: engine events ended; a MOB is unmonitored');
    _eventsDone = true;
    _syncSound();
    _notify();
  }

  void _onWatchdog() {
    _watchdog = null;
    if (!state.active || _silent) return;
    debugPrint('MOB watch: no MOB event for $mobSilenceLimit; unmonitored');
    _silent = true;
    _syncSound();
    _notify();
  }

  /// Take a new engine state. Never throws.
  void _apply(MobStateDto s, {bool heard = false}) {
    final before = state;
    state = s;
    // Only a tick shows the engine's MOB stage is alive: a user action
    // (silence, move, press) sends an event too, with the same tickSeq.
    final tick =
        heard && (!before.active || !s.active || s.tickSeq > before.tickSeq);
    if (tick) {
      _silent = false;
      _watchdog?.cancel();
      _watchdog = s.active ? Timer(mobSilenceLimit, _onWatchdog) : null;
    } else if (s.active && _watchdog == null && !_silent) {
      _watchdog = Timer(mobSilenceLimit, _onWatchdog);
    }
    if (!s.active) {
      placingId = null;
      _clearPlaceNotice();
      _watchdog?.cancel();
      _watchdog = null;
      _silent = false;
      showFullScreen = false;
    } else if (!before.active) {
      showFullScreen = true;
    } else if (_newUnacknowledged(before, s) &&
        // Not away from the chart while a mark is being placed: the strip
        // has the cause and Silence. The anchor's screen hides the chart
        // anyway (#314).
        (placingId == null || (anchorAlarmUp?.call() ?? false))) {
      showFullScreen = true;
    }
    try {
      hub.setActive(AlarmKind.mob, s.active);
    } catch (e) {
      debugPrint('MOB watch: telling the hub failed: $e');
    }
    _syncSound();
    _notify();
  }

  /// [after] has an unacknowledged cause [before] did not.
  bool _newUnacknowledged(MobStateDto before, MobStateDto after) {
    final had = {
      for (final c in before.causes)
        if (!c.acknowledged) c.kind,
    };
    return after.causes.any((c) => !c.acknowledged && !had.contains(c.kind));
  }

  // The sound and the lock screen.

  /// Bring the hub in line with the state: sounding by the engine, or the
  /// monitor lost and not silenced. Never throws.
  void _syncSound() {
    final lost = monitorLost;
    if (!lost) {
      _lostAcked = false;
      _resound?.cancel();
      _resound = null;
    }
    final want = alarmSounding;
    final text = _reasonText(mobAlarmCause(this) ?? MobAlarmCause.press, state);
    if (want) {
      if (!_soundOn) {
        _soundOn = true;
        _soundReason = text;
        unawaited(_play());
      } else if (soundError != null) {
        // The sound failed: ask the player again on every update.
        _soundReason = text;
        unawaited(_play());
      } else if (_soundReason != text) {
        _soundReason = text;
        try {
          hub.updateAlarm(AlarmKind.mob, text);
        } catch (e) {
          debugPrint('MOB watch: updating the alarm failed: $e');
        }
      }
    } else if (_soundOn || soundMayBeOn) {
      _soundOn = false;
      unawaited(_stopSound());
    }
    _syncLockScreen();
  }

  void _syncLockScreen() {
    final on = state.active && (_soundOn || showFullScreen);
    if (_overLock == on || _lockBusy || _disposed) return;
    _lockBusy = true;
    Future<void> call;
    try {
      call = hub.showOverLockScreen(AlarmKind.mob, on);
    } catch (e) {
      call = Future<void>.error(e);
    }
    // Only a call that worked counts: a failed one is tried again at the
    // next state change.
    unawaited(
      call.then<void>(
        (_) {
          _overLock = on;
          _lockBusy = false;
          if (!_disposed) _syncLockScreen();
        },
        onError: (Object e) {
          debugPrint('MOB watch: lock screen setting failed: $e');
          _lockBusy = false;
        },
      ),
    );
  }

  Future<void> _play() async {
    try {
      await hub.sound(AlarmKind.mob, _soundReason);
      if (_soundOn && soundError != null) {
        soundError = null;
        _notify();
      }
    } catch (e) {
      debugPrint('MOB watch: the alarm sound did not start: $e');
      if (!_soundOn) return;
      soundError = noAlarmSoundText;
      _notify();
    }
  }

  Future<void> _stopSound() async {
    try {
      await hub.silence(AlarmKind.mob);
      soundMayBeOn = false;
      if (!_soundOn) soundError = null;
    } catch (e) {
      debugPrint('MOB watch: the alarm sound did not stop: $e');
      if (_soundOn) return; // sounding again: the next stop retries
      soundMayBeOn = true;
      soundError = mobSoundMayBeOnText;
    }
    _notify();
  }

  /// The sound stopped by itself (audio focus, a player error): sound
  /// again while the alarm is on.
  void _onPlayerInterrupted() {
    if (!_soundOn) return;
    unawaited(_play());
  }

  // What the crew does.

  /// Press MOB. Never throws and is never refused; pressing during an
  /// active MOB is a second mark.
  void press() {
    _press();
    // After the mark is made, so nothing here can hold it up.
    onPressed?.call();
  }

  void _press() {
    try {
      final s = api.markMob();
      error = null;
      if (_disposed) return; // the press was made; nothing is left to show it
      showFullScreen = true;
      // Another person in the water ends placing the earlier mark.
      placingId = null;
      _apply(s, heard: true);
    } catch (e, st) {
      debugPrint('MOB watch: markMob failed: $e\n$st');
      error = 'MOB could not be marked${_why(e)}. Press again.';
      _notify();
    }
  }

  /// Silence the alarm. The MOB stays active.
  void silence() {
    try {
      api.silenceMob();
      error = null;
    } catch (e) {
      error = 'Could not silence MOB${_why(e)}.${wrongTail(e)}';
    }
    // Read back first: the engine may have been sounding when the monitor
    // was lost, and this silence just ended that.
    _readBack();
    if (monitorLost && !state.sounding) {
      // Acknowledge the "not monitored" alarm, and sound it again later.
      _lostAcked = true;
      _resound?.cancel();
      _resound = Timer(resoundMobAfter, () {
        _resound = null;
        _lostAcked = false;
        _syncSound();
      });
    }
    _syncSound(); // also tries again to stop a sound that failed to stop
    // The anchor is still in alarm: its screen comes first. The MOB strip
    // stays, and a new cause brings the MOB screen back.
    if (state.active && showFullScreen && (anchorAlarmUp?.call() ?? false)) {
      showChart();
      return;
    }
    _notify();
  }

  /// Read the state back rather than wait for an event, which may never
  /// come if the stream has ended.
  void _readBack() {
    try {
      _apply(api.mobState());
    } catch (e) {
      debugPrint('MOB watch: reading the state failed: $e');
    }
  }

  /// The MOB screen shrinks to the strip.
  void showChart() {
    showFullScreen = false;
    chartAsked++;
    _syncLockScreen();
    _notify();
  }

  /// The MOB screen comes back (from the strip).
  void showScreen() {
    if (!state.active) return;
    showFullScreen = true;
    _syncLockScreen();
    _notify();
  }

  /// A clear is under way. The engine can take seconds to answer when the
  /// data file is busy, so the Clear control is off meanwhile.
  bool clearing = false;

  /// Clear the MOB (saves its marks). Null, with [error] set, on failure:
  /// the MOB stays active. Null too, with nothing changed, while another
  /// clear is under way.
  Future<MobClearReportDto?> clear() async {
    if (clearing) return null;
    clearing = true;
    _notify();
    try {
      final report = await api.clearMob(utcOffset().inMinutes);
      error = null;
      clearing = false;
      _readBack();
      _notify();
      return report;
    } catch (e) {
      error = 'Could not clear MOB${_why(e)}. It is still on.${wrongTail(e)}';
      clearing = false;
      _notify();
      return null;
    }
  }

  void setTarget(String id) {
    try {
      api.setMobTarget(id);
      error = null;
    } catch (e) {
      error = 'Could not change the MOB target${_why(e)}.${wrongTail(e)}';
    }
    _readBack();
    _notify();
  }

  /// Null on success, else the message to show.
  String? moveMark(String id, LatLonDto to) {
    try {
      api.moveMobMark(id, to);
    } catch (e) {
      return 'Could not move the mark${_why(e)}.${wrongTail(e)}';
    }
    _readBack();
    return null;
  }

  /// Take back the last move of mark [id]. Null on success, else the
  /// message to show.
  String? undoMove(String id) {
    try {
      api.undoMobMove(id);
    } catch (e) {
      return 'Could not undo${_why(e)}.${wrongTail(e)}';
    }
    _readBack();
    return null;
  }

  /// Ctrl+Space or Pause marks (key down only, not repeat). True when used.
  bool handleKey(KeyEvent e) {
    if (e is! KeyDownEvent) return false;
    final key = e.logicalKey;
    final mark =
        key == LogicalKeyboardKey.pause ||
        (key == LogicalKeyboardKey.space &&
            HardwareKeyboard.instance.isControlPressed);
    if (!mark) return false;
    press();
    return true;
  }
}
