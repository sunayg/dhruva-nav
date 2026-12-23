// SPDX-License-Identifier: GPL-3.0-or-later

/// Keeps a chart download alive on Android (a `dataSync` foreground
/// service) and tells the engine when the network is metered. The engine
/// does the downloading; this only starts and stops the notification.
///
/// The service is started only by a person's tap (Download, Resume): a
/// start from the background is refused by Android 12 and later. It then
/// stays up while any job is queued, downloading, unpacking or committing,
/// so a second job never needs a start of its own. On Linux there is no
/// service: [DownloadService] with no channel does nothing.
library;

import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../engine/engine_api.dart';
import 'downloads_controller.dart';
import 'network_state.dart';

/// The platform channel to the Kotlin service and network code.
///
/// Methods to Kotlin: `start(title)`, `update(title, text, percent)`,
/// `stop()`, `isMetered()`. Calls from Kotlin: `action` (`"pause"` or
/// `"cancel"`), `timeout`, `meteredChanged(bool)`. One object owns the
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
  final r = await Process.run('nmcli', [
    '-t',
    '-g',
    'GENERAL.METERED',
    'device',
    'show',
  ]);
  if (r.exitCode != 0) return null;
  return parseNmMetered('${r.stdout}');
}

/// Linux: NetworkManager's metered flag when it can say, else unknown.
/// Unknown does not block a first download ([metered] is false) but
/// updates wait ([unknown] is true; the engine refuses an update that is
/// asked for as metered). Read when a screen asks, never on a timer.
class LinuxNetworkState implements NetworkState {
  LinuxNetworkState({Future<bool?> Function()? read})
    : _read = read ?? _readNetworkManager;

  final Future<bool?> Function() _read;

  Future<bool?> _answer() async {
    try {
      return await _read();
    } catch (e) {
      debugPrint('Dhruva: no network state: $e');
      return null;
    }
  }

  @override
  Future<bool> metered() async => await _answer() ?? false;

  @override
  Future<bool> unknown() async => await _answer() == null;

  @override
  Stream<bool> get meteredChanges => const Stream.empty();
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
  }) : _channel = channel {
    if (channel == null) return;
    controller
      ..onUserStart = _userStart
      ..addListener(_evaluate);
    _subs = [
      channel.actions.listen(_onAction),
      channel.timeouts.listen((_) => _pauseAll()),
    ];
  }

  final DownloadsController controller;
  final EngineApi api;
  final DownloadChannel? _channel;
  List<StreamSubscription<Object?>> _subs = const [];

  bool _running = false;

  /// User actions whose answer has not come, and the jobs they made that
  /// the list has not shown yet: the service stays up for them.
  int _awaiting = 0;
  final _expected = <String>{};

  /// What was last sent to the notification, so it is sent once.
  String? _lastNote;

  void _userStart(Future<String> pending) {
    final channel = _channel;
    if (channel == null) return;
    _awaiting++;
    if (!_running) {
      _running = true;
      _lastNote = null;
      unawaited(
        channel.start('Chart downloads').catchError((Object e) {
          debugPrint('Dhruva: download service did not start: $e');
          _running = false;
        }),
      );
    }
    // The job list needs events: local only, no network.
    unawaited(controller.load());
    pending.then(
      (id) {
        _awaiting--;
        _expected.add(id);
        _evaluate();
      },
      onError: (Object _) {
        _awaiting--;
        _evaluate();
      },
    );
  }

  List<DownloadJobDto> get _active => [
    for (final j in controller.jobs)
      if (_needsService(j)) j,
  ];

  void _evaluate() {
    final channel = _channel;
    if (channel == null || !_running) return;
    final jobs = controller.jobs;
    _expected.removeWhere((id) => jobs.any((j) => j.id == id));
    final active = _active;
    if (active.isEmpty && _awaiting == 0 && _expected.isEmpty) {
      _running = false;
      _lastNote = null;
      unawaited(channel.stop().catchError((Object _) {}));
      return;
    }
    if (active.isEmpty) return;
    // The job shown: the one working, else the first waiting.
    final j = active.firstWhere(
      (j) => j.phase != JobPhaseDto.queued,
      orElse: () => active.first,
    );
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
      _ => ('Waiting in line$more', -1),
    };
    final note = '${j.name}|$text|$percent';
    if (note == _lastNote) return;
    _lastNote = note;
    unawaited(channel.update(j.name, text, percent).catchError((Object _) {}));
  }

  Future<void> _onAction(String action) async {
    switch (action) {
      case 'pause':
        await _pauseAll();
      case 'cancel':
        for (final j in _active) {
          try {
            await controller.cancel(j.id);
          } on BridgeError {
            // Busy while it commits: the notification stays.
          }
        }
    }
  }

  /// Pause every job that can be: Pause on the notification, and the
  /// time out. A job that is committing cannot pause; it ends soon.
  Future<void> _pauseAll() async {
    for (final j in _active) {
      try {
        await api.pauseDownload(j.id);
      } on BridgeError {
        // Not running any more, or committing: nothing to pause.
      }
    }
  }

  void dispose() {
    if (_channel == null) return;
    controller
      ..onUserStart = null
      ..removeListener(_evaluate);
    for (final s in _subs) {
      unawaited(s.cancel());
    }
  }
}
