// SPDX-License-Identifier: GPL-3.0-or-later

/// Keeps the engine's Charts folders in step with the phone's storage: an
/// SD card put in or taken out while the app runs (#168). The engine
/// decides what changed; this only passes on what the platform says.
library;

import 'dart:async';

import 'package:flutter/widgets.dart';

import '../engine/engine_api.dart';
import 'chart_import_platform.dart';

class LibraryDirsWatcher with WidgetsBindingObserver {
  LibraryDirsWatcher({
    required this.api,
    required this.platform,
    this.onResume,
  }) {
    _sub = platform.volumeChanges().listen((_) => refresh());
    WidgetsBinding.instance.addObserver(this);
  }

  final EngineApi api;
  final ChartImportPlatform platform;

  /// Called each time the app comes back to the screen (the chart import
  /// reads an import that went on or stopped while the app was away).
  final void Function()? onResume;
  late final StreamSubscription<void> _sub;
  bool _running = false;
  bool _again = false;
  bool _disposed = false;

  /// Ask the platform for the folders and pass them to the engine, which
  /// scans again only if they changed. One at a time: a call that comes
  /// while one runs makes it run once more after. Never sends anything if
  /// the platform could not say (an empty list would mark a folder out).
  Future<void> refresh() async {
    if (_running) {
      _again = true;
      return;
    }
    _running = true;
    try {
      do {
        _again = false;
        if (_disposed) break;
        try {
          final dirs = await platform.libraryDirs();
          if (dirs.isNotEmpty && !_disposed) {
            await api.setLibraryDirs(dirs, rescan: true);
          }
        } catch (e) {
          debugPrint('Dhruva: could not refresh the Charts folders: $e');
        }
      } while (_again);
    } finally {
      _running = false;
    }
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state != AppLifecycleState.resumed) return;
    refresh();
    onResume?.call();
  }

  void dispose() {
    _disposed = true;
    WidgetsBinding.instance.removeObserver(this);
    _sub.cancel();
  }
}
