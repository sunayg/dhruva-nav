// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../gpx/gpx_actions.dart';
import '../map/mark_symbols.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/position_text.dart';

/// The marks (stand-alone waypoints): name and position, delete, and GPX
/// import and export.
class MarksScreen extends StatefulWidget {
  const MarksScreen({
    super.key,
    required this.api,
    this.files,
    this.onShowBounds,
  });

  final EngineApi api;

  /// The files GPX needs; the real ones when null.
  final GpxFiles? files;

  /// Show the imported items on the chart.
  final ValueChanged<BoundsDto>? onShowBounds;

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
  String _query = '';
  bool _loading = false;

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
      if (e.kind == EngineEventKind.dataChanged && mounted) _reload();
    });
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
      setState(() => _error = 'Could not read the marks: ${errorText(e)}');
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

  Future<void> _delete(WaypointDto m) async {
    final ok = await confirmDelete(
      context,
      title: 'Delete mark?',
      body: '"${m.name}" will be deleted. This cannot be undone.',
    );
    if (!ok || !mounted) return;
    try {
      await widget.api.deleteWaypoint(m.id);
      await _reload();
    } on BridgeError catch (e) {
      if (mounted) setState(() => _error = e.message);
    }
  }

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final sizes = DhruvaSizes.of(context);
    return DhruvaPage(
      api: widget.api,
      title: 'Marks',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: EdgeInsets.all(sizes.pagePad),
            child: GpxButtons(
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
          ),
          if (_error != null)
            Padding(
              padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
              child: Text(_error!, style: text.titleMedium),
            ),
          Padding(
            padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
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
                  style: text.titleMedium,
                ),
              ],
            ),
          ),
          Expanded(
            child: _marks.isEmpty
                ? Center(
                    child: Text(
                      _query.isEmpty ? 'No marks yet' : 'No marks found',
                      style: text.titleLarge,
                    ),
                  )
                : ListView.separated(
                    controller: _scroll,
                    padding: EdgeInsets.all(sizes.pagePad),
                    itemCount: _marks.length,
                    separatorBuilder: (_, _) => const Divider(),
                    itemBuilder: (context, i) {
                      final m = _marks[i];
                      return ConstrainedBox(
                        key: Key('markRow_${m.id}'),
                        constraints: BoxConstraints(minHeight: sizes.sheetRow),
                        child: Row(
                          children: [
                            MarkSymbolIcon(
                              sym: m.sym,
                              size: sizes.icon,
                              color: Theme.of(context).colorScheme.primary,
                            ),
                            SizedBox(width: sizes.gap),
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(m.name, style: sizes.rowTitle(text)),
                                  Text(
                                    '${formatLat(m.pos.lat)} '
                                    '${formatLon(m.pos.lon)}',
                                    style: sizes.rowDetail(text),
                                  ),
                                ],
                              ),
                            ),
                            SizedBox(width: sizes.gap),
                            OutlinedButton(
                              key: Key('delete_${m.id}'),
                              style: OutlinedButton.styleFrom(
                                minimumSize: sizes.rowButton,
                              ),
                              onPressed: () => _delete(m),
                              child: const Text('Delete'),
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
