// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../downloads/get_charts_screen.dart';
import '../downloads/network_state.dart';
import '../downloads/updates_list.dart';
import '../engine/engine_api.dart';
import '../layout/places.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'chart_folder_row.dart';
import 'chart_groups_screen.dart';
import 'chart_import_controller.dart';
import 'chart_import_screen.dart';
import 'charts_list_screen.dart';
import 'settings_deps.dart';
import 'settings_platform.dart';
import 'settings_summary.dart';
import 'settings_widgets.dart';
import 'vector_charts_page.dart';

/// The record source of a chart set a download made.
const downloadSourcePrefix = 'download:';
const uninstallLine =
    'Uninstalling Dhruva deletes imported charts. Keep your originals.';

/// The system picker URI for a v0.1.0 chart folder, so the picker opens
/// there (best effort: null for a path it cannot place).
String? oldFolderPickerUri(String path) {
  const prefixes = ['/storage/emulated/0/', '/sdcard/'];
  String? doc;
  for (final p in prefixes) {
    if (path.startsWith(p)) doc = 'primary:${path.substring(p.length)}';
  }
  final m = RegExp(r'^/storage/([^/]+)/(.+)$').firstMatch(path);
  if (doc == null && m != null && m[1] != 'emulated' && m[1] != 'self') {
    doc = '${m[1]}:${m[2]}';
  }
  if (doc == null) return null;
  return 'content://com.android.externalstorage.documents/document/'
      '${Uri.encodeComponent(doc)}';
}

/// Settings › Charts: chart folders (or imports on Android), Get charts,
/// chart groups, show or hide charts, vector charts, chart detail and the
/// chart list rebuild.
class ChartSettingsPage extends StatefulWidget {
  const ChartSettingsPage({super.key, required this.deps});

  final SettingsDeps deps;

  @override
  State<ChartSettingsPage> createState() => _ChartSettingsPageState();
}

class _ChartSettingsPageState extends State<ChartSettingsPage> {
  SettingsDeps get _deps => widget.deps;
  EngineApi get _api => _deps.api;
  SettingsPlatform get _platform => _deps.platform;
  late List<String> _dirs;
  late List<ChartErrorDto> _errors;
  bool _scanning = false;
  String? _folderError;

  /// OpenCPN's chart zoom modifier, -5 to 5.
  int _detail = 0;
  String? _detailError;
  int _chartCount = 0;
  StreamSubscription<EngineEventDto>? _sub;

  /// Android: the imported sets, and where a USB copy goes.
  List<LibrarySetDto> _sets = const [];

  /// Source id to its publisher, for the sets a download made.
  Map<String, String> _sourceNames = const {};
  String? _libraryDir;
  ChartImportState? _lastImportState;

  /// Android: the Charts folder and imports instead of "Add folder".
  bool get _android => _platform.isAndroid && _deps.chartImport != null;

  /// The sets in the app's Charts folder are listed on Android, and on
  /// Linux too once downloads can fill it.
  bool get _listsSets => _android || _deps.downloads != null;

  @override
  void initState() {
    super.initState();
    // The engine scans charts in the background after it opens: follow
    // ChartsChanged. Subscribe first, then read (as the chart screen does).
    _sub = _api.events().listen((e) {
      if (e.kind != EngineEventKind.chartsChanged || !mounted) return;
      setState(() {
        _errors = _api.chartErrors();
        _chartCount = _countCharts();
      });
      if (_listsSets) unawaited(_loadSets());
    });
    _dirs = _api.chartDirs();
    _errors = _api.chartErrors();
    _chartCount = _countCharts();
    try {
      _detail = _api.chartDetail().clamp(-5, 5);
    } catch (e) {
      _detailError = errorText(e);
    }
    if (_android) {
      final c = _deps.chartImport!;
      _lastImportState = c.state;
      c.addListener(_importChanged);
      unawaited(_loadSets());
      unawaited(_loadLibraryDir());
    } else if (_listsSets) {
      unawaited(_loadSets());
    }
  }

  void _importChanged() {
    if (!mounted) return;
    final now = _deps.chartImport!.state;
    final done =
        now == ChartImportState.done &&
        _lastImportState != ChartImportState.done;
    _lastImportState = now;
    setState(() {});
    if (done) unawaited(_loadSets());
  }

  Future<void> _loadSets() async {
    try {
      final sets = await _api.librarySets();
      // The source list is local: only read when a download made a set.
      final names = sets.any((s) => _downloadSource(s) != null)
          ? {for (final src in await _api.chartSources()) src.id: src.publisher}
          : const <String, String>{};
      if (mounted) {
        setState(() {
          _sets = sets;
          _sourceNames = names;
          _errors = _api.chartErrors();
          _chartCount = _countCharts();
        });
      }
    } on BridgeError catch (e) {
      if (mounted) setState(() => _folderError = _say(e));
    }
  }

  Future<void> _loadLibraryDir() async {
    try {
      final dirs = await _deps.chartImport!.platform.libraryDirs();
      if (mounted && dirs.isNotEmpty) setState(() => _libraryDir = dirs.first);
    } catch (e) {
      debugPrint('Dhruva: no Charts folder: $e');
    }
  }

  /// How many charts are loaded; also counts the charts under each folder
  /// and set (into [_perPath]) so a rebuild of the page does not.
  int _countCharts() {
    final paths = [
      for (final c in _api.charts())
        if (c.kind != ChartKindDto.basemap) c.path,
    ];
    final roots = [..._dirs, for (final s in _sets) s.path];
    _perPath = {
      for (final r in roots)
        r: paths.where((p) => p == r || p.startsWith('$r/')).length,
    };
    return paths.length;
  }

  Map<String, int> _perPath = const {};

  String _chartsLine(String root) {
    final n = _perPath[root] ?? 0;
    return n == 1 ? '1 chart' : '$n charts';
  }

  @override
  void dispose() {
    _sub?.cancel();
    if (_android) _deps.chartImport!.removeListener(_importChanged);
    super.dispose();
  }

  String _say(BridgeError e) =>
      e.message.isEmpty ? 'Engine error: ${e.kind.name}' : e.message;

  // ---- Chart folders ----

  /// "+ Add folder": choose a folder with the picker, or type a path.
  Future<void> _addFolder() async {
    setState(() => _folderError = null);
    final how = await showDialog<String>(
      context: context,
      builder: (dialog) => SimpleDialog(
        children: [
          for (final (key, label, value) in const [
            ('chooseFolderButton', 'Choose a folder', 'pick'),
            ('typePathButton', 'Type a path', 'type'),
          ])
            SimpleDialogOption(
              key: Key(key),
              onPressed: () => Navigator.of(dialog).pop(value),
              child: SizedBox(
                height: DhruvaSizes.of(dialog).button,
                child: Align(
                  alignment: Alignment.centerLeft,
                  child: Text(
                    label,
                    style: Theme.of(dialog).textTheme.titleLarge,
                  ),
                ),
              ),
            ),
        ],
      ),
    );
    if (how == null || !mounted) return;
    String? picked;
    if (how == 'type') {
      picked = await _typePath(pickerMissing: false);
    } else {
      try {
        picked = await _platform.pickDirectory();
      } on PickerUnavailable {
        if (!mounted) return;
        picked = await _typePath(pickerMissing: true);
      }
    }
    if (!mounted || picked == null) return;
    await _addPath(picked);
  }

  Future<String?> _typePath({required bool pickerMissing}) =>
      showDialog<String>(
        context: context,
        builder: (_) => _TypePathDialog(pickerMissing: pickerMissing),
      );

  Future<void> _addPath(String path) async {
    if (_dirs.contains(path)) {
      setState(() => _folderError = 'Already in the list');
      return;
    }
    await _applyDirs([..._dirs, path]);
  }

  /// Asks first: the folder's charts leave the chart at once.
  Future<void> _removeFolder(int i) async {
    final dir = _dirs[i];
    final ok = await confirmDelete(
      context,
      title: 'Remove chart folder?',
      body:
          'Charts in "$dir" will no longer be shown. The files themselves '
          'are not deleted.',
      confirmLabel: 'Remove',
    );
    if (!ok || !mounted) return;
    final i2 = _dirs.indexOf(dir); // the list may have changed meanwhile
    if (i2 < 0) return;
    await _applyDirs([..._dirs]..removeAt(i2));
  }

  /// Tell the engine which Charts folders the platform has now, so an SD
  /// card put back (or taken out) is seen by this scan. Never sent when the
  /// platform could not say: an empty list would mark the folders as out.
  Future<void> _refreshLibraryDirs() async {
    if (!_android) return;
    try {
      final dirs = await _deps.chartImport!.platform.libraryDirs();
      if (dirs.isNotEmpty) await _api.setLibraryDirs(dirs);
    } catch (e) {
      debugPrint('Dhruva: could not refresh the Charts folders: $e');
    }
  }

  Future<void> _applyDirs(List<String> dirs) async {
    final unique = <String>[
      for (final d in dirs)
        if (!dirs.sublist(0, dirs.indexOf(d)).contains(d)) d,
    ];
    setState(() {
      _scanning = true;
      _folderError = null;
    });
    try {
      await _refreshLibraryDirs();
      final errors = await _api.setChartDirs(unique);
      if (!mounted) return;
      setState(() {
        _dirs = _api.chartDirs();
        _errors = errors;
        _chartCount = _countCharts();
      });
    } on BridgeError catch (e) {
      if (!mounted) return;
      setState(() => _folderError = _say(e));
    } finally {
      if (mounted) setState(() => _scanning = false);
    }
  }

  Future<void> _startImport(ChartImportRequest request) =>
      openPlace<void>(
        context,
        (_) => ChartImportCheckScreen(
          api: _api,
          controller: _deps.chartImport!,
          request: request,
        ),
      ).then((_) {
        if (mounted) unawaited(_loadSets());
      });

  Future<void> _showImport() => openPlace<void>(
    context,
    (_) => ChartImportProgressScreen(api: _api, controller: _deps.chartImport!),
  );

  /// Asks first: the copy in the Charts folder goes; the originals stay.
  Future<void> _removeSet(LibrarySetDto set) async {
    final ok = await confirmDelete(
      context,
      title: 'Remove ${set.name}?',
      body:
          'This frees ${formatBytes(set.bytes.toInt())} on this device. '
          'Your originals are not touched. You can import them again.',
      confirmLabel: 'Remove',
    );
    if (!ok || !mounted) return;
    try {
      await _api.removeLibrarySet(set.path);
    } on BridgeError catch (e) {
      if (mounted) setState(() => _folderError = _say(e));
      return;
    }
    await _loadSets();
  }

  /// A saved v0.1.0 folder the app can no longer read: drop it from the
  /// saved list. Asks first, as Linux does: its charts leave the chart.
  /// Nothing is deleted on disk.
  Future<void> _forgetFolder(String dir) async {
    final ok = await confirmDelete(
      context,
      title: 'Remove chart folder?',
      body:
          'Charts in "$dir" will no longer be shown. The files themselves '
          'are not deleted.',
      confirmLabel: 'Remove',
    );
    if (!ok || !mounted) return;
    await _applyDirs([
      for (final d in _dirs)
        if (d != dir) d,
    ]);
  }

  /// Asks first: every chart is opened again, which takes a while with a
  /// large chart set.
  Future<void> _rebuildChartList() async {
    final go = await _confirm(
      title: 'Rebuild chart list?',
      body:
          'Dhruva keeps a list of your charts so it starts fast, and checks '
          'the chart folders for changes by itself. Rebuild only if a chart '
          'looks wrong after its file was replaced. Every chart is read '
          'again, which can take a few minutes with many charts.',
      okKey: const Key('rebuildChartListOk'),
      okLabel: 'Rebuild',
    );
    if (!go || !mounted) return;
    setState(() {
      _scanning = true;
      _folderError = null;
    });
    try {
      final errors = await _api.rebuildChartList();
      if (!mounted) return;
      setState(() {
        _errors = errors;
        _chartCount = _countCharts();
      });
    } on BridgeError catch (e) {
      if (!mounted) return;
      setState(() => _folderError = _say(e));
    } finally {
      if (mounted) setState(() => _scanning = false);
    }
  }

  // ---- Chart groups, detail and list ----

  Future<void> _open(Widget Function() page) =>
      openPlace<void>(context, (_) => page());

  Future<void> _setDetail(double v) async {
    try {
      await _api.setChartDetail(v.round());
      if (mounted) setState(() => _detailError = null);
    } catch (e) {
      if (mounted) setState(() => _detailError = errorText(e));
    }
  }

  Future<bool> _confirm({
    required String title,
    required String body,
    required String okLabel,
    Key okKey = const Key('confirmOk'),
  }) => settingsConfirm(
    context,
    title: title,
    body: body,
    okLabel: okLabel,
    okKey: okKey,
  );

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final side = sizes.pagePad + 8;
    return DhruvaPage(
      key: const Key('chartSettingsPage'),
      api: _api,
      title: 'Charts',
      child: ListView(
        padding: EdgeInsets.only(bottom: sizes.pagePad),
        children: [
          if (_deps.downloads != null)
            SettingsRow(
              key: const Key('getChartsButton'),
              title: 'Get charts',
              line: const Text('Download chart packs'),
              onTap: _getCharts,
            ),
          Padding(
            padding: EdgeInsets.fromLTRB(side, sizes.pagePad, side, 0),
            child: Text(
              'Folders',
              key: const Key('foldersHeading'),
              style: theme.textTheme.titleMedium?.copyWith(
                fontWeight: FontWeight.w800,
              ),
            ),
          ),
          if (_android) ..._androidFolders(theme) else ..._folders(theme),
          SettingsRow(
            key: const Key('chartGroupsButton'),
            title: 'Chart groups',
            onTap: () => _open(() => ChartGroupsScreen(api: _api)),
          ),
          SettingsRow(
            key: const Key('chartListButton'),
            title: 'Show or hide charts',
            onTap: () => _open(() => ChartsListScreen(api: _api)),
          ),
          SettingsRow(
            key: const Key('vectorChartsButton'),
            title: 'Vector charts',
            line: _vectorLine() == null ? null : Text(_vectorLine()!),
            onTap: () => _open(() => VectorChartsPage(deps: _deps)),
          ),
          ..._detailSlider(theme),
          Padding(
            padding: EdgeInsets.symmetric(horizontal: side),
            child: Align(
              alignment: Alignment.centerLeft,
              child: TextButton(
                key: const Key('rebuildChartListButton'),
                style: TextButton.styleFrom(
                  minimumSize: Size(sizes.button, sizes.button),
                ),
                onPressed: _scanning ? null : _rebuildChartList,
                child: const Text('Rebuild chart list'),
              ),
            ),
          ),
          if (_android)
            Padding(
              padding: EdgeInsets.symmetric(horizontal: side),
              child: Text(uninstallLine, style: theme.textTheme.bodyLarge),
            ),
        ],
      ),
    );
  }

  /// "Safety depth 5 m · Standard", or null when the settings can't be read.
  String? _vectorLine() {
    try {
      return vectorSummary(_api.s52Settings());
    } catch (_) {
      return null;
    }
  }

  void _getCharts() => openGetCharts(
    context,
    api: _api,
    downloads: _deps.downloads!,
    network: _deps.network ?? const DefaultNetworkState(),
    mode: _deps.mode,
    centre: _deps.mapCentre(),
    onShowOnChart: _deps.onShowOnChart,
    chart: _deps.chart?.call(),
  );

  Widget _notice(ThemeData theme, String text, {Key? key}) => Padding(
    padding: EdgeInsets.symmetric(horizontal: DhruvaSizes.of(context).pagePad),
    child: settingsNotice(theme, text, key: key),
  );

  /// Room at the page's side for a button or a line.
  Widget _inset(Widget child) => Padding(
    padding: EdgeInsets.symmetric(
      horizontal: DhruvaSizes.of(context).pagePad + 8,
      vertical: DhruvaSizes.of(context).gapSmall,
    ),
    child: Align(alignment: Alignment.centerLeft, child: child),
  );

  /// A folder's name: its last part, or all of it when two share one.
  String _folderName(String path, Iterable<String> others) {
    final parts = path.split('/').where((p) => p.isNotEmpty).toList();
    final name = parts.isEmpty ? path : parts.last;
    final clash = others.where((o) {
      final p = o.split('/').where((q) => q.isNotEmpty).toList();
      return o != path && p.isNotEmpty && p.last == name;
    });
    return clash.isEmpty ? name : path;
  }

  List<Widget> _folders(ThemeData theme) {
    final names = [..._dirs, for (final s in _sets) s.path];
    return [
      if (_dirs.isEmpty && _sets.isEmpty)
        _inset(Text('No chart folders yet.', style: theme.textTheme.bodyLarge)),
      ..._setRows(),
      for (var i = 0; i < _dirs.length; i++)
        ChartFolderRow(
          key: Key('folderRow$i'),
          menuKey: Key('folderMenu$i'),
          title: _folderName(_dirs[i], names),
          lines: [_chartsLine(_dirs[i])],
          enabled: !_scanning,
          actions: [
            FolderAction(
              key: Key('removeFolder$i'),
              label: 'Remove',
              onSelected: () => _removeFolder(i),
            ),
          ],
        ),
      _inset(
        _smallButton(
          key: const Key('addFolderButton'),
          label: '+ Add folder',
          onPressed: _scanning ? null : _addFolder,
        ),
      ),
      if (_folderError != null)
        _notice(theme, _folderError!, key: const Key('folderError')),
      ..._scanSummary(theme),
    ];
  }

  List<Widget> _scanSummary(
    ThemeData theme, {
    bool Function(ChartErrorDto)? hide,
  }) {
    final count = _chartCount;
    final errors = [
      for (final e in _errors)
        if (hide == null || !hide(e)) e,
    ];
    final side = DhruvaSizes.of(context).pagePad + 8;
    return [
      Padding(
        padding: EdgeInsets.symmetric(horizontal: side),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            if (_scanning)
              Text('Reading charts…', style: theme.textTheme.titleLarge)
            else ...[
              Text(
                count == 1 ? '1 chart loaded' : '$count charts loaded',
                key: const Key('chartCount'),
                style: theme.textTheme.titleLarge,
              ),
              if (errors.isNotEmpty) ...[
                const SizedBox(height: 8),
                Text(
                  // A folder is no file.
                  errors.any((e) => e.folder)
                      ? (errors.length == 1
                            ? '1 problem'
                            : '${errors.length} problems')
                      : (errors.length == 1
                            ? '1 file failed'
                            : '${errors.length} files failed'),
                  style: theme.textTheme.titleLarge?.copyWith(
                    fontWeight: FontWeight.w800,
                  ),
                ),
                for (final e in errors)
                  Padding(
                    padding: const EdgeInsets.only(top: 8),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(e.path, style: theme.textTheme.titleMedium),
                        Text(e.message, style: theme.textTheme.bodyLarge),
                      ],
                    ),
                  ),
              ],
            ],
            SizedBox(height: DhruvaSizes.of(context).gapSmall),
          ],
        ),
      ),
    ];
  }

  static bool _noAccess(ChartErrorDto e) => e.noAccess;

  /// What the "No access" error of [folder] says after naming it: what
  /// route checks miss.
  List<String> _missedWithout(String folder) {
    final named = 'No access to $folder. ';
    return [
      for (final e in _errors)
        if (e.noAccess && e.path == folder && e.message.startsWith(named))
          e.message.substring(named.length),
    ];
  }

  /// The source id of a set a download made (`download:source/pack`).
  static String? _downloadSource(LibrarySetDto set) {
    final s = set.source;
    if (s == null || !s.startsWith(downloadSourcePrefix)) return null;
    return s.substring(downloadSourcePrefix.length).split('/').first;
  }

  /// A set's Update: a downloaded set opens Get charts' updates (never
  /// the folder picker); an imported set imports its folder again.
  FolderAction? _updateAction(int i) {
    final set = _sets[i];
    if (set.source == null) return null;
    final downloaded = _downloadSource(set) != null;
    if (downloaded && _deps.downloads == null) return null;
    // Linux has no folder import to repeat: only a download updates.
    if (!downloaded && !_android) return null;
    return FolderAction(
      key: Key('updateSet$i'),
      label: 'Update',
      onSelected: downloaded
          ? () => openUpdates(
              context,
              api: _api,
              downloads: _deps.downloads!,
              network: _deps.network ?? const DefaultNetworkState(),
            )
          : () => _startImport(UpdateSet(set)),
    );
  }

  Widget _smallButton({
    required Key key,
    required String label,
    required VoidCallback? onPressed,
    bool filled = false,
  }) => settingsSmallButton(
    context,
    key: key,
    label: label,
    onPressed: onPressed,
    filled: filled,
  );

  /// One row per set in the app's Charts folder: name, charts, where from
  /// and size; ⋯ has Update (when it applies) and Remove.
  List<Widget> _setRows() => [
    for (var i = 0; i < _sets.length; i++)
      ChartFolderRow(
        key: Key('setRow$i'),
        menuKey: Key('setMenu$i'),
        title: _sets[i].name,
        lines: [
          _chartsLine(_sets[i].path),
          if (_downloadSource(_sets[i]) case final src?)
            'Downloaded · ${_sourceNames[src] ?? src}',
          formatBytes(_sets[i].bytes.toInt()),
        ],
        actions: [
          ?_updateAction(i),
          FolderAction(
            key: Key('removeSet$i'),
            label: 'Remove',
            onSelected: () => _removeSet(_sets[i]),
          ),
        ],
      ),
  ];

  /// "+ Add charts": a choice of a folder or single files.
  Future<void> _addCharts() async {
    final what = await showDialog<ChartImportRequest>(
      context: context,
      builder: (dialog) => SimpleDialog(
        children: [
          for (final (key, label, request) in [
            ('importFolderButton', 'Import a folder', const ImportFolder()),
            ('importFilesButton', 'Import files', const ImportFiles()),
          ])
            SimpleDialogOption(
              key: Key(key),
              onPressed: () => Navigator.of(dialog).pop(request),
              child: SizedBox(
                height: DhruvaSizes.of(dialog).button,
                child: Align(
                  alignment: Alignment.centerLeft,
                  child: Text(
                    label,
                    style: Theme.of(dialog).textTheme.titleLarge,
                  ),
                ),
              ),
            ),
        ],
      ),
    );
    if (what == null || !mounted) return;
    await _startImport(what);
  }

  List<Widget> _androidFolders(ThemeData theme) {
    final c = _deps.chartImport!;
    final noAccess = {
      for (final e in _errors)
        if (_noAccess(e)) e.path,
    };
    final others = [
      for (final d in _dirs)
        if (!noAccess.contains(d)) d,
    ];
    final old = [
      for (final d in _dirs)
        if (noAccess.contains(d)) d,
    ];
    final progress = switch (c.state) {
      ChartImportState.copying =>
        'Importing ${c.sourceName ?? 'files'}: '
            '${(c.fraction * 100).floor()}%. Tap to see it.',
      ChartImportState.done => 'Import finished. Tap to see it.',
      ChartImportState.stopped =>
        'Import of ${c.sourceName ?? 'files'} stopped at '
            '${c.stoppedBytesTotal <= 0 ? 0 : (c.stoppedBytesDone * 100 ~/ c.stoppedBytesTotal)}%. '
            'Tap to resume.',
      ChartImportState.failed => 'Import stopped. Tap to see why.',
      ChartImportState.cancelled => 'Import cancelled. Tap to see it.',
      _ => null,
    };
    final size = DhruvaSizes.of(context);
    final names = [..._dirs, for (final s in _sets) s.path];
    return [
      if (progress != null)
        InkWell(
          key: const Key('importProgressLine'),
          onTap: _showImport,
          child: ConstrainedBox(
            constraints: BoxConstraints(minHeight: size.tile),
            child: Padding(
              padding: EdgeInsets.symmetric(horizontal: size.pagePad + 8),
              child: Align(
                alignment: Alignment.centerLeft,
                child: Text(progress, style: theme.textTheme.titleMedium),
              ),
            ),
          ),
        ),
      if (_sets.isEmpty && old.isEmpty && others.isEmpty)
        _inset(Text('No chart folders yet.', style: theme.textTheme.bodyLarge)),
      ..._setRows(),
      for (var i = 0; i < old.length; i++)
        ChartFolderRow(
          key: Key('oldFolderRow$i'),
          menuKey: Key('oldFolderMenu$i'),
          title: 'No access to ${old[i]}',
          lines: _missedWithout(old[i]),
          actions: [
            FolderAction(
              key: Key('importOldFolder$i'),
              label: 'Import',
              onSelected: () => _startImport(
                ImportFolder(initialUri: oldFolderPickerUri(old[i])),
              ),
            ),
            FolderAction(
              key: Key('removeOldFolder$i'),
              label: 'Remove',
              onSelected: () => _forgetFolder(old[i]),
            ),
          ],
          enabled: !_scanning,
        ),
      for (var i = 0; i < others.length; i++)
        ChartFolderRow(
          key: Key('folderRow$i'),
          menuKey: Key('folderMenu$i'),
          title: _folderName(others[i], names),
          lines: [_chartsLine(others[i])],
          enabled: !_scanning,
          actions: [
            FolderAction(
              key: Key('removeFolder$i'),
              label: 'Remove',
              onSelected: () => _forgetFolder(others[i]),
            ),
          ],
        ),
      _inset(
        _smallButton(
          key: const Key('addChartsButton'),
          label: '+ Add charts',
          onPressed: _addCharts,
        ),
      ),
      if (_folderError != null)
        _notice(theme, _folderError!, key: const Key('folderError')),
      _inset(
        Text(
          _libraryDir == null
              ? 'To add charts by USB, copy them into the Charts folder of '
                    'Dhruva, then rescan.'
              : 'To add charts by USB, copy them into $_libraryDir, then '
                    'rescan.',
          key: const Key('usbLine'),
          style: theme.textTheme.bodyLarge,
        ),
      ),
      _inset(
        _smallButton(
          key: const Key('rescanButton'),
          label: 'Rescan charts',
          onPressed: _scanning ? null : () => _applyDirs(_dirs),
        ),
      ),
      ..._scanSummary(theme, hide: _noAccess),
    ];
  }

  // The labels go under the slider, not beside it: beside it they leave a
  // narrow phone no room for the slider.
  List<Widget> _detailSlider(ThemeData theme) {
    final side = DhruvaSizes.of(context).pagePad + 8;
    return [
      Padding(
        padding: EdgeInsets.fromLTRB(
          side,
          DhruvaSizes.of(context).gapSmall,
          side,
          0,
        ),
        child: Text('Chart detail', style: theme.textTheme.titleLarge),
      ),
      Padding(
        padding: EdgeInsets.symmetric(
          horizontal: DhruvaSizes.of(context).pagePad,
        ),
        child: SizedBox(
          height: DhruvaSizes.of(context).button,
          child: Slider(
            key: const Key('chartDetailSlider'),
            min: -5,
            max: 5,
            divisions: 10,
            value: _detail.toDouble(),
            label: _detail > 0 ? '+$_detail' : '$_detail',
            onChanged: (v) => setState(() => _detail = v.round()),
            onChangeEnd: _setDetail,
          ),
        ),
      ),
      Padding(
        padding: EdgeInsets.symmetric(horizontal: side),
        child: Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: [
            Flexible(child: Text('Less', style: theme.textTheme.bodyLarge)),
            const SizedBox(width: 16),
            Flexible(
              child: Text(
                'More',
                textAlign: TextAlign.end,
                style: theme.textTheme.bodyLarge,
              ),
            ),
          ],
        ),
      ),
      if (_detailError != null)
        _notice(theme, _detailError!, key: const Key('detailError')),
    ];
  }
}

/// The add step's typed path: the person types the folder path (the way
/// to add one, or the fallback when the system folder picker is missing). Pops the path, or null on Cancel.
class _TypePathDialog extends StatefulWidget {
  const _TypePathDialog({required this.pickerMissing});

  /// The picker failed: say so above the box.
  final bool pickerMissing;

  @override
  State<_TypePathDialog> createState() => _TypePathDialogState();
}

class _TypePathDialogState extends State<_TypePathDialog> {
  final _controller = TextEditingController();

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  void _done() {
    final path = _controller.text.trim();
    if (path.isNotEmpty) Navigator.of(context).pop(path);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final button = DhruvaSizes.of(context).dialogButton;
    return AlertDialog(
      title: const Text('Add a chart folder'),
      content: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            if (widget.pickerMissing) ...[
              Text(
                "The folder picker isn't available here. Type the folder "
                'path instead.',
                style: theme.textTheme.bodyLarge,
              ),
              const SizedBox(height: 16),
            ],
            TextField(
              key: const Key('folderPathField'),
              controller: _controller,
              autofocus: true,
              style: theme.textTheme.titleLarge,
              decoration: const InputDecoration(
                labelText: 'Folder path',
                border: OutlineInputBorder(),
              ),
              onSubmitted: (_) => _done(),
            ),
          ],
        ),
      ),
      actions: [
        TextButton(
          key: const Key('folderPathCancel'),
          style: TextButton.styleFrom(minimumSize: button),
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Cancel'),
        ),
        TextButton(
          key: const Key('folderPathAdd'),
          style: TextButton.styleFrom(minimumSize: button),
          onPressed: _done,
          child: const Text('Add this path'),
        ),
      ],
    );
  }
}
