// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/settings/chart_import_platform.dart';

/// Scripted [ChartImportPlatform]; every call is recorded in [calls].
class FakeChartImportPlatform implements ChartImportPlatform {
  List<String> dirs = ['/data/Charts'];

  /// Thrown by [libraryDirs] when set.
  Object? libraryDirsError;

  /// Runs inside [libraryDirs] (to hold a call open).
  Future<void> Function()? onLibraryDirs;

  final _volumes = StreamController<void>.broadcast();

  /// A storage volume was mounted or taken out.
  void fireVolumeChange() => _volumes.add(null);

  @override
  Stream<void> volumeChanges() => _volumes.stream;

  /// What the pickers return (null = the user backed out).
  PickedTree? tree = const PickedTree(uri: 'content://tree/maps', name: 'Maps');
  List<PickedFile>? files;

  /// What listing the picked folder gives.
  List<PickedFile> listing = const [];

  /// Fail opening these documents.
  final openErrors = <String, ChartImportPlatformError>{};

  /// Runs inside `openFd` (to press Cancel while a file opens).
  Future<void> Function(String docUri)? onOpen;

  /// `listTree` throws this when set (the permission to the folder is
  /// gone); [listErrorOnce] clears it after the first throw.
  ChartImportPlatformError? listError;
  bool listErrorOnce = false;

  /// `startImport` throws this when set.
  ChartImportPlatformError? startError;

  final calls = <String>[];
  final fdsOpened = <int>[];
  int _nextFd = 100;

  final _events = StreamController<ImportPlatformEvent>.broadcast();

  @override
  Stream<ImportPlatformEvent> get events => _events.stream;

  /// The service says import [id] ended with [word].
  void emitEnded(String id, String word) =>
      _events.add(ImportPlatformEnded(id, word));

  /// Android refused to start the service.
  void emitRefused(String message) =>
      _events.add(ImportPlatformRefused(message));

  @override
  Future<void> startImport(String id, String title) async {
    calls.add('startImport $id $title');
    if (startError != null) throw startError!;
  }

  /// Documents `statFiles` cannot read.
  final unreadable = <String>{};

  @override
  Future<List<FileStat?>> statFiles(List<String> uris) async {
    calls.add('statFiles ${uris.join(',')}');
    return [
      for (final u in uris)
        unreadable.contains(u) ? null : const FileStat(size: 7, modifiedMs: 2),
    ];
  }

  @override
  Future<void> releaseGrants(List<String> keep) async =>
      calls.add('releaseGrants ${keep.join(',')}'.trim());

  @override
  Future<List<String>> libraryDirs() async {
    final now = List.of(dirs);
    await onLibraryDirs?.call();
    if (libraryDirsError != null) throw libraryDirsError!;
    return now;
  }

  @override
  Future<PickedTree?> pickTree({String? initialUri}) async {
    calls.add('pickTree ${initialUri ?? ''}'.trim());
    return tree;
  }

  @override
  Future<List<PickedFile>?> pickFiles() async {
    calls.add('pickFiles');
    return files;
  }

  @override
  Future<List<PickedFile>> listTree(String uri) async {
    calls.add('listTree $uri');
    final e = listError;
    if (e != null) {
      if (listErrorOnce) listError = null;
      throw e;
    }
    return listing;
  }

  @override
  Future<int> openFd(String docUri) async {
    calls.add('openFd $docUri');
    await onOpen?.call(docUri);
    final e = openErrors[docUri];
    if (e != null) throw e;
    final fd = _nextFd++;
    fdsOpened.add(fd);
    return fd;
  }
}
