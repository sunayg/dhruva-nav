// SPDX-License-Identifier: GPL-3.0-or-later

/// The platform calls the settings screen needs, behind one interface so
/// tests can replace them.
library;

import 'dart:io';
import 'dart:typed_data';

import 'package:device_info_plus/device_info_plus.dart';
import 'package:file_picker/file_picker.dart';
import 'package:package_info_plus/package_info_plus.dart';
import 'package:permission_handler/permission_handler.dart';

/// The folder picker is not available here (on Linux it needs a running
/// xdg-desktop-portal). The screen then offers a text field for the path.
class PickerUnavailable implements Exception {
  const PickerUnavailable([this.detail = '']);
  final String detail;
}

/// The picked file is not of a type the plugin asked for.
class PickerWrongType implements Exception {
  const PickerWrongType(this.allowed);
  final List<String> allowed;
}

/// The biggest plugin file: 256 MiB unpacked plus 16 MiB of zip, the
/// engine's `MAX_PACKAGE_BYTES`. A bigger file is never read.
const pluginPackageMaxBytes = (256 + 16) * 1024 * 1024;

/// The bytes of a file are more than [pluginPackageMaxBytes].
class PluginFileTooBig implements Exception {
  const PluginFileTooBig();
}

/// A plugin file the person chose. [size] is null when the picker could not
/// say; [read] then stops at the maximum.
class PickedPluginFile {
  const PickedPluginFile({required this.name, this.size, required this.read});
  final String name;
  final int? size;

  /// The bytes. Throws [PluginFileTooBig] past [pluginPackageMaxBytes].
  final Future<Uint8List> Function() read;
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

  /// Ask the user for a plugin file. Null if cancelled. Throws
  /// [PickerUnavailable] if no picker can be shown. The bytes are read only
  /// when [PickedPluginFile.read] is called.
  Future<PickedPluginFile?> pickPluginFile();

  /// Ask the user for one file a plugin asked for, as a real path. [title]
  /// already carries the plugin's name. [extensions] limit the choice (no
  /// dot); empty means any file. Null if cancelled. Throws
  /// [PickerUnavailable] if no picker can be shown.
  Future<String?> pickPluginDataFile({
    required String title,
    List<String> extensions = const [],
  });

  /// True on Android, where charts outside app storage need "All files
  /// access" before the engine can read them by path.
  bool get needsAllFilesAccess;

  /// Whether "All files access" is already granted.
  Future<bool> hasAllFilesAccess();

  /// Open the system screen for "All files access". True if granted after.
  Future<bool> requestAllFilesAccess();

  /// App version from pubspec, e.g. "1.0.0".
  Future<String> version();
}

class DefaultSettingsPlatform implements SettingsPlatform {
  DefaultSettingsPlatform({
    bool? isAndroid,
    Future<int> Function()? sdkInt,
    Future<bool> Function(Permission)? isGranted,
    Future<bool> Function(Permission)? request,
    this._picker,
    this._filesPicker,
    this._pluginPicker,
    Future<String?> Function(String title, List<String>? allowed)?
    dataFilePicker,
  }) : _android = isAndroid ?? Platform.isAndroid,
       _dataFilePicker = dataFilePicker ?? _dataFilePick,
       _sdkInt = sdkInt ?? _deviceSdk,
       _isGranted = isGranted ?? ((p) => p.isGranted),
       _request = request ?? ((p) async => (await p.request()).isGranted);

  final bool _android;
  final Future<String?> Function()? _picker;
  final Future<PickedPluginFile?> Function()? _pluginPicker;

  /// Picks one file by path, limited to [allowed] extensions or any type
  /// when null; for tests.
  final Future<String?> Function(String title, List<String>? allowed)
  _dataFilePicker;

  /// The picked paths (null where a file has none); for tests.
  final Future<List<String?>> Function()? _filesPicker;
  final Future<int> Function() _sdkInt;
  final Future<bool> Function(Permission) _isGranted;
  final Future<bool> Function(Permission) _request;

  static Future<int> _deviceSdk() async =>
      (await DeviceInfoPlugin().androidInfo).version.sdkInt;

  /// "All files access" exists from Android 11 (API 30); before that the
  /// plain storage permission is what gives path access.
  Future<Permission> _permission() async => await _sdkInt() >= 30
      ? Permission.manageExternalStorage
      : Permission.storage;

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
  Future<PickedPluginFile?> pickPluginFile() async {
    // Any failure means "no picker here", as for pickDirectory. Android
    // hands over a copy in the app's cache (the system picker, no storage
    // permission); Linux the file itself.
    try {
      final f = await (_pluginPicker ?? _pluginPick)();
      return f;
    } catch (e) {
      throw PickerUnavailable('$e');
    }
  }

  static Future<PickedPluginFile?> _pluginPick() async {
    final f = await FilePicker.pickFile(
      dialogTitle: 'Plugin file',
      type: FileType.any,
    );
    if (f == null) return null;
    return PickedPluginFile(
      name: f.name,
      size: f.lengthSync(),
      read: () async {
        final out = BytesBuilder(copy: false);
        await for (final chunk in f.readAsByteStream()) {
          out.add(chunk);
          if (out.length > pluginPackageMaxBytes) {
            throw const PluginFileTooBig();
          }
        }
        return out.takeBytes();
      },
    );
  }

  @override
  Future<String?> pickPluginDataFile({
    required String title,
    List<String> extensions = const [],
  }) async {
    final allowed = [for (final e in extensions) e.toLowerCase()];
    try {
      String? path;
      if (allowed.isEmpty) {
        path = await _dataFilePicker(title, null);
      } else {
        try {
          path = await _dataFilePicker(title, allowed);
        } catch (_) {
          // Android may refuse an extension it knows no type for: ask for
          // any file and check the extension below.
          path = await _dataFilePicker(title, null);
        }
      }
      if (path == null) return null;
      if (allowed.isNotEmpty) {
        final name = path.split('/').last;
        final dot = name.lastIndexOf('.');
        final ext = dot < 0 ? '' : name.substring(dot + 1).toLowerCase();
        if (!allowed.contains(ext)) throw PickerWrongType(allowed);
      }
      return path;
    } on PickerWrongType {
      rethrow;
    } catch (e) {
      throw PickerUnavailable('$e');
    }
  }

  static Future<String?> _dataFilePick(
    String title,
    List<String>? allowed,
  ) async => (await FilePicker.pickFile(
    dialogTitle: title,
    type: allowed == null ? FileType.any : FileType.custom,
    allowedExtensions: allowed,
  ))?.path;

  @override
  bool get needsAllFilesAccess => _android;

  @override
  Future<bool> hasAllFilesAccess() async => _isGranted(await _permission());

  @override
  Future<bool> requestAllFilesAccess() async => _request(await _permission());

  @override
  Future<String> version() async => (await PackageInfo.fromPlatform()).version;
}
