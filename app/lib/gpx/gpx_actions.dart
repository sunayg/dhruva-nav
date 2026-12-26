// SPDX-License-Identifier: GPL-3.0-or-later

/// GPX in the app: picking a file, the cache copy, the import and export
/// flows. The engine does the work; the app only shows and asks.
library;

import 'dart:async';
import 'dart:convert' show utf8;
import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/services.dart'
    show MethodChannel, MissingPluginException, PlatformException;
import 'package:material_ui/material_ui.dart';
import 'package:path_provider/path_provider.dart';

import '../engine/engine_api.dart';
import '../engine/ids.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart' show errorText;
import '../widgets/dhruva_sheet.dart';
import 'gpx_import_sheet.dart';

const _importDir = 'gpx-import';
const _exportDir = 'gpx-export';

/// The files GPX needs, behind one interface so tests need no disk or
/// picker.
/// A file chosen for import. [isCopy] is true for a copy in the cache (the
/// only kind the app deletes); false for the user's own file, used in
/// place.
class GpxPick {
  const GpxPick(this.path, {required this.isCopy});
  final String path;
  final bool isCopy;
}

/// A file the system picker gave.
class PickedGpx {
  const PickedGpx({
    required this.name,
    this.path,
    this.size,
    required this.open,
  });
  final String name;
  final String? path;
  final int? size;
  final Stream<List<int>> Function() open;
}

/// The save dialog, in the two forms the platforms have.
abstract class GpxSaveDialog {
  bool get streams;
  Future<Uri?> saveBare(String fileName);
  Future<Uri?> saveStream(String fileName, Stream<Uint8List> data);
}

/// A copy would be more than [gpxCopyLimitBytes].
class GpxTooBig implements Exception {
  const GpxTooBig(this.name);
  final String name;
  @override
  String toString() => 'larger than 1 GiB';
}

const gpxCopyLimitBytes = 1 << 30;

abstract class GpxFiles {
  /// Ask the user for a GPX file.
  Future<GpxPick?> pickForImport();

  /// Where the engine writes an export before it is saved:
  /// `{cache}/gpx-export/{fileName}`.
  Future<String> exportPath(String fileName);

  /// Ask the user where to save the file at [tempPath]. False if
  /// cancelled.
  Future<bool> saveExport(String tempPath, String fileName);

  /// Delete a cache copy. Never throws.
  Future<void> delete(String path);
}

/// The real files: the system picker and the app's cache folder. The
/// parts that touch the system can be replaced, for tests.
class DefaultGpxFiles implements GpxFiles {
  const DefaultGpxFiles({
    this.cacheDir,
    this.isAndroid,
    this.picker,
    this.saveDialog,
    this.copier,
  });

  final Future<Directory> Function()? cacheDir;
  final bool? isAndroid;
  final Future<PickedGpx?> Function()? picker;
  final GpxSaveDialog? saveDialog;

  /// Copies [from] to the path; the real copy when null (tests replace it).
  final Future<void> Function(File from, String to)? copier;

  Future<Directory> _cache() => (cacheDir ?? getTemporaryDirectory)();

  static Future<PickedGpx?> _systemPick() async {
    final f = await FilePicker.pickFile(
      dialogTitle: 'Import GPX',
      type: FileType.any,
    );
    if (f == null) return null;
    return PickedGpx(
      name: f.name,
      path: f.path,
      size: f.lengthSync(),
      open: f.readAsByteStream,
    );
  }

  /// On Linux the chosen path goes to the engine as it is (design 2.5): no
  /// copy, and nothing of the user's is ever deleted. On Android the file
  /// has no usable path, so it is copied to the cache.
  @override
  Future<GpxPick?> pickForImport() async {
    final picked = await (picker ?? _systemPick)();
    if (picked == null) return null;
    final own = picked.path;
    if (!(isAndroid ?? Platform.isAndroid) && own != null) {
      return GpxPick(own, isCopy: false);
    }
    final size = picked.size;
    if (size != null && size > gpxCopyLimitBytes) {
      throw GpxTooBig(picked.name);
    }
    final path = await copyToImportCache(
      await _cache(),
      picked.name,
      picked.open(),
    );
    return GpxPick(path, isCopy: true);
  }

  @override
  Future<String> exportPath(String fileName) async {
    final dir = Directory('${(await _cache()).path}/$_exportDir/${newId()}');
    await dir.create(recursive: true);
    return '${dir.path}/${safeGpxName(fileName)}';
  }

  /// Streams where the platform can (Android); otherwise the dialog only
  /// gives a path and the file is copied there, so the export never sits
  /// in memory whole.
  @override
  Future<bool> saveExport(String tempPath, String fileName) async {
    final dialog = saveDialog ?? const _SystemSaveDialog();
    final file = File(tempPath);
    if (dialog.streams) {
      final saved = await dialog.saveStream(
        fileName,
        file.openRead().map((c) => c is Uint8List ? c : Uint8List.fromList(c)),
      );
      return saved != null;
    }
    final uri = await dialog.saveBare(fileName);
    if (uri == null) return false;
    if (uri.scheme != 'file') {
      throw UnsupportedError('cannot save to ${uri.scheme}: here');
    }
    // Copy beside the chosen file, then rename over it: a copy that fails
    // half way never leaves a half-written file where the user chose.
    final target = uri.toFilePath();
    // A name nobody else uses, so the user's own `<path>.part` is never
    // touched.
    final rnd = math.Random.secure();
    final tag = [
      for (var i = 0; i < 4; i++)
        rnd.nextInt(256).toRadixString(16).padLeft(2, '0'),
    ].join();
    final part = File('$target.$tag.part');
    try {
      await (copier ?? (from, to) => from.copy(to))(file, part.path);
      await part.rename(target);
    } catch (_) {
      try {
        if (part.existsSync()) await part.delete();
      } catch (e) {
        debugPrint('Dhruva: could not delete ${part.path}: $e');
      }
      rethrow;
    }
    return true;
  }

  /// Deletes a cache copy (its folder too). Anything outside the GPX cache
  /// folders is left alone.
  @override
  Future<void> delete(String path) async {
    try {
      final cache = await _cache();
      for (final d in [_importDir, _exportDir]) {
        final root = '${cache.path}/$d/';
        if (!path.startsWith(root) || path.contains('..')) continue;
        final parts = path.substring(root.length).split('/');
        final target = parts.length >= 2 ? '$root${parts.first}' : path;
        final type = FileSystemEntity.typeSync(target);
        if (type == FileSystemEntityType.directory) {
          await Directory(target).delete(recursive: true);
        } else if (type == FileSystemEntityType.file) {
          await File(target).delete();
        }
        return;
      }
      debugPrint('Dhruva: not a cache copy, kept: $path');
    } catch (e) {
      debugPrint('Dhruva: could not delete $path: $e');
    }
  }
}

class _SystemSaveDialog implements GpxSaveDialog {
  const _SystemSaveDialog();
  static const _mime = 'application/gpx+xml';

  @override
  bool get streams => FilePicker.supportsSaveFileFromStream;

  /// Without bytes: the dialog only gives where to write.
  @override
  Future<Uri?> saveBare(String fileName) => FilePicker.saveFile(
    fileName: fileName,
    mimeType: _mime,
    dialogTitle: 'Save GPX',
    bytes: Uint8List(0),
  );

  @override
  Future<Uri?> saveStream(String fileName, Stream<Uint8List> data) =>
      FilePicker.saveFileFromStream(
        fileName: fileName,
        mimeType: _mime,
        dialogTitle: 'Save GPX',
        data: data,
      );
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

/// Copy [bytes] into `{cache}/gpx-import/<id>/<name>`: its own folder, so
/// two files of one name never meet and the engine's messages still show
/// the real file name. Stops once more than [maxBytes] have come, and
/// deletes the partial copy on any failure.
Future<String> copyToImportCache(
  Directory cache,
  String name,
  Stream<List<int>> bytes, {
  int maxBytes = gpxCopyLimitBytes,
}) async {
  final dir = Directory('${cache.path}/$_importDir/${newId()}');
  await dir.create(recursive: true);
  final file = File('${dir.path}/${safeGpxName(name)}');
  final sink = file.openWrite();
  var total = 0;
  try {
    await for (final chunk in bytes) {
      total += chunk.length;
      if (total > maxBytes) throw GpxTooBig(safeGpxName(name));
      sink.add(chunk);
      await sink.flush();
    }
    await sink.close();
  } catch (_) {
    try {
      await sink.close();
    } catch (_) {}
    try {
      await dir.delete(recursive: true);
    } catch (_) {}
    rethrow;
  }
  return file.path;
}

/// [name] as a plain file name: no folders, no control characters. A name
/// with nothing usable, with a NUL, or over 255 bytes (what a file system
/// takes) becomes `import.gpx`.
String safeGpxName(String name) {
  if (name.contains('\u0000')) return 'import.gpx';
  final base = name
      .split(RegExp(r'[/\\]'))
      .last
      .replaceAll(RegExp(r'[\x01-\x1f]'), '')
      .trim();
  if (base.isEmpty ||
      base == '.' ||
      base == '..' ||
      utf8.encode(base).length > 255) {
    return 'import.gpx';
  }
  return base;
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

/// "12 marks, 2 routes, 1 track imported; 3 skipped — show". The count
/// is the engine's.
String gpxSummaryText(GpxImportReportDto r, {required bool expanded}) {
  final parts = [
    if (r.waypoints > 0) _count(r.waypoints, 'mark', 'marks'),
    if (r.routes > 0) _count(r.routes, 'route', 'routes'),
    if (r.tracks > 0) _count(r.tracks, 'track', 'tracks'),
  ];
  final done = parts.isEmpty
      ? 'Nothing imported'
      : '${parts.join(', ')} imported';
  if (r.skippedCount == 0) return done;
  return '$done; ${r.skippedCount} skipped — ${expanded ? 'hide' : 'show'}';
}

/// True while an export runs (the Export buttons are off then).
final gpxExportBusy = ValueNotifier<bool>(false);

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

/// Pick a file (unless [path] is given: a cache copy of a file opened from
/// outside), show the preview sheet and import what the user checks. Only
/// cache copies are deleted, at the end, whatever happens; the user's own
/// file never is. [onShow] gets the imported box when the user taps "Show
/// on chart".
Future<void> importGpx(
  BuildContext context, {
  required EngineApi api,
  required GpxFiles files,
  String? path,
  ValueChanged<BoundsDto>? onShow,
}) async {
  var pick = path == null ? null : GpxPick(path, isCopy: true);
  if (pick == null) {
    try {
      pick = await files.pickForImport();
    } catch (e) {
      if (context.mounted) {
        // A too-big file says its name once, here.
        final what = e is GpxTooBig ? e.name : 'the file';
        _say(context, 'Could not open $what: ${errorText(e)}');
      }
      return;
    }
    if (pick == null) return;
  }
  final chosen = pick;
  Future<void> cleanUp() async {
    if (chosen.isCopy) await files.delete(chosen.path);
  }

  if (!context.mounted) {
    await cleanUp();
    return;
  }
  final job = GpxImportJob();
  BoundsDto? show;
  try {
    show = await showDhruvaSheet<BoundsDto>(
      context: context,
      isScrollControlled: true,
      bodyScrolls: true,
      // The sheet cannot be dragged away: it holds the import open.
      enableDrag: false,
      constraints: BoxConstraints(
        maxHeight:
            MediaQuery.sizeOf(context).height *
            DhruvaSizes.of(context).sheetMaxScreenFraction,
      ),
      builder: (sheet) => GpxImportSheet(api: api, path: chosen.path, job: job),
    );
  } finally {
    await job.done;
    await cleanUp();
  }
  if (show != null) onShow?.call(show);
}

/// Export [sel] as GPX: write a temp file, let the user save it, delete
/// the temp file. Warns first when the engine says there are too many track points.
Future<void> exportGpx(
  BuildContext context, {
  required EngineApi api,
  required GpxFiles files,
  required ExportSelectionDto sel,
  required String fileName,
}) async {
  // One export at a time: a double tap must not start a second.
  if (gpxExportBusy.value) return;
  gpxExportBusy.value = true;
  try {
    if (sel.tracks == null || sel.tracks!.isNotEmpty) {
      final check = await api.gpxExportCheck(sel);
      if (check.tooMany) {
        if (!context.mounted) return;
        if (!await _confirmBigExport(context, check)) return;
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
  } finally {
    gpxExportBusy.value = false;
  }
}

Future<bool> _confirmBigExport(
  BuildContext context,
  GpxExportCheckDto check,
) async {
  final ok = await showDialog<bool>(
    context: context,
    builder: (dialog) => AlertDialog(
      title: const Text('Very large export'),
      content: Text(
        'This export holds ${groupThousands(check.points)} track points. Dhruva '
        'reads at most ${groupThousands(check.limit)} points from one '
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
        ValueListenableBuilder<bool>(
          valueListenable: gpxExportBusy,
          builder: (context, busy, _) => OutlinedButton.icon(
            key: const Key('exportGpxButton'),
            style: style,
            onPressed: busy
                ? null
                : () => exportGpx(
                    context,
                    api: api,
                    files: files,
                    sel: export,
                    fileName: gpxExportName(exportName),
                  ),
            icon: const Icon(Icons.file_upload),
            label: const Text('Export'),
          ),
        ),
      ],
    );
  }
}

/// The ⋯ in a page header holding "Import GPX" and "Export all", for the
/// Marks, Routes and Tracks pages (a [DhruvaPage] action). [export] says
/// what Export writes; [exportName] names the file.
class GpxMenuButton extends StatelessWidget {
  const GpxMenuButton({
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
    return ValueListenableBuilder<bool>(
      valueListenable: gpxExportBusy,
      builder: (context, busy, _) => PopupMenuButton<String>(
        key: const Key('pageMenu'),
        tooltip: 'More',
        icon: const Icon(Icons.more_horiz),
        style: IconButton.styleFrom(
          minimumSize: Size.square(sizes.button),
          fixedSize: Size.square(sizes.button),
        ),
        onSelected: (v) {
          if (v == 'import') {
            importGpx(context, api: api, files: files, onShow: onShowBounds);
          } else {
            exportGpx(
              context,
              api: api,
              files: files,
              sel: export,
              fileName: gpxExportName(exportName),
            );
          }
        },
        itemBuilder: (_) => [
          PopupMenuItem<String>(
            key: const Key('importGpxButton'),
            value: 'import',
            height: sizes.tapFloor,
            child: const Text('Import GPX'),
          ),
          PopupMenuItem<String>(
            key: const Key('exportGpxButton'),
            value: 'export',
            enabled: !busy,
            height: sizes.tapFloor,
            child: const Text('Export all'),
          ),
        ],
      ),
    );
  }
}

/// A GPX file opened from outside: its cache path, or why it failed.
class OpenedFile {
  const OpenedFile.path(String this.path) : error = null;
  const OpenedFile.error(String this.error) : path = null;
  final String? path;
  final String? error;
}

/// GPX files opened from outside ("Open with Dhruva" on Android). The
/// native side copies the file into `{cache}/gpx-import/<id>/` when asked
/// and says where. The cache is emptied first (at start), so a stale copy
/// never meets a new one.
class OpenedGpx {
  OpenedGpx({MethodChannel? channel, Future<String?> Function()? take})
    : _channel =
          channel ?? const MethodChannel('org.dhruvanav.dhruva/open_file') {
    _takeCall = take ?? () => _channel.invokeMethod<String>('take');
  }

  final MethodChannel _channel;
  late final Future<String?> Function() _takeCall;
  final _files = StreamController<OpenedFile>();
  Future<void> _cleaned = Future.value();

  /// Files waiting to be imported, or why one failed. Buffered until
  /// listened to.
  Stream<OpenedFile> get files => _files.stream;

  /// Start listening. Nothing is taken before [cleaned] (the cache
  /// clean-up) is done, whichever side asks first.
  void start(Future<void> cleaned) {
    _cleaned = cleaned.catchError((Object _) {});
    _channel.setMethodCallHandler((call) async {
      if (call.method == 'opened') {
        await _cleaned;
        await _take();
      }
    });
    unawaited(_cleaned.then((_) => _take()));
  }

  Future<void> _take() async {
    try {
      final path = await _takeCall();
      if (path != null) _files.add(OpenedFile.path(path));
    } on MissingPluginException {
      // Not Android: nothing opens files here.
    } on PlatformException catch (e) {
      final name = e.details is String ? e.details as String : 'the file';
      _files.add(
        OpenedFile.error('Could not open $name: ${e.message ?? e.code}'),
      );
    } catch (e) {
      _files.add(OpenedFile.error('Could not open the file: $e'));
    }
  }
}
