// SPDX-License-Identifier: GPL-3.0-or-later

/// The Android side of chart import: the system picker and file
/// descriptors, behind one interface so tests need no phone. The channel
/// is `org.dhruvanav.dhruva/chart_import` (`ChartImport.kt`).
library;

import 'package:flutter/foundation.dart' show debugPrint;
import 'package:flutter/services.dart'
    show EventChannel, MethodChannel, MissingPluginException, PlatformException;

/// A folder the user picked.
class PickedTree {
  const PickedTree({required this.uri, required this.name});
  final String uri;
  final String name;
}

/// One file below a picked folder, or one picked file. [size] is -1 when
/// the provider does not know it.
class PickedFile {
  const PickedFile({
    required this.relPath,
    required this.docUri,
    required this.size,
    required this.modifiedMs,
  });
  final String relPath;
  final String docUri;
  final int size;
  final int modifiedMs;
}

/// The picker or the file could not be used. [message] is plain words.
class ChartImportPlatformError implements Exception {
  const ChartImportPlatformError(this.code, this.message);
  final String code;
  final String message;

  @override
  String toString() => message;
}

abstract class ChartImportPlatform {
  /// The app's own Charts folders, one per storage volume (created if
  /// missing). Imports go there.
  Future<List<String>> libraryDirs();

  /// One event each time a storage volume (an SD card) is mounted or taken
  /// out. Android only; a platform without it gives no events.
  Stream<void> volumeChanges();

  /// Ask for a folder; null if the user backed out. [initialUri] opens
  /// the picker at that folder.
  Future<PickedTree?> pickTree({String? initialUri});

  /// Ask for files; null if the user backed out.
  Future<List<PickedFile>?> pickFiles();

  /// Every file below the picked folder.
  Future<List<PickedFile>> listTree(String uri);

  /// A read-only file descriptor for the document. The caller must hand
  /// it to the engine's `importFile`, which closes it.
  Future<int> openFd(String docUri);
}

/// The real channel.
class DefaultChartImportPlatform implements ChartImportPlatform {
  DefaultChartImportPlatform([MethodChannel? channel, EventChannel? volumes])
    : _channel =
          channel ?? const MethodChannel('org.dhruvanav.dhruva/chart_import'),
      _volumes = volumes ?? const EventChannel('org.dhruvanav.dhruva/volumes');

  final MethodChannel _channel;
  final EventChannel _volumes;

  @override
  Stream<void> volumeChanges() =>
      _volumes.receiveBroadcastStream().map((_) {}).handleError((Object e) {
        debugPrint('Dhruva: volume events failed: $e');
      });

  Future<T?> _call<T>(String method, [Map<String, Object?>? args]) async {
    try {
      return await _channel.invokeMethod<T>(method, args);
    } on PlatformException catch (e) {
      throw ChartImportPlatformError(
        e.code,
        e.message ?? 'The file picker failed (${e.code}).',
      );
    } on MissingPluginException {
      throw const ChartImportPlatformError(
        'no_picker',
        'Importing needs Android.',
      );
    }
  }

  static PickedFile _file(Object? m, {String? relPathKey}) {
    final map = m! as Map<Object?, Object?>;
    return PickedFile(
      relPath: (map[relPathKey ?? 'relPath'] ?? map['name'])! as String,
      docUri: (map['docUri'] ?? map['uri'])! as String,
      size: (map['size'] as num?)?.toInt() ?? -1,
      modifiedMs: (map['modifiedMs'] as num?)?.toInt() ?? 0,
    );
  }

  @override
  Future<List<String>> libraryDirs() async =>
      ((await _call<List<Object?>>('libraryDirs')) ?? const []).cast<String>();

  @override
  Future<PickedTree?> pickTree({String? initialUri}) async {
    final m = await _call<Map<Object?, Object?>>('pickTree', {
      'initialUri': initialUri,
    });
    if (m == null) return null;
    return PickedTree(uri: m['uri']! as String, name: m['name']! as String);
  }

  @override
  Future<List<PickedFile>?> pickFiles() async {
    final l = await _call<List<Object?>>('pickFiles');
    return l?.map((m) => _file(m, relPathKey: 'name')).toList();
  }

  @override
  Future<List<PickedFile>> listTree(String uri) async =>
      ((await _call<List<Object?>>('listTree', {'uri': uri})) ?? const [])
          .map(_file)
          .toList();

  @override
  Future<int> openFd(String docUri) async {
    final fd = await _call<int>('openFd', {'docUri': docUri});
    if (fd == null || fd < 0) {
      throw const ChartImportPlatformError(
        'open_failed',
        'The file could not be opened.',
      );
    }
    return fd;
  }
}
