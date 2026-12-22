// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'chart_group_edit_screen.dart' show normPath;

/// Every chart (base maps left out) with its kind, scale and folder, a
/// search over name and folder, and a Show switch for each.
class ChartsListScreen extends StatefulWidget {
  const ChartsListScreen({super.key, required this.api});

  final EngineApi api;

  @override
  State<ChartsListScreen> createState() => _ChartsListScreenState();
}

class _Entry {
  _Entry(this.chart)
    : path = normPath(chart.path),
      folder = _folderOf(normPath(chart.path));

  final ChartInfoDto chart;
  final String path;
  final String folder;

  static String _folderOf(String path) {
    final i = path.lastIndexOf('/');
    return i <= 0 ? '/' : path.substring(0, i);
  }
}

class _ChartsListScreenState extends State<ChartsListScreen> {
  List<_Entry> _all = const [];
  Set<String> _hidden = const {};
  String _query = '';
  String? _error;
  StreamSubscription<EngineEventDto>? _sub;

  EngineApi get _api => widget.api;

  @override
  void initState() {
    super.initState();
    // Subscribe first, then read (as the chart screen does).
    _sub = _api.events().listen((e) {
      if (e.kind != EngineEventKind.chartsChanged || !mounted) return;
      setState(_load);
    });
    _load();
  }

  @override
  void dispose() {
    _sub?.cancel();
    super.dispose();
  }

  void _load() {
    try {
      _all = [
        for (final c in _api.charts())
          if (c.kind != ChartKindDto.basemap) _Entry(c),
      ]..sort((a, b) => a.chart.name.compareTo(b.chart.name));
      _hidden = {for (final p in _api.hiddenCharts()) normPath(p)};
    } catch (e) {
      _error = 'Could not read the charts: ${errorText(e)}';
    }
  }

  void _setShown(_Entry e, bool shown) {
    try {
      _api.setChartHidden(e.chart.path, !shown);
      setState(() {
        _hidden = {for (final p in _api.hiddenCharts()) normPath(p)};
        _error = null;
      });
    } catch (err) {
      setState(() => _error = errorText(err));
    }
  }

  static String _kind(ChartKindDto k) => switch (k) {
    ChartKindDto.bsb => 'BSB raster',
    ChartKindDto.mbTiles => 'MBTiles',
    ChartKindDto.basemap => 'Base map',
    ChartKindDto.enc => 'S-57 vector',
    ChartKindDto.cm93 => 'CM93 (not official)',
  };

  /// The name; a CM93 set with adjusted areas says how many.
  static String _title(ChartInfoDto c) {
    final n = c.adjustedAreas;
    if (c.kind != ChartKindDto.cm93 || n <= 0) return c.name;
    return '${c.name} — ${n == 1 ? '1 area' : '$n areas'} adjusted';
  }

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final q = _query.trim().toLowerCase();
    final shown = q.isEmpty
        ? _all
        : [
            for (final e in _all)
              if (e.chart.name.toLowerCase().contains(q) ||
                  e.folder.toLowerCase().contains(q))
                e,
          ];
    final sizes = DhruvaSizes.of(context);
    return DhruvaPage(
      api: _api,
      title: 'Charts',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(12, 12, 12, 4),
            child: TextField(
              key: const Key('chartSearch'),
              style: text.titleLarge,
              decoration: const InputDecoration(
                labelText: 'Search by name or folder',
                prefixIcon: Icon(Icons.search),
                border: OutlineInputBorder(),
              ),
              onChanged: (v) => setState(() => _query = v),
            ),
          ),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
            child: Text(
              q.isEmpty
                  ? '${_all.length} charts'
                  : '${shown.length} of ${_all.length} charts',
              style: text.titleMedium,
            ),
          ),
          if (_error != null)
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 16),
              child: Text(_error!, style: text.titleMedium),
            ),
          Expanded(
            child: ListView.builder(
              padding: const EdgeInsets.symmetric(horizontal: 12),
              itemCount: shown.length,
              itemExtent: sizes.chartListItem,
              itemBuilder: (context, i) {
                final e = shown[i];
                final on = !_hidden.contains(e.path);
                return InkWell(
                  onTap: () => _setShown(e, !on),
                  child: Row(
                    children: [
                      Expanded(
                        child: Column(
                          mainAxisAlignment: MainAxisAlignment.center,
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              _title(e.chart),
                              style: sizes.rowTitle(text),
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                            ),
                            Text(
                              e.chart.kind == ChartKindDto.cm93
                                  ? _kind(e.chart.kind)
                                  : '${_kind(e.chart.kind)} · 1:${e.chart.scale}',
                              style: sizes.rowDetail(text),
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                            ),
                            Text(
                              e.folder,
                              style: text.bodyMedium,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                            ),
                          ],
                        ),
                      ),
                      const SizedBox(width: 12),
                      Text('Show', style: text.titleMedium),
                      const SizedBox(width: 8),
                      Switch(
                        key: Key('show_${e.chart.path}'),
                        // Padded to a full tap target in Compact too.
                        materialTapTargetSize: MaterialTapTargetSize.padded,
                        value: on,
                        onChanged: (v) => _setShown(e, v),
                      ),
                    ],
                  ),
                );
              },
            ),
          ),
        ],
      ),
    );
  }
}
