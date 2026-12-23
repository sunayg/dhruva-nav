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
  bool isAndroid = false;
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
  Future<String> version() async => '1.2.3';
}
