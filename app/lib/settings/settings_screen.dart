// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../anchor/anchor_sheet.dart' show anchorNotHereText, boatGpsQuestion;
import '../anchor/anchor_watch.dart';
import '../downloads/downloads_controller.dart';
import '../downloads/get_charts_screen.dart';
import '../downloads/network_state.dart';
import '../downloads/updates_list.dart';
import '../engine/engine_api.dart';
import '../theme.dart';
import '../tides/tide_prefs.dart';
import '../tides/tide_settings_screen.dart';
import '../widgets/app_text.dart';
import '../widgets/dhruva_page.dart';
import 'chart_groups_screen.dart';
import 'chart_import_controller.dart';
import 'chart_import_screen.dart';
import 'charts_list_screen.dart';
import 'magnetic_section.dart';
import 'settings_platform.dart';
import 'ui_prefs.dart';
import 'vector_settings_section.dart';

const appName = 'Dhruva: Marine Navigator';
const licenceLine = 'Free software under the GNU GPL v3 or later';

/// The record source of a chart set a download made.
const downloadSourcePrefix = 'download:';

const boatGpsOffWhileArmed =
    'The anchor alarm is on. Turning this off will set off the GPS lost '
    'alarm. Turn off?';
const simulatorWhileArmed =
    'The anchor alarm is on. It will keep using the real GPS once it has '
    'a fix.';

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

/// Chart folders, chart groups, chart detail, the chart list, Boat GPS,
/// simulator, colour mode and About.
class SettingsScreen extends StatefulWidget {
  const SettingsScreen({
    super.key,
    required this.api,
    required this.watch,
    required this.mode,
    required this.onModeChanged,
    required this.size,
    required this.onSizeChanged,
    this.bearings,
    this.onBearingsChanged,
    required this.mapCentre,
    this.platform,
    this.tidePrefs,
    this.chartImport,
    this.downloads,
    this.network,
    this.onShowOnChart,
  });

  final EngineApi api;
  final AnchorWatch watch;

  /// The colour mode now; the app sets the theme from it.
  final ValueListenable<ColourModeDto> mode;
  final ValueChanged<ColourModeDto> onModeChanged;

  /// The Size choice now; the app sets the theme from it.
  final ValueListenable<UiSize> size;
  final ValueChanged<UiSize> onSizeChanged;

  /// The Bearings choice now (True, Magnetic or Both); the app keeps it.
  /// Without it the section keeps its own, for a screen shown alone.
  final ValueListenable<BearingMode>? bearings;
  final ValueChanged<BearingMode>? onBearingsChanged;

  /// Where the simulator starts: the centre of the chart.
  final LatLng Function() mapCentre;
  final SettingsPlatform? platform;

  /// The tide height unit and time zone; the Tide data page edits them.
  final TidePrefsController? tidePrefs;

  /// The app's one chart import (Android); null elsewhere.
  final ChartImportController? chartImport;

  /// Get charts: the downloads and the network. No "Get charts" button
  /// without [downloads].
  final DownloadsController? downloads;
  final NetworkState? network;

  /// Move the chart to a pack's area (Get charts' "Show on chart").
  final void Function(PackBoxDto area)? onShowOnChart;

  @override
  State<SettingsScreen> createState() => _SettingsScreenState();
}

class _SettingsScreenState extends State<SettingsScreen> {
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

  bool _boat = false;
  String? _boatError;

  final _speed = TextEditingController(text: '5');
  final _course = TextEditingController(text: '0');
  String? _simError;

  final _ownBearings = ValueNotifier(BearingMode.trueOnly);

  late final Future<String> _version = _platform.version();

  EngineApi get _api => widget.api;
  late final SettingsPlatform _platform =
      widget.platform ?? DefaultSettingsPlatform();
  int _chartCount = 0;
  StreamSubscription<EngineEventDto>? _sub;

  /// Android: the imported sets, and where a USB copy goes.
  List<LibrarySetDto> _sets = const [];

  /// Source id to its publisher, for the sets a download made.
  Map<String, String> _sourceNames = const {};
  String? _libraryDir;
  ChartImportState? _lastImportState;

  /// Android: the Charts folder and imports instead of "Add folder".
  bool get _android => _platform.isAndroid && widget.chartImport != null;

  /// The sets in the app's Charts folder are listed on Android, and on
  /// Linux too once downloads can fill it.
  bool get _listsSets => _android || widget.downloads != null;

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
    final running = _api.simConfig;
    if (running != null) {
      _speed.text = _fmt(running.sogKn);
      _course.text = _fmt(running.cogDeg);
    }
    try {
      _detail = _api.chartDetail().clamp(-5, 5);
    } catch (e) {
      _detailError = errorText(e);
    }
    try {
      _boat = _api.boatGps() ?? false;
    } on BridgeError {
      _boat = false;
    }
    if (_android) {
      final c = widget.chartImport!;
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
    final now = widget.chartImport!.state;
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
      final dirs = await widget.chartImport!.platform.libraryDirs();
      if (mounted && dirs.isNotEmpty) setState(() => _libraryDir = dirs.first);
    } catch (e) {
      debugPrint('Dhruva: no Charts folder: $e');
    }
  }

  int _countCharts() =>
      _api.charts().where((c) => c.kind != ChartKindDto.basemap).length;

  String _fmt(double v) => v == v.roundToDouble() ? '${v.round()}' : '$v';

  @override
  void dispose() {
    _sub?.cancel();
    if (_android) widget.chartImport!.removeListener(_importChanged);
    _ownBearings.dispose();
    _pathController.dispose();
    _speed.dispose();
    _course.dispose();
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
                controller: widget.chartImport!,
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
          ChartImportProgressScreen(api: _api, controller: widget.chartImport!),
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

  // ---- Boat GPS ----

  Future<void> _setBoat(bool on) async {
    setState(() => _boatError = null);
    if (!on && widget.watch.armed) {
      final ok = await _confirm(
        title: 'Turn off Boat GPS?',
        body: boatGpsOffWhileArmed,
        okLabel: 'Turn off',
      );
      if (!ok || !mounted) return;
    }
    try {
      _api.setBoatGps(on);
      setState(() => _boat = on);
    } on BridgeError catch (e) {
      setState(() => _boatError = _say(e));
    }
  }

  // ---- Simulator ----

  double? _number(String text) =>
      double.tryParse(text.trim().replaceAll(',', '.'));

  Future<void> _setSimulator(bool on) async {
    setState(() => _simError = null);
    if (!on) {
      _try(() => _api.setSimulator(null));
      return;
    }
    final speed = _number(_speed.text);
    final course = _number(_course.text);
    if (speed == null || speed < 0 || speed > 99) {
      setState(() => _simError = 'Speed must be 0 to 99 knots.');
      return;
    }
    if (course == null || course < 0 || course > 360) {
      setState(() => _simError = 'Course must be 0 to 360 degrees.');
      return;
    }
    if (widget.watch.armed) {
      final ok = await _confirm(
        title: 'Start the simulator?',
        body: simulatorWhileArmed,
        okLabel: 'Start',
      );
      if (!ok || !mounted) return;
    }
    final at = widget.mapCentre();
    _try(
      () => _api.setSimulator(
        SimConfigDto(
          start: LatLonDto(lat: at.latitude, lon: at.longitude),
          sogKn: speed,
          cogDeg: course % 360,
        ),
      ),
    );
  }

  void _try(void Function() action) {
    try {
      action();
    } on BridgeError catch (e) {
      setState(() => _simError = _say(e));
    }
  }

  // ---- Shared ----

  Future<bool> _confirm({
    required String title,
    required String body,
    required String okLabel,
    Key okKey = const Key('confirmOk'),
  }) async {
    final ok = await showDialog<bool>(
      context: context,
      builder: (dialog) => AlertDialog(
        title: Text(title),
        content: Text(body),
        actions: [
          TextButton(
            key: const Key('confirmCancel'),
            style: TextButton.styleFrom(
              minimumSize: DhruvaSizes.of(dialog).dialogButton,
            ),
            onPressed: () => Navigator.of(dialog).pop(false),
            child: const Text('Cancel'),
          ),
          TextButton(
            key: okKey,
            style: TextButton.styleFrom(
              minimumSize: DhruvaSizes.of(dialog).dialogButton,
            ),
            onPressed: () => Navigator.of(dialog).pop(true),
            child: Text(okLabel),
          ),
        ],
      ),
    );
    return ok ?? false;
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final heading = theme.textTheme.headlineSmall?.copyWith(
      fontWeight: FontWeight.w800,
    );
    return DhruvaPage(
      api: _api,
      title: 'Settings',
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
          Text('Boat GPS', style: heading),
          const SizedBox(height: 8),
          if (widget.watch.allowedHere)
            _switchRow(
              theme,
              switchKey: const Key('boatGpsSwitch'),
              title: 'This device is the boat GPS',
              subtitle: boatGpsQuestion,
              value: _boat,
              onChanged: _setBoat,
            )
          else
            Text(
              anchorNotHereText,
              key: const Key('anchorNotHere'),
              style: theme.textTheme.titleMedium,
            ),
          if (_boatError != null) _notice(theme, _boatError!),
          const SizedBox(height: 32),
          Text('Simulator', style: heading),
          const SizedBox(height: 8),
          ..._simulator(theme),
          const SizedBox(height: 32),
          Text('Colour mode', style: heading),
          const SizedBox(height: 8),
          _modes(),
          const SizedBox(height: 32),
          Text('Size', style: heading),
          const SizedBox(height: 8),
          _sizes(),
          const SizedBox(height: 32),
          MagneticSection(
            api: _api,
            platform: _platform,
            bearings: widget.bearings ?? _ownBearings,
            onBearingsChanged:
                widget.onBearingsChanged ?? (b) => _ownBearings.value = b,
          ),
          const SizedBox(height: 32),
          Text('Vector charts', style: heading),
          const SizedBox(height: 8),
          VectorSettingsSection(api: _api),
          const SizedBox(height: 32),
          Text('Tide data', style: heading),
          const SizedBox(height: 8),
          _pageButton(
            key: const Key('tideDataTile'),
            icon: Icons.waves,
            label: 'Tide data sets and units',
            onPressed: () => _open(
              () => TideSettingsScreen(
                api: _api,
                prefs: widget.tidePrefs ?? TidePrefsController(),
                platform: _platform,
              ),
            ),
          ),
          const SizedBox(height: 32),
          Text('About', key: const Key('aboutSection'), style: heading),
          const SizedBox(height: 8),
          ..._about(theme),
        ],
      ),
    );
  }

  Widget _notice(ThemeData theme, String text, {Key? key}) => Container(
    key: key,
    margin: const EdgeInsets.symmetric(vertical: 8),
    padding: const EdgeInsets.all(16),
    decoration: BoxDecoration(
      border: Border.all(color: theme.colorScheme.primary, width: 3),
      borderRadius: BorderRadius.circular(8),
    ),
    child: Text(text, style: theme.textTheme.titleMedium),
  );

  Widget _switchRow(
    ThemeData theme, {
    required Key switchKey,
    required String title,
    String? subtitle,
    required bool value,
    required ValueChanged<bool>? onChanged,
  }) => InkWell(
    onTap: onChanged == null ? null : () => onChanged(!value),
    child: ConstrainedBox(
      constraints: BoxConstraints(minHeight: DhruvaSizes.of(context).tile),
      child: Row(
        children: [
          Expanded(
            child: Padding(
              padding: const EdgeInsets.symmetric(vertical: 8),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(title, style: theme.textTheme.titleLarge),
                  if (subtitle != null)
                    Text(subtitle, style: theme.textTheme.bodyLarge),
                ],
              ),
            ),
          ),
          const SizedBox(width: 16),
          Switch(key: switchKey, value: value, onChanged: onChanged),
        ],
      ),
    ),
  );

  List<Widget> _folders(ThemeData theme) {
    return [
      if (widget.downloads != null) ...[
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
      downloads: widget.downloads!,
      network: widget.network ?? const DefaultNetworkState(),
      mode: widget.mode,
      centre: widget.mapCentre(),
      onShowOnChart: widget.onShowOnChart,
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
    if (downloaded && widget.downloads == null) return null;
    // Linux has no folder import to repeat: only a download updates.
    if (!downloaded && !_android) return null;
    return _smallButton(
      key: Key('updateSet$i'),
      label: 'Update',
      onPressed: downloaded
          ? () => openUpdates(
              context,
              api: _api,
              downloads: widget.downloads!,
              network: widget.network ?? const DefaultNetworkState(),
            )
          : () => _startImport(UpdateSet(set)),
    );
  }

  Widget _smallButton({
    required Key key,
    required String label,
    required VoidCallback? onPressed,
    bool filled = false,
  }) {
    final size = DhruvaSizes.of(context);
    final style = ButtonStyle(
      minimumSize: WidgetStatePropertyAll(Size(size.button, size.button)),
    );
    return filled
        ? FilledButton(
            key: key,
            style: style,
            onPressed: onPressed,
            child: Text(label),
          )
        : OutlinedButton(
            key: key,
            style: style,
            onPressed: onPressed,
            child: Text(label),
          );
  }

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
    final c = widget.chartImport!;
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
          if (widget.downloads != null) _getChartsButton(),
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
  }) => SizedBox(
    height: DhruvaSizes.of(context).button,
    child: OutlinedButton.icon(
      key: key,
      onPressed: onPressed,
      icon: Icon(icon),
      label: Text(label),
    ),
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

  List<Widget> _simulator(ThemeData theme) => [
    ValueListenableBuilder<bool>(
      valueListenable: _api.simulating,
      builder: (context, on, _) => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _switchRow(
            theme,
            switchKey: const Key('simulatorSwitch'),
            title: 'Simulator',
            subtitle:
                'A pretend boat that starts at the centre of the chart. '
                'It is off again after the app restarts.',
            value: on,
            onChanged: _setSimulator,
          ),
          const SizedBox(height: 8),
          Row(
            children: [
              Expanded(
                child: TextField(
                  key: const Key('simSpeedField'),
                  controller: _speed,
                  enabled: !on,
                  keyboardType: const TextInputType.numberWithOptions(
                    decimal: true,
                  ),
                  style: theme.textTheme.titleLarge,
                  decoration: const InputDecoration(
                    labelText: 'Speed (kn)',
                    border: OutlineInputBorder(),
                  ),
                ),
              ),
              const SizedBox(width: 16),
              Expanded(
                child: TextField(
                  key: const Key('simCourseField'),
                  controller: _course,
                  enabled: !on,
                  keyboardType: const TextInputType.numberWithOptions(
                    decimal: true,
                  ),
                  style: theme.textTheme.titleLarge,
                  decoration: const InputDecoration(
                    labelText: 'Course (°)',
                    border: OutlineInputBorder(),
                  ),
                ),
              ),
            ],
          ),
          if (_simError != null)
            _notice(theme, _simError!, key: const Key('simError')),
        ],
      ),
    ),
  ];

  Widget _modes() => _choice(
    listenable: widget.mode,
    values: ColourModeDto.values,
    keyPrefix: 'mode',
    name: _modeName,
    onChanged: widget.onModeChanged,
  );

  Widget _sizes() => _choice(
    listenable: widget.size,
    values: UiSize.values,
    keyPrefix: 'size',
    name: _sizeName,
    onChanged: widget.onSizeChanged,
  );

  /// One button per value; the current one filled.
  Widget _choice<T extends Enum>({
    required ValueListenable<T> listenable,
    required List<T> values,
    required String keyPrefix,
    required String Function(T) name,
    required ValueChanged<T> onChanged,
  }) => ValueListenableBuilder<T>(
    valueListenable: listenable,
    builder: (context, current, _) => Row(
      children: [
        for (final v in values) ...[
          if (v != values.first) const SizedBox(width: 12),
          Expanded(
            child: SizedBox(
              height: DhruvaSizes.of(context).button,
              child: v == current
                  ? FilledButton(
                      key: Key('${keyPrefix}_${v.name}'),
                      onPressed: () => onChanged(v),
                      // Shrinks to fit a narrow phone, never wraps or clips.
                      child: FittedBox(
                        fit: BoxFit.scaleDown,
                        child: Text(name(v), maxLines: 1),
                      ),
                    )
                  : OutlinedButton(
                      key: Key('${keyPrefix}_${v.name}'),
                      onPressed: () => onChanged(v),
                      // Shrinks to fit a narrow phone, never wraps or clips.
                      child: FittedBox(
                        fit: BoxFit.scaleDown,
                        child: Text(name(v), maxLines: 1),
                      ),
                    ),
            ),
          ),
        ],
      ],
    ),
  );

  String _sizeName(UiSize s) => switch (s) {
    UiSize.auto => switch (resolveUiSize(s, defaultTargetPlatform)) {
      UiDensity.comfortable => 'Auto (Comfortable)',
      UiDensity.compact => 'Auto (Compact)',
    },
    UiSize.comfortable => 'Comfortable',
    UiSize.compact => 'Compact',
  };

  String _modeName(ColourModeDto m) => switch (m) {
    ColourModeDto.day => 'Day',
    ColourModeDto.dusk => 'Dusk',
    ColourModeDto.night => 'Night',
  };

  List<Widget> _about(ThemeData theme) => [
    Text(appName, style: theme.textTheme.titleLarge),
    FutureBuilder<String>(
      future: _version,
      builder: (context, snap) => Text(
        snap.hasData ? 'Version ${snap.data}' : '',
        style: theme.textTheme.bodyLarge,
      ),
    ),
    const SizedBox(height: 8),
    Text(licenceLine, style: theme.textTheme.bodyLarge),
    const SizedBox(height: 16),
    Container(
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        border: Border.all(color: theme.colorScheme.primary, width: 3),
        borderRadius: BorderRadius.circular(8),
      ),
      child: Text(
        notForNavigation,
        style: theme.textTheme.headlineSmall?.copyWith(
          fontWeight: FontWeight.w900,
        ),
      ),
    ),
    const SizedBox(height: 24),
  ];
}
