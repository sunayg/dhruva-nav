// SPDX-License-Identifier: GPL-3.0-or-later

/// Keeps the anchor watch alive with the screen off, and makes the noise.
///
/// The engine, the device GPS feed and the alarm sound all live in the
/// app's main isolate. On Android a location foreground service
/// ([AndroidAlarmService]) keeps that process and its CPU awake while the
/// anchor is armed; the service's own task isolate does nothing but watch
/// for the main isolate going away (see [WatchdogHandler]). On Linux there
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
import 'package:path_provider/path_provider.dart';

import '../alarm/alarm_hub.dart' show AlarmKind;

/// The running service could not take the options for what is watched now
/// (e.g. a MOB watch could not get its wake lock and restart settings).
class ServiceChangeFailed implements Exception {
  const ServiceChangeFailed(this.message);
  final String message;
  @override
  String toString() => message;
}

/// The background part of the anchor watch.
abstract class AlarmService {
  /// Start keeping the app alive. Null on success, else why it failed.
  Future<String?> start();
  Future<void> stop();

  /// Which watches need the service now: the notification text, and what
  /// the watchdog warns about. Called whenever the set changes, also with
  /// the empty set before a stop. [recording] and [following] say a track
  /// is recorded or a route followed: the service then also runs for GPS
  /// alone, with no alarm kind.
  Future<void> setWatching(
    Set<AlarmKind> kinds, {
    bool recording = false,
    bool following = false,
  });

  /// Show [kind]'s alarm over everything (lock screen too), with [reason].
  Future<void> showAlarm(AlarmKind kind, String reason);
  Future<void> clearAlarm(AlarmKind kind);

  /// Send the app to the background without ending it (Back while armed).
  Future<void> moveToBackground();

  /// Let the app show over the lock screen (only while the alarm is up).
  Future<void> showOverLockScreen(bool on);

  /// Why the alarm cannot show as a notification, or null.
  Future<String?> notificationProblem();

  /// Ask for notification permission if it is not granted. May wait for
  /// the user for ever (a dialog): never await it where something else
  /// waits behind it.
  Future<void> requestNotificationPermission();

  /// The crew tapped Stop on an alarm notification: which alarm.
  Stream<AlarmKind> get stopTaps;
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

  /// Why this player cannot make the alarm sound, or null if it can.
  /// Asked when a watch is armed, so the crew hears of it long before an
  /// alarm. Never silent about a failed check: a throw counts as a warning.
  Future<String?> soundProblem();
}

/// Told on the anchor page and chart when no sound player is installed
/// (Linux).
const noSoundPlayerText =
    'NO ALARM SOUND PLAYER — install pw-play, paplay or gst-launch-1.0';

/// Told when the check for a sound player itself failed.
const soundCheckFailedText = "CAN'T CHECK THE ALARM SOUND — it may be silent";

/// Told on the anchor page and chart when the background service did not
/// start. Why is in the log only.
const serviceCouldNotStartText =
    'The alarm service could not start. '
    'Keep Dhruva open with the screen on.';

const alarmAsset = 'assets/sounds/alarm.ogg';

const notificationsOffText =
    "Notifications are off — the alarm can't show on the lock screen";

/// The id of the Stop action on the alarm notifications.
const stopActionId = 'stop';

/// Stop on an alarm notification. It opens the app (the alarm screen) and
/// goes down the same path as the screen's Stop button. The notification
/// stays until that Stop worked.
const _stopAction = AndroidNotificationAction(
  stopActionId,
  'Stop',
  showsUserInterface: true,
  cancelNotification: false,
);

/// Silence on the MOB alarm notification: the same action id and effect as
/// Stop, but it says what the screen's button says.
const _silenceAction = AndroidNotificationAction(
  stopActionId,
  'Silence',
  showsUserInterface: true,
  cancelNotification: false,
);

/// What this platform cannot do in the background, told on the anchor
/// sheet. Null when the watch keeps working with the screen off.
///
/// Not on Android on the web too (prototypes), where dart:io's Platform
/// throws.
String? get alarmLimitation =>
    // Platform is not asked on the web, where it throws.
    kIsWeb
    ? alarmLimitationFor(web: true, android: false)
    : alarmLimitationFor(web: false, android: Platform.isAndroid);

/// [alarmLimitation] in one line, for the MOB strip, which must stay low.
/// Null in the same cases.
String? get alarmLimitationShort =>
    alarmLimitation == null ? null : 'Keep Dhruva open and the computer awake.';

/// [alarmLimitation] for a platform: none on Android (the alarm service runs
/// with the screen off); elsewhere, and on the web, keep Dhruva open.
@visibleForTesting
String? alarmLimitationFor({required bool web, required bool android}) =>
    !web && android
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
const _mobAlarmNotificationId = 4103;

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
  actions: const [_stopAction],
);

/// The man-overboard alarm: the same raw tone, alarm usage, insistent and
/// full screen as [_alarmDetails], on its own channel so the crew can tell
/// the two apart in the system settings. A new channel id is needed for any
/// later change to its sound or vibration (see [_alarmDetails]).
final _mobAlarmDetails = AndroidNotificationDetails(
  'mob_alarm_v1',
  'Man overboard',
  channelDescription: 'Wakes you when someone goes overboard.',
  importance: Importance.max,
  priority: Priority.max,
  category: AndroidNotificationCategory.alarm,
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
  actions: const [_silenceAction],
);

/// Which alarm a Stop tap on a notification is for, or null if [r] is not
/// Stop on an alarm notification.
AlarmKind? stopTapKind(NotificationResponse r) {
  if (r.actionId != stopActionId) return null;
  return switch (r.id) {
    _alarmNotificationId => AlarmKind.anchor,
    _mobAlarmNotificationId => AlarmKind.mob,
    _ => null,
  };
}

/// The notification for [kind]'s alarm: its id, texts and channel.
({int id, String title, String body, AndroidNotificationDetails details})
alarmNotificationFor(AlarmKind kind, String reason) => switch (kind) {
  AlarmKind.anchor => (
    id: _alarmNotificationId,
    title: 'ANCHOR ALARM',
    body: reason,
    details: _alarmDetails,
  ),
  AlarmKind.mob => _mobNotification(reason),
};

/// The MOB alarm notification: the reason is "title\nbody". With no line
/// break the reason is the body; with no reason, the plain text.
({int id, String title, String body, AndroidNotificationDetails details})
_mobNotification(String reason) {
  const title = 'MAN OVERBOARD';
  final cut = reason.indexOf('\n');
  final (t, b) = reason.isEmpty
      ? (title, 'Man overboard — tap to open')
      : cut < 0
      ? (title, reason)
      : (reason.substring(0, cut), reason.substring(cut + 1));
  return (
    id: _mobAlarmNotificationId,
    title: t,
    body: b,
    details: _mobAlarmDetails,
  );
}

/// The persistent notification's title while [kinds] are watched. Alarm
/// kinds win; with none, it says what keeps the GPS running.
String watchingTitle(
  Set<AlarmKind> kinds, {
  bool recording = false,
  bool following = false,
}) {
  final mob = kinds.contains(AlarmKind.mob);
  final anchor = kinds.contains(AlarmKind.anchor);
  if (mob && anchor) return 'MOB and anchor watch on';
  if (mob) return 'MOB watch on';
  if (anchor) return 'Anchor watch on';
  if (recording && following) return 'Recording track and following route';
  if (recording) return 'Recording track';
  if (following) return 'Following route';
  return 'Anchor watch on';
}

/// The persistent notification's text; see [watchingTitle].
String watchingBody(
  Set<AlarmKind> kinds, {
  bool recording = false,
  bool following = false,
}) {
  final mob = kinds.contains(AlarmKind.mob);
  final anchor = kinds.contains(AlarmKind.anchor);
  if (kinds.isEmpty) {
    if (recording && following) {
      return 'Dhruva is recording your track and following your route. '
          'Tap to open.';
    }
    if (recording) return 'Dhruva is recording your track. Tap to open.';
    if (following) return 'Dhruva is following your route. Tap to open.';
  }
  if (mob && anchor) {
    return 'Dhruva is watching for man overboard and the anchor. '
        'Tap to open.';
  }
  if (mob) return 'Dhruva is watching for man overboard. Tap to open.';
  return 'Dhruva is watching the anchor. Tap to open.';
}

/// The channel the watchdog warns on: MOB's own when MOB is watched.
AndroidNotificationDetails watchdogDetailsFor(Set<AlarmKind> kinds) =>
    kinds.contains(AlarmKind.mob) ? _mobWatchdogDetails : _watchdogDetails;

/// What the watchdog says when the heartbeats stop. [kinds] is what the
/// last heartbeat said was being watched; MOB wins when it is among them.
/// With no kinds known (no heartbeat yet) it is the anchor text.
({String title, String body, String serviceBody}) watchdogText(
  Set<AlarmKind> kinds,
) {
  final mob = kinds.contains(AlarmKind.mob);
  if (!mob) {
    return (
      title: 'ANCHOR WATCH STOPPED',
      body: 'Dhruva is no longer watching the anchor. Open Dhruva now.',
      serviceBody: 'Open Dhruva to watch the anchor again.',
    );
  }
  return (
    title: 'MOB WATCH STOPPED — open Dhruva',
    body: kinds.contains(AlarmKind.anchor)
        ? 'Dhruva is no longer watching for man overboard or the anchor. '
              'Open Dhruva now.'
        : 'Dhruva is no longer watching for man overboard. '
              'Open Dhruva now.',
    serviceBody: 'Open Dhruva to watch again.',
  );
}

/// The message the main isolate sends the watchdog: a beat, and what is
/// being watched.
Map<String, Object> heartbeatMessage(Set<AlarmKind> kinds) => {
  'beat': true,
  'kinds': [
    for (final k in AlarmKind.values)
      if (kinds.contains(k)) k.name,
  ],
};

/// The kinds a heartbeat carries, or null if [data] is not a heartbeat.
Set<AlarmKind>? parseHeartbeat(Object? data) {
  if (data is! Map || data['beat'] != true) return null;
  final kinds = data['kinds'];
  return {
    if (kinds is List)
      for (final k in kinds)
        for (final kind in AlarmKind.values)
          if (kind.name == k) kind,
  };
}

/// The MOB watch's own warning channel, so muting "Anchor watch stopped"
/// never mutes it. Same settings as [_watchdogDetails].
final _mobWatchdogDetails = AndroidNotificationDetails(
  'mob_watch_stopped_v1',
  'MOB watch stopped',
  channelDescription: 'Sounds if the man-overboard watch stops working.',
  importance: Importance.max,
  priority: Priority.max,
  category: AndroidNotificationCategory.alarm,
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

/// [onResponse] gets taps on the notifications (the main isolate only).
Future<AndroidFlutterLocalNotificationsPlugin> _notifications({
  void Function(NotificationResponse)? onResponse,
}) async {
  final n = AndroidFlutterLocalNotificationsPlugin();
  await n.initialize(
    settings: const AndroidInitializationSettings('@mipmap/ic_launcher'),
    onDidReceiveNotificationResponse: onResponse,
  );
  // The silent alarm channel of earlier builds (see _alarmDetails).
  try {
    await n.deleteNotificationChannel(channelId: 'anchor_alarm');
  } catch (e) {
    debugPrint('Old alarm channel not deleted: $e');
  }
  return n;
}

/// The service's options for a mode. Only `allowAutoRestart` differs: an
/// alarm watch is brought back after a kill (its watchdog must sound); GPS
/// alone is not. Both keep the wake lock, so the tick, the watchdog and the
/// fixes run with the screen off.
///
/// `stopWithTask` is never true: the plugin then stops the service as soon
/// as no activity is resumed (TrackVisibilityUtils: screen off, app in the
/// background), which would end the very GPS keep-alive this is for, and
/// later any alarm service too. A GPS-only service can still come back
/// after a kill (sticky restart, restart alarm on task removal); its
/// watchdog then stops it, using the guard copy (see [WatchdogHandler]), and
/// also stops it when the app is swiped away.
///
/// A mode change is one `updateService` carrying these: the native service
/// reloads its options from them at every command. It must not be followed
/// by a restart (the last writer wins on the action, and a restart turned
/// into an update would not take the wake lock). Every other `updateService`
/// call carries them too: the native side drops `stopWithTask` when an
/// update leaves it out.
ForegroundTaskOptions serviceOptions({required bool gpsOnly}) =>
    ForegroundTaskOptions(
      eventAction: ForegroundTaskEventAction.repeat(
        _heartbeatEvery.inMilliseconds,
      ),
      allowWakeLock: true,
      allowAutoRestart: !gpsOnly,
      stopWithTask: false,
    );

/// One platform call in a mode change: longer is a failure, so a hung call
/// never blocks the changes behind it.
const _platformCallTimeout = Duration(seconds: 10);

/// Where the watchdog finds what was watched when it starts afresh (a
/// restarted service has no heartbeat yet). Its isolate cannot reach
/// MainActivity's channel, so [AndroidAlarmService] keeps this copy of the
/// watch guard beside the native one. Tests replace it.
@visibleForTesting
Future<File> Function() watchGuardFile = () async =>
    File('${(await getApplicationSupportDirectory()).path}/watch_guard_kinds');

/// The kinds in the guard copy, or null when it cannot be read (missing,
/// unreadable): the watchdog then warns.
@visibleForTesting
Future<Set<AlarmKind>?> readWatchGuardKinds() async {
  try {
    final text = await (await watchGuardFile()).readAsString();
    return {
      for (final name in text.split(','))
        for (final kind in AlarmKind.values)
          if (kind.name == name.trim()) kind,
    };
  } catch (e) {
    debugPrint('Alarm service: reading the watch guard failed: $e');
    return null;
  }
}

/// A `location` foreground service with a persistent "Anchor watch on"
/// notification and a wake lock, plus the full-screen alarm notification.
class AndroidAlarmService implements AlarmService {
  AndroidFlutterLocalNotificationsPlugin? _notes;
  Timer? _beat;

  /// What the hub says needs the service now (see [setWatching]).
  Set<AlarmKind> _kinds = const {};
  bool _recording = false;
  bool _following = false;

  /// The service runs for GPS alone: it must not outlive the app (its
  /// notification would say "recording" while nothing records).
  bool get _gpsOnly => _kinds.isEmpty;

  /// The mode the service was last set up in, to see when it must change.
  bool? _startedGpsOnly;

  Future<AndroidFlutterLocalNotificationsPlugin> _n() async =>
      _notes ??= await _notifications(onResponse: _onResponse);

  final _stopTaps = StreamController<AlarmKind>.broadcast();

  @override
  Stream<AlarmKind> get stopTaps => _stopTaps.stream;

  void _onResponse(NotificationResponse r) {
    final kind = stopTapKind(r);
    if (kind != null) _stopTaps.add(kind);
  }

  /// Tell MainActivity.kt what is watched (or that nothing is), so it can
  /// sound and offer "Tap to resume" when the app is gone: after a reboot,
  /// or when Android ends the app and will not let the service start again
  /// from the background. Never throws.
  Future<void> _writeWatchGuard(Set<AlarmKind> kinds) async {
    try {
      await _alarmChannel.invokeMethod<void>('setWatchGuard', [
        for (final k in AlarmKind.values)
          if (kinds.contains(k)) k.name,
      ]);
    } catch (e) {
      debugPrint('Alarm service: writing the watch guard failed: $e');
    }
    try {
      await (await watchGuardFile()).writeAsString(
        [
          for (final k in AlarmKind.values)
            if (kinds.contains(k)) k.name,
        ].join(','),
        flush: true,
      );
    } catch (e) {
      debugPrint('Alarm service: writing the watch guard copy failed: $e');
    }
  }

  /// Set the plugin's options for [gpsOnly]. This only sets Dart fields: the
  /// native service reads its options from what `startService` or
  /// `updateService` last sent (see [_applyMode]).
  void _init(bool gpsOnly) {
    FlutterForegroundTask.init(
      androidNotificationOptions: AndroidNotificationOptions(
        channelId: 'anchor_watch',
        channelName: 'Anchor watch',
        channelDescription: 'Shown while the anchor watch is on.',
        onlyAlertOnce: true,
      ),
      iosNotificationOptions: const IOSNotificationOptions(),
      foregroundTaskOptions: serviceOptions(gpsOnly: gpsOnly),
    );
  }

  /// Make the RUNNING service use [gpsOnly]'s options and text: one
  /// `updateService`, no restart. Null on success (and only then is the mode
  /// remembered, so a failed change is tried again), else why not.
  Future<String?> _applyMode(bool gpsOnly) async {
    try {
      _init(gpsOnly);
      final sent = await FlutterForegroundTask.updateService(
        foregroundTaskOptions: serviceOptions(gpsOnly: gpsOnly),
        notificationTitle: _title(),
        notificationText: _body(),
      ).timeout(_platformCallTimeout);
      if (sent is ServiceRequestFailure) return _changeFailed(sent.error);
      _startedGpsOnly = gpsOnly;
      return null;
    } catch (e) {
      return _changeFailed(e);
    }
  }

  /// The mode change in flight, shared by every caller: two never run at
  /// once.
  Future<String?>? _applying;

  /// Bring the running service to the mode the hub wants now. A change made
  /// while another is in flight is seen when that one ends: the loop looks
  /// again, so the service never stays in a mode nobody wants any more.
  /// Null when settled (or the service is not running), else why not.
  Future<String?> _settle() async {
    for (var i = 0; i < 4; i++) {
      final started = _startedGpsOnly;
      if (started == null || started == _gpsOnly) return null;
      final err = await (_applying ??= _applyMode(_gpsOnly)
          .whenComplete(() => _applying = null));
      if (err != null) return err;
    }
    return null;
  }

  String _changeFailed(Object? why) {
    debugPrint('Alarm service: could not change its settings: $why');
    return 'The alarm service could not change its settings. '
        'Keep Dhruva open with the screen on.';
  }

  @override
  Future<String?> start() async {
    try {
      // Notification permission is asked for apart from this (see
      // requestNotificationPermission): its dialog must not hold up the
      // start.
      // The guard first: a fresh service's watchdog must never read an
      // older, emptier one.
      await _writeWatchGuard(_kinds);
      // Read before the next await: a change made while this runs is
      // applied below.
      final gpsOnly = _gpsOnly;
      _init(gpsOnly);
      final ServiceRequestResult result;
      if (await FlutterForegroundTask.isRunningService) {
        // Left from an earlier run of the app: its native options may be
        // the other mode's. Send ours (no restart).
        final err = await _applyMode(gpsOnly);
        if (err != null) return err;
        result = const ServiceRequestSuccess();
      } else {
        result = await FlutterForegroundTask.startService(
          serviceId: _serviceId,
          serviceTypes: [ForegroundServiceTypes.location],
          notificationTitle: _title(),
          notificationText: _body(),
          notificationInitialRoute: '/',
          callback: anchorWatchdogCallback,
        );
      }
      if (result is ServiceRequestFailure) {
        // The watchdog warning or "Tap to resume" (WatchGuard.kt) stays
        // up and sounding: nothing watches in the background yet.
        debugPrint('Alarm service: did not start: ${result.error}');
        return serviceCouldNotStartText;
      }
      // Watching again: the watchdog warning or "Tap to resume" left from
      // a dead earlier run goes.
      try {
        await (await _n()).cancel(id: _watchdogNotificationId);
      } catch (e) {
        debugPrint('Alarm service: clearing the old warning failed: $e');
      }
      _beat?.cancel();
      _beat = Timer.periodic(
        _heartbeatEvery,
        (_) => FlutterForegroundTask.sendDataToTask(heartbeatMessage(_kinds)),
      );
      FlutterForegroundTask.sendDataToTask(heartbeatMessage(_kinds));
      _startedGpsOnly = gpsOnly;
      // A restarted service keeps its old title; a change made while it
      // started was not sent (see setWatching).
      await _updateNotification();
      // An alarm kind that joined (or left) while the start ran: the
      // service started in the other mode.
      if (_gpsOnly != gpsOnly) {
        final err = await _settle();
        if (err != null) return err;
        FlutterForegroundTask.sendDataToTask(heartbeatMessage(_kinds));
        await _updateNotification();
      }
      return null;
    } catch (e) {
      debugPrint('Alarm service: did not start: $e');
      return serviceCouldNotStartText;
    }
  }

  @override
  Future<void> stop() async {
    _beat?.cancel();
    _beat = null;
    _startedGpsOnly = null;
    await _writeWatchGuard(const {});
    try {
      await FlutterForegroundTask.stopService();
      await (await _n()).cancel(id: _watchdogNotificationId);
    } catch (e) {
      debugPrint('Anchor watch: stopping the service failed: $e');
    }
  }

  String _title() =>
      watchingTitle(_kinds, recording: _recording, following: _following);

  String _body() =>
      watchingBody(_kinds, recording: _recording, following: _following);

  @override
  Future<void> setWatching(
    Set<AlarmKind> kinds, {
    bool recording = false,
    bool following = false,
  }) async {
    // Set before any await: a start that follows reads it.
    _kinds = {...kinds};
    _recording = recording;
    _following = following;
    await _writeWatchGuard(kinds);
    if (_beat == null || (kinds.isEmpty && !recording && !following)) return;
    // A running service set up for the other mode (an alarm kind joined
    // GPS alone, or the last one left) gets the new options, in one update.
    String? failure;
    failure = await _settle();
    // The next heartbeat tells the watchdog; the notification now.
    try {
      FlutterForegroundTask.sendDataToTask(heartbeatMessage(_kinds));
    } catch (e) {
      debugPrint('Alarm service: telling the watchdog failed: $e');
    }
    await _updateNotification();
    // The hub tells the crew; the mode is tried again at the next call.
    if (failure != null) throw ServiceChangeFailed(failure);
  }

  Future<void> _updateNotification() async {
    try {
      // After a mode change in flight: an update with the old options must
      // not land after the new ones.
      await _applying;
      await FlutterForegroundTask.updateService(
        // The mode wanted now (what a change in flight or a retry brings),
        // or the native side drops stopWithTask.
        foregroundTaskOptions: serviceOptions(gpsOnly: _gpsOnly),
        notificationTitle: _title(),
        notificationText: _body(),
      );
    } catch (e) {
      debugPrint('Alarm service: updating the notification failed: $e');
    }
  }

  @override
  Future<void> showAlarm(AlarmKind kind, String reason) async {
    try {
      final n = alarmNotificationFor(kind, reason);
      await (await _n()).show(
        id: n.id,
        title: n.title,
        body: n.body,
        notificationDetails: n.details,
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
  Future<void> requestNotificationPermission() async {
    try {
      final perm = await FlutterForegroundTask.checkNotificationPermission();
      if (perm != NotificationPermission.granted) {
        await FlutterForegroundTask.requestNotificationPermission();
      }
    } catch (e) {
      debugPrint('Anchor watch: notification permission request failed: $e');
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
  Future<void> clearAlarm(AlarmKind kind) async {
    try {
      await (await _n()).cancel(
        id: switch (kind) {
          AlarmKind.anchor => _alarmNotificationId,
          AlarmKind.mob => _mobAlarmNotificationId,
        },
      );
    } catch (e) {
      debugPrint('Anchor watch: clearing the alarm notification failed: $e');
    }
  }
}

/// Runs in the foreground service's own isolate.
@pragma('vm:entry-point')
void anchorWatchdogCallback() {
  FlutterForegroundTask.setTaskHandler(WatchdogHandler());
}

/// Whether the main isolate's heartbeats have stopped, timed on a
/// monotonic clock (a [Stopwatch]): a wall-clock change (NTP, the user,
/// a time zone) must not raise a false warning or hide a real one.
class HeartbeatMonitor {
  /// [elapsed] replaces the stopwatch in tests: time since an arbitrary
  /// start, never going backwards.
  HeartbeatMonitor({Duration Function()? elapsed})
    : _elapsed = elapsed ?? _stopwatch() {
    beat();
  }

  final Duration Function() _elapsed;
  late Duration _lastBeat;

  static Duration Function() _stopwatch() {
    final watch = Stopwatch()..start();
    return () => watch.elapsed;
  }

  void beat() => _lastBeat = _elapsed();

  /// No beat for [_watchdogTimeout].
  bool get overdue => _elapsed() - _lastBeat >= _watchdogTimeout;
}

/// The main isolate sends a heartbeat every 5 s while the service runs. If
/// they stop for 30 s (the app was swiped away, or its isolate died) and an
/// alarm kind was watched, nothing is watching any more: sound the system
/// alarm and say so. It stops when heartbeats come back or the service
/// stops. If the last heartbeat watched no alarm kind (GPS only), there is
/// nothing to warn about, and the service stops itself: its notification
/// would claim a recording that no longer happens.
@visibleForTesting
class WatchdogHandler extends TaskHandler {
  WatchdogHandler({
    Duration Function()? elapsed,
    Future<Set<AlarmKind>?> Function()? readGuard,
  }) : _beats = HeartbeatMonitor(elapsed: elapsed),
       _readGuard = readGuard ?? readWatchGuardKinds;

  /// What was watched when the app last said so, null when unreadable.
  final Future<Set<AlarmKind>?> Function() _readGuard;
  bool _resolving = false;

  final HeartbeatMonitor _beats;
  bool _warned = false;
  bool _stopping = false;
  AndroidFlutterLocalNotificationsPlugin? _notes;

  /// What the latest heartbeat said is being watched; null before the
  /// first one (a restart: see [_resolveFresh]).
  Set<AlarmKind>? _kinds;

  @override
  Future<void> onStart(DateTime timestamp, TaskStarter starter) async {
    _beats.beat();
  }

  @override
  void onReceiveData(Object data) {
    final kinds = parseHeartbeat(data);
    if (kinds == null) return;
    _kinds = kinds;
    _beats.beat();
    if (_warned) {
      _warned = false;
      unawaited(_notes?.cancel(id: _watchdogNotificationId));
    }
  }

  @override
  void onRepeatEvent(DateTime timestamp) {
    if (_warned || _stopping || !_beats.overdue) return;
    final kinds = _kinds;
    if (kinds == null) {
      // No heartbeat yet: a service restarted after its process died.
      if (_resolving) return;
      _resolving = true;
      unawaited(_resolveFresh());
      return;
    }
    if (kinds.isEmpty) {
      _stopping = true;
      unawaited(_stopGpsOnly());
      return;
    }
    _warned = true;
    unawaited(_warn());
  }

  /// A restarted service has no heartbeat to say what it watched: the
  /// guard copy does. Empty, nothing was watched (GPS only): stop silently.
  /// Anything else, or a guard that cannot be read, warns (fail safe).
  Future<void> _resolveFresh() async {
    Set<AlarmKind>? stored;
    try {
      stored = await _readGuard();
    } catch (e) {
      debugPrint('Anchor watchdog: reading the guard failed: $e');
    }
    _resolving = false;
    if (_warned || _stopping || _kinds != null) return; // a beat came
    if (stored != null && stored.isEmpty) {
      _stopping = true;
      await _stopGpsOnly();
      return;
    }
    _kinds = stored ?? const {AlarmKind.mob};
    _warned = true;
    await _warn();
  }

  Future<void> _stopGpsOnly() async {
    try {
      await FlutterForegroundTask.stopService();
    } catch (e) {
      debugPrint('Anchor watchdog: stopping a GPS-only service failed: $e');
      _stopping = false; // try again at the next repeat
    }
  }

  Future<void> _warn() async {
    try {
      final kinds = _kinds ?? const <AlarmKind>{};
      final text = watchdogText(kinds);
      final n = _notes ??= await _notifications();
      await n.show(
        id: _watchdogNotificationId,
        title: text.title,
        body: text.body,
        notificationDetails: watchdogDetailsFor(kinds),
      );
      FlutterForegroundTask.wakeUpScreen();
      await FlutterForegroundTask.updateService(
        // The watchdog warns only for an alarm watch: its options.
        foregroundTaskOptions: serviceOptions(gpsOnly: false),
        notificationTitle: text.title,
        notificationText: text.serviceBody,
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

  /// Builds a new looping alarm player, with its own native player id,
  /// ready to resume. [live] is checked after every platform call: once it
  /// is false the build makes no more calls except disposing its own
  /// player, and throws [AlarmAbandoned]. It shares no state with earlier
  /// builds, so a call that answers late can only touch its own player.
  Future<AlarmSound> build(bool Function() live);
}

/// One native alarm player.
abstract class AlarmSound {
  /// The player completed or reported an error.
  Stream<void> get ended;
  Future<void> resume();
  Future<void> stop();

  /// Releases the native player (and stops it), and stops [ended].
  Future<void> dispose();

  /// Playback position in ms; null if not known.
  Future<int?> position();
}

/// A build that was no longer wanted (Stop, or its play timed out).
class AlarmAbandoned implements Exception {
  const AlarmAbandoned();
  @override
  String toString() => 'the alarm player build was abandoned';
}

/// The tone through audioplayers' Android player on the alarm stream
/// (sounds with the ringer on silent), looped, with no audio focus, and
/// with the system alarm volume raised to full while it sounds
/// (MainActivity.kt).
///
/// Uses the audioplayers platform interface directly rather than the
/// `audioplayers` package: that package also pulls in its Linux plugin,
/// which needs the GStreamer development files to build.
///
/// Every build gets a new player id. audioplayers_android's `create`
/// replaces any player already under the same id without releasing it, so
/// a late `create` on a shared id would leave the live tone playing where
/// no stop can reach it.
class AudioplayersAlarmAudio implements AlarmAudio {
  AudioplayersAlarmAudio({
    AudioplayersPlatformInterface? platform,
    GlobalAudioplayersPlatformInterface? global,
  }) : _p = platform ?? AudioplayersPlatformInterface.instance,
       _global = global ?? GlobalAudioplayersPlatformInterface.instance;

  static const _idBase = 'dhruva-anchor-alarm';

  final AudioplayersPlatformInterface _p;
  final GlobalAudioplayersPlatformInterface _global;
  bool _globalReady = false;
  int _next = 0;

  @override
  Future<void> raiseVolume() => _alarmChannel.invokeMethod<void>('raise');

  @override
  Future<void> restoreVolume() => _alarmChannel.invokeMethod<void>('restore');

  @override
  Future<AlarmSound> build(bool Function() live) async {
    void check() {
      if (!live()) throw const AlarmAbandoned();
    }

    if (!_globalReady) {
      // Disposes every player, so only before the first one exists.
      await _global.init();
      _globalReady = true;
    }
    check();
    final sound = _AudioplayersSound(_p, '$_idBase-${_next++}');
    try {
      await _p.create(sound.id);
      check();
      sound.listen();
      // The usage must be set before the source is prepared.
      await _p.setAudioContext(
        sound.id,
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
      check();
      await _p.setReleaseMode(sound.id, ReleaseMode.loop);
      check();
      // Never PlayerMode.lowLatency: its SoundPool player has no position
      // (always null), so the stuck-sound check would rebuild it forever.
      final bytes = await rootBundle.load(alarmAsset);
      check();
      await _p.setSourceBytes(
        sound.id,
        bytes.buffer.asUint8List(bytes.offsetInBytes, bytes.lengthInBytes),
        mimeType: 'audio/ogg',
      );
      check();
      await _p.setVolume(sound.id, 1.0);
      check();
      return sound;
    } catch (_) {
      // Failed or no longer wanted: throw away this half-built player (its
      // own id only; a throwing create may still have made one).
      try {
        await sound.dispose();
      } catch (e) {
        debugPrint('Alarm player: disposing ${sound.id} failed: $e');
      }
      rethrow;
    }
  }
}

class _AudioplayersSound implements AlarmSound {
  _AudioplayersSound(this._p, this.id);

  final AudioplayersPlatformInterface _p;
  final String id;
  final _ended = StreamController<void>.broadcast();
  StreamSubscription<AudioEvent>? _events;

  void listen() {
    _events = _p
        .getEventStream(id)
        .listen(
          (e) {
            if (e.eventType == AudioEventType.complete) _ended.add(null);
          },
          onError: (Object e) {
            debugPrint('Alarm player $id error: $e');
            _ended.add(null);
          },
        );
  }

  @override
  Stream<void> get ended => _ended.stream;

  @override
  Future<void> resume() => _p.resume(id);

  @override
  Future<void> stop() => _p.stop(id);

  @override
  Future<void> dispose() async {
    await _events?.cancel();
    _events = null;
    await _p.dispose(id);
  }

  @override
  Future<int?> position() => _p.getCurrentPosition(id);
}

/// Length of `assets/sounds/alarm.ogg`, one loop of the tone.
const alarmToneLength = Duration(seconds: 2);

/// One [AndroidAlarmPlayer.play] attempt. Once [dead] (its play timed out)
/// or from an older generation (a Stop came), it is stale: it makes no
/// more platform calls on shared players and writes no shared state.
class _Attempt {
  _Attempt(this.gen);
  final int gen;
  bool dead = false;

  /// Completes when the attempt ended or was given up.
  final settled = Completer<void>();
}

/// The native player no longer exists (audioplayers_android's
/// `getPlayer`: "Player has not yet been created or has already been
/// disposed."), so it cannot be sounding.
bool isPlayerGone(Object e) =>
    e is PlatformException &&
    (e.message ?? '').contains(
      'has not yet been created or has already been disposed',
    );

/// A native player the [AndroidAlarmPlayer] made, until it is disposed.
class _Held {
  _Held(this.sound);
  final AlarmSound sound;
  StreamSubscription<void>? ended;
  Future<bool>? _silencing;

  /// Stop and dispose it, bounded by [bound]. True if it is known silent
  /// (stopped or disposed). Calls at once share one try; a try that failed
  /// or timed out is made afresh next time.
  Future<bool> silence(Duration bound, void Function() onGone) =>
      _silencing ??= _silence(onGone).timeout(
        bound,
        onTimeout: () {
          _silencing = null;
          return false;
        },
      );

  /// A player that is already gone ([isPlayerGone]) counts as stopped and
  /// disposed: otherwise Stop would fail for ever and keep the alarm
  /// screen up.
  Future<bool> _silence(void Function() onGone) async {
    var silent = false;
    try {
      await sound.stop();
      silent = true;
    } catch (e) {
      if (isPlayerGone(e)) {
        onGone();
        return true;
      }
      debugPrint('Alarm player: stop failed: $e');
    }
    try {
      await sound.dispose();
      onGone();
      return true;
    } catch (e) {
      if (isPlayerGone(e)) {
        onGone();
        return true;
      }
      debugPrint('Alarm player: dispose failed: $e');
    }
    _silencing = null;
    return silent;
  }
}

/// Plays the alarm through [AlarmAudio] and keeps it going.
///
/// * The native player reports no pause, so while sounding its position is
///   checked every [checkEvery]. Two stuck readings in a row, or no
///   position on two checks, count as stopped; so do a `complete` or error
///   event. Each failure marks the player for a full rebuild and fires
///   [interrupted]; the watch then calls [play] again, which builds a new
///   native player. No check runs, and events are ignored, while a [play]
///   is in flight.
/// * After [maxFailures] failures in a row, [play] still rebuilds and
///   plays but then throws, so the alarm screen says there is no alarm sound; checks
///   go on. When the position moves again, [recovered] fires.
/// * Every platform call is bounded by [callTimeout]. A [play] is bounded
///   as a whole, its wait for an earlier attempt included: one that never
///   answers ends in an error (no alarm sound) within [callTimeout] and a
///   rebuild next time, never in silence that looks like sound.
/// * Only one attempt is live at a time. A second [play] in the same
///   generation shares the first; a new one waits for the earlier attempt
///   to end or be given up. A stale attempt (timed out, or from before a
///   Stop) only ever touches a player it built itself and never adopted.
/// * [stop] acts at once: it makes every attempt stale and stops and
///   disposes every player that may sound. If any may still sound, it
///   throws, so the screen can say so and Stop can be tapped again.
class AndroidAlarmPlayer implements AlarmPlayer {
  /// The app plays the tone itself: nothing to look for.
  @override
  Future<String?> soundProblem() async => null;

  AndroidAlarmPlayer({
    AlarmAudio? audio,
    this.checkEvery = const Duration(seconds: 3),
    this.callTimeout = const Duration(seconds: 10),
  }) : assert(
         checkEvery.inMilliseconds % alarmToneLength.inMilliseconds != 0,
         'a check interval that is a multiple of the tone length reads the '
         'same position on every loop and looks stuck',
       ),
       _audio = audio ?? AudioplayersAlarmAudio();

  static const maxFailures = 3;

  /// Stuck readings in a row that count as a stopped sound.
  static const stuckReadings = 2;

  final AlarmAudio _audio;

  /// Must not be a multiple of [alarmToneLength] (see the assert).
  final Duration checkEvery;
  final Duration callTimeout;

  /// Bumped by [stop].
  int _gen = 0;
  _Attempt? _last;

  /// The play in flight, if any.
  Future<void>? _pending;

  /// The player in use.
  _Held? _sound;

  /// Players replaced or stopped but not yet known to be disposed.
  final _leftovers = <_Held>{};

  bool _playing = false;
  bool _needsRebuild = false;
  int _failures = 0;
  Timer? _check;
  bool _reading = false;
  int? _lastPosition;
  int _unknownPositions = 0;
  int _stuck = 0;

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

  @visibleForTesting
  int get failuresForTest => _failures;

  @override
  Future<void> play() {
    final pending = _pending;
    final last = _last;
    if (pending != null && last != null && last.gen == _gen) return pending;
    final a = _Attempt(_gen);
    _last = a;
    late final Future<void> done;
    done = _attempt(a, last)
        .timeout(
          callTimeout,
          onTimeout: () {
            a.dead = true;
            if (a.gen == _gen) {
              _needsRebuild = true;
              // Keep checking, so the watch hears of it and tries again.
              _startChecks();
            }
            throw StateError(
              'the alarm player did not answer within '
              '${callTimeout.inSeconds} s',
            );
          },
        )
        .whenComplete(() {
          if (identical(_pending, done)) _pending = null;
          if (!a.settled.isCompleted) a.settled.complete();
        });
    _pending = done;
    return done;
  }

  Future<void> _attempt(_Attempt a, _Attempt? earlier) async {
    // Inside the play's bound: an earlier attempt that hangs is given up
    // at its own bound, which started first.
    if (earlier != null) await earlier.settled.future;
    bool live() => !a.dead && a.gen == _gen;
    if (!live()) return;
    try {
      await _audio.raiseVolume();
    } catch (e) {
      // Still play, at the alarm volume the user has set.
      debugPrint('Alarm volume could not be raised: $e');
    }
    if (!live()) return;
    var held = _sound;
    try {
      if (held == null || _needsRebuild) {
        // The native player only acts on resume() when it thinks it is not
        // playing, so a stuck one is replaced by a new one.
        _needsRebuild = false;
        if (held != null) _retire(held);
        final sound = await _audio.build(live);
        if (!live()) {
          unawaited(_quietly(sound.dispose));
          return;
        }
        held = _adopt(sound);
      }
      await held.sound.resume();
      if (!live()) {
        // A resume that lands after a Stop: make sure it is silent.
        if (a.gen != _gen) unawaited(_quietly(held.sound.stop));
        return;
      }
    } catch (_) {
      if (!live()) return;
      _needsRebuild = true;
      rethrow;
    }
    _playing = true;
    _lastPosition = null;
    _unknownPositions = 0;
    _stuck = 0;
    _startChecks();
    if (_failures >= maxFailures) {
      throw StateError(
        'the alarm sound stopped $_failures times in a row and is not '
        'known to be playing',
      );
    }
  }

  void _startChecks() {
    _playing = true;
    _check ??= Timer.periodic(checkEvery, (_) => _checkPlaying());
  }

  _Held _adopt(AlarmSound sound) {
    final held = _Held(sound);
    held.ended = sound.ended.listen((_) {
      // A play in flight is rebuilding or resuming it.
      if (identical(_sound, held) && _pending == null) {
        _fail('player ended or failed');
      }
    });
    _sound = held;
    return held;
  }

  /// No longer the player in use; may still sound until disposed.
  void _drop(_Held held) {
    held.ended?.cancel();
    held.ended = null;
    if (identical(_sound, held)) _sound = null;
    _leftovers.add(held);
  }

  void _retire(_Held held) {
    _drop(held);
    unawaited(_silence(held));
  }

  Future<bool> _silence(_Held held) =>
      held.silence(callTimeout, () => _leftovers.remove(held));

  Future<void> _quietly(Future<void> Function() call) async {
    try {
      await call().timeout(callTimeout);
    } catch (e) {
      debugPrint('Alarm player: clean-up failed: $e');
    }
  }

  void _fail(String why) {
    if (!_playing) return;
    debugPrint('Alarm sound stopped by itself: $why');
    _failures++;
    _needsRebuild = true;
    _lastPosition = null;
    _unknownPositions = 0;
    _stuck = 0;
    _interrupted.add(null);
  }

  Future<void> _checkPlaying() async {
    // A play in flight is rebuilding: no position to read yet.
    if (!_playing || _pending != null || _reading) return;
    final gen = _gen;
    final held = _sound;
    bool current() =>
        gen == _gen && _playing && _pending == null && identical(held, _sound);
    int? pos;
    _reading = true;
    try {
      pos = held == null
          ? null
          : await held.sound.position().timeout(callTimeout);
    } catch (e) {
      if (current()) _fail('position unreadable: $e');
      return;
    } finally {
      _reading = false;
    }
    if (!current()) return;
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
      // One equal reading can be chance; two in a row are not.
      if (++_stuck >= stuckReadings) _fail('position stuck at $pos ms');
    } else {
      _stuck = 0;
      if (_failures > 0) {
        _failures = 0;
        _recovered.add(null);
      }
    }
  }

  /// Throws if any player may still sound (stop or dispose failed or did
  /// not answer); call again to retry.
  @override
  Future<void> stop() async {
    _gen++;
    _pending = null;
    _playing = false;
    _needsRebuild = false;
    _failures = 0;
    _check?.cancel();
    _check = null;
    final held = _sound;
    if (held != null) _drop(held);
    Object? failure;
    try {
      final silent = await Future.wait([
        for (final h in _leftovers.toList()) _silence(h),
      ]).timeout(callTimeout);
      if (silent.contains(false)) failure = 'a player did not stop';
    } catch (e) {
      failure = e;
    }
    unawaited(_quietly(_audio.restoreVolume));
    if (failure != null) {
      throw StateError('the alarm sound may still be playing ($failure)');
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
  Future<void> setWatching(
    Set<AlarmKind> kinds, {
    bool recording = false,
    bool following = false,
  }) async {}
  @override
  Future<void> showAlarm(AlarmKind kind, String reason) async {}
  @override
  Future<void> clearAlarm(AlarmKind kind) async {}
  @override
  Future<void> moveToBackground() async {}
  @override
  Future<void> showOverLockScreen(bool on) async {}
  @override
  Future<String?> notificationProblem() async => null;

  @override
  Future<void> requestNotificationPermission() async {}

  @override
  Stream<AlarmKind> get stopTaps => const Stream.empty();
}

/// Loops the tone through a sound player found on the system (PipeWire,
/// PulseAudio or GStreamer's command-line tools).
class DesktopAlarmPlayer implements AlarmPlayer {
  /// [onPath] says whether a program is installed; tests give their own.
  DesktopAlarmPlayer({Future<bool> Function(String program)? onPath})
    : _onPath = onPath ?? programOnPath;

  final Future<bool> Function(String program) _onPath;

  /// The programs [play] tries, in order.
  static const players = ['pw-play', 'paplay', 'gst-launch-1.0'];

  /// A program with an execute bit in a folder of PATH. A few `stat`
  /// calls, done at once: real file I/O never completes under a widget
  /// test's fake clock, which would leave the hub's check timer pending.
  static Future<bool> programOnPath(String program) async {
    final path = Platform.environment['PATH'] ?? '';
    for (final dir in path.split(':')) {
      if (dir.isEmpty) continue;
      final stat = FileStat.statSync('$dir/$program');
      if (stat.type == FileSystemEntityType.file && stat.mode & 0x49 != 0) {
        return true;
      }
    }
    return false;
  }

  @override
  Future<String?> soundProblem() async {
    try {
      for (final p in players) {
        if (await _onPath(p)) return null;
      }
      return noSoundPlayerText;
    } catch (e) {
      debugPrint('Alarm player: the check for a sound player failed: $e');
      return soundCheckFailedText;
    }
  }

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
