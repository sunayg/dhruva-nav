// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/settings/settings_platform.dart';

/// Scripted [SettingsPlatform]; records the order of calls in [calls].
class FakeSettingsPlatform implements SettingsPlatform {
  /// What the picker returns (null = cancelled).
  String? picked;

  /// When true the picker throws [PickerUnavailable].
  bool pickerMissing = false;

  /// What the file picker returns (null = cancelled).
  List<String>? pickedFiles;

  @override
  bool needsAllFilesAccess = false;
  bool allFilesGranted = false;
  bool grantOnRequest = true;
  final calls = <String>[];

  @override
  Future<String?> pickDirectory() async {
    calls.add('pick');
    if (pickerMissing) throw const PickerUnavailable('no portal');
    return picked;
  }

  /// What the file picker returns (null = cancelled).
  String? pickedFile;

  @override
  Future<String?> pickModelFile() async {
    calls.add('pickFile');
    if (pickerMissing) throw const PickerUnavailable('no portal');
    return pickedFile;
  }

  @override
  Future<List<String>?> pickFiles() async {
    calls.add('pickFiles');
    if (pickerMissing) throw const PickerUnavailable('no portal');
    return pickedFiles;
  }

  @override
  Future<bool> hasAllFilesAccess() async => allFilesGranted;

  @override
  Future<bool> requestAllFilesAccess() async {
    calls.add('request');
    allFilesGranted = grantOnRequest;
    return allFilesGranted;
  }

  @override
  Future<String> version() async => '1.2.3';
}
