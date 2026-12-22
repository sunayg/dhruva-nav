// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:typed_data';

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

  /// What the plugin picker returns (null = cancelled), and how often its
  /// bytes were read.
  PickedPluginFile? pickedPlugin;
  int pluginReads = 0;

  /// A plugin file of [bytes] (or a [size] it only claims) for the picker.
  void choosePlugin(
    List<int> bytes, {
    int? size,
    String name = 'p.dhruvaplugin',
  }) {
    pickedPlugin = PickedPluginFile(
      name: name,
      size: size ?? bytes.length,
      read: () async {
        pluginReads++;
        return Uint8List.fromList(bytes);
      },
    );
  }

  @override
  Future<PickedPluginFile?> pickPluginFile() async {
    calls.add('pickPlugin');
    if (pickerMissing) throw const PickerUnavailable('no portal');
    return pickedPlugin;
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
