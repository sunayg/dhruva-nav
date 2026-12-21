// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/gpx/gpx_actions.dart';

/// Scripted [GpxFiles]: no disk, no picker. Records what the app did.
class FakeGpxFiles implements GpxFiles {
  /// What the import picker returns (null = cancelled).
  String? picked = '/cache/gpx-import/trip.gpx';

  /// When set, the pickers throw it.
  Object? pickError;

  /// What the save dialog answers (false = cancelled).
  bool saves = true;

  final calls = <String>[];

  /// Paths the app asked to delete (the cache copies).
  final deleted = <String>[];

  /// `(temp path, file name)` of every export handed to the save dialog.
  final saved = <(String, String)>[];

  @override
  Future<String?> pickForImport() async {
    calls.add('pick');
    if (pickError != null) throw pickError!;
    return picked;
  }

  @override
  Future<String> exportPath(String fileName) async {
    calls.add('exportPath');
    return '/cache/gpx-export/$fileName';
  }

  @override
  Future<bool> saveExport(String tempPath, String fileName) async {
    calls.add('save');
    if (pickError != null) throw pickError!;
    saved.add((tempPath, fileName));
    return saves;
  }

  @override
  Future<void> delete(String path) async {
    calls.add('delete');
    deleted.add(path);
  }
}
