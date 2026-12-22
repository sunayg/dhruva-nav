// SPDX-License-Identifier: GPL-3.0-or-later

/// The app half of a plugin's file pick. The engine sends a `pickFile`
/// event; this opens the app's own file picker (the same seam as GPX import
/// and plugin packages), with the plugin's name in the title, and tells the
/// engine the path, or null when the person cancelled or no picker works.
/// Only one picker is open at a time: a second request is answered null.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';

import '../engine/engine_api.dart';
import '../settings/settings_platform.dart';

class PluginFilePicks {
  PluginFilePicks({required this.api, required this.platform});

  final EngineApi api;
  final SettingsPlatform platform;
  bool _open = false;

  /// Handle a `pickFile` event.
  Future<void> handle(PluginEventDto e) async {
    final req = e.req;
    if (req == null) return;
    final id = req.toInt();
    if (_open) {
      await _answer(id, null);
      return;
    }
    _open = true;
    String? path;
    try {
      final name = await _pluginName(e.plugin);
      final title = e.title ?? 'Choose a file';
      path = await platform.pickPluginDataFile(
        title: '$name: $title',
        extensions: e.extensions,
      );
    } catch (err) {
      // Cancelled, or no picker here: the plugin is told "no file".
      debugPrint('Plugin file pick: $err');
      path = null;
    } finally {
      _open = false;
    }
    await _answer(id, path);
  }

  Future<String> _pluginName(String? id) async {
    if (id == null) return 'A plugin';
    try {
      for (final p in await api.plugins()) {
        if (p.id == id) return p.name;
      }
    } catch (_) {
      // Fall back to the id.
    }
    return id;
  }

  Future<void> _answer(int req, String? path) async {
    try {
      await api.pluginFilePicked(req, path);
    } catch (err) {
      debugPrint('Plugin file pick: could not answer: $err');
    }
  }
}
