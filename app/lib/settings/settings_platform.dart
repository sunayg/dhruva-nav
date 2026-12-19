// SPDX-License-Identifier: GPL-3.0-or-later

/// The platform calls the settings screen needs, behind one interface so
/// tests can replace them.
library;

import 'dart:io';

import 'package:file_picker/file_picker.dart';
import 'package:package_info_plus/package_info_plus.dart';
import 'package:permission_handler/permission_handler.dart';

/// The folder picker is not available here (on Linux it needs zenity or
/// kdialog). The screen then offers a text field for the path.
class PickerUnavailable implements Exception {
  const PickerUnavailable([this.detail = '']);
  final String detail;
}

abstract class SettingsPlatform {
  /// Ask the user for a folder. Null if cancelled. Throws
  /// [PickerUnavailable] if no picker can be shown.
  Future<String?> pickDirectory();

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
  const DefaultSettingsPlatform();

  @override
  Future<String?> pickDirectory() async {
    try {
      // The deprecated call returns a file path; Rust reads charts by path,
      // so a content:// URI would not help.
      // ignore: deprecated_member_use
      return await FilePicker.getDirectoryPath(dialogTitle: 'Chart folder');
    } on Exception catch (e) {
      throw PickerUnavailable('$e');
    }
  }

  @override
  bool get needsAllFilesAccess => Platform.isAndroid;

  @override
  Future<bool> hasAllFilesAccess() =>
      Permission.manageExternalStorage.isGranted;

  @override
  Future<bool> requestAllFilesAccess() async =>
      (await Permission.manageExternalStorage.request()).isGranted;

  @override
  Future<String> version() async => (await PackageInfo.fromPlatform()).version;
}
