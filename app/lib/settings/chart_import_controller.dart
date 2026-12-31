// SPDX-License-Identifier: GPL-3.0-or-later

/// Chart import on Android: one import at a time, from the check (screen
/// B) through the copy (screen C) to the result. The engine owns the plan,
/// the staging folder and the move into place; the Android import service
/// copies the files. This starts the service, follows progress and the end
/// from the engine's events, and knows an import that stopped and can
/// resume. It lives above the routes, so leaving the progress screen does
/// not stop the import.
///
/// Only the user's Cancel (`importCancel`) and Discard (`importDiscard`)
/// end an import for good. An error, a closed screen or the app going away
/// never cancels or discards one.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';

import '../engine/engine_api.dart';
import '../widgets/dhruva_page.dart' show errorText;
import 'chart_import_platform.dart';

enum ChartImportState {
  /// Nothing is happening.
  idle,

  /// Screen B: picking and planning, then the plan waiting for "Import".
  checking,

  /// Screen C: copying (and the final move into place).
  copying,
  done,
  failed,
  cancelled,

  /// An import that stopped (a read error, a full disk, the time limit, a
  /// kill). What it copied is kept; it can resume or be discarded.
  stopped,
}

/// What the user wants to import.
sealed class ChartImportRequest {
  const ChartImportRequest();
}

/// A new folder, picked now.
class ImportFolder extends ChartImportRequest {
  const ImportFolder({this.initialUri});

  /// Where the picker opens, e.g. a v0.1.0 chart folder (best effort).
  final String? initialUri;
}

/// Single files, picked now.
class ImportFiles extends ChartImportRequest {
  const ImportFiles();
}

/// Bring the set [set] up to date: its source folder is picked again.
class UpdateSet extends ChartImportRequest {
  const UpdateSet(this.set);
  final LibrarySetDto set;
}

/// How [ChartImportController.prepare] ended.
enum ChartImportPrepare {
  /// A plan is waiting; show the check.
  ready,

  /// The user backed out of the picker. Nothing changed.
  pickerCancelled,

  /// Another import is running or being checked.
  busy,

  /// It could not be planned; see [ChartImportController.result].
  failed,
}

/// How an import ended.
class ChartImportResult {
  const ChartImportResult({
    this.files = 0,
    this.bytes = 0,
    this.charts,
    this.unreadable = 0,
    this.firstUnreadable,
    this.cancelled = 0,
    this.failedFiles = const [],
    this.message,
  });

  /// Files and bytes added (done only).
  final int files;
  final int bytes;

  /// What the files gave (done only). [charts] is null when the engine has
  /// no report: then nothing is known of the three others either.
  final int? charts;
  final int unreadable;
  final String? firstUnreadable;
  final int cancelled;

  /// The files that could not be copied, by their path in the folder.
  final List<String> failedFiles;

  /// Why it stopped, in words that name the file where there is one.
  final String? message;
}

/// Bytes as the user reads them: MB without decimals under 1 GB, else GB
/// with one decimal ("1.4 GB").
String formatBytes(num bytes) {
  const gb = 1e9, mb = 1e6;
  // 999.5 MB would round to "1000 MB".
  if (bytes >= gb - mb / 2) return '${(bytes / gb).toStringAsFixed(1)} GB';
  if (bytes > 0 && bytes < mb) return '<1 MB';
  return '${(bytes / mb).round()} MB';
}

/// "About 3 min left", or "Less than a minute left".
String formatTimeLeft(Duration d) {
  if (d.inSeconds < 60) return 'Less than a minute left';
  final min = (d.inSeconds / 60).round();
  return 'About $min min left';
}

class ChartImportController extends ChangeNotifier {
  ChartImportController({
    required this.api,
    required this.platform,
    this.askNotifications,
    DateTime Function()? now,
  }) : _now = now ?? DateTime.now;

  final EngineApi api;
  final ChartImportPlatform platform;

  /// Asks for the notification permission if it is not granted yet (Android
  /// 13+), so the import's progress notification shows. Called, not waited
  /// for, when an import begins. Null where there is no such question.
  final Future<void> Function()? askNotifications;
  final DateTime Function() _now;

  /// The span the speed is read over, and the data needed before a time
  /// left is shown.
  static const rateWindow = Duration(seconds: 10);
  static const rateMinimum = Duration(seconds: 3);

  ChartImportState _state = ChartImportState.idle;
  ChartImportState get state => _state;

  /// True while an import is being checked or copied; no second one starts.
  bool get busy =>
      _state == ChartImportState.checking || _state == ChartImportState.copying;

  /// The plan the check shows (null while it is being made).
  ImportPlanDto? get plan => _plan;
  ImportPlanDto? _plan;

  /// The folder's name, or null when single files were picked.
  String? get sourceName => _sourceName;
  String? _sourceName;

  /// True for an update of an existing set.
  bool get isUpdate => _plan?.update ?? _update;
  bool _update = false;

  /// True once every byte is copied and the set is moved into place (it
  /// cannot be cancelled then).
  bool get finishing =>
      _state == ChartImportState.copying &&
      _bytesTotal > 0 &&
      _bytesDone >= _bytesTotal;

  /// The engine's progress names no file, so none is shown.
  String get currentFile => '';

  int get bytesDone => _bytesDone;
  int _bytesDone = 0;
  int get bytesTotal => _bytesTotal;
  int _bytesTotal = 0;

  /// 0 to 1.
  double get fraction =>
      _bytesTotal <= 0 ? 0 : (_bytesDone / _bytesTotal).clamp(0.0, 1.0);

  /// What a stopped import had copied, and of how much.
  int get stoppedBytesDone => _stoppedBytesDone;
  int _stoppedBytesDone = 0;
  int get stoppedBytesTotal => _stoppedBytesTotal;
  int _stoppedBytesTotal = 0;

  /// Why the import stopped, naming the file where there is one; null for
  /// a stop nobody caused (Android or the user asked for it).
  String? get stopWhy => _stopWhy;
  String? _stopWhy;

  ChartImportResult? get result => _result;
  ChartImportResult? _result;

  /// The time left, from the speed of the last 10 s; null until 3 s of
  /// copying have been seen.
  Duration? get timeLeft {
    if (_state != ChartImportState.copying || _samples.length < 2) return null;
    final first = _samples.first, last = _samples.last;
    final span = last.$1.difference(first.$1);
    if (span < rateMinimum) return null;
    final bytes = last.$2 - first.$2;
    if (bytes <= 0) return null;
    final left = (_bytesTotal - last.$2).clamp(0, _bytesTotal);
    return Duration(
      milliseconds: (left / (bytes / span.inMilliseconds)).ceil(),
    );
  }

  final _samples = <(DateTime, int)>[];

  // What a new import needs.
  ChartImportRequest? _request;
  String? _root;
  String? _treeUri;
  List<PickedFile> _picked = const [];
  int _generation = 0;

  /// The import copying now, as far as this controller knows. An end for
  /// any other id is not ours, or was handled already.
  String? _runningId;

  /// `begin` is between `importStart` and the service call.
  bool _starting = false;

  /// The stopped import (the one `resume` and `discardStopped` act on) and
  /// the folder it was picked from.
  String? _stoppedId;
  String? _source;

  /// The stopped import ended in this session (not read by `load`).
  bool _stoppedLive = false;

  /// The check is for a resumed import: leaving it goes back to `stopped`.
  bool _resuming = false;

  /// After a refusal the stopped import is read again when the result is
  /// dismissed.
  bool _reloadOnDismiss = false;

  int _filesTotal = 0;

  StreamSubscription<EngineEventDto>? _engineSub;
  StreamSubscription<ImportPlatformEvent>? _platformSub;

  void _set(ChartImportState s) {
    _state = s;
    notifyListeners();
  }

  /// Follow the engine's events and the service's. Safe to call again.
  void _listen() {
    _engineSub ??= api.events().listen(
      _onEvent,
      onError: (Object e) => debugPrint('Dhruva: import events failed: $e'),
    );
    _platformSub ??= platform.events.listen(
      _onPlatform,
      onError: (Object e) => debugPrint('Dhruva: import service events: $e'),
    );
  }

  /// Read the import the engine has: copying (it ran on while the app was
  /// gone) or stopped. Call once at start, and when the app comes back.
  Future<void> load() async {
    _listen();
    final ImportStateDto? s;
    try {
      s = await api.importState();
    } catch (e) {
      debugPrint('Dhruva: could not read the import: $e');
      return;
    }
    if (_disposed) return;
    // A check, a start in progress or a result being read is not touched.
    if (_state == ChartImportState.checking || _starting) return;
    await _releaseUnneeded(s);
    if (_disposed) return;
    if (_state == ChartImportState.checking || _starting) return;
    if (s == null) {
      if (_state == ChartImportState.copying ||
          _state == ChartImportState.stopped) {
        _runningId = null;
        _stoppedId = null;
        _reset();
        _set(ChartImportState.idle);
      }
      return;
    }
    if (_state == ChartImportState.done ||
        _state == ChartImportState.failed ||
        _state == ChartImportState.cancelled) {
      return;
    }
    final total = s.bytesTotal.toInt();
    final done = s.bytesDone.toInt();
    _sourceName = s.name;
    _update = s.update;
    _filesTotal = s.filesTotal;
    if (s.running) {
      final same = _runningId == s.id && _state == ChartImportState.copying;
      _runningId = s.id;
      _stoppedId = null;
      _source = s.source;
      _bytesDone = done;
      _bytesTotal = total;
      if (!same) _samples.clear();
      _set(ChartImportState.copying);
    } else {
      if (_stoppedId != s.id) _stopWhy = null;
      _runningId = null;
      _stoppedId = s.id;
      _source = s.source;
      _stoppedBytesDone = done;
      _stoppedBytesTotal = total;
      _result = ChartImportResult(message: _stopWhy);
      _set(ChartImportState.stopped);
    }
  }

  /// Pick and plan [request]. Moves to [ChartImportState.checking]; the
  /// user then calls [begin] or [discard]. Refused while another import is
  /// being checked or copied, or is stopped and waits to resume.
  Future<ChartImportPrepare> prepare(ChartImportRequest request) async {
    if (busy || _state == ChartImportState.stopped) {
      return ChartImportPrepare.busy;
    }
    _reset();
    _request = request;
    _set(ChartImportState.checking);
    final mine = ++_generation;
    try {
      final dirs = await platform.libraryDirs();
      if (dirs.isEmpty) {
        throw const ChartImportPlatformError(
          'library_dirs',
          'The Charts folder is not available.',
        );
      }
      switch (request) {
        case ImportFiles():
          final files = await platform.pickFiles();
          if (files == null || files.isEmpty) return _backedOut(mine);
          _root = dirs.first;
          _sourceName = null;
          _treeUri = null;
          _picked = files;
        case ImportFolder(:final initialUri):
          final tree = await platform.pickTree(initialUri: initialUri);
          if (tree == null) return _backedOut(mine);
          _root = dirs.first;
          _sourceName = tree.name;
          _treeUri = tree.uri;
          _picked = await platform.listTree(tree.uri);
        case UpdateSet(:final set):
          final tree = await platform.pickTree(initialUri: set.source);
          if (tree == null) return _backedOut(mine);
          final cut = set.path.lastIndexOf('/');
          _root = cut > 0 ? set.path.substring(0, cut) : dirs.first;
          _sourceName = set.name;
          _treeUri = tree.uri;
          _picked = await platform.listTree(tree.uri);
      }
      if (mine != _generation) return ChartImportPrepare.pickerCancelled;
      final plan = await _makePlan();
      if (mine != _generation) {
        // Left while planning: nobody wants this plan.
        await _abort(plan.id);
        unawaited(_releaseUnneededNow());
        return ChartImportPrepare.pickerCancelled;
      }
      _plan = plan;
      _bytesTotal = plan.bytes.toInt();
      notifyListeners();
      return ChartImportPrepare.ready;
    } catch (e) {
      if (mine != _generation) return ChartImportPrepare.pickerCancelled;
      _fail(_words(e));
      unawaited(_releaseUnneededNow());
      return ChartImportPrepare.failed;
    }
  }

  ChartImportPrepare _backedOut(int mine) {
    if (mine == _generation) {
      _reset();
      _set(ChartImportState.idle);
    }
    return ChartImportPrepare.pickerCancelled;
  }

  Future<ImportPlanDto> _makePlan() async {
    final root = _root!;
    final entries = _entries();
    return switch (_request!) {
      ImportFiles() => await api.importFilesPlan(root, entries),
      ImportFolder() => await api.importPlan(
        root,
        _sourceName!,
        _treeUri!,
        entries,
      ),
      UpdateSet(:final set) => await api.importUpdatePlan(
        root,
        set.path.substring(set.path.lastIndexOf('/') + 1),
        _treeUri!,
        entries,
      ),
    };
  }

  List<SourceEntryDto> _entries() => [
    for (final f in _picked)
      SourceEntryDto(
        relPath: f.relPath,
        size: f.size,
        modifiedMs: f.modifiedMs,
        docUri: f.docUri,
      ),
  ];

  /// Leave the check without importing. The plan is thrown away; a
  /// stopped import it was made for stays.
  Future<void> discard() async {
    if (_state != ChartImportState.checking) return;
    final id = _plan?.id;
    _generation++;
    final resuming = _resuming;
    _resuming = false;
    _reset();
    if (resuming && _stoppedId != null) {
      _backToStopped();
    } else {
      _set(ChartImportState.idle);
    }
    if (id != null) await _abort(id);
    // A fresh check made a permission; a resume check leaves the stopped
    // import its own.
    if (!resuming) unawaited(_releaseUnneededNow());
  }

  /// Back to idle after the user has read a result. A stopped import stays.
  void dismiss() {
    if (busy || _state == ChartImportState.stopped) return;
    _reset();
    _set(ChartImportState.idle);
    if (_reloadOnDismiss) {
      _reloadOnDismiss = false;
      unawaited(load());
    }
  }

  /// Start copying the plan: the engine makes the job, the Android service
  /// runs it. The end comes as an event; this returns once it has started.
  /// Keeps running if no screen is watching.
  Future<void> begin() async {
    final plan = _plan;
    if (_state != ChartImportState.checking || plan == null || !plan.fits) {
      return;
    }
    _listen();
    _askNotifications();
    _starting = true;
    _runningId = plan.id;
    // Where a resume lists again: the folder picked now (none for picked
    // files); a resume keeps the source it has.
    if (!_resuming) {
      _source = _treeUri ?? '';
    } else if (_treeUri != null) {
      _source = _treeUri;
    }
    _filesTotal = plan.files.length;
    _bytesTotal = plan.totalBytes.toInt();
    _bytesDone = (plan.totalBytes - plan.bytes).toInt();
    _samples.clear();
    _stopWhy = null;
    _set(ChartImportState.copying);
    try {
      try {
        await api.importStart(plan.id);
      } catch (e) {
        // Nothing runs. The plan is still open: forget it (a stopped
        // import it was made for stays).
        _runningId = null;
        await _abort(plan.id);
        _startFailed(_words(e));
        return;
      }
      _resuming = false;
      try {
        await platform.startImport(plan.id, _title(plan));
      } catch (e) {
        // The job runs but nothing copies it: stop it, keeping what is
        // copied. Never cancel or discard it here.
        _runningId = null;
        try {
          await api.importStop(plan.id);
        } catch (e2) {
          debugPrint('Dhruva: import stop failed: $e2');
        }
        _fail(_words(e));
      }
    } finally {
      _starting = false;
    }
  }

  /// The import starts whether or not the user answers, or allows it.
  void _askNotifications() {
    final ask = askNotifications;
    if (ask == null) return;
    unawaited(
      Future.sync(ask).catchError(
        (Object e) => debugPrint('Dhruva: notification permission: $e'),
      ),
    );
  }

  /// The import could not be started: a resumed one is still stopped.
  void _startFailed(String message) {
    if (_resuming && _stoppedId != null) {
      _resuming = false;
      _stoppedAgain(message);
    } else {
      _fail(message);
      unawaited(_releaseUnneededNow());
    }
  }

  void _stoppedAgain(String message) {
    _stopWhy = message;
    _backToStopped();
  }

  /// The stopped import as it was (a resume that came to nothing).
  void _backToStopped() {
    _plan = null;
    _resuming = false;
    _result = ChartImportResult(message: _stopWhy);
    _set(ChartImportState.stopped);
  }

  static String _title(ImportPlanDto plan) {
    final cut = plan.dest.lastIndexOf('/');
    final name = cut >= 0 ? plan.dest.substring(cut + 1) : plan.dest;
    return name.isEmpty ? 'charts' : name;
  }

  /// Plan the rest of the stopped import from a new listing of its source,
  /// and start it if it fits; otherwise the check shows the plan. If the
  /// permission to the folder is gone, the user picks the folder again.
  Future<void> resume() async {
    final id = _stoppedId, source = _source;
    if (_state != ChartImportState.stopped || id == null) return;
    if (source == null) {
      // Never silent: say why nothing happens.
      _stoppedAgain("Can't resume this import. Remove it and start again.");
      return;
    }
    final mine = ++_generation;
    _resuming = true;
    _plan = null;
    _result = null;
    _treeUri = null;
    _set(ChartImportState.checking);
    try {
      List<PickedFile> listing;
      try {
        listing = source.isEmpty
            // Picked files have no folder to list: look at each file again.
            ? await _statKept(id)
            : await platform.listTree(source);
        if (source.isEmpty && listing.isEmpty) {
          if (mine == _generation) {
            _stoppedAgain('None of the picked files can be read any more.');
          }
          return;
        }
      } on ChartImportPlatformError catch (e) {
        // The folder cannot be read: most likely its permission went.
        if (e.code != 'list_failed' || source.isEmpty) rethrow;
        final tree = await platform.pickTree(initialUri: source);
        if (tree == null) {
          if (mine == _generation) _backToStopped();
          return;
        }
        listing = await platform.listTree(tree.uri);
        if (mine != _generation) return;
        if (!await _sameFolder(id, source, tree.uri, listing)) {
          _stoppedAgain(
            'That is a different folder. Pick ${_sourceName ?? 'the same folder'} '
            'to resume.',
          );
          // The wrong folder's permission goes; the stopped import keeps its own.
          unawaited(_releaseUnneededNow());
          return;
        }
        _treeUri = tree.uri;
      }
      if (mine != _generation) return;
      _picked = listing;
      final plan = await api.importResumePlan(id, _entries());
      if (mine != _generation) {
        await _abort(plan.id);
        return;
      }
      _plan = plan;
      _bytesTotal = plan.totalBytes.toInt();
      notifyListeners();
      if (plan.fits) await begin();
    } catch (e) {
      if (mine != _generation) return;
      _resuming = false;
      _stoppedAgain(_words(e));
    }
  }

  /// Is [uri], listed as [listing], the folder the stopped import [id] was
  /// picked from ([source])? Yes when it has the same address. Another
  /// address can still be the same folder (another provider), so then at
  /// least half of the journal's files must be in the new listing.
  Future<bool> _sameFolder(
    String id,
    String source,
    String uri,
    List<PickedFile> listing,
  ) async {
    if (uri == source) return true;
    final kept = await api.importStoppedEntries(id);
    if (kept.isEmpty) return true;
    final have = {for (final f in listing) f.relPath};
    final found = kept.where((e) => have.contains(e.relPath)).length;
    return found * 2 >= kept.length;
  }

  /// The files a stopped import of picked files was to copy, as they are
  /// now: size and time from the provider. A file that cannot be read any
  /// more is left out.
  Future<List<PickedFile>> _statKept(String id) async {
    final kept = await api.importStoppedEntries(id);
    final stats = await platform.statFiles([for (final e in kept) e.docUri]);
    return [
      for (var i = 0; i < kept.length; i++)
        if (i < stats.length && stats[i] != null)
          PickedFile(
            relPath: kept[i].relPath,
            docUri: kept[i].docUri,
            size: stats[i]!.size,
            modifiedMs: stats[i]!.modifiedMs,
          ),
    ];
  }

  /// Delete the stopped import and what it copied, and give the folder
  /// permission back. Only the user's Discard calls this.
  Future<void> discardStopped() async {
    final id = _stoppedId;
    if (_state != ChartImportState.stopped || id == null) return;
    try {
      await api.importDiscard(id);
    } catch (e) {
      _stopWhy = _words(e);
      _result = ChartImportResult(message: _stopWhy);
      notifyListeners();
      return;
    }
    _stoppedId = null;
    _source = null;
    _stopWhy = null;
    _stoppedLive = false;
    _reset();
    await _releaseGrants();
    _set(ChartImportState.idle);
  }

  /// Give back every folder permission the engine's import does not need:
  /// all of them when there is no import. A stopped import keeps its
  /// folder (or, for picked files, each file). A running files import
  /// keeps everything.
  Future<void> _releaseUnneeded(ImportStateDto? s) async {
    var keep = const <String>[];
    if (s != null) {
      // A running import may read from a folder picked again on a resume,
      // which the engine's source does not name: give nothing back.
      if (s.running) return;
      if (s.source.isNotEmpty) {
        keep = [s.source];
      } else {
        try {
          keep = [
            for (final e in await api.importStoppedEntries(s.id)) e.docUri,
          ];
        } catch (e) {
          debugPrint('Dhruva: could not read the stopped files: $e');
          return;
        }
      }
    }
    await _releaseGrants(keep);
  }

  /// After a new import came to nothing: give back what the engine's
  /// import, if any, does not need. A stopped import keeps its grants and a
  /// running one is left alone, as at start.
  Future<void> _releaseUnneededNow() async {
    final ImportStateDto? s;
    try {
      s = await api.importState();
    } catch (e) {
      // Unsure what the engine holds: give nothing back.
      debugPrint('Dhruva: could not read the import: $e');
      return;
    }
    await _releaseUnneeded(s);
  }

  Future<void> _releaseGrants([List<String> keep = const []]) async {
    try {
      await platform.releaseGrants(keep);
    } catch (e) {
      debugPrint('Dhruva: could not release folder permissions: $e');
    }
  }

  /// Forget a plan that was never started. Never touches a running or a
  /// stopped import (the engine's abort cannot).
  Future<void> _abort(String id) async {
    try {
      await api.importAbort(id);
    } catch (e) {
      debugPrint('Dhruva: import abort failed: $e');
    }
  }

  /// Ask the copy to stop and throw away what it copied. The end comes as
  /// an event. Once the final move has begun it can no longer be stopped.
  Future<void> cancel() async {
    final id = _runningId;
    if (_state != ChartImportState.copying || id == null || finishing) return;
    try {
      await api.importCancel(id);
    } catch (e) {
      debugPrint('Dhruva: import cancel failed: $e');
    }
  }

  void _onEvent(EngineEventDto e) {
    switch (e.kind) {
      case EngineEventKind.importProgress:
        final p = e.importProgress;
        if (p == null || p.id != _runningId) return;
        if (_state != ChartImportState.copying) return;
        _bytesDone = p.bytesDone.toInt();
        _bytesTotal = p.bytesTotal.toInt();
        final t = _now();
        _samples.add((t, _bytesDone));
        while (_samples.length > 2 &&
            t.difference(_samples[1].$1) >= rateWindow) {
          _samples.removeAt(0);
        }
        notifyListeners();
      case EngineEventKind.importEnded:
        final end = e.importEnd;
        if (end == null) return;
        _ended(end.id, done: end.done, cancelled: end.cancelled, why: end.why);
      default:
        break;
    }
  }

  void _onPlatform(ImportPlatformEvent e) {
    switch (e) {
      case ImportPlatformEnded(:final id, :final word):
        final cut = word.indexOf('\t');
        final kind = cut < 0 ? word : word.substring(0, cut);
        final why = cut < 0 ? null : word.substring(cut + 1);
        _ended(
          id,
          done: kind == 'done',
          cancelled: kind == 'cancelled',
          why: (why == null || why.isEmpty) ? null : why,
        );
      case ImportPlatformRefused(:final message):
        // The service did not start; the job was stopped and can resume.
        if (_state == ChartImportState.copying ||
            (_state == ChartImportState.stopped && _stoppedLive)) {
          _runningId = null;
          _stoppedLive = false;
          _reloadOnDismiss = true;
          _fail(message);
        }
    }
  }

  /// An import ended. Both the engine and the service say so: the first to
  /// arrive counts, the other finds no running import and is ignored.
  void _ended(
    String id, {
    required bool done,
    required bool cancelled,
    String? why,
  }) {
    if (id != _runningId) return;
    _runningId = null;
    if (done) {
      _result = _doneResult(id);
      _bytesDone = _bytesTotal;
      _set(ChartImportState.done);
      unawaited(_releaseGrants());
    } else if (cancelled) {
      _result = const ChartImportResult();
      _set(ChartImportState.cancelled);
      unawaited(_releaseGrants());
    } else {
      // Stopped: what is copied stays, the folder permission stays.
      _stoppedId = id;
      _stoppedLive = true;
      _stopWhy = why;
      _stoppedBytesDone = _bytesDone;
      _stoppedBytesTotal = _bytesTotal;
      if (_treeUri != null) _source = _treeUri;
      _result = ChartImportResult(message: why);
      _set(ChartImportState.stopped);
    }
  }

  /// How import [id] ended, with what its files gave where the engine
  /// says. The engine has it before either "ended" is sent.
  ChartImportResult _doneResult(String id) {
    ImportReportDto? report;
    try {
      report = api.importReport(id);
    } catch (e) {
      debugPrint('Dhruva: could not read what the import gave: $e');
    }
    return ChartImportResult(
      files: _filesTotal,
      bytes: _bytesTotal,
      charts: report?.charts,
      unreadable: report?.unreadable ?? 0,
      firstUnreadable: report?.firstUnreadable,
      cancelled: report?.cancelled ?? 0,
    );
  }

  void _fail(String message) {
    _plan = null;
    _result = ChartImportResult(message: message);
    _set(ChartImportState.failed);
  }

  void _reset() {
    _plan = null;
    _result = null;
    _request = null;
    _sourceName = null;
    _treeUri = null;
    _picked = const [];
    _bytesDone = 0;
    _bytesTotal = 0;
    _filesTotal = 0;
    _update = false;
    _resuming = false;
    _samples.clear();
  }

  static String _words(Object e) => errorText(e);

  bool _disposed = false;

  /// A screen may finish its clean-up after the app has gone.
  @override
  void notifyListeners() {
    if (!_disposed) super.notifyListeners();
  }

  /// Leaves every import as it is: a running one carries on in its service.
  @override
  void dispose() {
    _disposed = true;
    unawaited(_engineSub?.cancel());
    unawaited(_platformSub?.cancel());
    super.dispose();
  }
}
