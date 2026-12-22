// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../gpx/gpx_actions.dart';
import '../settings/ui_prefs.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/instrument_strip.dart';
import '../theme.dart';
import 'leg_text.dart';

/// Saved routes: name, length, points, and Activate / Edit / Delete.
/// Activating or editing returns to the chart through the callbacks.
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
    this.bearings,
    this.files,
    this.onShowBounds,
  });

  /// The files GPX needs; the real ones when null.
  final GpxFiles? files;

  /// Show the imported items on the chart.
  final ValueChanged<BoundsDto>? onShowBounds;

  /// True, magnetic or both for the leg bearings; True when null.
  final ValueListenable<BearingMode>? bearings;

  final EngineApi api;

  /// The route being followed, if known.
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

  final _trueOnly = ValueNotifier(BearingMode.trueOnly);

  /// The route whose legs are shown, and its points.
  String? _open;
  RouteDto? _openRoute;

  Future<void> _toggle(String id) async {
    if (_open == id) {
      setState(() => _open = null);
      return;
    }
    try {
      final route = await widget.api.getRoute(id);
      if (!mounted) return;
      setState(() {
        _open = id;
        _openRoute = route;
        _error = null;
      });
    } catch (e) {
      setState(() => _error = 'Could not read the route: ${errorText(e)}');
    }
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
    _sub = widget.api.events().listen((e) {
      if (e.kind == EngineEventKind.dataChanged && mounted) _reload();
    });
    _scroll.addListener(() {
      if (_scroll.position.extentAfter < 400) _loadMore();
    });
    _reload();
  }

  @override
  void dispose() {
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
  }

  Future<void> _run(FutureOr<void> Function() action) async {
    try {
      await action();
      if (mounted) setState(() => _error = null);
    } on BridgeError catch (e) {
      if (mounted) setState(() => _error = e.message);
    }
  }

  Future<void> _delete(RouteSummaryDto r) async {
    final ok = await confirmDelete(
      context,
      title: 'Delete route?',
      body: '"${r.name}" will be deleted. This cannot be undone.',
    );
    if (!ok || !mounted) return;
    await _run(() async {
      await widget.api.deleteRoute(r.id);
      widget.onRouteDeleted(r.id);
      await _reload();
    });
  }

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    return DhruvaPage(
      api: widget.api,
      title: 'Routes',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.all(12),
            child: Row(
              children: [
                Expanded(
                  child: FilledButton.icon(
                    key: const Key('newRouteButton'),
                    style: FilledButton.styleFrom(
                      minimumSize: Size(0, DhruvaSizes.of(context).button),
                    ),
                    onPressed: widget.onNew,
                    icon: const Icon(Icons.add),
                    label: const Text('New route'),
                  ),
                ),
                if (widget.activeId != null) ...[
                  const SizedBox(width: 12),
                  Expanded(
                    child: OutlinedButton(
                      key: const Key('stopFollowingButton'),
                      style: OutlinedButton.styleFrom(
                        minimumSize: Size(0, DhruvaSizes.of(context).button),
                      ),
                      onPressed: widget.onStopFollowing,
                      child: const Text('Stop following'),
                    ),
                  ),
                ],
              ],
            ),
          ),
          Padding(
            padding: EdgeInsets.symmetric(
              horizontal: DhruvaSizes.of(context).pagePad,
            ),
            child: Align(
              alignment: Alignment.centerLeft,
              child: GpxButtons(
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
            ),
          ),
          if (_error != null)
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 16),
              child: Text(_error!, style: text.titleMedium),
            ),
          Expanded(
            child: _routes.isEmpty
                ? Center(child: Text('No routes yet', style: text.titleLarge))
                : ListView.separated(
                    controller: _scroll,
                    padding: const EdgeInsets.all(12),
                    itemCount: _routes.length,
                    separatorBuilder: (_, _) => const Divider(height: 24),
                    itemBuilder: (context, i) {
                      final r = _routes[i];
                      return Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          InkWell(
                            key: Key('routeRow_${r.id}'),
                            onTap: () => _toggle(r.id),
                            child: ConstrainedBox(
                              constraints: BoxConstraints(
                                minHeight: DhruvaSizes.of(context).button,
                              ),
                              child: Align(
                                alignment: Alignment.centerLeft,
                                child: Row(
                                  children: [
                                    Expanded(
                                      child: Text(
                                        r.name,
                                        style: text.titleLarge,
                                      ),
                                    ),
                                    Icon(
                                      _open == r.id
                                          ? Icons.expand_less
                                          : Icons.expand_more,
                                    ),
                                  ],
                                ),
                              ),
                            ),
                          ),
                          Text(
                            '${InstrumentStrip.distance(r.lengthNm)} nm · '
                            '${r.points} points'
                            '${r.id == widget.activeId ? ' · ACTIVE' : ''}',
                            style: text.titleMedium,
                          ),
                          if (_open == r.id) ...[
                            SizedBox(height: DhruvaSizes.of(context).gapSmall),
                            _legs(text),
                          ],
                          SizedBox(height: DhruvaSizes.of(context).gapSmall),
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            children: [
                              FilledButton(
                                key: Key('activate_${r.id}'),
                                style: FilledButton.styleFrom(
                                  minimumSize: DhruvaSizes.of(context)
                                      .rowButton,
                                ),
                                onPressed: () => _run(() async {
                                  final route = await widget.api.getRoute(r.id);
                                  await widget.api.activateRoute(r.id);
                                  widget.onActivate(route);
                                }),
                                child: const Text('Activate'),
                              ),
                              OutlinedButton(
                                key: Key('edit_${r.id}'),
                                style: OutlinedButton.styleFrom(
                                  minimumSize: DhruvaSizes.of(context)
                                      .rowButton,
                                ),
                                onPressed: () => _run(
                                  () async => widget.onEdit(
                                    await widget.api.getRoute(r.id),
                                  ),
                                ),
                                child: const Text('Edit'),
                              ),
                              OutlinedButton(
                                key: Key('export_${r.id}'),
                                style: OutlinedButton.styleFrom(
                                  minimumSize: DhruvaSizes.of(context)
                                      .rowButton,
                                ),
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
                                child: const Text('Export'),
                              ),
                              OutlinedButton(
                                key: Key('delete_${r.id}'),
                                style: OutlinedButton.styleFrom(
                                  minimumSize: DhruvaSizes.of(context)
                                      .rowButton,
                                ),
                                onPressed: () => _delete(r),
                                child: const Text('Delete'),
                              ),
                            ],
                          ),
                        ],
                      );
                    },
                  ),
          ),
        ],
      ),
    );
  }
}
