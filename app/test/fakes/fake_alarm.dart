// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/alarm/alarm_hub.dart' show AlarmKind;
import 'package:dhruva/anchor/alarm_service.dart';

/// Records what the anchor watch asked of the background service.
class FakeAlarmService implements AlarmService {
  int starts = 0;
  int stops = 0;
  final alarms = <String>[];
  int clears = 0;

  /// Every alarm shown, with its kind.
  final shown = <(AlarmKind, String)>[];

  /// The kinds whose alarm notification is up now.
  final alarmUp = <AlarmKind>{};

  /// What happened, in order: 'start', 'stop', 'watching:anchor,mob',
  /// 'show:mob', 'clear:mob'.
  final events = <String>[];

  /// When set, [showAlarm] throws it (before recording anything).
  Object? failShow;

  /// Called as an alarm is shown (to see what happened before it).
  void Function()? onShow;

  /// Every [setWatching] call, in order.
  final watching = <Set<AlarmKind>>[];
  bool running = false;

  /// When set, [start] fails with this message.
  String? startError;

  /// When set, [start] throws it.
  Object? failStart;

  /// When set, [start] waits for it before the service starts.
  Completer<void>? holdStart;

  @override
  Future<String?> start() async {
    events.add('start');
    starts++;
    final hold = holdStart;
    if (hold != null) await hold.future;
    final fail = failStart;
    if (fail != null) throw fail;
    if (startError != null) return startError;
    running = true;
    return null;
  }

  int permissionRequests = 0;

  /// When set, [requestNotificationPermission] waits for it (a dialog the
  /// user has not answered).
  Completer<void>? holdPermission;

  @override
  Future<void> requestNotificationPermission() async {
    permissionRequests++;
    final hold = holdPermission;
    if (hold != null) await hold.future;
  }

  /// When set, [stop] waits for it before the service stops.
  Completer<void>? holdStop;

  @override
  Future<void> stop() async {
    events.add('stop');
    stops++;
    final hold = holdStop;
    if (hold != null) await hold.future;
    running = false;
  }

  @override
  Future<void> setWatching(Set<AlarmKind> kinds) async {
    watching.add({...kinds});
    events.add('watching:${kinds.map((k) => k.name).join(',')}');
  }

  @override
  Future<void> showAlarm(AlarmKind kind, String reason) async {
    final fail = failShow;
    if (fail != null) throw fail;
    events.add('show:${kind.name}');
    onShow?.call();
    alarms.add(reason);
    shown.add((kind, reason));
    alarmUp.add(kind);
  }

  @override
  Future<void> clearAlarm(AlarmKind kind) async {
    events.add('clear:${kind.name}');
    clears++;
    alarmUp.remove(kind);
  }

  int backgrounds = 0;
  @override
  Future<void> moveToBackground() async => backgrounds++;

  /// Every showOverLockScreen call, in order.
  final lockScreen = <bool>[];
  @override
  Future<void> showOverLockScreen(bool on) async {
    final fail = failLockScreen;
    if (fail != null) throw fail;
    lockScreen.add(on);
  }

  /// When set, [showOverLockScreen] throws it.
  Object? failLockScreen;

  /// What [notificationProblem] reports.
  String? notificationWarning;
  @override
  Future<String?> notificationProblem() async => notificationWarning;

  /// What [fullScreenProblem] reports.
  String? fullScreenWarning;

  /// When set, [fullScreenProblem] throws it.
  Object? failFullScreenCheck;

  @override
  Future<String?> fullScreenProblem() async {
    final fail = failFullScreenCheck;
    if (fail != null) throw fail;
    return fullScreenWarning;
  }

  int fullScreenSettingsOpened = 0;
  @override
  Future<void> openFullScreenSettings() async => fullScreenSettingsOpened++;

  final _stopTaps = StreamController<AlarmKind>.broadcast();

  /// The crew tapped Stop on [kind]'s alarm notification.
  void tapStop(AlarmKind kind) => _stopTaps.add(kind);

  @override
  Stream<AlarmKind> get stopTaps => _stopTaps.stream;
}

/// Records play and stop instead of making a sound.
class FakeAlarmPlayer implements AlarmPlayer {
  int plays = 0;
  int stops = 0;
  bool playing = false;

  /// When set, [play] throws it.
  Object? failPlay;

  /// What [soundProblem] reports (no problem by default).
  String? soundWarning;

  /// When set, [soundProblem] throws it.
  Object? failCheck;

  /// How many times the sound player was checked.
  int checks = 0;

  @override
  Future<String?> soundProblem() async {
    checks++;
    final fail = failCheck;
    if (fail != null) throw fail;
    return soundWarning;
  }

  final _interrupted = StreamController<void>.broadcast();

  /// The player reports it stopped by itself (e.g. lost audio focus).
  void interrupt() {
    playing = false;
    _interrupted.add(null);
  }

  @override
  Stream<void> get interrupted => _interrupted.stream;

  final _recovered = StreamController<void>.broadcast();

  /// The player reports its sound is going again after a failure.
  void recover() => _recovered.add(null);

  @override
  Stream<void> get recovered => _recovered.stream;

  @override
  Future<void> play() async {
    plays++;
    if (failPlay != null) throw failPlay!;
    playing = true;
  }

  /// When set, [stop] waits for it.
  Completer<void>? holdStop;

  /// When set, [stop] throws it and the sound goes on.
  Object? failStop;

  @override
  Future<void> stop() async {
    stops++;
    final fail = failStop;
    if (fail != null) throw fail;
    playing = false;
    final hold = holdStop;
    if (hold != null) await hold.future;
  }
}
