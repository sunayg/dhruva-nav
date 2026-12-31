// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../gpx/gpx_actions.dart';
import '../layout/sidebar.dart';
import '../settings/ui_prefs.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/instrument_strip.dart';
import '../theme.dart';
import '../widgets/quiet_row.dart';
import 'follow_line.dart';
import 'leg_text.dart';

/// Saved routes as quiet rows: name, length and points; a row opens to its
/// legs and buttons (Follow, Edit; Rename, Export and Delete under ⋯). The route
/// being followed sits first, says "Following", is open when the page opens,
/// and has Stop and Skip in place of Follow.
class RoutesScreen extends StatefulWidget {
  const RoutesScreen({
    super.key,
    required this.api,
    required this.activeId,
    required this.onActivate,
    required this.onEdit,
    required this.onNew,
    required this.onStopFollowing,
    required this.onRouteDeleted,
    this.changes,
    this.readActiveId,
    this.bearings,
    this.files,
    this.onShowBounds,
    this.onShow,
    this.initialOpenId,
    this.onSkip,
    this.onRenamed,
  });

  /// A route has a new name: what the chart shows of it takes it.
  final void Function(String id, String name)? onRenamed;

  /// Skip the followed route's next point, [from] (the one shown).
  final void Function(String id, int from)? onSkip;

  /// The files GPX needs; the real ones when null.
  final GpxFiles? files;

  /// Show the imported items on the chart.
  final ValueChanged<BoundsDto>? onShowBounds;

  /// Draw a route on the chart, or (null) nothing. In the sidebar the open
  /// row's route is shown; on a phone the Show button sends it, and the
  /// chart then closes the page.
  final ValueChanged<RouteDto?>? onShow;

  /// A route to open (and show) as the page opens: the one just saved.
  final String? initialOpenId;

  /// Ticks when the chart's follow state may have changed (arrival, Stop
  /// from the chart); the page then asks [readActiveId] again.
  final Listenable? changes;

  /// The route the chart is following now; the page keeps its own
  /// idea of it when null.
  final String? Function()? readActiveId;

  /// True, magnetic or both for the leg bearings; True when null.
  final ValueListenable<BearingMode>? bearings;

  final EngineApi api;

  /// The route being followed when the page opens; the page tracks it
  /// after that.
  final String? activeId;
  final void Function(RouteDto route) onActivate;
  final void Function(RouteDto route) onEdit;
  final VoidCallback onNew;
  final VoidCallback onStopFollowing;
  final void Function(String id) onRouteDeleted;

  @override
  State<RoutesScreen> createState() => _RoutesScreenState();
}

/// Route summaries loaded per page.
const routesPageSize = 100;

class _RoutesScreenState extends State<RoutesScreen> {
  /// The summaries loaded so far (a page at a time), and how many routes
  /// there are. Points are read only when a route is opened.
  List<RouteSummaryDto> _routes = [];
  int _total = 0;
  bool _loading = false;
  int _generation = 0;
  final _scroll = ScrollController();
  String? _error;

  /// The data file is down: no list, only that it is not available.
  bool _down = false;

  final _trueOnly = ValueNotifier(BearingMode.trueOnly);

  /// The route whose legs are shown, and its points.
  String? _open;
  RouteDto? _openRoute;

  /// The route being followed, tracked here after Follow and Stop.
  String? _activeId;

  /// The followed route's next point, as the page shows it.
  int? _next;

  /// The followed route's summary, kept even when it is not on a loaded
  /// page; it is shown first and never repeated below.
  RouteSummaryDto? _pinned;

  /// The summary of [RoutesScreen.initialOpenId], listed after the followed
  /// route: a route just saved would else be at the end of a long list.
  RouteSummaryDto? _first;

  /// Counts row taps, so a slow read never opens a row after a later tap.
  int _openSeq = 0;

  /// Whether the page is beside the chart, and whether it has a route drawn
  /// there. Kept for [dispose], which cannot ask the context.
  bool _sidebar = false;
  bool _showing = false;

  /// In the sidebar the chart stays in view; as a full page it does not.
  bool _inSidebar(BuildContext context) =>
      SidebarScope.maybeOf(context) != null;

  /// Draw [route] beside the chart, or take it away.
  void _show(RouteDto? route) {
    _showing = route != null;
    widget.onShow?.call(route);
  }

  Future<void> _tap(RouteSummaryDto r) async {
    if (_open == r.id) {
      _openSeq++;
      setState(() => _open = null);
      if (_sidebar) _show(null);
      return;
    }
    await _openRow(r.id, show: _sidebar);
  }

  Future<void> _openRow(String id, {required bool show}) async {
    final seq = ++_openSeq;
    try {
      final route = await widget.api.getRoute(id);
      if (!mounted || seq != _openSeq) return;
      setState(() {
        _open = id;
        _openRoute = route;
        _error = null;
      });
      if (show) _show(route);
    } catch (e) {
      if (mounted && seq == _openSeq) {
        setState(() => _error = failedText('Could not read the route', e));
      }
    }
  }

  /// Keep the followed route's summary for the list's first row.
  Future<void> _pin() async {
    final id = _activeId;
    if (id == null) {
      _pinned = null;
      return;
    }
    for (final r in _routes) {
      if (r.id == id) {
        _pinned = r;
        return;
      }
    }
    if (_pinned?.id == id) return;
    final summary = await _summaryOf(id);
    if (summary == null || !mounted || _activeId != id) return;
    setState(() => _pinned = summary);
  }

  /// A route's summary read from the route itself; null if it cannot be.
  Future<RouteSummaryDto?> _summaryOf(String id) async {
    try {
      final route = await widget.api.getRoute(id);
      var nm = 0.0;
      for (var i = 0; i + 1 < route.points.length; i++) {
        nm += widget.api
            .rangeBearing(route.points[i].pos, route.points[i + 1].pos)
            .distanceNm;
      }
      return RouteSummaryDto(
        id: id,
        name: route.name,
        lengthNm: nm,
        points: route.points.length,
      );
    } catch (_) {
      // The row simply is not listed first.
      return null;
    }
  }

  Future<void> _readFirst() async {
    final id = widget.initialOpenId;
    if (id == null) return;
    final summary = await _summaryOf(id);
    if (mounted) setState(() => _first = summary);
  }

  /// The rows: the followed route first, then the one the page opened for,
  /// then the loaded ones.
  List<RouteSummaryDto> get _rows {
    // Stopping keeps the row listed (without its tag) until the next reload.
    final pinned = _pinned;
    final first = _first?.id == pinned?.id ? null : _first;
    final top = [?pinned, ?first];
    if (top.isEmpty) return _routes;
    return [...top, ..._routes.where((r) => top.every((t) => t.id != r.id))];
  }

  Widget _legs(TextTheme text, {required bool following}) {
    final pts = _openRoute?.points ?? const <WaypointDto>[];
    if (pts.length < 2) {
      return Text(
        'No legs',
        key: const Key('noLegs'),
        style: DhruvaSizes.of(context).rowDetail(text),
      );
    }
    // Night has no dimmer red that still reads: there the weight alone says it.
    final grey = Theme.of(context).extension<DhruvaColors>()?.stale;
    // The leg being sailed ends at the next point. On the way to the first
    // point the boat is on no leg: none is bold, none grey.
    final next = following ? _next : null;
    final now = next == null ? null : next - 1;
    final done = next == null ? 0 : next - 1;
    return ValueListenableBuilder<BearingMode>(
      valueListenable: widget.bearings ?? _trueOnly,
      builder: (context, mode, _) => Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          for (var i = 0; i + 1 < pts.length; i++)
            Builder(
              builder: (context) {
                String line;
                try {
                  final leg = legInfo(
                    widget.api,
                    pts[i].pos,
                    pts[i + 1].pos,
                    mode,
                  );
                  line =
                      'Leg ${i + 1}: ${leg.label} · '
                      '${InstrumentStrip.distance(leg.distanceNm)} nm';
                } catch (_) {
                  line = 'Leg ${i + 1}: no reading';
                }
                var style = DhruvaSizes.of(context).rowDetail(text);
                if (next != null) {
                  style = style?.copyWith(
                    color: i < done ? grey : null,
                    fontWeight: i == now ? FontWeight.w700 : FontWeight.normal,
                  );
                }
                return Text(line, key: Key('leg_${_open}_$i'), style: style);
              },
            ),
        ],
      ),
    );
  }

  StreamSubscription<EngineEventDto>? _sub;
  late final GpxFiles _files = widget.files ?? const DefaultGpxFiles();

  @override
  void initState() {
    super.initState();
    // Subscribe first, then read: a change in between arrives as an event.
    // An import adds routes while this page is open.
    _activeId = widget.activeId;
    _next = widget.api.activeRouteNext();
    _sub = widget.api.events().listen((e) {
      if (!mounted) return;
      if (e.kind == EngineEventKind.dataStore) {
        setState(() => _down = e.dataStore != null);
        _reload();
      }
      if (e.kind == EngineEventKind.dataChanged) _reload();
    });
    _down = isDataFileDown(widget.api);
    widget.changes?.addListener(_followMayHaveChanged);
    _scroll.addListener(() {
      if (_scroll.position.extentAfter < 400) _loadMore();
    });
    _start();
  }

  /// Following started, stopped or ended elsewhere: the list follows.
  void _followMayHaveChanged() {
    final read = widget.readActiveId;
    if (!mounted || read == null) return;
    final now = read();
    final next = widget.api.activeRouteNext();
    if (now == _activeId && next == _next) return;
    setState(() {
      _activeId = now;
      _next = next;
    });
    // A stopped route stays listed until the next reload, as after Stop.
    if (now != null) unawaited(_pin());
  }

  /// The first read. The route asked for, else the followed one, is then
  /// open and shown beside the chart: the chart draws the followed one
  /// already, and keeps the open one drawn after Stop.
  Future<void> _start() async {
    final seq = _openSeq;
    await _reload();
    await _readFirst();
    final id = widget.initialOpenId ?? _activeId;
    // A row tapped meanwhile wins.
    if (id == null || !mounted || seq != _openSeq) return;
    await _openRow(id, show: _sidebar);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _sidebar = _inSidebar(context);
  }

  @override
  void dispose() {
    // Leaving the page takes its route off the chart. After the frame: the
    // chart cannot be rebuilt while this one is being taken down.
    if (_sidebar && _showing) {
      final onShow = widget.onShow;
      WidgetsBinding.instance.addPostFrameCallback((_) => onShow?.call(null));
    }
    widget.changes?.removeListener(_followMayHaveChanged);
    _sub?.cancel();
    _scroll.dispose();
    super.dispose();
  }

  /// Start again from the first page.
  Future<void> _reload() async {
    final generation = ++_generation;
    _loading = false;
    await _load(generation, 0, replace: true);
  }

  Future<void> _loadMore() async {
    if (_loading || _routes.length >= _total) return;
    await _load(_generation, _routes.length, replace: false);
  }

  /// An unreadable list is told on the page, never a red screen.
  Future<void> _load(
    int generation,
    int offset, {
    required bool replace,
  }) async {
    _loading = true;
    try {
      final r = await widget.api.listRoutesPage(offset, routesPageSize);
      if (!mounted || generation != _generation) return;
      setState(() {
        _routes = replace ? [...r.routes] : [..._routes, ...r.routes];
        _total = r.total;
        _error = null;
      });
    } catch (e) {
      if (!mounted || generation != _generation) return;
      setState(() => _error = failedText('Could not read the routes', e));
    } finally {
      if (generation == _generation) _loading = false;
    }
    if (mounted && generation == _generation) await _pin();
  }

  Future<void> _run(FutureOr<void> Function() action) async {
    try {
      await action();
      if (mounted) setState(() => _error = null);
    } on BridgeError catch (e) {
      if (mounted) setState(() => _error = e.message);
    }
  }

  Future<void> _follow(RouteSummaryDto r) => _run(() async {
    final route = await widget.api.getRoute(r.id);
    await widget.api.activateRoute(r.id);
    if (mounted) {
      setState(() {
        _activeId = r.id;
        _next = widget.api.activeRouteNext();
      });
      await _pin();
    }
    widget.onActivate(route);
  });

  /// Stop following; the page stays as it is. It then shows what the
  /// chart reports: a refused stop keeps the route followed.
  void _stopOnly() {
    widget.onStopFollowing();
    final read = widget.readActiveId;
    if (mounted) setState(() => _activeId = read?.call());
  }

  /// The Stop button asks first. Then narrow goes back to the chart, as
  /// Follow does; the sidebar list stays.
  Future<void> _stop(RouteSummaryDto r) async {
    bool still() => _activeId == r.id;
    final ok = await confirmStopFollowing(
      context,
      r.name,
      changes: widget.changes,
      still: still,
    );
    if (!ok || !mounted || !still()) return;
    final close = !_inSidebar(context);
    _stopOnly();
    if (close) Navigator.of(context).pop();
  }

  /// Show (on a phone): the chart draws the route and closes the page.
  Future<void> _showOnChart(RouteSummaryDto r) => _run(() async {
    final route = await widget.api.getRoute(r.id);
    if (mounted) widget.onShow?.call(route);
  });

  /// Skip: off at the last point.
  QuietAction _skip(RouteSummaryDto r) {
    final next = _next;
    return QuietAction(
      key: Key('skip_${r.id}'),
      label: 'Skip',
      onPressed: next == null || next >= r.points - 1
          ? null
          : () => widget.onSkip?.call(r.id, next),
    );
  }

  /// The rows are changed where they are: a reload would go back to the
  /// first page.
  Future<void> _rename(RouteSummaryDto r) async {
    final name = (await askText(
      context,
      title: 'Rename route',
      initial: r.name,
    ))?.trim();
    if (name == null || name.isEmpty || name == r.name || !mounted) return;
    try {
      await widget.api.renameRoute(r.id, name);
    } on BridgeError catch (e) {
      if (mounted) setState(() => _error = actionErrorText(widget.api, e));
      return;
    }
    // Also when the page has gone meanwhile: the chart is still there.
    widget.onRenamed?.call(r.id, name);
    if (!mounted) return;
    RouteSummaryDto renamed(RouteSummaryDto s) => s.id != r.id
        ? s
        : RouteSummaryDto(
            id: s.id,
            name: name,
            lengthNm: s.lengthNm,
            points: s.points,
          );
    setState(() {
      _error = null;
      _routes = [for (final s in _routes) renamed(s)];
      if (_pinned case final s?) _pinned = renamed(s);
      if (_first case final s?) _first = renamed(s);
      if (_openRoute case final o? when o.id == r.id) {
        _openRoute = RouteDto(id: o.id, name: name, points: o.points);
      }
    });
  }

  Future<void> _delete(RouteSummaryDto r) async {
    final active = r.id == _activeId;
    final ok = await confirmDelete(
      context,
      title: 'Delete route?',
      body: active
          ? 'Stop following and delete ${r.name}?'
          : '"${r.name}" will be deleted. This cannot be undone.',
    );
    if (!ok || !mounted) return;
    await _run(() async {
      // The engine stops following itself, and only when the delete will
      // go ahead: a failed delete keeps the route followed.
      await widget.api.deleteRoute(r.id);
      if (active && mounted) setState(() => _activeId = null);
      widget.onRouteDeleted(r.id);
      if (_open == r.id) _open = null;
      if (_first?.id == r.id) _first = null;
      if (mounted) await _reload();
    });
  }

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final sizes = DhruvaSizes.of(context);
    final top = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: EdgeInsets.all(sizes.pagePad),
          child: MainButton(
            key: const Key('newRouteButton'),
            minimumSize: Size(0, sizes.button),
            onPressed: widget.onNew,
            icon: const Icon(Icons.add),
            label: const Text('New route'),
          ),
        ),
        if (_error != null && !_down)
          Padding(
            padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
            child: Text(_error!, style: sizes.rowDetail(text)),
          ),
      ],
    );
    final rows = _rows;
    return DhruvaPage(
      api: widget.api,
      title: 'Routes',
      actions: [
        GpxMenuButton(
          api: widget.api,
          files: _files,
          onShowBounds: widget.onShowBounds,
          exportName: 'routes',
          export: const ExportSelectionDto(
            waypoints: [],
            routes: null,
            tracks: [],
          ),
        ),
      ],
      child: TopThenList(
        top: top,
        empty: Text(
          _down ? notAvailable : 'No routes yet',
          style: sizes.rowTitle(text),
        ),
        controller: _scroll,
        padding: QuietRow.listPadding(sizes),
        itemCount: _down ? 0 : rows.length,
        separatorBuilder: (_, _) => QuietRow.separator(sizes),
        itemBuilder: (context, i) {
          final r = rows[i];
          final active = r.id == _activeId;
          return QuietRow(
            key: Key('routeRow_${r.id}'),
            title: r.name,
            fullWhenOpen: true,
            detailLead: active ? 'Following' : null,
            mainFirst: !active,
            detail:
                '${InstrumentStrip.distance(r.lengthNm)} nm · '
                '${r.points} points',
            open: _open == r.id && _openRoute?.id == r.id,
            onTap: () => _tap(r),
            body: _open == r.id ? _legs(text, following: active) : null,
            actions: [
              QuietAction(
                key: Key('activate_${r.id}'),
                label: active ? 'Stop' : 'Follow',
                onPressed: active ? () => _stop(r) : () => _follow(r),
              ),
              if (active) _skip(r),
              if (!active && !_sidebar)
                QuietAction(
                  key: Key('show_${r.id}'),
                  label: 'Show',
                  onPressed: () => _showOnChart(r),
                ),
              QuietAction(
                key: Key('edit_${r.id}'),
                label: 'Edit',
                onPressed: () => _run(
                  () async => widget.onEdit(await widget.api.getRoute(r.id)),
                ),
              ),
            ],
            more: [
              QuietAction(
                key: Key('rename_${r.id}'),
                label: 'Rename',
                onPressed: () => _rename(r),
              ),
              QuietAction(
                key: Key('export_${r.id}'),
                label: 'Export',
                onPressed: () => exportGpx(
                  context,
                  api: widget.api,
                  files: _files,
                  sel: ExportSelectionDto(
                    waypoints: const [],
                    routes: [r.id],
                    tracks: const [],
                  ),
                  fileName: gpxExportName(r.name),
                ),
              ),
              QuietAction(
                key: Key('delete_${r.id}'),
                label: 'Delete',
                onPressed: () => _delete(r),
              ),
            ],
          );
        },
      ),
    );
  }
}
