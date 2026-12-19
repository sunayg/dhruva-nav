// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:io';

import 'package:flutter/foundation.dart';

import '../engine/engine_api.dart';

/// Keeps the colour mode across launches, so the app opened at night
/// opens in Night, not in a bright Day.
abstract class ColourModeStore {
  Future<void> save(ColourModeDto mode);
}

/// The mode's name in a small file in the app's own data folder.
class FileColourModeStore implements ColourModeStore {
  FileColourModeStore(this.file);

  final File file;

  /// The saved mode, or null if none was saved or it cannot be read.
  static Future<ColourModeDto?> load(File file) async {
    try {
      if (!await file.exists()) return null;
      final name = (await file.readAsString()).trim();
      for (final m in ColourModeDto.values) {
        if (m.name == name) return m;
      }
    } catch (e) {
      debugPrint('Colour mode not read: $e');
    }
    return null;
  }

  /// Written to a temporary file first, so a crash never leaves half a
  /// name behind.
  @override
  Future<void> save(ColourModeDto mode) async {
    final tmp = File('${file.path}.tmp');
    await tmp.writeAsString(mode.name, flush: true);
    await tmp.rename(file.path);
  }
}
