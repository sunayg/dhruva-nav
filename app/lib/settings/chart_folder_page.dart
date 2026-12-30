// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../downloads/downloads_controller.dart' show chartsBox;
import '../engine/engine_api.dart';
import '../layout/places.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'chart_group_edit_screen.dart' show normPath;
import 'chart_import_controller.dart';
import 'chart_import_screen.dart';
import 'chart_set.dart';
import 'rename_dialog.dart';
import 'settings_deps.dart';
import 'settings_widgets.dart';

/// More charts than this get a search field.
const _searchOver = 12;

/// One folder of charts: where it is from, a switch for each chart, and
/// Show, Import again, Rename and Remove. It closes itself when the folder
/// is gone.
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
  Set<String> _hidden = const {};
  String _query = '';
  String? _error;
  bool _removing = false;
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
    } catch (e) {
      if (mounted && gen == _gen) {
        setState(() => _error = 'Could not read the charts: ${errorText(e)}');
      }
    }
  }

  void _read() {
    final all = chartSetsOf(_api, sets: _library, sources: _sources);
    final set = all.where((s) => s.path == _path).firstOrNull;
    if (set == null) {
      _close();
      return;
    }
    setState(() {
      _set = set;
      _twin = all.any((s) => s.path != _path && s.name == set.name);
      _hidden = {for (final p in _api.hiddenCharts()) normPath(p)};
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
    final leave = n == 1 ? '1 chart leaves' : '$n charts leave';
    final String after;
    if (!set.isLibrary) {
      after = 'The files stay where they are.';
    } else {
      final freed = '${formatBytes(set.bytes!.toInt())} is freed.';
      after = set.sourceId != null
          ? '$freed You can download them again.'
          : set.library!.source != null
          ? '$freed Your originals are not touched.'
          : '$freed The files in this folder are deleted.';
    }
    final ok = await confirmDelete(
      context,
      title: 'Remove ${set.name}?',
      body: '$leave the chart. $after',
      confirmLabel: 'Remove',
    );
    if (!ok || !mounted) return;
    setState(() => _removing = true);
    await _try(() async {
      if (set.isLibrary) {
        await _api.removeLibrarySet(set.library!.path);
      } else {
        await _refreshLibraryDirs();
        await _api.setChartDirs([
          for (final d in _api.chartDirs())
            if (normPath(d) != set.path) d,
        ]);
      }
    });
    if (mounted) setState(() => _removing = false);
  }

  /// Tell the engine which Charts folders the platform has now, so an SD
  /// card put back (or taken out) is seen by the scan. Never sent when the
  /// platform could not say: an empty list would mark the folders as out.
  Future<void> _refreshLibraryDirs() async {
    final import = _deps.chartImport;
    if (!_deps.platform.isAndroid || import == null) return;
    try {
      final dirs = await import.platform.libraryDirs();
      if (dirs.isNotEmpty) await _api.setLibraryDirs(dirs);
    } catch (e) {
      debugPrint('Dhruva: could not refresh the Charts folders: $e');
    }
  }

  Future<void> _importAgain(LibrarySetDto set) async {
    await openPlace<void>(
      context,
      (_) => ChartImportCheckScreen(
        api: _api,
        controller: _deps.chartImport!,
        request: UpdateSet(set),
      ),
    );
    if (mounted) await _load();
  }

  Future<void> _setShown(ChartInfoDto c, bool shown) =>
      _try(() => _api.setChartHidden(c.path, !shown));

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
              if (c.name.toLowerCase().contains(query)) c,
          ];
    final box = chartsBox(set.charts, set.path);
    final show = _deps.onShowOnChart;
    final side = EdgeInsets.symmetric(horizontal: sizes.pagePad + 8);
    // Under a long list the buttons would be thousands of rows away.
    final actions = Padding(
      padding: side.add(EdgeInsets.symmetric(vertical: sizes.gap)),
      child: _actions(context, set),
    );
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
                style: text.bodyLarge,
              ),
              if (_twin)
                Text(
                  set.path,
                  key: const Key('folderPath'),
                  style: text.bodyMedium,
                ),
              if (show != null && box != null)
                Padding(
                  padding: EdgeInsets.only(top: sizes.gap),
                  child: Align(
                    alignment: Alignment.centerLeft,
                    child: settingsSmallButton(
                      context,
                      key: const Key('showSet'),
                      label: 'Show',
                      onPressed: () => show(box),
                    ),
                  ),
                ),
            ],
          ),
        ),
        if (many) SliverToBoxAdapter(child: actions),
        SliverPadding(
          padding: side,
          sliver: SliverList.list(
            children: [
              SizedBox(height: sizes.sectionGap),
              Text(
                'Shown on the chart',
                style: text.titleMedium?.copyWith(fontWeight: FontWeight.w800),
              ),
              if (many)
                Padding(
                  padding: EdgeInsets.only(top: sizes.gap),
                  child: TextField(
                    key: const Key('chartSearch'),
                    decoration: const InputDecoration(
                      labelText: 'Search by name',
                      prefixIcon: Icon(Icons.search),
                      border: OutlineInputBorder(),
                    ),
                    onChanged: (v) => setState(() => _query = v),
                  ),
                ),
              if (query.isNotEmpty && shown.isEmpty)
                Padding(
                  padding: EdgeInsets.only(top: sizes.gap),
                  child: Text('No chart by that name.', style: text.bodyLarge),
                ),
            ],
          ),
        ),
        SliverPadding(
          padding: side,
          sliver: SliverList.builder(
            itemCount: shown.length,
            itemBuilder: (context, i) {
              final c = shown[i];
              final on = !_hidden.contains(normPath(c.path));
              return SwitchListTile(
                key: Key('show_${c.path}'),
                contentPadding: EdgeInsets.zero,
                title: Text(c.name, style: sizes.rowTitle(text)),
                subtitle: Text(_line(c), style: sizes.rowDetail(text)),
                value: on,
                onChanged: (v) => _setShown(c, v),
              );
            },
          ),
        ),
        if (!many) SliverToBoxAdapter(child: actions),
      ],
    );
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
    return Wrap(
      spacing: sizes.gap,
      runSpacing: sizes.gapSmall,
      children: [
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
