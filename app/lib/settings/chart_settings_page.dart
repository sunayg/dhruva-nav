// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../downloads/download_screen.dart' show openJobPage;
import '../downloads/downloads_list.dart';
import '../downloads/get_charts_screen.dart';
import '../downloads/network_state.dart';
import '../engine/engine_api.dart';
import '../layout/places.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/quiet_row.dart' show MainButton;
import 'add_files_dialog.dart';
import 'chart_dirs.dart';
import 'chart_folder_page.dart';
import 'chart_folder_row.dart';
import 'chart_group_edit_screen.dart' show normPath;
import 'chart_groups_screen.dart';
import 'chart_import_controller.dart';
import 'chart_import_screen.dart';
import 'chart_set.dart';
import 'depths_page.dart';
import 'detail_page.dart';
import 'problem_files_page.dart';
import 'settings_deps.dart';
import 'settings_platform.dart';
import 'settings_summary.dart';
import 'settings_widgets.dart';
import 'updates_section.dart';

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

/// Settings › Charts: get or add charts, what is on the device and what is
/// wrong with it, and how charts look. Opening it reads the chart folders
/// once, so a file copied in by USB shows up.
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
  late final NetworkState _network =
      _deps.network ?? const DefaultNetworkState();

  /// Android: the Charts folder and imports instead of folders in place.
  bool get _android => _platform.isAndroid && _deps.chartImport != null;

  List<LibrarySetDto> _library = const [];
  List<SourceDto> _sources = const [];

  /// The rows of "On this device", and the saved folders Android no longer
  /// lets the app read.
  List<ChartSet> _sets = const [];
  List<String> _noAccess = const [];
  List<String> _groups = const [];
  int _problems = 0;
  S52SettingsDto? _s52;
  bool _lostDepths = false;

  /// The sets have been read once, so "no charts" can be said.
  bool _loaded = false;

  /// Scans and reloads of this page not yet finished.
  int _reading = 0;
  String? _error;
  String? _libraryDir;
  bool _metered = false;
  ChartImportState? _lastImportState;

  /// Bumped by every [_load]; a load that finishes late is dropped.
  int _gen = 0;
  StreamSubscription<EngineEventDto>? _sub;
  StreamSubscription<bool>? _netSub;

  @override
  void initState() {
    super.initState();
    // The engine scans in the background after it opens: subscribe first,
    // then read (as the chart screen does).
    _sub = _api.events().listen((e) {
      // The depths are in the data file: it may be lost, or open later.
      if (e.kind == EngineEventKind.chartsChanged ||
          e.kind == EngineEventKind.dataStore) {
        unawaited(_load());
      }
    });
    unawaited(_load());
    if (_deps.downloads case final downloads?) {
      downloads.addListener(_changed);
      unawaited(downloads.load());
      _netSub = _network.meteredChanges.listen((m) {
        if (mounted) setState(() => _metered = m);
      });
      unawaited(
        _network.metered().then((m) {
          if (mounted) setState(() => _metered = m);
        }),
      );
    }
    if (_android) {
      _lastImportState = _deps.chartImport!.state;
      _deps.chartImport!.addListener(_importChanged);
      unawaited(_loadLibraryDir());
    }
    WidgetsBinding.instance.addPostFrameCallback(
      (_) => unawaited(_scanOnOpening()),
    );
  }

  @override
  void dispose() {
    _sub?.cancel();
    _netSub?.cancel();
    _deps.downloads?.removeListener(_changed);
    if (_android) _deps.chartImport!.removeListener(_importChanged);
    super.dispose();
  }

  void _changed() {
    if (mounted) setState(() {});
  }

  void _importChanged() {
    if (!mounted) return;
    final now = _deps.chartImport!.state;
    final done =
        now == ChartImportState.done &&
        _lastImportState != ChartImportState.done;
    _lastImportState = now;
    setState(() {});
    if (done) unawaited(_load());
  }

  Future<void> _loadLibraryDir() async {
    try {
      final dirs = await _deps.chartImport!.platform.libraryDirs();
      if (mounted && dirs.isNotEmpty) _libraryDir = dirs.first;
    } catch (e) {
      debugPrint('Dhruva: no Charts folder: $e');
    }
  }

  /// Reads everything the page shows from the engine.
  Future<void> _load() async {
    final gen = ++_gen;
    var library = _library;
    var sources = _sources;
    var groups = _groups;
    String? failed;
    try {
      library = await _api.librarySets();
      // The source list is local: only read when a download made a set.
      if (library.any(
        (s) => s.source?.startsWith(downloadSourcePrefix) ?? false,
      )) {
        sources = await _api.chartSources();
      }
      groups = [for (final g in await _api.listChartGroups()) g.name];
    } catch (e) {
      failed = 'Could not read the charts: ${errorText(e)}';
    }
    if (!mounted || gen != _gen) return;
    _library = library;
    _sources = sources;
    setState(() {
      _groups = groups;
      _loaded = true;
      if (failed != null) _error = failed;
      try {
        _read();
      } catch (e) {
        _error = 'Could not read the charts: ${errorText(e)}';
      }
    });
  }

  void _read() {
    final noAccess = _android
        ? {
            for (final e in _api.chartErrors())
              if (e.noAccess) normPath(e.path),
          }
        : const <String>{};
    _noAccess = [
      for (final d in _api.chartDirs())
        if (noAccess.contains(normPath(d))) d,
    ];
    _sets = [
      for (final s in chartSetsOf(_api, sets: _library, sources: _sources))
        if (!noAccess.contains(s.path)) s,
    ];
    _problems = problemsOf(_api, android: _android).length;
    try {
      _s52 = _api.s52Settings();
      _lostDepths = _api.s52RestoreError() != null;
    } catch (_) {
      // The Depths page says why.
      _s52 = null;
    }
  }

  // ---- Reading the chart folders ----

  /// Once per page: finds files copied in since the last scan.
  Future<void> _scanOnOpening() async {
    if (!mounted || (_deps.chartImport?.busy ?? false)) return;
    try {
      // Android always has its Charts folder to look in.
      if (!_android &&
          _api.chartDirs().isEmpty &&
          (await _api.librarySets()).isEmpty) {
        return;
      }
    } catch (e) {
      debugPrint('Dhruva: no scan on opening: $e');
      return;
    }
    if (mounted) await _changeDirs((dirs) => dirs);
  }

  /// Runs a scan of the chart folders and says why it failed. The list
  /// stays as it is until the engine has a new one.
  Future<void> _scan(Future<List<ChartErrorDto>> Function() call) async {
    setState(() {
      _reading++;
      _error = null;
    });
    try {
      final failed = await call();
      if (!mounted) return;
      // What is about no chart file (the folders could not be saved) is in
      // this answer only.
      final listed = {for (final e in _api.chartErrors()) e.message};
      final other = [
        for (final e in failed)
          if (!listed.contains(e.message)) e.message,
      ];
      if (other.isNotEmpty) setState(() => _error = other.join('\n'));
    } catch (e) {
      if (mounted) setState(() => _error = errorText(e));
    } finally {
      if (mounted) setState(() => _reading--);
    }
    if (mounted) await _load();
  }

  Future<void> _changeDirs(List<String> Function(List<String>) change) => _scan(
    () => changeChartDirs(
      _api,
      _android ? _deps.chartImport!.platform : null,
      change,
    ),
  );

  Future<void> _reload() async {
    final go = await settingsConfirm(
      context,
      title: 'Reload charts?',
      body:
          'Use this if a chart looks wrong. Every chart is read again, which '
          'can take a few minutes. Nothing is deleted.',
      okLabel: 'Reload',
      okKey: const Key('reloadOk'),
    );
    if (!go || !mounted) return;
    final api = _api;
    final platform = _android ? _deps.chartImport!.platform : null;
    await _scan(
      () => inChartTurn(api, () async {
        await refreshLibraryDirs(api, platform);
        return api.rebuildChartList();
      }),
    );
  }

  // ---- Adding and removing ----

  Future<void> _addFiles() async {
    setState(() => _error = null);
    final what = await askAddFiles(
      context,
      android: _android,
      chartsDir: _libraryDir,
    );
    if (what == null || !mounted) return;
    if (_android) {
      await _startImport(
        what == AddFiles.files ? const ImportFiles() : const ImportFolder(),
      );
      return;
    }
    String? picked;
    if (what == AddFiles.typePath) {
      picked = await askFolderPath(context, pickerMissing: false);
    } else {
      try {
        picked = await _platform.pickDirectory();
      } on PickerUnavailable {
        if (!mounted) return;
        picked = await askFolderPath(context, pickerMissing: true);
      }
    }
    if (!mounted || picked == null) return;
    final path = picked;
    if (_api.chartDirs().contains(path)) {
      setState(() => _error = 'Already in the list');
      return;
    }
    await _changeDirs((dirs) => dirs.contains(path) ? dirs : [...dirs, path]);
  }

  Future<void> _startImport(ChartImportRequest request) => _open(
    () => ChartImportCheckScreen(
      api: _api,
      controller: _deps.chartImport!,
      request: request,
    ),
  );

  /// A saved v0.1.0 folder the app can no longer read: drop it from the
  /// saved list. Nothing is deleted on disk.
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
    await _changeDirs(
      (dirs) => [
        for (final d in dirs)
          if (d != dir) d,
      ],
    );
  }

  // ---- The page ----

  /// Opens a page and reads again when it is closed.
  Future<void> _open(Widget Function() page) async {
    await openPlace<void>(context, (_) => page());
    if (mounted) await _load();
  }

  void _getCharts() => openGetCharts(
    context,
    api: _api,
    downloads: _deps.downloads!,
    network: _network,
    mode: _deps.mode,
    centre: _deps.mapCentre(),
    onShowOnChart: _deps.onShowOnChart,
    chart: _deps.chart?.call(),
  );

  String? _importLine() {
    if (!_android) return null;
    final c = _deps.chartImport!;
    final name = c.sourceName ?? 'files';
    return switch (c.state) {
      ChartImportState.copying =>
        'Importing $name: ${(c.fraction * 100).floor()}%. Tap to see it.',
      ChartImportState.done => 'Import finished. Tap to see it.',
      ChartImportState.stopped =>
        'Import of $name stopped at '
            '${c.stoppedBytesTotal <= 0 ? 0 : (c.stoppedBytesDone * 100 ~/ c.stoppedBytesTotal)}%. '
            'Tap to resume.',
      ChartImportState.failed => 'Import stopped. Tap to see why.',
      ChartImportState.cancelled => 'Import cancelled. Tap to see it.',
      _ => null,
    };
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final text = theme.textTheme;
    final sizes = DhruvaSizes.of(context);
    final warning = theme.extension<DhruvaColors>()?.warning;
    final side = EdgeInsets.symmetric(horizontal: sizes.pagePad + 8);
    final downloads = _deps.downloads;
    final charts = _sets.any((s) => s.charts.isNotEmpty);
    final importLine = _importLine();
    final rows = _sets.isNotEmpty || _noAccess.isNotEmpty;
    final s52 = _s52;
    final buttonSize = Size(sizes.buttonMinWidth, sizes.button);

    return DhruvaPage(
      key: const Key('chartSettingsPage'),
      api: _api,
      title: 'Charts',
      actions: [
        if (rows)
          SizedBox(
            width: sizes.button,
            height: sizes.button,
            child: PopupMenuButton<void>(
              key: const Key('chartsMenu'),
              tooltip: 'More',
              padding: EdgeInsets.zero,
              icon: const Icon(Icons.more_horiz),
              itemBuilder: (_) => [
                PopupMenuItem<void>(
                  key: const Key('reloadItem'),
                  height: sizes.button,
                  enabled: _reading == 0,
                  onTap: _reload,
                  child: const Text('Reload'),
                ),
              ],
            ),
          ),
      ],
      child: SingleChildScrollView(
        padding: EdgeInsets.only(bottom: sizes.pagePad),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (_loaded && !charts)
              Padding(
                padding: side.add(EdgeInsets.only(top: sizes.gapSmall)),
                child: Text(
                  'No charts yet. You see only a rough world map, not for '
                  'sailing by.',
                  key: const Key('noChartsText'),
                  style: text.bodyLarge,
                ),
              ),
            Padding(
              padding: side.add(EdgeInsets.only(top: sizes.gap)),
              child: Row(
                children: [
                  if (downloads != null) ...[
                    Expanded(
                      child: MainButton(
                        key: const Key('getChartsButton'),
                        minimumSize: buttonSize,
                        onPressed: _getCharts,
                        label: const Text('Get charts'),
                      ),
                    ),
                    SizedBox(width: sizes.gap),
                  ],
                  Expanded(
                    child: OutlinedButton(
                      key: const Key('addFilesButton'),
                      style: OutlinedButton.styleFrom(minimumSize: buttonSize),
                      onPressed: _addFiles,
                      child: const Text('Add files'),
                    ),
                  ),
                ],
              ),
            ),
            if (_error != null)
              Padding(
                padding: side,
                child: settingsNotice(
                  theme,
                  _error!,
                  key: const Key('folderError'),
                ),
              ),
            if (downloads != null)
              for (final job in downloads.jobs)
                if (job.phase != JobPhaseDto.done)
                  JobCard(
                    key: ValueKey('card_${job.id}'),
                    job: job,
                    controller: downloads,
                    metered: _metered,
                    onTap: () => unawaited(
                      openJobPage(
                        context,
                        api: _api,
                        downloads: downloads,
                        network: _network,
                        job: job,
                        mode: _deps.mode,
                        onShowOnChart: _deps.onShowOnChart,
                      ),
                    ),
                  ),
            if (importLine != null)
              InkWell(
                key: const Key('importProgressLine'),
                onTap: () => _open(
                  () => ChartImportProgressScreen(
                    api: _api,
                    controller: _deps.chartImport!,
                  ),
                ),
                child: ConstrainedBox(
                  constraints: BoxConstraints(minHeight: sizes.tile),
                  child: Padding(
                    padding: side,
                    child: Align(
                      alignment: Alignment.centerLeft,
                      child: Text(importLine, style: text.titleMedium),
                    ),
                  ),
                ),
              ),
            if (_reading > 0)
              Padding(
                padding: side.add(EdgeInsets.only(top: sizes.gapSmall)),
                child: Text(
                  'Reading charts…',
                  key: const Key('readingCharts'),
                  style: text.bodyLarge,
                ),
              ),
            if (_problems > 0)
              SettingsRow(
                key: const Key('problemFilesRow'),
                leading: Icon(Icons.warning_amber, color: warning),
                title: _problems == 1
                    ? '1 problem file'
                    : '$_problems problem files',
                line: const Text('Your other charts work'),
                onTap: () => _open(() => ProblemFilesPage(deps: _deps)),
              ),
            if (rows) ...[
              UpdatesSection(
                // Keeps the answer when rows above or below come and go.
                key: const Key('updatesSection'),
                api: _api,
                downloads: downloads,
                network: _network,
              ),
              for (var i = 0; i < _sets.length; i++) _setRow(context, i),
              for (var i = 0; i < _noAccess.length; i++)
                ChartFolderRow(
                  key: Key('oldFolderRow$i'),
                  menuKey: Key('oldFolderMenu$i'),
                  title: 'No access to ${_noAccess[i]}',
                  actions: [
                    FolderAction(
                      key: Key('importOldFolder$i'),
                      label: 'Import',
                      onSelected: () => _startImport(
                        ImportFolder(
                          initialUri: oldFolderPickerUri(_noAccess[i]),
                        ),
                      ),
                    ),
                    FolderAction(
                      key: Key('removeOldFolder$i'),
                      label: 'Remove',
                      onSelected: () => _forgetFolder(_noAccess[i]),
                    ),
                  ],
                ),
            ],
            Padding(
              padding: side.add(EdgeInsets.only(top: sizes.sectionGap)),
              child: Text(
                'How they look',
                style: text.titleMedium?.copyWith(fontWeight: FontWeight.w800),
              ),
            ),
            SettingsRow(
              key: const Key('depthsRow'),
              title: 'Depths',
              line: s52 == null
                  ? null
                  : _lostDepths
                  ? Text(
                      'Back to the defaults. Check them.',
                      style: TextStyle(color: warning),
                    )
                  : Text(depthsLine(s52)),
              onTap: () => _open(() => DepthsPage(deps: _deps)),
            ),
            SettingsRow(
              key: const Key('detailRow'),
              title: 'Detail',
              line: s52 == null
                  ? null
                  : Text(
                      detailLine(s52.category),
                      style: s52.category == DisplayCategoryDto.base
                          ? TextStyle(color: warning)
                          : null,
                    ),
              onTap: () => _open(() => DetailPage(deps: _deps)),
            ),
            if (charts)
              SettingsRow(
                key: const Key('chartGroupsButton'),
                title: 'Groups',
                line: Text(_groups.isEmpty ? 'None yet' : _groups.join(', ')),
                onTap: () => _open(() => ChartGroupsScreen(api: _api)),
              ),
          ],
        ),
      ),
    );
  }

  /// "5 charts, 1 hidden · Official, NOAA".
  Widget _setRow(BuildContext context, int i) {
    final set = _sets[i];
    final warning = Theme.of(context).extension<DhruvaColors>()?.warning;
    final n = set.charts.length;
    // Two folders of one name are told apart by their paths.
    final twin = _sets.any((s) => s != set && s.name == set.name);
    return SettingsRow(
      key: Key('setRow$i'),
      title: set.name,
      line: Text.rich(
        TextSpan(
          children: [
            TextSpan(text: n == 1 ? '1 chart' : '$n charts'),
            if (set.hidden > 0)
              TextSpan(
                text: ', ${set.hidden} hidden',
                style: TextStyle(color: warning),
              ),
            TextSpan(text: ' · ${set.from}'),
            if (twin) TextSpan(text: '\n${set.path}'),
          ],
        ),
      ),
      onTap: () => _open(() => ChartFolderPage(deps: _deps, path: set.path)),
    );
  }
}
