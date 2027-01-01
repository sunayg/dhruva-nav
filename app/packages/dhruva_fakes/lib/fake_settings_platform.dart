// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:typed_data';

import 'package:dhruva/settings/settings_platform.dart';

/// Scripted [SettingsPlatform]; records the order of calls in [calls].
class FakeSettingsPlatform implements SettingsPlatform {
  /// What the folder picker returns (null = cancelled).
  List<String>? pickedFolders;

  /// When true the picker throws [PickerUnavailable].
  bool pickerMissing = false;

  /// What the file picker returns (null = cancelled).
  List<String>? pickedFiles;

  @override
  bool isAndroid = false;
  final calls = <String>[];

  @override
  Future<List<String>?> pickChartFolders() async {
    calls.add('pickChartFolders');
    if (pickerMissing) throw const PickerUnavailable('no portal');
    return pickedFolders;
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

  /// What the chart file picker returns (null = cancelled).
  List<String>? pickedChartFiles;

  @override
  Future<List<String>?> pickChartFiles() async {
    calls.add('pickChartFiles');
    if (pickerMissing) throw const PickerUnavailable('no portal');
    return pickedChartFiles;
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

  /// What the plugin file picker returns (null = cancelled), the titles and
  /// extensions it was opened with, and a completer that holds it open.
  String? pickedDataFile;
  final dataFileTitles = <String>[];
  final dataFileExtensions = <List<String>>[];
  Completer<void>? holdDataFile;

  /// When set, the plugin file picker throws it (after any hold).
  Object? failDataFile;

  @override
  Future<String?> pickPluginDataFile({
    required String title,
    List<String> extensions = const [],
  }) async {
    calls.add('pickDataFile');
    dataFileTitles.add(title);
    dataFileExtensions.add(extensions);
    final hold = holdDataFile;
    if (hold != null) await hold.future;
    if (pickerMissing) throw const PickerUnavailable('no portal');
    final fail = failDataFile;
    if (fail != null) throw fail;
    return pickedDataFile;
  }

  @override
  Future<String> version() async => '1.2.3';

  /// Whether Android's battery page opens.
  bool batteryOpens = true;

  @override
  Future<bool> openBatterySettings() async {
    calls.add('battery');
    return batteryOpens;
  }
}
