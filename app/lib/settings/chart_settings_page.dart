// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../downloads/get_charts_screen.dart';
import '../downloads/network_state.dart';
import '../downloads/updates_list.dart';
import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'chart_groups_screen.dart';
import 'chart_import_controller.dart';
import 'chart_import_screen.dart';
import 'charts_list_screen.dart';
import 'settings_deps.dart';
import 'settings_platform.dart';
import 'settings_widgets.dart';
import 'vector_settings_section.dart';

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

  /// The folder picker is missing; the user types a path instead.
  bool _typing = false;
  final _pathController = TextEditingController();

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

  int _countCharts() =>
      _api.charts().where((c) => c.kind != ChartKindDto.basemap).length;

  @override
  void dispose() {
    _sub?.cancel();
    if (_android) _deps.chartImport!.removeListener(_importChanged);
    _pathController.dispose();
    super.dispose();
  }

  String _say(BridgeError e) =>
      e.message.isEmpty ? 'Engine error: ${e.kind.name}' : e.message;

  // ---- Chart folders ----

  Future<void> _addFolder() async {
    setState(() => _folderError = null);
    final platform = _platform;
    String? picked;
    try {
      picked = await platform.pickDirectory();
    } on PickerUnavailable {
      if (!mounted) return;
      setState(() {
        _typing = true;
        _folderError =
            "The folder picker isn't available here. Type the folder path "
            'instead.';
      });
      return;
    }
    if (!mounted) return;
    if (picked == null) return;
    await _addPath(picked);
  }

  Future<void> _addTyped() async {
    final path = _pathController.text.trim();
    if (path.isEmpty) return;
    await _addPath(path);
    if (mounted && _folderError == null) {
      setState(() {
        _typing = false;
        _pathController.clear();
      });
    }
  }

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
      Navigator.of(context)
          .push(
            MaterialPageRoute<void>(
              builder: (_) => ChartImportCheckScreen(
                api: _api,
                controller: _deps.chartImport!,
                request: request,
              ),
            ),
          )
          .then((_) {
            if (mounted) unawaited(_loadSets());
          });

  Future<void> _showImport() => Navigator.of(context).push(
    MaterialPageRoute<void>(
      builder: (_) =>
          ChartImportProgressScreen(api: _api, controller: _deps.chartImport!),
    ),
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
  /// saved list. Nothing is deleted on disk.
  Future<void> _forgetFolder(String dir) => _applyDirs([
    for (final d in _dirs)
      if (d != dir) d,
  ]);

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
      Navigator.of(context)
          .push(MaterialPageRoute<void>(builder: (_) => page()));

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
    final heading = theme.textTheme.headlineSmall?.copyWith(
      fontWeight: FontWeight.w800,
    );
    return DhruvaPage(
      key: const Key('chartSettingsPage'),
      api: _api,
      title: 'Charts',
      child: ListView(
        padding: const EdgeInsets.all(24),
        children: [
          Text('Chart folders', style: heading),
          const SizedBox(height: 8),
          ..._android ? _androidFolders(theme) : _folders(theme),
          const SizedBox(height: 32),
          Text('Chart groups', style: heading),
          const SizedBox(height: 8),
          _pageButton(
            key: const Key('chartGroupsButton'),
            icon: Icons.folder_copy,
            label: 'Chart groups',
            onPressed: () => _open(() => ChartGroupsScreen(api: _api)),
          ),
          const SizedBox(height: 32),
          Text('Chart detail', style: heading),
          const SizedBox(height: 8),
          ..._detailSlider(theme),
          const SizedBox(height: 32),
          Text('Charts', style: heading),
          const SizedBox(height: 8),
          _pageButton(
            key: const Key('chartListButton'),
            icon: Icons.list,
            label: 'Show or hide charts',
            onPressed: () => _open(() => ChartsListScreen(api: _api)),
          ),
          const SizedBox(height: 32),
          Text('Vector charts', style: heading),
          const SizedBox(height: 8),
          VectorSettingsSection(api: _api),
        ],
      ),
    );
  }

  Widget _notice(ThemeData theme, String text, {Key? key}) =>
      settingsNotice(theme, text, key: key);

  List<Widget> _folders(ThemeData theme) {
    return [
      if (_deps.downloads != null) ...[
        Align(alignment: Alignment.centerLeft, child: _getChartsButton()),
        SizedBox(height: DhruvaSizes.of(context).gapSmall),
      ],
      if (_dirs.isEmpty && _sets.isEmpty)
        Padding(
          padding: const EdgeInsets.symmetric(vertical: 8),
          child: Text(
            'No chart folders yet.',
            style: theme.textTheme.bodyLarge,
          ),
        ),
      ..._setRows(theme),
      for (var i = 0; i < _dirs.length; i++)
        ConstrainedBox(
          constraints: BoxConstraints(
            minHeight: DhruvaSizes.of(context).button,
          ),
          child: Row(
            children: [
              Expanded(
                child: Text(_dirs[i], style: theme.textTheme.titleMedium),
              ),
              IconButton(
                key: Key('removeFolder$i'),
                tooltip: 'Remove folder',
                constraints: BoxConstraints.tightFor(
                  width: DhruvaSizes.of(context).button,
                  height: DhruvaSizes.of(context).button,
                ),
                onPressed: _scanning ? null : () => _removeFolder(i),
                icon: const Icon(Icons.delete),
              ),
            ],
          ),
        ),
      const SizedBox(height: 8),
      SizedBox(
        height: DhruvaSizes.of(context).button,
        child: FilledButton.icon(
          key: const Key('addFolderButton'),
          onPressed: _scanning ? null : _addFolder,
          icon: const Icon(Icons.create_new_folder),
          label: const Text('Add chart folder'),
        ),
      ),
      if (!_typing)
        SizedBox(
          height: DhruvaSizes.of(context).button,
          child: TextButton(
            key: const Key('typePathButton'),
            onPressed: _scanning ? null : () => setState(() => _typing = true),
            child: const Text('Type a path instead'),
          ),
        ),
      if (_folderError != null)
        _notice(theme, _folderError!, key: const Key('folderError')),
      if (_typing) ...[
        const SizedBox(height: 8),
        TextField(
          key: const Key('folderPathField'),
          controller: _pathController,
          style: theme.textTheme.titleLarge,
          decoration: const InputDecoration(
            labelText: 'Folder path',
            border: OutlineInputBorder(),
          ),
          onSubmitted: (_) => _addTyped(),
        ),
        const SizedBox(height: 8),
        SizedBox(
          height: DhruvaSizes.of(context).button,
          child: OutlinedButton(
            key: const Key('folderPathAdd'),
            onPressed: _scanning ? null : _addTyped,
            child: const Text('Add this path'),
          ),
        ),
      ],
      if (_dirs.isNotEmpty)
        SizedBox(
          height: DhruvaSizes.of(context).button,
          child: TextButton(
            key: const Key('rebuildChartListButton'),
            onPressed: _scanning ? null : _rebuildChartList,
            child: const Text('Rebuild chart list'),
          ),
        ),
      const SizedBox(height: 16),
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
    return [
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
            errors.length == 1
                ? '1 file failed'
                : '${errors.length} files failed',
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
    ];
  }

  static bool _noAccess(ChartErrorDto e) =>
      e.message.startsWith('No access to');

  /// The "Get charts" button, first among the ways to add charts.
  Widget _getChartsButton() => _smallButton(
    key: const Key('getChartsButton'),
    label: 'Get charts',
    filled: true,
    onPressed: () => openGetCharts(
      context,
      api: _api,
      downloads: _deps.downloads!,
      network: _deps.network ?? const DefaultNetworkState(),
      mode: _deps.mode,
      centre: _deps.mapCentre(),
      onShowOnChart: _deps.onShowOnChart,
    ),
  );

  /// The source id of a set a download made (`download:source/pack`).
  static String? _downloadSource(LibrarySetDto set) {
    final s = set.source;
    if (s == null || !s.startsWith(downloadSourcePrefix)) return null;
    return s.substring(downloadSourcePrefix.length).split('/').first;
  }

  /// A set's Update: a downloaded set opens Get charts' updates (never
  /// the folder picker); an imported set imports its folder again.
  Widget? _updateButton(int i) {
    final set = _sets[i];
    if (set.source == null) return null;
    final downloaded = _downloadSource(set) != null;
    if (downloaded && _deps.downloads == null) return null;
    // Linux has no folder import to repeat: only a download updates.
    if (!downloaded && !_android) return null;
    return _smallButton(
      key: Key('updateSet$i'),
      label: 'Update',
      onPressed: downloaded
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

  /// One row of the app's Charts folder: a set, with its source line,
  /// size, Update and Remove. Android and Linux both show these.
  List<Widget> _setRows(ThemeData theme) {
    final gap = DhruvaSizes.of(context).gapSmall;
    return [
      for (var i = 0; i < _sets.length; i++)
        Padding(
          padding: EdgeInsets.symmetric(vertical: gap),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(_sets[i].name, style: theme.textTheme.titleMedium),
              if (_downloadSource(_sets[i]) case final src?)
                Text(
                  'Downloaded · ${_sourceNames[src] ?? src}',
                  style: theme.textTheme.bodyLarge,
                ),
              Text(
                formatBytes(_sets[i].bytes.toInt()),
                style: theme.textTheme.bodyLarge,
              ),
              Padding(
                padding: EdgeInsets.only(top: gap),
                child: Wrap(
                  spacing: gap,
                  runSpacing: gap,
                  children: [
                    ?_updateButton(i),
                    _smallButton(
                      key: Key('removeSet$i'),
                      label: 'Remove',
                      onPressed: () => _removeSet(_sets[i]),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
    ];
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
      ChartImportState.failed => 'Import stopped. Tap to see why.',
      ChartImportState.cancelled => 'Import cancelled. Tap to see it.',
      _ => null,
    };
    final size = DhruvaSizes.of(context);
    Widget row(List<Widget> children) => Padding(
      padding: const EdgeInsets.symmetric(vertical: 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: children,
      ),
    );
    Widget buttons(List<Widget> bs) => Padding(
      padding: const EdgeInsets.only(top: 8),
      child: Wrap(spacing: 8, runSpacing: 8, children: bs),
    );
    return [
      Wrap(
        spacing: 8,
        runSpacing: 8,
        children: [
          if (_deps.downloads != null) _getChartsButton(),
          _smallButton(
            key: const Key('importFolderButton'),
            label: 'Import a folder',
            filled: true,
            onPressed: () => _startImport(const ImportFolder()),
          ),
          _smallButton(
            key: const Key('importFilesButton'),
            label: 'Import files',
            onPressed: () => _startImport(const ImportFiles()),
          ),
        ],
      ),
      if (progress != null)
        InkWell(
          key: const Key('importProgressLine'),
          onTap: _showImport,
          child: ConstrainedBox(
            constraints: BoxConstraints(minHeight: size.tile),
            child: Align(
              alignment: Alignment.centerLeft,
              child: Text(progress, style: theme.textTheme.titleMedium),
            ),
          ),
        ),
      const SizedBox(height: 8),
      if (_sets.isEmpty && old.isEmpty && others.isEmpty)
        Padding(
          padding: const EdgeInsets.symmetric(vertical: 8),
          child: Text(
            'No chart folders yet.',
            style: theme.textTheme.bodyLarge,
          ),
        ),
      ..._setRows(theme),
      for (var i = 0; i < old.length; i++)
        row([
          Text('No access to ${old[i]}', style: theme.textTheme.titleMedium),
          buttons([
            _smallButton(
              key: Key('importOldFolder$i'),
              label: 'Import',
              onPressed: () => _startImport(
                ImportFolder(initialUri: oldFolderPickerUri(old[i])),
              ),
            ),
            _smallButton(
              key: Key('removeOldFolder$i'),
              label: 'Remove',
              onPressed: _scanning ? null : () => _forgetFolder(old[i]),
            ),
          ]),
        ]),
      for (var i = 0; i < others.length; i++)
        row([
          Text(others[i], style: theme.textTheme.titleMedium),
          buttons([
            _smallButton(
              key: Key('removeFolder$i'),
              label: 'Remove',
              onPressed: _scanning ? null : () => _forgetFolder(others[i]),
            ),
          ]),
        ]),
      if (_folderError != null)
        _notice(theme, _folderError!, key: const Key('folderError')),
      const SizedBox(height: 16),
      Text(
        _libraryDir == null
            ? 'To add charts by USB, copy them into the Charts folder of '
                  'Dhruva, then rescan.'
            : 'To add charts by USB, copy them into $_libraryDir, then '
                  'rescan.',
        key: const Key('usbLine'),
        style: theme.textTheme.bodyLarge,
      ),
      const SizedBox(height: 8),
      Align(
        alignment: Alignment.centerLeft,
        child: _smallButton(
          key: const Key('rescanButton'),
          label: 'Rescan charts',
          onPressed: _scanning ? null : () => _applyDirs(_dirs),
        ),
      ),
      Align(
        alignment: Alignment.centerLeft,
        child: _smallButton(
          key: const Key('rebuildChartListButton'),
          label: 'Rebuild chart list',
          onPressed: _scanning ? null : _rebuildChartList,
        ),
      ),
      const SizedBox(height: 8),
      Text(uninstallLine, style: theme.textTheme.bodyLarge),
      const SizedBox(height: 16),
      ..._scanSummary(theme, hide: _noAccess),
    ];
  }

  Widget _pageButton({
    required Key key,
    required IconData icon,
    required String label,
    required VoidCallback onPressed,
  }) => settingsPageButton(
    context,
    key: key,
    icon: icon,
    label: label,
    onPressed: onPressed,
  );

  // The labels go under the slider, not beside it: beside it they leave a
  // narrow phone no room for the slider.
  List<Widget> _detailSlider(ThemeData theme) => [
    SizedBox(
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
    Row(
      mainAxisAlignment: MainAxisAlignment.spaceBetween,
      children: [
        Flexible(
          child: Text('Less detail', style: theme.textTheme.titleMedium),
        ),
        const SizedBox(width: 16),
        Flexible(
          child: Text(
            'More detail',
            textAlign: TextAlign.end,
            style: theme.textTheme.titleMedium,
          ),
        ),
      ],
    ),
    if (_detailError != null)
      _notice(theme, _detailError!, key: const Key('detailError')),
  ];
}
