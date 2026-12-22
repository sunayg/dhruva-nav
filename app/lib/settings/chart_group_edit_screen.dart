// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';

/// A folder with more entries than this starts closed.
const _closeAbove = 50;

// ---- Group membership, as the engine reads it ----
//
// The group's element list is the only state; each tick is derived from it.
// Paths compare component by component, as in the engine: /x/CMAP is not a
// prefix of /x/CMAP2.

/// [p] without repeated or trailing slashes or "." parts, as the engine
/// normalises group paths.
String normPath(String p) {
  final abs = p.startsWith('/');
  final parts = [
    for (final s in p.split('/'))
      if (s.isNotEmpty && s != '.') s,
  ];
  return (abs ? '/' : '') + parts.join('/');
}

/// Whether [path] is [base] or lies inside it (both normalised).
bool pathUnder(String path, String base) =>
    path == base || path.startsWith(base.endsWith('/') ? base : '$base/');

bool _covers(GroupElementDto e, String path) =>
    pathUnder(path, e.path) && !e.excluded.any((x) => pathUnder(path, x));

/// Whether [path] is in the group: under an element and not under one of
/// that element's exclusions.
bool isTicked(List<GroupElementDto> es, String path) =>
    es.any((e) => _covers(e, path));

/// [es] changed so that [path] and everything under it is in the group.
List<GroupElementDto> tickPath(List<GroupElementDto> es, String path) {
  if (isTicked(es, path)) return es;
  // Re-ticking an exclusion drops it, and the exclusions under it.
  final out = [
    for (final e in es)
      e.excluded.contains(path)
          ? GroupElementDto(
              path: e.path,
              excluded: [
                for (final x in e.excluded)
                  if (!pathUnder(x, path)) x,
              ],
            )
          : e,
  ];
  if (isTicked(out, path)) return out;
  // Otherwise it is its own element, absorbing the elements under it.
  return [
    for (final e in out)
      if (!pathUnder(e.path, path)) e,
    GroupElementDto(path: path, excluded: const []),
  ];
}

/// [es] changed so that nothing under [path] is in the group.
List<GroupElementDto> untickPath(List<GroupElementDto> es, String path) => [
  for (final e in es)
    if (!pathUnder(e.path, path))
      _covers(e, path)
          ? GroupElementDto(
              path: e.path,
              excluded: [
                for (final x in e.excluded)
                  if (!pathUnder(x, path)) x,
                path,
              ],
            )
          : e,
];

// ---- The tree ----

class _Folder {
  _Folder(this.path, this.name);

  final String path;
  final String name;
  final subfolders = <String>{};
  final charts = <ChartInfoDto>[];

  /// Charts here and in every subfolder.
  int total = 0;

  int get entries => subfolders.length + charts.length;
}

/// One shown row of the tree: a folder or a chart.
class _Row {
  const _Row(this.depth, {this.folder, this.chart});

  final int depth;
  final _Folder? folder;
  final ChartInfoDto? chart;

  String get path => folder?.path ?? chart!.path;
}

/// The chart folders, every folder between them and their charts, and the
/// charts as leaves. Base maps are left out; paths are normalised.
class _Tree {
  _Tree(List<String> dirs, List<ChartInfoDto> all) {
    final seen = <String>{};
    for (final c in all) {
      final path = normPath(c.path);
      if (c.kind == ChartKindDto.basemap || !seen.add(path)) continue;
      charts.add(
        ChartInfoDto(
          path: path,
          name: c.name,
          kind: c.kind,
          south: c.south,
          west: c.west,
          north: c.north,
          east: c.east,
          scale: c.scale,
          adjustedAreas: c.adjustedAreas,
        ),
      );
    }
    // A chart folder inside another one shows as that one's subfolder.
    final normed = {for (final d in dirs) normPath(d)};
    for (final dir in normed) {
      if (normed.any((o) => o != dir && pathUnder(dir, o))) continue;
      roots.add(dir);
      folders[dir] = _Folder(dir, dir);
    }
    for (final c in charts) {
      for (final dir in roots) {
        if (c.path == dir || !pathUnder(c.path, dir)) continue;
        final rest = c.path.substring(dir.length).split('/')
          ..removeWhere((s) => s.isEmpty);
        var at = folders[dir]!;
        at.total++;
        for (final part in rest.take(rest.length - 1)) {
          final sub = '${at.path == '/' ? '' : at.path}/$part';
          at.subfolders.add(sub);
          at = folders.putIfAbsent(sub, () => _Folder(sub, part));
          at.total++;
        }
        at.charts.add(c);
      }
    }
    for (final f in folders.values) {
      f.charts.sort((a, b) => a.name.compareTo(b.name));
    }
  }

  final roots = <String>[];
  final folders = <String, _Folder>{};
  final charts = <ChartInfoDto>[];

  List<_Folder> subfoldersOf(_Folder f) =>
      [for (final s in f.subfolders) folders[s]!]
        ..sort((a, b) => a.name.compareTo(b.name));
}

/// Picks a chart group's folders and charts. Saves on Back; if the engine
/// refuses, stays and says why.
class ChartGroupEditScreen extends StatefulWidget {
  const ChartGroupEditScreen({
    super.key,
    required this.api,
    required this.group,
  });

  final EngineApi api;
  final ChartGroupDto group;

  @override
  State<ChartGroupEditScreen> createState() => _ChartGroupEditScreenState();
}

class _ChartGroupEditScreenState extends State<ChartGroupEditScreen> {
  late List<GroupElementDto> _elements = [
    for (final e in widget.group.elements)
      GroupElementDto(
        path: normPath(e.path),
        excluded: [for (final x in e.excluded) normPath(x)],
      ),
  ];
  bool _changed = false;
  _Tree _tree = _Tree(const [], const []);

  /// Folders the user opened or closed; the rest follow the default.
  final _open = <String, bool>{};
  String? _error;
  StreamSubscription<EngineEventDto>? _sub;

  EngineApi get _api => widget.api;

  @override
  void initState() {
    super.initState();
    // The engine may still be scanning: follow ChartsChanged. Subscribe
    // first, then read (as the chart screen does).
    _sub = _api.events().listen((e) {
      if (e.kind != EngineEventKind.chartsChanged || !mounted) return;
      setState(_load);
    });
    _load();
  }

  void _load() {
    try {
      _tree = _Tree(_api.chartDirs(), _api.charts());
    } catch (e) {
      _error = 'Could not read the charts: ${errorText(e)}';
    }
  }

  @override
  void dispose() {
    _sub?.cancel();
    super.dispose();
  }

  bool _isOpen(_Folder f) => _open[f.path] ?? f.entries <= _closeAbove;

  /// The rows shown: only open folders are walked, so a closed folder of
  /// 1,400 charts costs one row.
  List<_Row> _rows() {
    final rows = <_Row>[];
    void add(_Folder f, int depth) {
      rows.add(_Row(depth, folder: f));
      if (!_isOpen(f)) return;
      for (final s in _tree.subfoldersOf(f)) {
        add(s, depth + 1);
      }
      for (final c in f.charts) {
        rows.add(_Row(depth + 1, chart: c));
      }
    }

    for (final r in _tree.roots) {
      add(_tree.folders[r]!, 0);
    }
    return rows;
  }

  void _toggle(String path) => setState(() {
    _elements = isTicked(_elements, path)
        ? untickPath(_elements, path)
        : tickPath(_elements, path);
    _changed = true;
  });

  bool _saving = false;

  Future<void> _back() async {
    if (_saving) return;
    if (_changed) {
      _saving = true;
      try {
        await _api.saveChartGroup(
          ChartGroupDto(
            id: widget.group.id,
            name: widget.group.name,
            elements: _elements,
          ),
        );
      } catch (e) {
        _saving = false;
        if (mounted) {
          setState(() => _error = 'Could not save the group: ${errorText(e)}');
        }
        return;
      }
      _saving = false;
    }
    if (mounted) Navigator.of(context).pop();
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final count = _tree.charts.where((c) => isTicked(_elements, c.path)).length;
    final rows = _rows();
    return PopScope(
      canPop: false,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) _back();
      },
      child: DhruvaPage(
        api: _api,
        title: widget.group.name,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(24, 12, 24, 4),
              child: Text(
                count == 1
                    ? '1 chart in this group'
                    : '$count charts in this group',
                key: const Key('groupChartCount'),
                style: theme.textTheme.titleLarge,
              ),
            ),
            if (_error != null)
              Container(
                key: const Key('groupError'),
                margin: const EdgeInsets.symmetric(horizontal: 24, vertical: 8),
                padding: const EdgeInsets.all(16),
                decoration: BoxDecoration(
                  border: Border.all(
                    color: theme.colorScheme.primary,
                    width: 3,
                  ),
                  borderRadius: BorderRadius.circular(8),
                ),
                child: Text(_error!, style: theme.textTheme.titleMedium),
              ),
            Expanded(
              child: rows.isEmpty
                  ? Padding(
                      padding: const EdgeInsets.all(24),
                      child: Text(
                        'No charts yet. Add a chart folder in Settings.',
                        style: theme.textTheme.titleLarge,
                      ),
                    )
                  : ListView.builder(
                      padding: const EdgeInsets.symmetric(vertical: 8),
                      itemCount: rows.length,
                      itemBuilder: (context, i) => _row(theme, rows[i]),
                    ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _row(ThemeData theme, _Row row) {
    final path = row.path;
    final folder = row.folder;
    final sizes = DhruvaSizes.of(context);
    final control = sizes.smallButton;
    return InkWell(
      onTap: () => _toggle(path),
      child: ConstrainedBox(
        constraints: BoxConstraints(minHeight: sizes.treeRow),
        child: Padding(
          padding: EdgeInsets.only(
            left: 8 + sizes.treeIndent * row.depth,
            right: 8,
          ),
          child: Row(
            children: [
              if (folder != null && folder.entries > 0)
                IconButton(
                  key: Key('open_$path'),
                  tooltip: _isOpen(folder) ? 'Close folder' : 'Open folder',
                  constraints: BoxConstraints.tightFor(
                    width: control,
                    height: control,
                  ),
                  onPressed: () =>
                      setState(() => _open[path] = !_isOpen(folder)),
                  icon: Icon(
                    _isOpen(folder) ? Icons.expand_more : Icons.chevron_right,
                  ),
                )
              else
                SizedBox(width: control),
              SizedBox(
                width: control,
                height: control,
                child: Checkbox(
                  key: Key('tick_$path'),
                  value: isTicked(_elements, path),
                  onChanged: (_) => _toggle(path),
                ),
              ),
              const SizedBox(width: 8),
              Icon(folder != null ? Icons.folder : Icons.map),
              const SizedBox(width: 12),
              Expanded(
                child: Padding(
                  padding: const EdgeInsets.symmetric(vertical: 8),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        folder?.name ?? row.chart!.name,
                        style: theme.textTheme.titleMedium,
                      ),
                      if (folder != null)
                        Text(
                          folder.total == 1
                              ? '1 chart'
                              : '${folder.total} charts',
                          style: theme.textTheme.bodyMedium,
                        ),
                    ],
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
