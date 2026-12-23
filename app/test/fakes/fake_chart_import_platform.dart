// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/settings/chart_import_platform.dart';

/// Scripted [ChartImportPlatform]; every call is recorded in [calls].
class FakeChartImportPlatform implements ChartImportPlatform {
  List<String> dirs = ['/data/Charts'];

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
  Future<List<String>> libraryDirs() async => dirs;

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

  @override
  Future<void> releaseGrant(String uri) async => calls.add('releaseGrant $uri');
}
