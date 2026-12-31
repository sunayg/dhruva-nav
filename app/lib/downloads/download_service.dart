// SPDX-License-Identifier: GPL-3.0-or-later

/// Keeps a chart download alive on Android (a `dataSync` foreground
/// service) and tells the engine when the network is metered. The engine
/// does the downloading; this only starts and stops the notification.
///
/// The service is started only by a person's tap (Download, Resume): a
/// start from the background is refused by Android 12 and later. It is
/// started once the engine has taken the job (the call's answer, right
/// after the tap while the app is still in front), so a call the engine
/// refuses at once never starts it, and never has to stop it before it
/// is up. It then
/// stays up while any job is queued, downloading, unpacking or committing,
/// so a second job never needs a start of its own. On Linux there is no
/// service: [DownloadService] with no channel does nothing.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../engine/engine_api.dart';
import 'downloads_controller.dart';
import 'network_state.dart';

/// The platform channel to the Kotlin service and network code.
///
/// Methods to Kotlin: `start(title)`, `update(title, text, percent)`,
/// `stop()`, `isMetered()`, `moveToBack()`. Calls from Kotlin: `action`
/// (`"pause"` or `"cancel"`), `timeout`, `refused(message)` (Android did not
/// let the service start), `meteredChanged(bool)`. One object owns the
/// channel's handler.
class DownloadChannel {
  DownloadChannel([MethodChannel? channel])
    : _channel =
          channel ?? const MethodChannel('org.dhruvanav.dhruva/downloads') {
    _channel.setMethodCallHandler(_onCall);
  }

  final MethodChannel _channel;
  final _actions = StreamController<String>.broadcast();
  final _timeouts = StreamController<void>.broadcast();
  final _metered = StreamController<bool>.broadcast();
  final _refusals = StreamController<String>.broadcast();

  /// Android refused to start the service; the text says why.
  Stream<String> get refusals => _refusals.stream;

  /// `"pause"` or `"cancel"`, from the notification's buttons.
  Stream<String> get actions => _actions.stream;

  /// Android stopped the service: it ran its time out.
  Stream<void> get timeouts => _timeouts.stream;

  /// Each change of the metered flag.
  Stream<bool> get meteredChanges => _metered.stream;

  Future<dynamic> _onCall(MethodCall call) async {
    switch (call.method) {
      case 'action':
        final a = call.arguments;
        if (a is String) _actions.add(a);
      case 'timeout':
        _timeouts.add(null);
      case 'refused':
        _refusals.add('${call.arguments ?? 'refused'}');
      case 'meteredChanged':
        final m = call.arguments;
        if (m is bool) _metered.add(m);
    }
    return null;
  }

  Future<void> start(String title) =>
      _channel.invokeMethod<void>('start', {'title': title});

  Future<void> update(String title, String text, int percent) =>
      _channel.invokeMethod<void>('update', {
        'title': title,
        'text': text,
        'percent': percent,
      });

  Future<void> stop() => _channel.invokeMethod<void>('stop');

  /// Send the app to the background (Android's `moveTaskToBack`).
  Future<void> moveToBack() => _channel.invokeMethod<void>('moveToBack');

  Future<bool> isMetered() async =>
      await _channel.invokeMethod<bool>('isMetered') ?? true;
}

/// Android: whether the active network is metered, from
/// `ConnectivityManager`.
class AndroidNetworkState implements NetworkState {
  AndroidNetworkState(this._channel);

  final DownloadChannel _channel;

  /// A question that fails counts as metered: no surprise mobile data.
  @override
  Future<bool> metered() async {
    try {
      return await _channel.isMetered();
    } on PlatformException {
      return true;
    } on MissingPluginException {
      return true;
    }
  }

  @override
  Future<bool> unknown() async => false;

  @override
  Stream<bool> get meteredChanges => _channel.meteredChanges;
}

/// What `nmcli -t -g GENERAL.METERED device show` printed, as a flag:
/// true when any device is metered ("yes", "yes (guessed)"), false when
/// the rest say "no", null when it cannot tell ("unknown", nothing).
bool? parseNmMetered(String out) {
  var any = false;
  for (final raw in out.split('\n')) {
    final line = raw.trim().toLowerCase();
    if (line.startsWith('yes')) return true;
    if (line.startsWith('no')) any = true;
  }
  return any ? false : null;
}

Future<bool?> _readNetworkManager() async {
  // A stuck nmcli is killed and counts as "cannot tell".
  final p = await Process.start('nmcli', [
    '-t',
    '-g',
    'GENERAL.METERED',
    'device',
    'show',
  ]);
  final out = p.stdout.transform(utf8.decoder).join();
  unawaited(p.stderr.drain<void>());
  try {
    final code = await p.exitCode.timeout(const Duration(seconds: 3));
    return code == 0 ? parseNmMetered(await out) : null;
  } on TimeoutException {
    p.kill(ProcessSignal.sigkill);
    return null;
  }
}

/// Linux: NetworkManager's metered flag when it can say, else unknown.
/// Unknown does not block a first download ([metered] is false) but
/// updates wait ([unknown] is true; the engine refuses an update that is
/// asked for as metered). Read when a screen asks, never on a timer.
///
/// One read serves the questions of one screen (they come together): it
/// is kept for [cache]. Each fresh read that differs from the one before
/// goes out on [meteredChanges], so the engine's flag follows what the
/// screens see.
class LinuxNetworkState implements NetworkState {
  LinuxNetworkState({
    Future<bool?> Function()? read,
    this.cache = const Duration(seconds: 2),
    DateTime Function()? now,
  }) : _read = read ?? _readNetworkManager,
       _now = now ?? DateTime.now;

  final Future<bool?> Function() _read;
  final Duration cache;
  final DateTime Function() _now;
  final _changes = StreamController<bool>.broadcast();
  Future<bool?>? _last;
  DateTime? _lastAt;
  bool? _lastMetered;

  Future<bool?> _answer() {
    final at = _lastAt;
    final last = _last;
    if (last != null && at != null && _now().difference(at) < cache) {
      return last;
    }
    _lastAt = _now();
    return _last = _fresh();
  }

  Future<bool?> _fresh() async {
    bool? v;
    try {
      v = await _read();
    } catch (e) {
      debugPrint('Dhruva: no network state: $e');
    }
    final metered = v ?? false;
    if (_lastMetered != metered) {
      _lastMetered = metered;
      _changes.add(metered);
    }
    return v;
  }

  @override
  Future<bool> metered() async => await _answer() ?? false;

  @override
  Future<bool> unknown() async => await _answer() == null;

  @override
  Stream<bool> get meteredChanges => _changes.stream;
}

/// Passes the network's metered flag to the engine: once when started,
/// then at each change. The engine decides what that pauses.
class NetworkEngineLink {
  NetworkEngineLink({required this.network, required this.api});

  final NetworkState network;
  final EngineApi api;
  StreamSubscription<bool>? _sub;
  bool _disposed = false;

  void start() {
    _sub = network.meteredChanges.listen(_send);
    unawaited(network.metered().then(_send, onError: (Object _) {}));
  }

  void _send(bool metered) {
    if (_disposed) return;
    unawaited(api.setMetered(metered).catchError((Object _) {}));
  }

  void dispose() {
    _disposed = true;
    unawaited(_sub?.cancel());
  }
}

/// The Linux Charts folder: `<dataDir>/Charts`, made if missing. Empty
/// when it cannot be made (the app then runs without a download folder).
List<String> linuxLibraryDirs(String dataDir) {
  final dir = Directory('$dataDir/Charts');
  try {
    dir.createSync(recursive: true);
    return [dir.path];
  } on FileSystemException catch (e) {
    debugPrint('Dhruva: no Charts folder: $e');
    return const [];
  }
}

/// True for a job that needs the service: waiting, or working.
bool _needsService(DownloadJobDto j) => switch (j.phase) {
  JobPhaseDto.queued ||
  JobPhaseDto.downloading ||
  JobPhaseDto.unpacking ||
  JobPhaseDto.committing => true,
  _ => false,
};

/// Runs the foreground service for [controller]'s jobs. With a null
/// [channel] (Linux) it does nothing.
class DownloadService {
  DownloadService({
    required this.controller,
    required this.api,
    required DownloadChannel? channel,
    this.askNotifications,
  }) : _channel = channel {
    if (channel == null) return;
    controller.onUserStart = _userStart;
    controller.addListener(_evaluate);
    _subs = [
      channel.actions.listen(_onAction),
      channel.timeouts.listen((_) => _onTimeout()),
      channel.refusals.listen(_refuse),
    ];
  }

  final DownloadsController controller;
  final EngineApi api;
  final DownloadChannel? _channel;

  /// Asks for the notification permission when it is not granted. A
  /// refusal does not stop a download. Asked once, at the first start.
  final Future<void> Function()? askNotifications;
  List<StreamSubscription<Object?>> _subs = const [];

  bool _running = false;
  bool _asked = false;

  /// Set when the service ended (refused, or timed out) while an action
  /// was in flight: the job it makes is paused with this reason, not left
  /// running with no service.
  Future<void> Function(String)? _late;

  /// User actions whose answer has not come, and the jobs they made that
  /// the list has not shown yet: the service stays up for them.
  int _awaiting = 0;
  final _expected = <String>{};

  /// What was last sent to the notification, so it is sent once.
  String? _lastNote;

  void _setRunning(bool on) {
    _running = on;
    // Back moves the app to the background only while the service runs.
    controller.moveToBack = on ? () => _channel!.moveToBack() : null;
  }

  void _userStart(Future<String> pending) {
    final channel = _channel;
    if (channel == null) return;
    _awaiting++;
    // A new tap with no service: an end of an older service is history.
    if (!_running) _late = null;
    // The job list needs events: local only, no network.
    unawaited(controller.load());
    pending.then(
      (id) {
        _awaiting--;
        final late = _late;
        if (late != null) {
          // The service ended while this call was in flight.
          unawaited(_pause([id], late));
          _evaluate();
          return;
        }
        _expected.add(id);
        if (!_running) _startService(channel);
        _evaluate();
      },
      onError: (Object _) {
        // Refused at once (no room, busy, an update on mobile data...):
        // no job, so no service was started and none is stopped.
        _awaiting--;
        _evaluate();
      },
    );
  }

  /// Start the service for a job the engine has taken.
  void _startService(DownloadChannel channel) {
    _setRunning(true);
    _lastNote = null;
    unawaited(
      channel
          .start('Chart downloads')
          .then(
            (_) {},
            onError: (Object e) {
              _refuse('$e');
            },
          ),
    );
    if (!_asked && askNotifications != null) {
      _asked = true;
      unawaited(
        askNotifications!().catchError((Object e) {
          debugPrint('Dhruva: notification permission: $e');
        }),
      );
    }
  }

  List<DownloadJobDto> get _active => [
    for (final j in controller.jobs)
      if (_needsService(j)) j,
  ];

  /// The job the notification shows: the one working, else the first
  /// waiting; null when none needs the service.
  DownloadJobDto? _shown(List<DownloadJobDto> active) {
    if (active.isEmpty) return null;
    return active.firstWhere(
      (j) => j.phase != JobPhaseDto.queued || j.waitingForScan,
      orElse: () => active.first,
    );
  }

  void _evaluate() {
    final channel = _channel;
    if (channel == null || !_running) return;
    final jobs = controller.jobs;
    _expected.removeWhere((id) => jobs.any((j) => j.id == id));
    final active = _active;
    if (active.isEmpty && _awaiting == 0 && _expected.isEmpty) {
      _setRunning(false);
      _lastNote = null;
      unawaited(channel.stop().catchError((Object _) {}));
      return;
    }
    final j = _shown(active);
    if (j == null) return;
    final waiting = active.length - 1;
    final more = waiting > 0 ? ' · $waiting more waiting' : '';
    final (text, percent) = switch (j.phase) {
      JobPhaseDto.downloading => () {
        final p = j.totalBytes > BigInt.zero
            ? (j.doneBytes * BigInt.from(100) ~/ j.totalBytes).toInt().clamp(
                0,
                100,
              )
            : 0;
        return ('Downloading · $p%$more', p);
      }(),
      JobPhaseDto.unpacking => ('Unpacking$more', -1),
      JobPhaseDto.committing => ('Adding to your charts$more', -1),
      _ when j.waitingForScan => ('Waiting for charts to load$more', -1),
      // All of them only wait: one count says it.
      _ => (waiting > 0 ? '${active.length} waiting' : 'Waiting', -1),
    };
    final note = '${j.name}|$text|$percent';
    if (note == _lastNote) return;
    _lastNote = note;
    unawaited(channel.update(j.name, text, percent).catchError((Object _) {}));
  }

  Future<void> _onAction(String action) async {
    switch (action) {
      case 'pause':
        await _pause([for (final j in _active) j.id], api.pauseDownload);
      case 'cancel':
        // Only the job the notification shows.
        final j = _shown(_active);
        if (j == null) return;
        try {
          await controller.cancel(j.id);
        } on BridgeError {
          // Busy while it commits: the notification stays.
        }
    }
  }

  /// Android's time limit ran out: the service has ended (Kotlin stops
  /// it), and every job that can pause is paused with that reason.
  Future<void> _onTimeout() async {
    _late = api.pauseForTimeout;
    final ids = {for (final j in _active) j.id, ..._expected}.toList();
    _expected.clear();
    _setRunning(false);
    _lastNote = null;
    await _pause(ids, api.pauseForTimeout);
  }

  /// Android did not let the service start (or it ended at once): no
  /// download may run on without it, so every active job is paused with
  /// that reason. Nothing else in the app is touched.
  Future<void> _refuse(String why) async {
    debugPrint('Dhruva: download service refused: $why');
    _late = api.pauseForServiceRefused;
    // The jobs shown, and those made but not shown yet.
    final ids = {for (final j in _active) j.id, ..._expected}.toList();
    _expected.clear();
    _setRunning(false);
    _lastNote = null;
    await _pause(ids, api.pauseForServiceRefused);
  }

  /// Pause the jobs [ids] with [pause]. A job that is committing cannot
  /// pause; it ends soon.
  Future<void> _pause(
    List<String> ids,
    Future<void> Function(String) pause,
  ) async {
    for (final id in ids) {
      try {
        await pause(id);
      } on BridgeError {
        // Not running any more, or committing: nothing to pause.
      }
    }
  }

  void dispose() {
    if (_channel == null) return;
    controller
      ..onUserStart = null
      ..moveToBack = null
      ..removeListener(_evaluate);
    for (final s in _subs) {
      unawaited(s.cancel());
    }
  }
}
