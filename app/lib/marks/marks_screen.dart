// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../gpx/gpx_actions.dart';
import '../layout/sidebar.dart';
import '../map/mark_symbols.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/position_text.dart';
import '../widgets/quiet_row.dart';

/// The marks (stand-alone waypoints): name and position, delete, and GPX
/// import and export.
class MarksScreen extends StatefulWidget {
  const MarksScreen({
    super.key,
    required this.api,
    this.files,
    this.onShowBounds,
    this.onGoTo,
    this.onPreview,
    this.onChanged,
  });

  final EngineApi api;

  /// The files GPX needs; the real ones when null.
  final GpxFiles? files;

  /// Show the imported items on the chart.
  final ValueChanged<BoundsDto>? onShowBounds;

  /// Go to a mark (a one-point route). On a narrow window the page closes
  /// to the chart first.
  final ValueChanged<WaypointDto>? onGoTo;

  /// Wide: move the chart to a mark without closing the page.
  final ValueChanged<BoundsDto>? onPreview;

  /// A mark was renamed or deleted here: the chart redraws its marks.
  final VoidCallback? onChanged;

  @override
  State<MarksScreen> createState() => _MarksScreenState();
}

/// Marks loaded per page.
const marksPageSize = 100;

class _MarksScreenState extends State<MarksScreen> {
  /// The marks loaded so far (a page at a time), and how many match.
  List<WaypointDto> _marks = [];
  int _total = 0;
  String? _error;

  /// The data file is down: no list, only that it is not available.
  bool _down = false;
  String _query = '';
  bool _loading = false;

  /// The id of the open row, if any (one at a time).
  String? _openId;

  /// Bumped on every new search or reload; an older reply is dropped.
  int _generation = 0;
  Timer? _typing;
  StreamSubscription<EngineEventDto>? _sub;
  final _scroll = ScrollController();
  late final GpxFiles _files = widget.files ?? const DefaultGpxFiles();

  @override
  void initState() {
    super.initState();
    _scroll.addListener(_onScroll);
    // Subscribe first, then read: a change in between arrives as an event.
    _sub = widget.api.events().listen((e) {
      if (!mounted) return;
      if (e.kind == EngineEventKind.dataStore) {
        setState(() => _down = e.dataStore != null);
        _reload();
      }
      if (e.kind == EngineEventKind.dataChanged) _reload();
    });
    _down = isDataFileDown(widget.api);
    _reload();
  }

  @override
  void dispose() {
    _typing?.cancel();
    _sub?.cancel();
    _scroll.dispose();
    super.dispose();
  }

  void _onScroll() {
    if (_scroll.position.extentAfter < 400) _loadMore();
  }

  /// Start again from the first page (a new search, or the marks changed).
  Future<void> _reload() async {
    final generation = ++_generation;
    _loading = false;
    await _load(generation, 0, replace: true);
  }

  Future<void> _loadMore() async {
    if (_loading || _marks.length >= _total) return;
    await _load(_generation, _marks.length, replace: false);
  }

  /// An unreadable list is told on the page, never a red screen.
  Future<void> _load(
    int generation,
    int offset, {
    required bool replace,
  }) async {
    _loading = true;
    try {
      final r = await widget.api.listMarksPage(
        offset,
        marksPageSize,
        query: _query.isEmpty ? null : _query,
      );
      if (!mounted || generation != _generation) return;
      setState(() {
        _marks = replace ? [...r.marks] : [..._marks, ...r.marks];
        _total = r.total;
        _error = null;
      });
    } catch (e) {
      if (!mounted || generation != _generation) return;
      setState(() => _error = failedText('Could not read the marks', e));
    } finally {
      if (generation == _generation) _loading = false;
    }
    // A short first page may leave room for more.
    if (mounted &&
        generation == _generation &&
        _scroll.hasClients &&
        _scroll.position.extentAfter < 400) {
      unawaited(_loadMore());
    }
  }

  void _onSearch(String text) {
    _typing?.cancel();
    _typing = Timer(const Duration(milliseconds: 300), () {
      if (!mounted || text.trim() == _query) return;
      _query = text.trim();
      _reload();
    });
  }

  /// A mark as a point: a box of no size.
  BoundsDto _point(WaypointDto m) => BoundsDto(
    south: m.pos.lat,
    west: m.pos.lon,
    north: m.pos.lat,
    east: m.pos.lon,
  );

  /// In the sidebar the chart stays in view; as a full page it does not
  /// (also on a wide window whose sidebar is too narrow).
  bool _inSidebar(BuildContext context) =>
      SidebarScope.maybeOf(context) != null;

  void _tap(WaypointDto m) {
    final opening = _openId != m.id;
    setState(() => _openId = opening ? m.id : null);
    if (opening && _inSidebar(context)) widget.onPreview?.call(_point(m));
  }

  Future<void> _rename(WaypointDto m) async {
    final name = await askText(context, title: 'Rename mark', initial: m.name);
    if (name == null || name.trim().isEmpty || !mounted) return;
    try {
      await widget.api.saveWaypoint(
        WaypointDto(
          id: m.id,
          name: name.trim(),
          pos: m.pos,
          sym: m.sym,
          note: m.note,
          createdMs: m.createdMs,
        ),
      );
      widget.onChanged?.call();
      await _reload();
    } on BridgeError catch (e) {
      if (mounted) setState(() => _error = e.message);
    }
  }

  Future<void> _delete(WaypointDto m) async {
    final ok = await confirmDelete(
      context,
      title: 'Delete mark?',
      body: '"${m.name}" will be deleted. This cannot be undone.',
    );
    if (!ok || !mounted) return;
    try {
      await widget.api.deleteWaypoint(m.id);
      if (_openId == m.id) _openId = null;
      widget.onChanged?.call();
      await _reload();
    } on BridgeError catch (e) {
      if (mounted) setState(() => _error = e.message);
    }
  }

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final sizes = DhruvaSizes.of(context);
    final top = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (!_down)
          Padding(
            padding: EdgeInsets.fromLTRB(
              sizes.pagePad,
              sizes.gapSmall,
              sizes.pagePad,
              0,
            ),
            child: Text(
              // A mouse hold does nothing on the chart.
              defaultTargetPlatform == TargetPlatform.linux
                  ? 'Right click the boat or the chart to add one.'
                  : 'Hold the boat or the chart to add one.',
              key: const Key('marksHow'),
              style: sizes
                  .rowDetail(text)
                  ?.copyWith(
                    color: Theme.of(context).colorScheme.onSurface
                        .withValues(alpha: 0.7),
                  ),
            ),
          ),
        if (_error != null && !_down)
          Padding(
            padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
            child: Text(_error!, style: sizes.rowDetail(text)),
          ),
        if (!_down)
          Padding(
            padding: EdgeInsets.all(sizes.pagePad),
            child: Row(
              children: [
                Expanded(
                  child: TextField(
                    key: const Key('marksSearch'),
                    onChanged: _onSearch,
                    decoration: const InputDecoration(
                      hintText: 'Search by name',
                      prefixIcon: Icon(Icons.search),
                    ),
                  ),
                ),
                SizedBox(width: sizes.gap),
                Text(
                  _query.isEmpty
                      ? '${groupThousands(_total)} marks'
                      : '${groupThousands(_total)} found',
                  key: const Key('marksTotal'),
                  style: sizes.rowDetail(text),
                ),
              ],
            ),
          ),
      ],
    );
    return DhruvaPage(
      api: widget.api,
      title: 'Marks',
      actions: [
        GpxMenuButton(
          api: widget.api,
          files: _files,
          onShowBounds: widget.onShowBounds,
          exportName: 'marks',
          export: const ExportSelectionDto(
            waypoints: null,
            routes: [],
            tracks: [],
          ),
        ),
      ],
      child: TopThenList(
        top: top,
        empty: _down || _query.isNotEmpty
            ? Text(
                _down ? notAvailable : 'No marks found',
                style: sizes.rowTitle(text),
              )
            // Scrolls, for large text on a short screen.
            : SingleChildScrollView(
                padding: EdgeInsets.all(sizes.pagePad),
                child: Text('No marks yet', style: sizes.rowTitle(text)),
              ),
        controller: _scroll,
        padding: QuietRow.listPadding(sizes),
        itemCount: _down ? 0 : _marks.length,
        separatorBuilder: (_, _) => QuietRow.separator(sizes),
        itemBuilder: (context, i) {
          final m = _marks[i];
          final wide = _inSidebar(context);
          final goTo = QuietAction(
            key: Key('goTo_${m.id}'),
            label: 'Go to',
            onPressed: () => widget.onGoTo?.call(m),
          );
          final rename = QuietAction(
            key: Key('rename_${m.id}'),
            label: 'Rename',
            onPressed: () => _rename(m),
          );
          return QuietRow(
            key: Key('markRow_${m.id}'),
            leading: MarkSymbolIcon(
              sym: m.sym,
              size: sizes.icon,
              color: Theme.of(context).colorScheme.primary,
            ),
            title: m.name,
            detail: '${formatLat(m.pos.lat)} ${formatLon(m.pos.lon)}',
            open: _openId == m.id,
            onTap: () => _tap(m),
            actions: wide
                ? [goTo, rename]
                : [
                    QuietAction(
                      key: Key('showOnChart_${m.id}'),
                      label: 'Show on chart',
                      onPressed: () => widget.onShowBounds?.call(_point(m)),
                    ),
                    rename,
                  ],
            more: [
              if (!wide) goTo,
              QuietAction(
                key: Key('delete_${m.id}'),
                label: 'Delete',
                onPressed: () => _delete(m),
              ),
            ],
          );
        },
      ),
    );
  }
}
