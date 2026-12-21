// SPDX-License-Identifier: GPL-3.0-or-later

/// GPX in the app: picking a file, the cache copy, the import and export
/// flows. The engine does the work; the app only shows and asks.
library;

import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/services.dart'
    show MethodChannel, MissingPluginException;
import 'package:material_ui/material_ui.dart';
import 'package:path_provider/path_provider.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart' show errorText;
import '../widgets/dhruva_sheet.dart';
import 'gpx_import_sheet.dart';

/// Dhruva itself reads at most this many track points from one file.
const gpxMaxPoints = 2000000;

const _importDir = 'gpx-import';
const _exportDir = 'gpx-export';

/// The files GPX needs, behind one interface so tests need no disk or
/// picker.
abstract class GpxFiles {
  /// Ask the user for a GPX file and copy it into `{cache}/gpx-import/`.
  /// The copy's path, or null if cancelled. Throws if no picker can be
  /// shown.
  Future<String?> pickForImport();

  /// Where the engine writes an export before it is saved:
  /// `{cache}/gpx-export/{fileName}`.
  Future<String> exportPath(String fileName);

  /// Ask the user where to save the file at [tempPath]. False if
  /// cancelled.
  Future<bool> saveExport(String tempPath, String fileName);

  /// Delete a cache copy. Never throws.
  Future<void> delete(String path);
}

/// The real files: the system picker and the app's cache folder.
class DefaultGpxFiles implements GpxFiles {
  const DefaultGpxFiles();

  @override
  Future<String?> pickForImport() async {
    final picked = await FilePicker.pickFile(
      dialogTitle: 'Import GPX',
      type: FileType.any,
    );
    if (picked == null) return null;
    return copyToImportCache(
      await getTemporaryDirectory(),
      picked.name,
      picked.readAsByteStream(),
    );
  }

  @override
  Future<String> exportPath(String fileName) async {
    final dir = Directory(
      '${(await getTemporaryDirectory()).path}/$_exportDir',
    );
    await dir.create(recursive: true);
    return '${dir.path}/${safeGpxName(fileName)}';
  }

  @override
  Future<bool> saveExport(String tempPath, String fileName) async {
    final file = File(tempPath);
    const mime = 'application/gpx+xml';
    final Uri? saved;
    if (FilePicker.supportsSaveFileFromStream) {
      saved = await FilePicker.saveFileFromStream(
        fileName: fileName,
        mimeType: mime,
        dialogTitle: 'Save GPX',
        data: file.openRead().map(
          (c) => c is Uint8List ? c : Uint8List.fromList(c),
        ),
      );
    } else {
      saved = await FilePicker.saveFile(
        fileName: fileName,
        mimeType: mime,
        dialogTitle: 'Save GPX',
        bytes: await file.readAsBytes(),
      );
    }
    return saved != null;
  }

  @override
  Future<void> delete(String path) async {
    try {
      final f = File(path);
      if (await f.exists()) await f.delete();
    } catch (e) {
      debugPrint('Dhruva: could not delete $path: $e');
    }
  }
}

/// Empty the GPX cache folders (copies left by a crash or a kill). Never
/// throws; the rest of the cache is left alone.
Future<void> clearGpxCache(Directory cache) async {
  for (final d in [_importDir, _exportDir]) {
    try {
      final dir = Directory('${cache.path}/$d');
      if (!await dir.exists()) continue;
      await for (final e in dir.list()) {
        try {
          await e.delete(recursive: true);
        } catch (e) {
          debugPrint('Dhruva: could not clear $d: $e');
        }
      }
    } catch (e) {
      debugPrint('Dhruva: could not clear $d: $e');
    }
  }
}

/// Copy [bytes] into `{cache}/gpx-import/` under a safe form of [name].
Future<String> copyToImportCache(
  Directory cache,
  String name,
  Stream<List<int>> bytes,
) async {
  final dir = Directory('${cache.path}/$_importDir');
  await dir.create(recursive: true);
  final file = File('${dir.path}/${safeGpxName(name)}');
  final sink = file.openWrite();
  try {
    await sink.addStream(bytes);
    await sink.close();
  } catch (_) {
    try {
      await sink.close();
      await file.delete();
    } catch (_) {}
    rethrow;
  }
  return file.path;
}

/// [name] cut down to a plain file name: no folders, no control
/// characters; a default if nothing is left.
String safeGpxName(String name) {
  final base = name
      .split(RegExp(r'[/\\]'))
      .last
      .replaceAll(RegExp(r'[\x00-\x1f]'), '')
      .trim();
  return base.isEmpty || base == '.' || base == '..' ? 'file.gpx' : base;
}

/// `dhruva-<what>.gpx` with [what] as plain lower-case words.
String gpxExportName(String what) {
  final slug = what
      .toLowerCase()
      .replaceAll(RegExp(r'[^\p{L}\p{N}]+', unicode: true), '-')
      .replaceAll(RegExp(r'^-+|-+$'), '');
  return slug.isEmpty ? 'dhruva-export.gpx' : 'dhruva-$slug.gpx';
}

/// 2000001 as "2,000,001".
String groupThousands(int n) =>
    n.toString().replaceAllMapped(RegExp(r'\B(?=(\d{3})+(?!\d))'), (_) => ',');

String _count(int n, String one, String many) => '$n ${n == 1 ? one : many}';

/// How many items the report's skipped lines stand for ("12 more not
/// listed" counts as 12).
int gpxSkippedCount(List<String> lines) {
  final more = RegExp(r'^(\d+) more not listed$');
  var n = 0;
  for (final l in lines) {
    final m = more.firstMatch(l);
    n += m == null ? 1 : int.parse(m[1]!);
  }
  return n;
}

/// "12 marks, 2 routes, 1 track imported; 3 skipped — show".
String gpxSummaryText(GpxImportReportDto r, {required bool expanded}) {
  final parts = [
    if (r.waypoints > 0) _count(r.waypoints, 'mark', 'marks'),
    if (r.routes > 0) _count(r.routes, 'route', 'routes'),
    if (r.tracks > 0) _count(r.tracks, 'track', 'tracks'),
  ];
  final done = parts.isEmpty
      ? 'Nothing imported'
      : '${parts.join(', ')} imported';
  final skipped = gpxSkippedCount(r.skipped);
  if (skipped == 0) return done;
  return '$done; $skipped skipped — ${expanded ? 'hide' : 'show'}';
}

/// Tracks the import running under a sheet, so the cache copy is not
/// deleted while the engine still reads it.
class GpxImportJob {
  Future<void> done = Future.value();
}

void _say(BuildContext context, String message) {
  ScaffoldMessenger.of(context)
    ..hideCurrentSnackBar()
    ..showSnackBar(SnackBar(content: Text(message)));
}

/// Pick a file (unless [path] is given: opened from outside), show the
/// preview sheet and import what the user checks. The cache copy is
/// deleted at the end, whatever happens. [onShow] gets the imported box
/// when the user taps "Show on chart".
Future<void> importGpx(
  BuildContext context, {
  required EngineApi api,
  required GpxFiles files,
  String? path,
  ValueChanged<BoundsDto>? onShow,
}) async {
  var picked = path;
  if (picked == null) {
    try {
      picked = await files.pickForImport();
    } catch (e) {
      if (context.mounted) {
        _say(context, 'Could not open the file: ${errorText(e)}');
      }
      return;
    }
    if (picked == null) return;
  }
  final file = picked;
  if (!context.mounted) {
    await files.delete(file);
    return;
  }
  final job = GpxImportJob();
  BoundsDto? show;
  try {
    show = await showDhruvaSheet<BoundsDto>(
      context: context,
      isScrollControlled: true,
      bodyScrolls: true,
      constraints: BoxConstraints(
        maxHeight:
            MediaQuery.sizeOf(context).height *
            DhruvaSizes.of(context).sheetMaxScreenFraction,
      ),
      builder: (sheet) => GpxImportSheet(api: api, path: file, job: job),
    );
  } finally {
    // The sheet may be closed under a running import.
    await job.done;
    await files.delete(file);
  }
  if (show != null) onShow?.call(show);
}

/// Export [sel] as GPX: write a temp file, let the user save it, delete
/// the temp file. Warns first about more than [gpxMaxPoints] track points.
Future<void> exportGpx(
  BuildContext context, {
  required EngineApi api,
  required GpxFiles files,
  required ExportSelectionDto sel,
  required String fileName,
}) async {
  try {
    if (sel.tracks == null || sel.tracks!.isNotEmpty) {
      final points = await api.gpxExportPointCount(sel);
      if (points > gpxMaxPoints) {
        if (!context.mounted) return;
        if (!await _confirmBigExport(context, points)) return;
      }
    }
    final temp = await files.exportPath(fileName);
    try {
      final left = await api.gpxExport(sel, temp);
      final saved = await files.saveExport(temp, fileName);
      if (saved && context.mounted) {
        _say(
          context,
          left == 0
              ? 'Saved $fileName'
              : 'Saved $fileName. ${_count(left, 'position', 'positions')} '
                    'could not be written and ${left == 1 ? 'was' : 'were'} '
                    'left out.',
        );
      }
    } finally {
      await files.delete(temp);
    }
  } catch (e) {
    if (context.mounted) _say(context, 'Could not export: ${errorText(e)}');
  }
}

Future<bool> _confirmBigExport(BuildContext context, int points) async {
  final ok = await showDialog<bool>(
    context: context,
    builder: (dialog) => AlertDialog(
      title: const Text('Very large export'),
      content: Text(
        'This export holds ${groupThousands(points)} track points. Dhruva '
        'reads at most ${groupThousands(gpxMaxPoints)} points from one '
        'file, so it could not read this file back. Export track by track '
        'instead: use Export on each track.',
      ),
      actions: [
        TextButton(
          key: const Key('cancelButton'),
          style: TextButton.styleFrom(
            minimumSize: DhruvaSizes.of(dialog).dialogButton,
          ),
          onPressed: () => Navigator.of(dialog).pop(false),
          child: const Text('Cancel'),
        ),
        TextButton(
          key: const Key('exportAnywayButton'),
          style: TextButton.styleFrom(
            minimumSize: DhruvaSizes.of(dialog).dialogButton,
          ),
          onPressed: () => Navigator.of(dialog).pop(true),
          child: const Text('Export anyway'),
        ),
      ],
    ),
  );
  return ok ?? false;
}

/// The Import GPX and Export buttons of the Marks, Routes and Tracks
/// pages. [export] says what Export writes; [exportName] names the file.
class GpxButtons extends StatelessWidget {
  const GpxButtons({
    super.key,
    required this.api,
    required this.files,
    required this.export,
    required this.exportName,
    this.onShowBounds,
  });

  final EngineApi api;
  final GpxFiles files;
  final ExportSelectionDto export;
  final String exportName;
  final ValueChanged<BoundsDto>? onShowBounds;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final style = OutlinedButton.styleFrom(minimumSize: Size(0, sizes.button));
    return Wrap(
      spacing: sizes.gapSmall,
      runSpacing: sizes.gapSmall,
      children: [
        OutlinedButton.icon(
          key: const Key('importGpxButton'),
          style: style,
          onPressed: () =>
              importGpx(context, api: api, files: files, onShow: onShowBounds),
          icon: const Icon(Icons.file_download),
          label: const Text('Import GPX'),
        ),
        OutlinedButton.icon(
          key: const Key('exportGpxButton'),
          style: style,
          onPressed: () => exportGpx(
            context,
            api: api,
            files: files,
            sel: export,
            fileName: gpxExportName(exportName),
          ),
          icon: const Icon(Icons.file_upload),
          label: const Text('Export'),
        ),
      ],
    );
  }
}

/// GPX files opened from outside ("Open with Dhruva" on Android). The
/// native side copies the file into `{cache}/gpx-import/` when asked and
/// says where. The cache is emptied first, so a stale copy never meets a
/// new one.
class OpenedGpx {
  static const _channel = MethodChannel('org.dhruvanav.dhruva/open_file');
  final _paths = StreamController<String>();

  /// Paths of copies waiting to be imported. Buffered until listened to.
  Stream<String> get paths => _paths.stream;

  /// Start listening. The first look for an opened file waits for
  /// [cleaned] (the cache clean-up).
  void start(Future<void> cleaned) {
    _channel.setMethodCallHandler((call) async {
      if (call.method == 'opened') await _take();
    });
    unawaited(cleaned.then((_) => _take()));
  }

  Future<void> _take() async {
    try {
      final path = await _channel.invokeMethod<String>('take');
      if (path != null) _paths.add(path);
    } on MissingPluginException {
      // Not Android: nothing opens files here.
    } catch (e) {
      debugPrint('Dhruva: could not take the opened file: $e');
    }
  }
}
