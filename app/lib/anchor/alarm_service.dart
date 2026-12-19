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

  /// Fires when the sound is going again after failures.
  Stream<void> get recovered;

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
///
/// Android fixes a channel's sound and vibration when it is first created:
/// changing these settings needs a NEW channel id (and the old one deleted
/// in [_notifications]). `anchor_alarm` (silent, earlier builds) became
/// `anchor_alarm_v2`.
final _alarmDetails = AndroidNotificationDetails(
  'anchor_alarm_v2',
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
  // The silent alarm channel of earlier builds (see _alarmDetails).
  try {
    await n.deleteNotificationChannel(channelId: 'anchor_alarm');
  } catch (e) {
    debugPrint('Old alarm channel not deleted: $e');
  }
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

/// The native side of [AndroidAlarmPlayer], behind an interface so the
/// recovery and Stop logic can be tested without a device.
abstract class AlarmAudio {
  Future<void> raiseVolume();
  Future<void> restoreVolume();

  /// Make the looping alarm player ready. [fresh] throws away any existing
  /// player first and builds a new one.
  Future<void> prepare({required bool fresh});
  Future<void> resume();
  Future<void> stop();

  /// Playback position in ms; null if not known (not prepared).
  Future<int?> position();

  /// The player completed or reported an error.
  Stream<void> get ended;
}

/// The tone through audioplayers' Android player on the alarm stream
/// (sounds with the ringer on silent), looped, with no audio focus, and
/// with the system alarm volume raised to full while it sounds
/// (MainActivity.kt).
///
/// Uses the audioplayers platform interface directly rather than the
/// `audioplayers` package: that package also pulls in its Linux plugin,
/// which needs the GStreamer development files to build.
class AudioplayersAlarmAudio implements AlarmAudio {
  static const _id = 'dhruva-anchor-alarm';

  final _p = AudioplayersPlatformInterface.instance;
  bool _globalReady = false;
  bool _ready = false;
  StreamSubscription<AudioEvent>? _events;
  final _ended = StreamController<void>.broadcast();

  @override
  Stream<void> get ended => _ended.stream;

  @override
  Future<void> raiseVolume() => _alarmChannel.invokeMethod<void>('raise');

  @override
  Future<void> restoreVolume() => _alarmChannel.invokeMethod<void>('restore');

  @override
  Future<void> prepare({required bool fresh}) async {
    if (_ready && !fresh) return;
    if (_ready) {
      // A real rebuild: the native player only acts on resume() when it
      // thinks it is not playing, so a stuck player must be replaced.
      _ready = false;
      try {
        await _p.stop(_id);
        await _p.dispose(_id);
      } catch (e) {
        debugPrint('Alarm player: disposing the old player failed: $e');
      }
    }
    await _events?.cancel();
    _events = null;
    if (!_globalReady) {
      await GlobalAudioplayersPlatformInterface.instance.init();
      _globalReady = true;
    }
    await _p.create(_id);
    _events = _p
        .getEventStream(_id)
        .listen(
          (e) {
            if (e.eventType == AudioEventType.complete) _ended.add(null);
          },
          onError: (Object e) {
            debugPrint('Alarm player error: $e');
            _ended.add(null);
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
  Future<void> resume() => _p.resume(_id);

  @override
  Future<void> stop() async {
    if (_ready) await _p.stop(_id);
  }

  @override
  Future<int?> position() => _p.getCurrentPosition(_id);
}

/// Plays the alarm through [AlarmAudio] and keeps it going.
///
/// * The native player reports no pause, so while sounding its position is
///   checked every [checkEvery]: a position that does not move, or none at
///   all, counts as stopped. So do a `complete` or error event. Each
///   failure marks the player for a full rebuild and fires [interrupted];
///   the watch then calls [play] again, which rebuilds it.
/// * After [maxFailures] failures in a row, [play] still rebuilds and
///   plays but then throws, so the alarm screen says SOUND FAILED; checks
///   go on. When the position moves again, [recovered] fires.
/// * [stop] bumps a generation: a [play] still waiting on the platform
///   sees it after every await, stops and gives up, so Stop always wins.
/// * Only one [play] runs at a time; a second call shares the first.
class AndroidAlarmPlayer implements AlarmPlayer {
  AndroidAlarmPlayer({
    AlarmAudio? audio,
    this.checkEvery = const Duration(seconds: 3),
  }) : _audio = audio ?? AudioplayersAlarmAudio() {
    _audio.ended.listen((_) => _fail('player ended or failed'));
  }

  static const maxFailures = 3;

  final AlarmAudio _audio;
  final Duration checkEvery;

  int _gen = 0;
  Future<void>? _inFlight;
  int _inFlightGen = -1;
  bool _playing = false;
  bool _needsRebuild = false;
  int _failures = 0;
  Timer? _check;
  int? _lastPosition;
  int _unknownPositions = 0;

  final _interrupted = StreamController<void>.broadcast();
  final _recovered = StreamController<void>.broadcast();

  @override
  Stream<void> get interrupted => _interrupted.stream;

  @override
  Stream<void> get recovered => _recovered.stream;

  @visibleForTesting
  bool get playingForTest => _playing;

  @visibleForTesting
  bool get checkingForTest => _check != null;

  @override
  Future<void> play() {
    final pending = _inFlight;
    if (pending != null && _inFlightGen == _gen) return pending;
    final gen = _gen;
    final run = _play(gen);
    _inFlight = run;
    _inFlightGen = gen;
    return run.whenComplete(() {
      if (identical(_inFlight, run)) _inFlight = null;
    });
  }

  Future<void> _play(int gen) async {
    bool stopped() => gen != _gen;
    try {
      await _audio.raiseVolume();
    } catch (e) {
      // Still play, at the alarm volume the user has set.
      debugPrint('Alarm volume could not be raised: $e');
    }
    if (stopped()) return;
    final fresh = _needsRebuild;
    _needsRebuild = false;
    try {
      await _audio.prepare(fresh: fresh);
      if (stopped()) {
        await _stopAudio();
        return;
      }
      await _audio.resume();
      if (stopped()) {
        await _stopAudio();
        return;
      }
    } catch (_) {
      _needsRebuild = true;
      rethrow;
    }
    _playing = true;
    _lastPosition = null;
    _unknownPositions = 0;
    _check ??= Timer.periodic(checkEvery, (_) => _checkPlaying());
    if (_failures >= maxFailures) {
      throw StateError(
        'the alarm sound stopped $_failures times in a row and is not '
        'known to be playing',
      );
    }
  }

  Future<void> _stopAudio() async {
    try {
      await _audio.stop();
    } catch (e) {
      debugPrint('Alarm player: stop failed: $e');
    }
  }

  void _fail(String why) {
    if (!_playing) return;
    debugPrint('Alarm sound stopped by itself: $why');
    _failures++;
    _needsRebuild = true;
    _lastPosition = null;
    _unknownPositions = 0;
    _interrupted.add(null);
  }

  Future<void> _checkPlaying() async {
    if (!_playing) return;
    final gen = _gen;
    int? pos;
    try {
      pos = await _audio.position();
    } catch (e) {
      if (gen == _gen) _fail('position unreadable: $e');
      return;
    }
    if (gen != _gen || !_playing) return;
    if (pos == null) {
      // Not prepared yet; give it two checks.
      if (++_unknownPositions >= 2) _fail('never started');
      return;
    }
    _unknownPositions = 0;
    final last = _lastPosition;
    _lastPosition = pos;
    if (last == null) return;
    if (pos == last) {
      _fail('position stuck at $pos ms');
    } else if (_failures > 0) {
      _failures = 0;
      _recovered.add(null);
    }
  }

  @override
  Future<void> stop() async {
    _gen++;
    _playing = false;
    _failures = 0;
    _check?.cancel();
    _check = null;
    try {
      await _stopAudio();
    } finally {
      try {
        await _audio.restoreVolume();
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

  @override
  Stream<void> get recovered => const Stream.empty();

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
