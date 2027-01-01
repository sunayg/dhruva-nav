// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../downloads/download_screen.dart' show openJobPage;
import '../downloads/downloads_list.dart';
import '../downloads/get_charts_screen.dart';
import '../downloads/network_state.dart';
import '../downloads/pack_credit.dart';
import '../engine/engine_api.dart';
import '../layout/places.dart';
import '../theme.dart';
import '../widgets/app_text.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/quiet_row.dart' show MainButton;
import 'add_files_dialog.dart';
import 'chart_dirs.dart';
import 'chart_folder_page.dart';
import 'chart_folder_row.dart';
import 'chart_import_controller.dart';
import 'chart_import_screen.dart';
import 'chart_set.dart';
import 'problem_files_page.dart';
import 'settings_deps.dart';
import 'settings_platform.dart';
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

/// Settings › My charts: get or add charts, what is on the device and what is
/// wrong with it, and the chart credits. Opening it reads the chart folders
/// once, so a file copied in by USB shows up.
class MyChartsPage extends StatefulWidget {
  const MyChartsPage({super.key, required this.deps, this.addFiles = false});

  /// Open "Add files" as the page comes (from the chart's first start card).
  final bool addFiles;

  final SettingsDeps deps;

  @override
  State<MyChartsPage> createState() => _MyChartsPageState();
}

class _MyChartsPageState extends State<MyChartsPage> {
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
  int _problems = 0;

  /// The installed packs' credit lines. The chart only shows them for a
  /// moment, so they are kept here to be found.
  List<String> _credits = const [];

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
      // What the data file holds may be lost, or open later.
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
    }
    final dir = _android ? _loadLibraryDir() : null;
    final ask = widget.addFiles;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      unawaited(_scanOnOpening());
      if (!ask) return;
      // The dialog names the Charts folder.
      unawaited(() async {
        await dir;
        if (mounted) await _addFiles();
      }());
    });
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
    var credits = _credits;
    String? failed;
    try {
      credits = PackCredits.listOf(await _api.installedPacks());
    } catch (e) {
      debugPrint('Could not read the chart credits: $e');
    }
    try {
      library = await _api.librarySets();
      // The source list is local: only read when a download made a set.
      if (library.any(
        (s) => s.source?.startsWith(downloadSourcePrefix) ?? false,
      )) {
        sources = await _api.chartSources();
      }
    } catch (e) {
      failed = failedText('Could not read the charts', e);
    }
    if (!mounted || gen != _gen) return;
    _library = library;
    _sources = sources;
    _credits = credits;
    setState(() {
      _loaded = true;
      if (failed != null) _error = failed;
      try {
        _read();
      } catch (e) {
        _error = failedText('Could not read the charts', e);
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
    List<String>? picked;
    if (what == AddFiles.typePath) {
      picked = await _typedPath(pickerMissing: false);
    } else {
      try {
        if (what == AddFiles.files) {
          picked = await _platform.pickChartFiles();
        } else {
          final folder = await _platform.pickDirectory();
          if (folder != null) picked = [folder];
        }
      } on PickerUnavailable {
        if (!mounted) return;
        picked = await _typedPath(pickerMissing: true);
      }
    }
    if (!mounted || picked == null) return;
    final paths = picked;
    if (paths.every(_api.chartDirs().contains)) {
      setState(() => _error = 'Already in the list');
      return;
    }
    // One scan for them all.
    await _changeDirs((dirs) => {...dirs, ...paths}.toList());
  }

  Future<List<String>?> _typedPath({required bool pickerMissing}) async {
    final path = await askFolderPath(context, pickerMissing: pickerMissing);
    return path == null ? null : [path];
  }

  Future<void> _startImport(ChartImportRequest request) => _open(
    () => ChartImportCheckScreen(
      api: _api,
      controller: _deps.chartImport!,
      request: request,
      onProblemFiles: _openProblemFiles,
    ),
  );

  /// A saved v0.1.0 folder the app can no longer read: drop it from the
  /// saved list. Nothing is deleted on disk.
  Future<void> _forgetFolder(String dir) async {
    final ok = await confirmDelete(
      context,
      title: 'Remove chart folder?',
      body: 'Charts in "$dir" stop showing. The files are not deleted.',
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

  void _openProblemFiles() =>
      unawaited(_open(() => ProblemFilesPage(deps: _deps)));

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
    final side = EdgeInsets.symmetric(horizontal: sizes.pagePad);
    final downloads = _deps.downloads;
    final charts = _sets.any((s) => s.charts.isNotEmpty);
    final importLine = _importLine();
    final rows = _sets.isNotEmpty || _noAccess.isNotEmpty;
    final buttonSize = Size(sizes.buttonMinWidth, sizes.button);

    return DhruvaPage(
      key: const Key('myChartsPage'),
      api: _api,
      title: 'My charts',
      child: SingleChildScrollView(
        padding: EdgeInsets.only(bottom: sizes.pagePad),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (_loaded && !charts)
              Padding(
                padding: side.add(EdgeInsets.only(top: sizes.gapSmall)),
                child: Text(
                  'No charts yet. The world map is too rough to sail by.',
                  key: const Key('noChartsText'),
                  style: sizes.rowDetail(text),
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
                    onProblemFiles: _openProblemFiles,
                  ),
                ),
                child: ConstrainedBox(
                  constraints: BoxConstraints(minHeight: sizes.tile),
                  child: Padding(
                    padding: side,
                    child: Align(
                      alignment: Alignment.centerLeft,
                      child: Text(importLine, style: sizes.rowTitle(text)),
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
                  style: sizes.rowDetail(text),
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
                onTap: _openProblemFiles,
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
            if (_credits.isNotEmpty) _creditsBlock(context),
          ],
        ),
      ),
    );
  }

  /// The chart credits, every licence line of them.
  Widget _creditsBlock(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final text = Theme.of(context).textTheme;
    return Padding(
      key: const Key('chartCredits'),
      padding: EdgeInsets.fromLTRB(
        sizes.pagePad,
        sizes.sectionGap,
        sizes.pagePad,
        0,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text('Chart credits', style: sizes.sectionTitle(text)),
          for (final line in [
            ..._credits,
            if (_credits.any((c) => c.contains('OpenStreetMap')))
              osmLicenceNote,
            notForNavigation,
          ])
            Padding(
              padding: EdgeInsets.only(top: sizes.gapSmall),
              child: Text(line, style: sizes.rowDetail(text)),
            ),
        ],
      ),
    );
  }

  /// "5 charts, 1 hidden · Official, NOAA", or "5 charts · Hidden".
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
            if (set.hidden > 0 && set.hidden < n)
              TextSpan(
                text: ', ${set.hidden} hidden',
                style: TextStyle(color: warning),
              ),
            if (n > 0 && set.hidden >= n) ...[
              const TextSpan(text: ' · '),
              TextSpan(
                text: 'Hidden',
                style: TextStyle(color: warning),
              ),
            ] else
              TextSpan(text: ' · ${set.from}'),
            if (twin) TextSpan(text: '\n${set.path}'),
          ],
        ),
      ),
      onTap: () => _open(() => ChartFolderPage(deps: _deps, path: set.path)),
    );
  }
}
