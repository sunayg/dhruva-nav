// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:typed_data';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart'
    show errorText, failedText, isDataFileError, notAvailable;
import 'gpx_actions.dart';

/// One row of the preview list: a heading, a problem or an item.
class _Row {
  const _Row.heading(this.text) : kind = null, item = null, problem = null;
  const _Row.problem(this.problem) : kind = null, item = null, text = null;
  const _Row.item(this.kind, this.item) : text = null, problem = null;

  final String? text;
  final String? problem;
  final String? kind; // waypoint, route or track
  final PreviewItemDto? item;
}

/// The import sheet: reads the file, lists what it holds with check boxes,
/// imports the checked items and says what happened. Pops with the
/// imported box when the user asks to see it on the chart.
class GpxImportSheet extends StatefulWidget {
  const GpxImportSheet({
    super.key,
    required this.api,
    required this.path,
    required this.job,
  });

  final EngineApi api;
  final String path;
  final GpxImportJob job;

  @override
  State<GpxImportSheet> createState() => _GpxImportSheetState();
}

class _GpxImportSheetState extends State<GpxImportSheet> {
  GpxPreviewDto? _preview;
  List<_Row> _rows = const [];
  String? _error;
  bool _importing = false;
  GpxImportReportDto? _report;
  bool _showSkipped = false;
  final _checked = <String, Set<int>>{'waypoint': {}, 'route': {}, 'track': {}};

  @override
  void initState() {
    super.initState();
    _read();
  }

  Future<void> _read() async {
    try {
      final p = await widget.api.gpxPreview(widget.path);
      if (!mounted) return;
      setState(() {
        _preview = p;
        _rows = _buildRows(p);
      });
    } catch (e) {
      if (mounted) setState(() => _error = _told(e));
    }
  }

  /// The file's name, as the engine saw it (the cache copy keeps it).
  String get _name => widget.path.split('/').last;

  /// An error in words. A bad file's message names the file already;
  /// anything else gets the name in front.
  String _told(Object e, {String? what}) {
    if (isDataFileError(widget.api, e)) return notAvailable;
    if (e is BridgeError && e.kind == BridgeErrorKind.badFile) {
      return errorText(e);
    }
    return '$_name: ${what == null ? errorText(e) : failedText(what, e)}';
  }

  List<_Row> _buildRows(GpxPreviewDto p) {
    final rows = <_Row>[];
    if (p.problems.isNotEmpty) {
      rows.add(_Row.heading('Problems in ${p.fileName}'));
      for (final t in p.problems) {
        rows.add(_Row.problem(t));
      }
    }
    void kind(String k, String title, List<PreviewItemDto> items) {
      if (items.isEmpty) return;
      rows.add(_Row.heading('$title (${items.length})'));
      for (final i in items) {
        rows.add(_Row.item(k, i));
        if (i.skipReason == null) _checked[k]!.add(i.index);
      }
    }

    kind('waypoint', 'Marks', p.waypoints);
    kind('route', 'Routes', p.routes);
    kind('track', 'Tracks', p.tracks);
    return rows;
  }

  int get _selected => _checked.values.fold(0, (n, s) => n + s.length);

  void _toggle(String kind, int index) => setState(() {
    final s = _checked[kind]!;
    s.contains(index) ? s.remove(index) : s.add(index);
  });

  Uint32List _sorted(String kind) =>
      Uint32List.fromList(_checked[kind]!.toList()..sort());

  void _import() {
    setState(() => _importing = true);
    final run = widget.api.gpxImport(
      widget.path,
      GpxSelectionDto(
        waypoints: _sorted('waypoint'),
        routes: _sorted('route'),
        tracks: _sorted('track'),
      ),
    );
    widget.job.done = run.then<void>((_) {}, onError: (_) {});
    run.then(
      (r) {
        if (mounted) {
          setState(() {
            _importing = false;
            _report = r;
          });
        }
      },
      onError: (Object e) {
        if (mounted) {
          setState(() {
            _importing = false;
            _error = _told(e, what: 'import failed');
          });
        }
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final text = Theme.of(context).textTheme;
    final warning = Theme.of(context).extension<DhruvaColors>()!.warning;
    final p = _preview;
    final pad = EdgeInsets.symmetric(horizontal: sizes.gapLarge);

    Widget buttons(List<Widget> children) => Padding(
      padding: EdgeInsets.all(sizes.gap),
      child: Wrap(
        alignment: WrapAlignment.end,
        spacing: sizes.gap,
        runSpacing: sizes.gapSmall,
        children: children,
      ),
    );
    ButtonStyle style() => ButtonStyle(
      minimumSize: WidgetStatePropertyAll(
        Size(sizes.buttonMinWidth, sizes.button),
      ),
    );
    Widget close(String label) => OutlinedButton(
      key: const Key('cancelImportButton'),
      style: style(),
      onPressed: _importing ? null : () => Navigator.of(context).pop(),
      child: Text(label),
    );

    final Widget body;
    if (_error != null) {
      body = Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: pad,
            child: Text(
              _error!,
              key: const Key('importError'),
              style: sizes.rowDetail(text)?.copyWith(color: warning),
            ),
          ),
          buttons([close('Close')]),
        ],
      );
    } else if (_report case final r?) {
      body = _done(context, r, pad, buttons, style, warning);
    } else if (_importing || p == null) {
      body = Padding(
        padding: EdgeInsets.all(sizes.gapLarge),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              _importing ? 'Importing…' : 'Reading the file…',
              style: sizes.rowDetail(text),
            ),
            SizedBox(height: sizes.gap),
            LinearProgressIndicator(
              key: Key(_importing ? 'importProgress' : 'readingProgress'),
            ),
            if (!_importing) buttons([close('Cancel')]),
          ],
        ),
      );
    } else {
      body = Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: pad,
            child: Text(p.fileName, style: sizes.sectionTitle(text)),
          ),
          Padding(
            padding: pad,
            child: Text(
              '${_counts(p)} in this file',
              style: sizes.rowDetail(text),
            ),
          ),
          if (p.truncated != null)
            Padding(
              padding: pad,
              child: Text(
                p.truncated!,
                key: const Key('truncatedNote'),
                style: sizes.rowDetail(text)?.copyWith(color: warning),
              ),
            ),
          Flexible(
            child: ListView.builder(
              shrinkWrap: _rows.length <= 40,
              itemCount: _rows.length,
              itemBuilder: (context, i) => _row(context, _rows[i], warning),
            ),
          ),
          buttons([
            OutlinedButton(
              key: const Key('cancelImportButton'),
              style: style(),
              onPressed: () => Navigator.of(context).pop(),
              child: const Text('Cancel'),
            ),
            FilledButton(
              key: const Key('importButton'),
              style: style(),
              onPressed: _selected == 0 ? null : _import,
              child: const Text('Import'),
            ),
          ]),
        ],
      );
    }
    // While the engine imports, the sheet stays: the file is in use.
    return PopScope(
      canPop: !_importing,
      child: SafeArea(
        child: KeyedSubtree(key: const Key('gpxImportSheet'), child: body),
      ),
    );
  }

  String _counts(GpxPreviewDto p) {
    String n(int c, String one, String many) => '$c ${c == 1 ? one : many}';
    return [
      n(p.waypoints.length, 'mark', 'marks'),
      n(p.routes.length, 'route', 'routes'),
      n(p.tracks.length, 'track', 'tracks'),
    ].join(', ');
  }

  Widget _row(BuildContext context, _Row row, Color warning) {
    final sizes = DhruvaSizes.of(context);
    final text = Theme.of(context).textTheme;
    final pad = EdgeInsets.symmetric(horizontal: sizes.gapLarge);
    if (row.text != null) {
      return Padding(
        padding: pad.copyWith(top: sizes.gap, bottom: sizes.gapSmall),
        child: Text(row.text!, style: sizes.sectionTitle(text)),
      );
    }
    if (row.problem != null) {
      return Padding(
        padding: pad.copyWith(bottom: sizes.gapSmall),
        child: Text(
          row.problem!,
          style: sizes.rowDetail(text)?.copyWith(color: warning),
        ),
      );
    }
    final kind = row.kind!;
    final item = row.item!;
    final skip = item.skipReason;
    final faint = Theme.of(context).colorScheme.onSurface.withAlpha(0x80);
    final key = '${kind}_${item.index}';
    final checked = _checked[kind]!.contains(item.index);
    return InkWell(
      key: Key('item_$key'),
      onTap: skip == null ? () => _toggle(kind, item.index) : null,
      child: ConstrainedBox(
        constraints: BoxConstraints(minHeight: sizes.sheetRow),
        child: Padding(
          padding: EdgeInsets.symmetric(horizontal: sizes.gap),
          child: Row(
            children: [
              Checkbox(
                key: Key('check_$key'),
                value: checked,
                onChanged: skip == null
                    ? (_) => _toggle(kind, item.index)
                    : null,
              ),
              SizedBox(width: sizes.gapSmall),
              Expanded(
                // Air above and below, so that rows whose words wrap are
                // as far apart as rows of one line.
                child: Padding(
                  padding: EdgeInsets.symmetric(vertical: sizes.gap),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        item.name,
                        style: sizes
                            .rowTitle(text)
                            ?.copyWith(color: skip == null ? null : faint),
                      ),
                      if (kind != 'waypoint')
                        Text(
                          '${groupThousands(item.points)} '
                          '${item.points == 1 ? 'point' : 'points'}',
                          style: sizes
                              .rowDetail(text)
                              ?.copyWith(color: skip == null ? null : faint),
                        ),
                      if (skip != null)
                        Text(
                          skip,
                          style: sizes.rowDetail(text)?.copyWith(color: faint),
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

  Widget _done(
    BuildContext context,
    GpxImportReportDto r,
    EdgeInsets pad,
    Widget Function(List<Widget>) buttons,
    ButtonStyle Function() style,
    Color warning,
  ) {
    final sizes = DhruvaSizes.of(context);
    final text = Theme.of(context).textTheme;
    final summary = Text(
      gpxSummaryText(r, expanded: _showSkipped),
      style: sizes.sectionTitle(text),
    );
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (r.skipped.isEmpty)
          Padding(
            padding: pad.copyWith(top: sizes.gap, bottom: sizes.gap),
            child: KeyedSubtree(
              key: const Key('importSummary'),
              child: summary,
            ),
          )
        else
          InkWell(
            key: const Key('importSummary'),
            onTap: () => setState(() => _showSkipped = !_showSkipped),
            child: ConstrainedBox(
              constraints: BoxConstraints(minHeight: sizes.button),
              child: Padding(
                padding: pad,
                child: Align(alignment: Alignment.centerLeft, child: summary),
              ),
            ),
          ),
        if (r.truncated != null)
          Padding(
            padding: pad,
            child: Text(
              r.truncated!,
              key: const Key('truncatedNote'),
              style: sizes.rowDetail(text)?.copyWith(color: warning),
            ),
          ),
        if (_showSkipped)
          Flexible(
            child: ListView(
              shrinkWrap: true,
              padding: pad,
              children: [
                for (final line in r.skipped)
                  Padding(
                    padding: EdgeInsets.only(bottom: sizes.gapSmall),
                    child: Text(line, style: sizes.rowDetail(text)),
                  ),
              ],
            ),
          ),
        buttons([
          if (r.bounds case final b?)
            OutlinedButton(
              key: const Key('showOnChartButton'),
              style: style(),
              onPressed: () => Navigator.of(context).pop(b),
              child: const Text('Show on chart'),
            ),
          FilledButton(
            key: const Key('importDoneButton'),
            style: style(),
            onPressed: () => Navigator.of(context).pop(),
            child: const Text('Done'),
          ),
        ]),
      ],
    );
  }
}
