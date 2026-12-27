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

  final calls = <String>[];
  final fdsOpened = <int>[];
  int _nextFd = 100;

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
