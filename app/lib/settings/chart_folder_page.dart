// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../downloads/downloads_controller.dart' show chartsBox;
import '../engine/engine_api.dart';
import '../layout/places.dart';
import '../theme.dart';
import '../widgets/chart_names.dart';
import '../widgets/dhruva_page.dart';
import 'chart_dirs.dart';
import 'chart_import_controller.dart';
import 'chart_import_screen.dart';
import 'chart_set.dart';
import 'old_charts.dart';
import 'problem_files_page.dart';
import 'rename_dialog.dart';
import 'settings_deps.dart';
import 'settings_widgets.dart';

/// More charts than this get a search field.
const _searchOver = 12;

/// One folder of charts: where it is from, Show, Import again, Rename and
/// Remove, and the list of its charts. Hiding is done in "Charts on screen".
/// It closes itself when the folder is gone.
class ChartFolderPage extends StatefulWidget {
  const ChartFolderPage({super.key, required this.deps, required this.path});

  final SettingsDeps deps;
  final String path;

  @override
  State<ChartFolderPage> createState() => _ChartFolderPageState();
}

class _ChartFolderPageState extends State<ChartFolderPage> {
  SettingsDeps get _deps => widget.deps;
  EngineApi get _api => _deps.api;
  late final String _path = normPath(widget.path);

  List<LibrarySetDto> _library = const [];
  List<SourceDto> _sources = const [];
  ChartSet? _set;
  bool _twin = false;
  String _query = '';

  /// The charts' places by path; null until the engine has answered.
  Map<String, String>? _places;
  String? _error;
  bool _removing = false;
  bool _oldDetails = false;
  bool _closed = false;

  /// Bumped by every [_load]; a load that finishes late is dropped.
  int _gen = 0;
  StreamSubscription<EngineEventDto>? _sub;

  @override
  void initState() {
    super.initState();
    // Subscribe first, then read (as the chart screen does).
    _sub = _api.events().listen((e) {
      if (e.kind == EngineEventKind.chartsChanged) unawaited(_load());
    });
    unawaited(_load());
  }

  @override
  void dispose() {
    _sub?.cancel();
    super.dispose();
  }

  Future<void> _load() async {
    final gen = ++_gen;
    try {
      final library = await _api.librarySets();
      // Only a download needs the source list, for who made it.
      var sources = _sources;
      if (sources.isEmpty &&
          library.any(
            (s) => s.source?.startsWith(downloadSourcePrefix) ?? false,
          )) {
        try {
          sources = await _api.chartSources();
        } on BridgeError {
          // The page works without the publisher's name.
        }
      }
      if (!mounted || gen != _gen) return;
      _library = library;
      _sources = sources;
      _read();
      unawaited(_loadPlaces(gen));
    } catch (e) {
      if (mounted && gen == _gen) {
        setState(() => _error = failedText('Could not read the charts', e));
      }
    }
  }

  /// Apart from [_load]: the page does not wait for places.
  Future<void> _loadPlaces(int gen) async {
    var places = const <String, String>{};
    try {
      places = await _api.chartPlaces(_path);
    } on BridgeError catch (e) {
      debugPrint('Could not find the charts\' places: $e');
    }
    if (mounted && gen == _gen) setState(() => _places = places);
  }

  /// The row of [c]. Until the places are known the code stands for one, so
  /// the line under it, and so the row's height, is already as it will be.
  ({String title, String? code}) _title(ChartInfoDto c) {
    final places = _places;
    return chartTitle(c, places == null ? chartCode(c) : places[c.path]);
  }

  void _read() {
    final all = chartSetsOf(
      _api,
      sets: _library,
      sources: _sources,
      withHidden: false,
    );
    final set = all.where((s) => s.path == _path).firstOrNull;
    if (set == null) {
      _close();
      return;
    }
    setState(() {
      _set = set;
      _twin = all.any((s) => s.path != _path && s.name == set.name);
    });
  }

  void _close() {
    final route = ModalRoute.of(context);
    if (_closed || route == null || route.isFirst) return;
    _closed = true;
    // A dialog or a later page may be above: take out this one only.
    if (route.isCurrent) {
      Navigator.of(context).pop();
    } else {
      Navigator.of(context).removeRoute(route);
    }
  }

  /// Runs an engine call and shows why it failed; the page shows what the
  /// engine has either way.
  Future<void> _try(Future<void> Function() call) async {
    try {
      await call();
      if (mounted) setState(() => _error = null);
    } catch (e) {
      if (mounted) setState(() => _error = errorText(e));
    }
    if (mounted) await _load();
  }

  Future<void> _rename(ChartSet set) async {
    final name = await askFolderName(context, set.name);
    if (name == null || !mounted) return;
    await _try(() => _api.renameChartFolder(set.path, name));
  }

  Future<void> _remove(ChartSet set) async {
    final n = set.charts.length;
    final charts = n == 1 ? '1 chart' : '$n charts';
    final String body;
    if (!set.isLibrary) {
      body = 'Removes $charts from Dhruva. The files stay where they are.';
    } else if (set.sourceId != null) {
      final size = formatBytes(set.bytes!.toInt());
      body = 'Frees $size. You can download it again.';
    } else {
      final removes =
          'Removes $charts and frees ${formatBytes(set.bytes!.toInt())}.';
      body = set.library!.source != null
          ? '$removes Your originals stay.'
          : '$removes The files in this folder are deleted.';
    }
    final ok = await confirmDelete(
      context,
      title: 'Remove ${set.name}?',
      body: body,
      confirmLabel: 'Remove',
    );
    if (!ok || !mounted) return;
    setState(() => _removing = true);
    await _try(() async {
      if (set.isLibrary) {
        await _api.removeLibrarySet(set.library!.path);
      } else {
        await changeChartDirs(
          _api,
          _deps.platform.isAndroid ? _deps.chartImport?.platform : null,
          (dirs) => [
            for (final d in dirs)
              if (normPath(d) != set.path) d,
          ],
        );
      }
    });
    if (mounted) setState(() => _removing = false);
  }

  Future<void> _importAgain(LibrarySetDto set) async {
    await openPlace<void>(
      context,
      (_) => ChartImportCheckScreen(
        api: _api,
        controller: _deps.chartImport!,
        request: UpdateSet(set),
        onProblemFiles: () => unawaited(
          openPlace<void>(context, (_) => ProblemFilesPage(deps: _deps)),
        ),
      ),
    );
    if (mounted) await _load();
  }

  @override
  Widget build(BuildContext context) {
    final set = _set;
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    return DhruvaPage(
      key: const Key('chartFolderPage'),
      api: _api,
      title: set?.name ?? _api.chartFolderName(_path),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(
            child: set == null ? const SizedBox.shrink() : _body(context, set),
          ),
          if (_error != null)
            ConstrainedBox(
              constraints: BoxConstraints(
                maxHeight: MediaQuery.sizeOf(context).height / 4,
              ),
              child: SingleChildScrollView(
                padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
                child: settingsNotice(
                  theme,
                  _error!,
                  key: const Key('folderError'),
                ),
              ),
            ),
        ],
      ),
    );
  }

  Widget _body(BuildContext context, ChartSet set) {
    final sizes = DhruvaSizes.of(context);
    final text = Theme.of(context).textTheme;
    final many = set.charts.length > _searchOver;
    final query = many ? _query.trim().toLowerCase() : '';
    final shown = query.isEmpty
        ? set.charts
        : [
            for (final c in set.charts)
              if ('${c.name}\n${chartCode(c)}\n${_places?[c.path] ?? ''}'
                  .toLowerCase()
                  .contains(query))
                c,
          ];
    final side = EdgeInsets.symmetric(horizontal: sizes.pagePad);
    final n = set.charts.length;
    return CustomScrollView(
      slivers: [
        SliverPadding(
          padding: side,
          sliver: SliverList.list(
            children: [
              SizedBox(height: sizes.gapSmall),
              Text(
                set.bytes == null
                    ? set.from
                    : '${set.from} · ${formatBytes(set.bytes!.toInt())}',
                key: const Key('folderSource'),
                style: sizes.rowDetail(text),
              ),
              if (_twin)
                Text(
                  set.path,
                  key: const Key('folderPath'),
                  style: sizes.rowDetail(text),
                ),
              if (set.cancelled.isNotEmpty) ..._oldCharts(context, set),
              SizedBox(height: sizes.gap),
              _actions(context, set),
              SizedBox(height: sizes.sectionGap),
              Text(
                n == 1 ? '1 chart' : '$n charts',
                style: sizes.sectionTitle(text),
              ),
              if (many)
                Padding(
                  padding: EdgeInsets.only(top: sizes.gap),
                  child: TextField(
                    key: const Key('chartSearch'),
                    decoration: const InputDecoration(
                      labelText: 'Search by name or code',
                      prefixIcon: Icon(Icons.search),
                      border: OutlineInputBorder(),
                    ),
                    onChanged: (v) => setState(() => _query = v),
                  ),
                ),
              if (query.isNotEmpty && shown.isEmpty)
                Padding(
                  padding: EdgeInsets.only(top: sizes.gap),
                  child: Text(
                    'No chart by that name.',
                    style: sizes.rowDetail(text),
                  ),
                ),
            ],
          ),
        ),
        SliverPadding(
          padding: side.add(EdgeInsets.only(bottom: sizes.pagePad)),
          sliver: SliverList.builder(
            itemCount: shown.length,
            itemBuilder: (context, i) {
              final c = shown[i];
              final (:title, :code) = _title(c);
              return ListTile(
                key: Key('chart_${c.path}'),
                contentPadding: EdgeInsets.zero,
                title: Text(title, style: sizes.rowTitle(text)),
                subtitle: Text(_detail(c, code), style: sizes.rowDetail(text)),
              );
            },
          ),
        ),
      ],
    );
  }

  /// The cancelled cells left out, their names behind Details.
  List<Widget> _oldCharts(BuildContext context, ChartSet set) {
    final sizes = DhruvaSizes.of(context);
    final text = Theme.of(context).textTheme;
    return [
      SizedBox(height: sizes.gapSmall),
      Text(
        oldChartsLine(set.cancelled.length),
        key: const Key('oldCharts'),
        style: sizes.rowDetail(text),
      ),
      Align(
        alignment: Alignment.centerLeft,
        child: TextButton.icon(
          key: const Key('oldChartsDetails'),
          style: TextButton.styleFrom(
            // Level with the lines above and below.
            padding: EdgeInsets.zero,
            minimumSize: Size(sizes.button, sizes.button),
          ),
          onPressed: () => setState(() => _oldDetails = !_oldDetails),
          icon: Icon(_oldDetails ? Icons.expand_less : Icons.expand_more),
          iconAlignment: IconAlignment.end,
          label: const Text('Details'),
        ),
      ),
      if (_oldDetails)
        Text(set.cancelled.join(', '), style: sizes.rowDetail(text)),
    ];
  }

  Widget _actions(BuildContext context, ChartSet set) {
    final sizes = DhruvaSizes.of(context);
    final style = TextButton.styleFrom(
      minimumSize: Size(sizes.button, sizes.button),
    );
    final library = set.library;
    final importAgain =
        _deps.platform.isAndroid &&
        _deps.chartImport != null &&
        library?.source != null &&
        set.sourceId == null;
    final listed = _api.chartDirs().any((d) => normPath(d) == set.path);
    final box = chartsBox(set.charts, set.path);
    final show = _deps.onShowFolder;
    return Wrap(
      spacing: sizes.gap,
      runSpacing: sizes.gapSmall,
      children: [
        if (show != null && box != null)
          settingsSmallButton(
            context,
            key: const Key('showSet'),
            label: 'Show',
            onPressed: () => show(box, set.path),
          ),
        if (importAgain)
          TextButton(
            key: const Key('importAgain'),
            style: style,
            onPressed: _removing ? null : () => _importAgain(library!),
            child: const Text('Import again'),
          ),
        TextButton(
          key: const Key('renameSet'),
          style: style,
          onPressed: _removing ? null : () => _rename(set),
          child: const Text('Rename'),
        ),
        // Files loose in the Charts folder are neither: nothing to remove.
        if (set.isLibrary || listed)
          TextButton(
            key: const Key('removeSet'),
            style: style,
            onPressed: _removing ? null : () => _remove(set),
            child: const Text('Remove'),
          ),
      ],
    );
  }
}

/// The small line under a chart: its code first, when the title is not the
/// code, then [_line], which keeps together when the line wraps.
String _detail(ChartInfoDto c, String? code) =>
    code == null ? _line(c) : '$code · ${_line(c).replaceAll(' ', '\u00a0')}';

/// The line under a chart's name: what kind of chart and its scale.
String _line(ChartInfoDto c) {
  if (c.kind == ChartKindDto.cm93) {
    // CM93 is many scales in one set, so it has none to show.
    final n = c.adjustedAreas;
    return n <= 0
        ? 'CM93 (not official)'
        : 'CM93 (not official) · $n ${n == 1 ? 'area' : 'areas'} adjusted';
  }
  final kind = switch (c.scale) {
    <= 4000 => 'Berthing',
    <= 22000 => 'Harbour',
    <= 90000 => 'Approach',
    <= 350000 => 'Coastal',
    <= 1500000 => 'General',
    _ => 'Overview',
  };
  final scale = '${c.scale}'.replaceAll(RegExp(r'\B(?=(\d{3})+$)'), ',');
  return '$kind · 1:$scale';
}
