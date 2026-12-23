// SPDX-License-Identifier: GPL-3.0-or-later

/// The platform calls the settings screen needs, behind one interface so
/// tests can replace them.
library;

import 'dart:io';

import 'package:file_picker/file_picker.dart';
import 'package:package_info_plus/package_info_plus.dart';

/// The folder picker is not available here (on Linux it needs a running
/// xdg-desktop-portal). The screen then offers a text field for the path.
class PickerUnavailable implements Exception {
  const PickerUnavailable([this.detail = '']);
  final String detail;
}

abstract class SettingsPlatform {
  /// Ask the user for a folder. Null if cancelled. Throws
  /// [PickerUnavailable] if no picker can be shown.
  Future<String?> pickDirectory();

  /// Ask the user for a file (a magnetic model, `WMM.COF`). Null if
  /// cancelled. Throws [PickerUnavailable] if no picker can be shown.
  Future<String?> pickModelFile();

  /// Ask the user for one or more files; real paths. Null if cancelled.
  /// Throws [PickerUnavailable] if no picker can be shown.
  Future<List<String>?> pickFiles();

  /// True on Android: charts are imported into the app's own Charts
  /// folder (Settings → Charts) instead of being read from anywhere.
  bool get isAndroid;

  /// App version from pubspec, e.g. "1.0.0".
  Future<String> version();
}

class DefaultSettingsPlatform implements SettingsPlatform {
  DefaultSettingsPlatform({bool? isAndroid, this._picker, this._filesPicker})
    : _android = isAndroid ?? Platform.isAndroid;

  final bool _android;
  final Future<String?> Function()? _picker;

  /// The picked paths (null where a file has none); for tests.
  final Future<List<String?>> Function()? _filesPicker;

  @override
  Future<String?> pickDirectory() async {
    // Any failure (on Linux a missing xdg-desktop-portal arrives as a D-Bus
    // error that is not always an Exception) means "no picker here".
    try {
      return await (_picker ?? _filePick)();
    } catch (e) {
      throw PickerUnavailable('$e');
    }
  }

  @override
  Future<String?> pickModelFile() async {
    try {
      return (await FilePicker.pickFile(
        dialogTitle: 'Magnetic model (WMM.COF)',
      ))?.path;
    } catch (e) {
      throw PickerUnavailable('$e');
    }
  }

  @override
  Future<List<String>?> pickFiles() async {
    // Any failure means "no picker here", as for pickDirectory.
    try {
      final paths = await (_filesPicker ?? _filesPick)();
      if (paths.isEmpty) return null; // cancelled
      final real = [for (final p in paths) ?p];
      // Files were picked but none has a path (a content:// URI, say):
      // the screen then asks for a typed path.
      if (real.isEmpty) {
        throw const PickerUnavailable('picked files have no path');
      }
      return real;
    } on PickerUnavailable {
      rethrow;
    } catch (e) {
      throw PickerUnavailable('$e');
    }
  }

  /// Several files, as real paths (a file with none gives null). Tide
  /// files have no one extension (a HARMONIC file has none), so any type.
  static Future<List<String?>> _filesPick() async {
    final picked = await FilePicker.pickFiles(
      dialogTitle: 'Tide files',
      type: FileType.any,
    );
    return [for (final f in picked) f.path];
  }

  Future<String?> _filePick() async {
    if (_android) {
      // Rust reads charts by path, so a content:// URI is no use. This
      // call turns the chosen tree into a path (null if it has none,
      // for example on an SD card, or if the picker failed).
      // ignore: deprecated_member_use
      return FilePicker.getDirectoryPath(dialogTitle: 'Chart folder');
    }
    final uri = await FilePicker.pickDirectory(dialogTitle: 'Chart folder');
    return uri != null && uri.scheme == 'file' ? uri.toFilePath() : null;
  }

  @override
  bool get isAndroid => _android;

  @override
  Future<String> version() async => (await PackageInfo.fromPlatform()).version;
}
