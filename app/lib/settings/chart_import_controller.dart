// SPDX-License-Identifier: GPL-3.0-or-later

/// Chart import on Android: one import at a time, from the check (screen
/// B) through the copy (screen C) to the result. The engine owns the plan,
/// the staging folder and the move into place; this runs the per-file loop
/// that gives it one file descriptor per file. It lives above the routes,
/// so leaving the progress screen does not stop the import.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';

import '../engine/engine_api.dart';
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
    this.failedFiles = const [],
    this.message,
  });

  /// Files and bytes added (done only).
  final int files;
  final int bytes;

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
    DateTime Function()? now,
  }) : _now = now ?? DateTime.now;

  final EngineApi api;
  final ChartImportPlatform platform;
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
  bool get isUpdate => _plan?.update ?? false;

  /// True while the copied files are moved into place (no file shown,
  /// and it cannot be cancelled).
  bool get finishing => _committing;

  String get currentFile => _currentFile;
  String _currentFile = '';

  int get bytesDone => _bytesDone;
  int _bytesDone = 0;
  int get bytesTotal => _bytesTotal;
  int _bytesTotal = 0;

  /// 0 to 1.
  double get fraction =>
      _bytesTotal <= 0 ? 0 : (_bytesDone / _bytesTotal).clamp(0.0, 1.0);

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

  // What the loop needs.
  ChartImportRequest? _request;
  String? _root;
  String? _treeUri;
  List<PickedFile> _picked = const [];
  bool _cancelRequested = false;
  bool _committing = false;
  StreamSubscription<EngineEventDto>? _progress;
  int _generation = 0;

  void _set(ChartImportState s) {
    _state = s;
    notifyListeners();
  }

  /// Pick and plan [request]. Moves to [ChartImportState.checking]; the
  /// user then calls [begin] or [discard]. Clears a stale import left by
  /// a crash first. Refused while another import is being checked or
  /// copied.
  Future<ChartImportPrepare> prepare(ChartImportRequest request) async {
    if (busy) return ChartImportPrepare.busy;
    _reset();
    _request = request;
    _set(ChartImportState.checking);
    final mine = ++_generation;
    try {
      await api.importAbortOpen();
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
        return ChartImportPrepare.pickerCancelled;
      }
      _plan = plan;
      _bytesTotal = plan.bytes.toInt();
      notifyListeners();
      return ChartImportPrepare.ready;
    } catch (e) {
      if (mine != _generation) return ChartImportPrepare.pickerCancelled;
      _fail(_words(e));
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
    final entries = [
      for (final f in _picked)
        SourceEntryDto(
          relPath: f.relPath,
          size: f.size,
          modifiedMs: f.modifiedMs,
          docUri: f.docUri,
        ),
    ];
    final root = _root!;
    final plan = switch (_request!) {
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
    return plan;
  }

  /// Leave the check without importing. The plan is thrown away.
  Future<void> discard() async {
    if (_state != ChartImportState.checking) return;
    final id = _plan?.id;
    _generation++;
    _reset();
    _set(ChartImportState.idle);
    if (id != null) await _abort(id);
  }

  /// Back to idle after the user has read a result.
  void dismiss() {
    if (busy) return;
    _reset();
    _set(ChartImportState.idle);
  }

  /// Start copying the plan. Runs until done, failed or cancelled; keeps
  /// running if no screen is watching.
  Future<void> begin() async {
    final plan = _plan;
    if (_state != ChartImportState.checking || plan == null || !plan.fits) {
      return;
    }
    _cancelRequested = false;
    _committing = false;
    _bytesDone = 0;
    _bytesTotal = plan.bytes.toInt();
    _currentFile = '';
    _samples.clear();
    _set(ChartImportState.copying);
    await _run(plan);
  }

  Future<void> _run(ImportPlanDto plan) async {
    _progress = api.events().listen(_onEvent);
    final failed = <String>[];
    String? current;
    try {
      for (var i = 0; i < plan.files.length; i++) {
        if (_cancelRequested) break;
        final entry = plan.files[i];
        current = entry.relPath;
        _currentFile = entry.relPath;
        notifyListeners();
        // The plan says which picked file each of its files is: two
        // picked files may share a name (the engine numbers the second).
        final src = i < plan.sources.length ? plan.sources[i] : -1;
        if (src < 0 || src >= _picked.length) {
          failed.add(entry.relPath);
          throw _Stop('${entry.relPath}: not one of the picked files');
        }
        final int fd;
        try {
          fd = await platform.openFd(_picked[src].docUri);
        } catch (e) {
          failed.add(entry.relPath);
          throw _Stop('${entry.relPath}: ${_words(e)}');
        }
        // Even if Cancel came while the file opened, the descriptor goes to
        // the engine: it closes it, and the sticky cancel stops the copy.
        try {
          await api.importFile(plan.id, i, fd);
        } on BridgeError catch (e) {
          if (e.kind != BridgeErrorKind.importCancelled &&
              e.kind != BridgeErrorKind.importNoRoom) {
            failed.add(entry.relPath);
          }
          rethrow;
        }
      }
      if (_cancelRequested) throw _Stop.cancelled();
      current = null;
      _committing = true;
      _currentFile = '';
      notifyListeners();
      await api.importCommit(plan.id);
      _result = ChartImportResult(
        files: plan.files.length,
        bytes: plan.bytes.toInt(),
      );
      _bytesDone = _bytesTotal;
      await _finish(ChartImportState.done);
    } on _Stop catch (s) {
      await _abort(plan.id);
      if (s.cancelled) {
        _result = const ChartImportResult();
        await _finish(ChartImportState.cancelled);
      } else {
        _result = ChartImportResult(failedFiles: failed, message: s.message);
        await _finish(ChartImportState.failed);
      }
    } on BridgeError catch (e) {
      await _abort(plan.id);
      switch (e.kind) {
        case BridgeErrorKind.importCancelled:
          _result = const ChartImportResult();
          await _finish(ChartImportState.cancelled);
        case BridgeErrorKind.importNoRoom:
          // The space shrank: back to the check, which now says so.
          _stopProgress();
          _committing = false;
          _samples.clear();
          _bytesDone = 0;
          try {
            final fresh = await _makePlan();
            _plan = fresh;
            _bytesTotal = fresh.bytes.toInt();
            _set(ChartImportState.checking);
          } catch (e2) {
            _fail(_words(e2));
          }
        default:
          _result = ChartImportResult(failedFiles: failed, message: _words(e));
          await _finish(ChartImportState.failed);
      }
    } catch (e) {
      if (current != null && !failed.contains(current)) failed.add(current);
      await _abort(plan.id);
      _result = ChartImportResult(failedFiles: failed, message: _words(e));
      await _finish(ChartImportState.failed);
    }
  }

  void _stopProgress() {
    final sub = _progress;
    _progress = null;
    if (sub != null) unawaited(sub.cancel());
  }

  Future<void> _finish(ChartImportState s) async {
    _stopProgress();
    _committing = false;
    _set(s);
  }

  Future<void> _abort(String id) async {
    try {
      await api.importAbort(id);
    } catch (e) {
      debugPrint('Dhruva: import abort failed: $e');
    }
  }

  /// Ask the copy to stop. Nothing from the import is added. Once the
  /// final move has begun it can no longer be stopped.
  Future<void> cancel() async {
    final plan = _plan;
    if (_state != ChartImportState.copying || plan == null || _committing) {
      return;
    }
    _cancelRequested = true;
    try {
      await api.importCancel(plan.id);
    } catch (e) {
      debugPrint('Dhruva: import cancel failed: $e');
    }
  }

  void _onEvent(EngineEventDto e) {
    final p = e.importProgress;
    if (e.kind != EngineEventKind.importProgress || p == null) return;
    if (p.id != _plan?.id || _state != ChartImportState.copying) return;
    _bytesDone = p.bytesDone.toInt();
    _bytesTotal = p.bytesTotal.toInt();
    final t = _now();
    _samples.add((t, _bytesDone));
    while (_samples.length > 2 && t.difference(_samples[1].$1) >= rateWindow) {
      _samples.removeAt(0);
    }
    notifyListeners();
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
    _currentFile = '';
    _samples.clear();
    _cancelRequested = false;
    _committing = false;
  }

  static String _words(Object e) => switch (e) {
    BridgeError(message: '') => 'engine error: ${e.kind.name}',
    BridgeError() => e.message,
    _ => '$e',
  };

  bool _disposed = false;

  /// A screen may finish its clean-up after the app has gone.
  @override
  void notifyListeners() {
    if (!_disposed) super.notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    _stopProgress();
    super.dispose();
  }
}

/// Ends the loop: a cancel, or a file that could not be opened.
class _Stop implements Exception {
  _Stop(this.message) : cancelled = false;
  _Stop.cancelled() : message = '', cancelled = true;
  final String message;
  final bool cancelled;
}
