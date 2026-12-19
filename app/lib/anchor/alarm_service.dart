// SPDX-License-Identifier: GPL-3.0-or-later

/// Keeps the anchor watch alive with the screen off, and makes the noise.
///
/// The engine, the device GPS feed and the alarm sound all live in the
/// app's main isolate. On Android a location foreground service
/// ([AndroidAlarmService]) keeps that process and its CPU awake while the
/// anchor is armed; the service's own task isolate does nothing but watch
/// for the main isolate going away (see [_WatchdogHandler]). On Linux there
/// is no service: the alarm only sounds while the app stays open.
library;

import 'dart:async';
import 'dart:io';

import 'package:audioplayers_platform_interface/audioplayers_platform_interface.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_foreground_task/flutter_foreground_task.dart'
    hide NotificationVisibility;
import 'package:flutter_local_notifications/flutter_local_notifications.dart';

/// The background part of the anchor watch.
abstract class AlarmService {
  /// Start keeping the app alive. Null on success, else why it failed.
  Future<String?> start();
  Future<void> stop();

  /// Show the alarm over everything (lock screen too), with [reason].
  Future<void> showAlarm(String reason);
  Future<void> clearAlarm();

  /// Send the app to the background without ending it (Back while armed).
  Future<void> moveToBackground();

  /// Let the app show over the lock screen (only while the alarm is up).
  Future<void> showOverLockScreen(bool on);

  /// Why the alarm cannot show as a notification, or null.
  Future<String?> notificationProblem();
}

/// The alarm sound: [alarmAsset], looped, at alarm volume.
abstract class AlarmPlayer {
  /// Fires when the sound stopped by itself.
  Stream<void> get interrupted;

  /// Throws if the sound cannot be started.
  Future<void> play();
  Future<void> stop();
}

const alarmAsset = 'assets/sounds/alarm.ogg';

const notificationsOffText =
    "Notifications are off — the alarm can't show on the lock screen";

/// What this platform cannot do in the background, told on the anchor
/// sheet. Null when the watch keeps working with the screen off.
String? get alarmLimitation => Platform.isAndroid
    ? null
    : 'On this computer the alarm only sounds while Dhruva stays open. '
          'Do not close it or let the computer sleep.';

AlarmService defaultAlarmService() =>
    Platform.isAndroid ? AndroidAlarmService() : DesktopAlarmService();

AlarmPlayer defaultAlarmPlayer() =>
    Platform.isAndroid ? AndroidAlarmPlayer() : DesktopAlarmPlayer();

// Android.

const _serviceId = 4100;
const _alarmNotificationId = 4101;
const _watchdogNotificationId = 4102;
const _heartbeat = 'heartbeat';

/// MainActivity.kt: alarm volume and showing over the lock screen.
const _alarmChannel = MethodChannel('org.dhruvanav.dhruva/alarm_volume');
const _heartbeatEvery = Duration(seconds: 5);

/// No heartbeat from the main isolate for this long: the watch is dead.
const _watchdogTimeout = Duration(seconds: 30);

/// The alarm notification makes its own noise too, as a backup to the
/// app's tone (AndroidAlarmPlayer): the same tone as a raw resource
/// (res/raw/anchor_alarm.ogg) on the alarm stream, repeated until the
/// notification goes (FLAG_INSISTENT = 4), with vibration.
final _alarmDetails = AndroidNotificationDetails(
  'anchor_alarm',
  'Anchor alarm',
  channelDescription: 'Wakes you when the anchor drags or GPS fails.',
  importance: Importance.max,
  priority: Priority.max,
  category: AndroidNotificationCategory.alarm,
  fullScreenIntent: true,
  ongoing: true,
  autoCancel: false,
  channelBypassDnd: true,
  playSound: true,
  sound: const RawResourceAndroidNotificationSound('anchor_alarm'),
  audioAttributesUsage: AudioAttributesUsage.alarm,
  enableVibration: true,
  vibrationPattern: Int64List.fromList(const [0, 1000, 500, 1000, 500]),
  additionalFlags: Int32List.fromList(const [4]),
  visibility: NotificationVisibility.public,
);

/// Used only when the main isolate is gone, so the app's own tone cannot
/// play: the system alarm sound, repeated until the notification goes
/// (FLAG_INSISTENT = 4).
final _watchdogDetails = AndroidNotificationDetails(
  'anchor_watch_stopped',
  'Anchor watch stopped',
  channelDescription: 'Sounds if the anchor watch stops working.',
  importance: Importance.max,
  priority: Priority.max,
  category: AndroidNotificationCategory.alarm,
  fullScreenIntent: true,
  ongoing: true,
  autoCancel: false,
  channelBypassDnd: true,
  sound: const UriAndroidNotificationSound(
    'content://settings/system/alarm_alert',
  ),
  audioAttributesUsage: AudioAttributesUsage.alarm,
  additionalFlags: Int32List.fromList(const [4]),
  visibility: NotificationVisibility.public,
);

Future<AndroidFlutterLocalNotificationsPlugin> _notifications() async {
  final n = AndroidFlutterLocalNotificationsPlugin();
  await n.initialize(
    settings: const AndroidInitializationSettings('@mipmap/ic_launcher'),
  );
  return n;
}

/// A `location` foreground service with a persistent "Anchor watch on"
/// notification and a wake lock, plus the full-screen alarm notification.
class AndroidAlarmService implements AlarmService {
  AndroidFlutterLocalNotificationsPlugin? _notes;
  Timer? _beat;

  Future<AndroidFlutterLocalNotificationsPlugin> _n() async =>
      _notes ??= await _notifications();

  @override
  Future<String?> start() async {
    try {
      final perm = await FlutterForegroundTask.checkNotificationPermission();
      if (perm != NotificationPermission.granted) {
        await FlutterForegroundTask.requestNotificationPermission();
      }
      // A watchdog warning left from a dead earlier run.
      await (await _n()).cancel(id: _watchdogNotificationId);
      FlutterForegroundTask.init(
        androidNotificationOptions: AndroidNotificationOptions(
          channelId: 'anchor_watch',
          channelName: 'Anchor watch',
          channelDescription: 'Shown while the anchor watch is on.',
          onlyAlertOnce: true,
        ),
        iosNotificationOptions: const IOSNotificationOptions(),
        foregroundTaskOptions: ForegroundTaskOptions(
          eventAction: ForegroundTaskEventAction.repeat(
            _heartbeatEvery.inMilliseconds,
          ),
          allowWakeLock: true,
          allowAutoRestart: true,
          // Keep running if the app is swiped away, so the watchdog can
          // sound (see _WatchdogHandler).
          stopWithTask: false,
        ),
      );
      final ServiceRequestResult result;
      if (await FlutterForegroundTask.isRunningService) {
        // Left from an earlier run of the app: restart it so its watchdog
        // starts afresh.
        result = await FlutterForegroundTask.restartService();
      } else {
        result = await FlutterForegroundTask.startService(
          serviceId: _serviceId,
          serviceTypes: [ForegroundServiceTypes.location],
          notificationTitle: 'Anchor watch on',
          notificationText: 'Dhruva is watching the anchor. Tap to open.',
          notificationInitialRoute: '/',
          callback: anchorWatchdogCallback,
        );
      }
      if (result is ServiceRequestFailure) {
        return 'The background anchor watch could not start '
            '(${result.error}). Keep Dhruva open with the screen on.';
      }
      _beat?.cancel();
      _beat = Timer.periodic(
        _heartbeatEvery,
        (_) => FlutterForegroundTask.sendDataToTask(_heartbeat),
      );
      FlutterForegroundTask.sendDataToTask(_heartbeat);
      return null;
    } catch (e) {
      return 'The background anchor watch could not start ($e). '
          'Keep Dhruva open with the screen on.';
    }
  }

  @override
  Future<void> stop() async {
    _beat?.cancel();
    _beat = null;
    try {
      await FlutterForegroundTask.stopService();
      await (await _n()).cancel(id: _watchdogNotificationId);
    } catch (e) {
      debugPrint('Anchor watch: stopping the service failed: $e');
    }
  }

  @override
  Future<void> showAlarm(String reason) async {
    try {
      await (await _n()).show(
        id: _alarmNotificationId,
        title: 'ANCHOR ALARM',
        body: reason,
        notificationDetails: _alarmDetails,
      );
      FlutterForegroundTask.wakeUpScreen();
    } catch (e) {
      debugPrint('Anchor watch: alarm notification failed: $e');
    }
  }

  @override
  Future<void> showOverLockScreen(bool on) async {
    try {
      await _alarmChannel.invokeMethod<void>('showOverLockScreen', on);
    } catch (e) {
      debugPrint('Anchor watch: lock screen setting failed: $e');
    }
  }

  @override
  Future<String?> notificationProblem() async {
    try {
      final perm = await FlutterForegroundTask.checkNotificationPermission();
      return perm == NotificationPermission.granted
          ? null
          : notificationsOffText;
    } catch (e) {
      return notificationsOffText;
    }
  }

  @override
  Future<void> moveToBackground() async {
    try {
      FlutterForegroundTask.minimizeApp();
    } catch (e) {
      debugPrint('Anchor watch: could not move to the background: $e');
    }
  }

  @override
  Future<void> clearAlarm() async {
    try {
      await (await _n()).cancel(id: _alarmNotificationId);
    } catch (e) {
      debugPrint('Anchor watch: clearing the alarm notification failed: $e');
    }
  }
}

/// Runs in the foreground service's own isolate.
@pragma('vm:entry-point')
void anchorWatchdogCallback() {
  FlutterForegroundTask.setTaskHandler(_WatchdogHandler());
}

/// The main isolate sends a heartbeat every 5 s while the anchor is armed.
/// If they stop for 30 s (the app was swiped away, or its isolate died)
/// nothing is watching the anchor any more: sound the system alarm and say
/// so. It stops when heartbeats come back or the service stops.
class _WatchdogHandler extends TaskHandler {
  DateTime _lastBeat = DateTime.now();
  bool _warned = false;
  AndroidFlutterLocalNotificationsPlugin? _notes;

  @override
  Future<void> onStart(DateTime timestamp, TaskStarter starter) async {
    _lastBeat = DateTime.now();
  }

  @override
  void onReceiveData(Object data) {
    if (data != _heartbeat) return;
    _lastBeat = DateTime.now();
    if (_warned) {
      _warned = false;
      unawaited(_notes?.cancel(id: _watchdogNotificationId));
    }
  }

  @override
  void onRepeatEvent(DateTime timestamp) {
    if (_warned || DateTime.now().difference(_lastBeat) < _watchdogTimeout) {
      return;
    }
    _warned = true;
    unawaited(_warn());
  }

  Future<void> _warn() async {
    try {
      final n = _notes ??= await _notifications();
      await n.show(
        id: _watchdogNotificationId,
        title: 'ANCHOR WATCH STOPPED',
        body: 'Dhruva is no longer watching the anchor. Open Dhruva now.',
        notificationDetails: _watchdogDetails,
      );
      FlutterForegroundTask.wakeUpScreen();
      await FlutterForegroundTask.updateService(
        notificationTitle: 'ANCHOR WATCH STOPPED',
        notificationText: 'Open Dhruva to watch the anchor again.',
      );
    } catch (e) {
      debugPrint('Anchor watchdog: $e');
    }
  }

  @override
  Future<void> onDestroy(DateTime timestamp, bool isTimeout) async {
    await _notes?.cancel(id: _watchdogNotificationId);
  }
}

/// The tone through audioplayers' Android player on the alarm stream
/// (sounds with the ringer on silent), looped, with the system alarm volume
/// raised to full while it sounds (MainActivity.kt).
///
/// Uses the audioplayers platform interface directly rather than the
/// `audioplayers` package: that package also pulls in its Linux plugin,
/// which needs the GStreamer development files to build.
class AndroidAlarmPlayer implements AlarmPlayer {
  static const _id = 'dhruva-anchor-alarm';
  static const _volume = _alarmChannel;

  /// How often a sounding player is checked to be still playing.
  static const _checkEvery = Duration(seconds: 3);

  final _p = AudioplayersPlatformInterface.instance;
  bool _ready = false;
  bool _playing = false;
  Timer? _check;
  int? _lastPosition;
  int _unknownPositions = 0;
  final _interrupted = StreamController<void>.broadcast();

  /// The player ended, failed or stopped moving while it should sound.
  /// The native player reports no pause, so a position that does not
  /// advance between checks counts as stopped.
  @override
  Stream<void> get interrupted => _interrupted.stream;

  void _interrupt(String why) {
    if (!_playing) return;
    debugPrint('Alarm player stopped by itself: $why');
    _interrupted.add(null);
  }

  Future<void> _checkPlaying() async {
    if (!_playing) return;
    int? pos;
    try {
      pos = await _p.getCurrentPosition(_id);
    } catch (e) {
      _interrupt('position unreadable: $e');
      return;
    }
    if (pos == null) {
      // Not prepared yet; give it two checks.
      if (++_unknownPositions >= 2) _interrupt('never started');
      return;
    }
    _unknownPositions = 0;
    if (pos == _lastPosition) _interrupt('position stuck at $pos ms');
    _lastPosition = pos;
  }

  Future<void> _prepare() async {
    if (_ready) return;
    await GlobalAudioplayersPlatformInterface.instance.init();
    await _p.create(_id);
    _p
        .getEventStream(_id)
        .listen(
          (e) {
            if (e.eventType == AudioEventType.complete) {
              _interrupt('completed');
            }
          },
          onError: (Object e) {
            // Build a fresh player on the next play().
            _ready = false;
            _interrupt('$e');
          },
        );
    // The usage must be set before the source is prepared.
    await _p.setAudioContext(
      _id,
      AudioContext(
        android: const AudioContextAndroid(
          usageType: AndroidUsageType.alarm,
          contentType: AndroidContentType.sonification,
          // No focus: with focus the player pauses for good when another
          // app (a call, a media app) takes it, or never starts if the
          // request is refused. An alarm must not yield.
          audioFocus: AndroidAudioFocus.none,
          stayAwake: true,
        ),
      ),
    );
    await _p.setReleaseMode(_id, ReleaseMode.loop);
    final bytes = await rootBundle.load(alarmAsset);
    await _p.setSourceBytes(
      _id,
      bytes.buffer.asUint8List(bytes.offsetInBytes, bytes.lengthInBytes),
      mimeType: 'audio/ogg',
    );
    await _p.setVolume(_id, 1.0);
    _ready = true;
  }

  @override
  Future<void> play() async {
    try {
      await _volume.invokeMethod<void>('raise');
    } catch (e) {
      // Still play, at the alarm volume the user has set.
      debugPrint('Alarm volume could not be raised: $e');
    }
    await _prepare();
    await _p.resume(_id);
    _playing = true;
    _lastPosition = null;
    _unknownPositions = 0;
    _check ??= Timer.periodic(_checkEvery, (_) => _checkPlaying());
  }

  @override
  Future<void> stop() async {
    _playing = false;
    _check?.cancel();
    _check = null;
    try {
      if (_ready) await _p.stop(_id);
    } finally {
      try {
        await _volume.invokeMethod<void>('restore');
      } catch (e) {
        debugPrint('Alarm volume could not be restored: $e');
      }
    }
  }
}

// Linux.

/// No service: the app must stay open (see [alarmLimitation]).
class DesktopAlarmService implements AlarmService {
  @override
  Future<String?> start() async => null;
  @override
  Future<void> stop() async {}
  @override
  Future<void> showAlarm(String reason) async {}
  @override
  Future<void> clearAlarm() async {}
  @override
  Future<void> moveToBackground() async {}
  @override
  Future<void> showOverLockScreen(bool on) async {}
  @override
  Future<String?> notificationProblem() async => null;
}

/// Loops the tone through a sound player found on the system (PipeWire,
/// PulseAudio or GStreamer's command-line tools).
class DesktopAlarmPlayer implements AlarmPlayer {
  static List<List<String>> _commands(String file) => [
    ['pw-play', file],
    ['paplay', file],
    ['gst-launch-1.0', '-q', 'playbin', 'uri=${Uri.file(file)}'],
  ];

  bool _playing = false;
  Process? _process;
  String? _file;

  @override
  Stream<void> get interrupted => const Stream.empty();

  /// The command in use; moves on when one fails.
  int _cmd = 0;

  Future<String> _soundFile() async {
    final existing = _file;
    if (existing != null) return existing;
    final bytes = await rootBundle.load(alarmAsset);
    final dir = await Directory.systemTemp.createTemp('dhruva-alarm');
    final f = File('${dir.path}/alarm.ogg');
    await f.writeAsBytes(
      bytes.buffer.asUint8List(bytes.offsetInBytes, bytes.lengthInBytes),
    );
    return _file = f.path;
  }

  @override
  Future<void> play() async {
    if (_playing) return;
    final file = await _soundFile();
    _playing = true;
    // Find a player that starts at all; later failures move on in _loop.
    final cmds = _commands(file);
    for (var tried = 0; tried < cmds.length; tried++) {
      try {
        await _run(cmds[_cmd], file);
        return;
      } on ProcessException {
        _cmd = (_cmd + 1) % cmds.length;
      }
    }
    _playing = false;
    throw StateError(
      'no sound player found (pw-play, paplay or gst-launch-1.0)',
    );
  }

  Future<void> _run(List<String> cmd, String file) async {
    final p = await Process.start(cmd.first, cmd.sublist(1));
    _process = p;
    final started = DateTime.now();
    unawaited(
      p.exitCode.then(
        (code) => _ended(
          p,
          // A run far shorter than the 2 s tone did not play it.
          DateTime.now().difference(started) < const Duration(seconds: 1)
              ? (code == 0 ? 1 : code)
              : code,
          file,
        ),
      ),
    );
  }

  /// One play-through ended: play again while the alarm is on. A player
  /// that fails is swapped for the next, with a pause so a broken set-up
  /// cannot spin.
  Future<void> _ended(Process p, int code, String file) async {
    if (!_playing || !identical(_process, p)) return;
    if (code != 0) {
      _cmd = (_cmd + 1) % _commands(file).length;
      await Future<void>.delayed(const Duration(milliseconds: 500));
      if (!_playing || !identical(_process, p)) return;
    }
    try {
      await _run(_commands(file)[_cmd], file);
    } on ProcessException {
      // Treated as a failed run: next player, after the pause.
      await _ended(p, 1, file);
    }
  }

  @override
  Future<void> stop() async {
    _playing = false;
    _process?.kill();
    _process = null;
  }
}
