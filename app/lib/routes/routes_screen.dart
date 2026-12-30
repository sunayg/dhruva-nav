// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../gpx/gpx_actions.dart';
import '../layout/sidebar.dart';
import '../map/bounds.dart';
import '../settings/ui_prefs.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/instrument_strip.dart';
import '../theme.dart';
import '../widgets/quiet_row.dart';
import 'leg_text.dart';

/// Saved routes as quiet rows: name, length and points; a row opens to its
/// legs and buttons (Follow, Edit; Export and Delete under ⋯). The route
/// being followed sits first, tagged, and is open when the page opens.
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
    this.onPreview,
  });

  /// The files GPX needs; the real ones when null.
  final GpxFiles? files;

  /// Show the imported items on the chart.
  final ValueChanged<BoundsDto>? onShowBounds;

  /// Wide: move the chart to a route without closing the page.
  final ValueChanged<BoundsDto>? onPreview;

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

  /// The followed route's summary, kept even when it is not on a loaded
  /// page; it is shown first and never repeated below.
  RouteSummaryDto? _pinned;

  /// In the sidebar the chart stays in view; as a full page it does not.
  bool _inSidebar(BuildContext context) =>
      SidebarScope.maybeOf(context) != null;

  Future<void> _tap(RouteSummaryDto r) async {
    if (_open == r.id) {
      setState(() => _open = null);
      return;
    }
    await _openRow(r.id, preview: _inSidebar(context));
  }

  Future<void> _openRow(String id, {required bool preview}) async {
    try {
      final route = await widget.api.getRoute(id);
      if (!mounted) return;
      setState(() {
        _open = id;
        _openRoute = route;
        _error = null;
      });
      if (preview && route.points.isNotEmpty) {
        widget.onPreview?.call(
          boundsOfPoints([for (final w in route.points) w.pos]),
        );
      }
    } catch (e) {
      if (mounted) {
        setState(() => _error = 'Could not read the route: ${errorText(e)}');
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
    try {
      final route = await widget.api.getRoute(id);
      var nm = 0.0;
      for (var i = 0; i + 1 < route.points.length; i++) {
        nm += widget.api
            .rangeBearing(route.points[i].pos, route.points[i + 1].pos)
            .distanceNm;
      }
      if (!mounted || _activeId != id) return;
      setState(
        () => _pinned = RouteSummaryDto(
          id: id,
          name: route.name,
          lengthNm: nm,
          points: route.points.length,
        ),
      );
    } catch (_) {
      // The row simply is not pinned.
    }
  }

  /// The rows: the followed route first, then the loaded ones.
  List<RouteSummaryDto> get _rows {
    // Stopping keeps the row listed (without its tag) until the next reload.
    final pinned = _pinned;
    if (pinned == null) return _routes;
    return [pinned, ..._routes.where((r) => r.id != pinned.id)];
  }

  Widget _legs(TextTheme text) {
    final pts = _openRoute?.points ?? const <WaypointDto>[];
    if (pts.length < 2) {
      return Text('No legs', key: const Key('noLegs'), style: text.titleMedium);
    }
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
                return Text(
                  line,
                  key: Key('leg_${_open}_$i'),
                  style: text.titleMedium,
                );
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
    if (now == _activeId) return;
    setState(() => _activeId = now);
    // A stopped route stays listed until the next reload, as after Stop.
    if (now != null) unawaited(_pin());
  }

  /// The first read; the followed route is then open, without a preview.
  Future<void> _start() async {
    await _reload();
    final id = _activeId;
    if (id != null && mounted) await _openRow(id, preview: false);
  }

  @override
  void dispose() {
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
      setState(() => _error = 'Could not read the routes: ${errorText(e)}');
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
      setState(() => _activeId = r.id);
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

  /// The Stop following button: narrow goes back to the chart, as Follow
  /// does; the sidebar list stays.
  void _stop() {
    final close = !_inSidebar(context);
    _stopOnly();
    if (close) Navigator.of(context).pop();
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
            child: Text(_error!, style: text.titleMedium),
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
          style: text.titleLarge,
        ),
        controller: _scroll,
        padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
        itemCount: _down ? 0 : rows.length,
        separatorBuilder: (_, _) => const Divider(),
        itemBuilder: (context, i) {
          final r = rows[i];
          final active = r.id == _activeId;
          return QuietRow(
            key: Key('routeRow_${r.id}'),
            title: r.name,
            tag: active ? const Text('FOLLOWING') : null,
            detail:
                '${InstrumentStrip.distance(r.lengthNm)} nm · '
                '${r.points} points',
            open: _open == r.id && _openRoute?.id == r.id,
            onTap: () => _tap(r),
            body: _open == r.id ? _legs(text) : null,
            actions: [
              QuietAction(
                key: Key('activate_${r.id}'),
                label: active ? 'Stop following' : 'Follow',
                onPressed: active ? _stop : () => _follow(r),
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
