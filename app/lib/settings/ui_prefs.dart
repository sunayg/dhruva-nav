// SPDX-License-Identifier: GPL-3.0-or-later

/// How big the controls are, whether the instrument strip is folded, and
/// which bearings are shown. All are kept across launches, like the colour mode.
library;

import 'dart:io';

import 'package:flutter/foundation.dart';

/// The user's Size choice.
enum UiSize { auto, comfortable, compact }

/// Which bearings are shown: true, magnetic, or both. A display choice
/// only: nothing in the engine depends on it.
enum BearingMode { trueOnly, magnetic, both }

/// What is drawn: Comfortable is the touch-first size, Compact gives the
/// chart more room.
enum UiDensity { comfortable, compact }

/// Auto is Compact on desktops and Comfortable on phones and tablets.
UiDensity resolveUiSize(UiSize choice, TargetPlatform platform) =>
    switch (choice) {
      UiSize.comfortable => UiDensity.comfortable,
      UiSize.compact => UiDensity.compact,
      UiSize.auto => switch (platform) {
        TargetPlatform.linux ||
        TargetPlatform.windows ||
        TargetPlatform.macOS => UiDensity.compact,
        _ => UiDensity.comfortable,
      },
    };

abstract class UiPrefsStore {
  Future<void> saveSize(UiSize size);
  Future<void> saveBearings(BearingMode mode);
  Future<void> saveInstrumentsFolded(bool folded);
}

/// Each value in a small file of its own in the app's data folder.
class FileUiPrefsStore implements UiPrefsStore {
  FileUiPrefsStore(this.dataDir);

  final Directory dataDir;

  static File _sizeFile(Directory dir) => File('${dir.path}/ui_size');
  static File _bearingsFile(Directory dir) => File('${dir.path}/bearings');
  static File _foldedFile(Directory dir) =>
      File('${dir.path}/instruments_folded');

  /// The saved values; Auto and unfolded for any missing, unreadable or
  /// unknown value. Never throws.
  static Future<({UiSize size, bool instrumentsFolded, BearingMode bearings})>
  load(Directory dataDir) async {
    final size = await _read(_sizeFile(dataDir));
    final folded = await _read(_foldedFile(dataDir));
    final bearings = await _read(_bearingsFile(dataDir));
    return (
      size:
          UiSize.values.where((s) => s.name == size).firstOrNull ?? UiSize.auto,
      instrumentsFolded: folded == 'true',
      bearings:
          BearingMode.values.where((b) => b.name == bearings).firstOrNull ??
          BearingMode.trueOnly,
    );
  }

  static Future<String?> _read(File file) async {
    try {
      if (!await file.exists()) return null;
      return (await file.readAsString()).trim();
    } catch (e) {
      debugPrint('UI setting not read: $e');
      return null;
    }
  }

  @override
  Future<void> saveSize(UiSize size) => _write(_sizeFile(dataDir), size.name);

  @override
  Future<void> saveBearings(BearingMode mode) =>
      _write(_bearingsFile(dataDir), mode.name);

  @override
  Future<void> saveInstrumentsFolded(bool folded) =>
      _write(_foldedFile(dataDir), '$folded');

  /// Written to a temporary file first, so a crash never leaves half a
  /// value behind.
  static Future<void> _write(File file, String value) async {
    final tmp = File('${file.path}.tmp');
    await tmp.writeAsString(value, flush: true);
    await tmp.rename(file.path);
  }
}
