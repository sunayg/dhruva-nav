// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/instrument_strip.dart';
import '../theme.dart';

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
  });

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

class _RoutesScreenState extends State<RoutesScreen> {
  List<RouteSummaryDto> _routes = const [];
  String? _error;

  @override
  void initState() {
    super.initState();
    // An unreadable list is told on the page, never a red screen.
    try {
      _routes = widget.api.listRoutes();
    } catch (e) {
      _error = 'Could not read the routes: ${errorText(e)}';
    }
  }

  void _run(void Function() action) {
    try {
      action();
      setState(() => _error = null);
    } on BridgeError catch (e) {
      setState(() => _error = e.message);
    }
  }

  Future<void> _delete(RouteSummaryDto r) async {
    final ok = await confirmDelete(
      context,
      title: 'Delete route?',
      body: '"${r.name}" will be deleted. This cannot be undone.',
    );
    if (!ok || !mounted) return;
    _run(() {
      widget.api.deleteRoute(r.id);
      widget.onRouteDeleted(r.id);
      _routes = widget.api.listRoutes();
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
          if (_error != null)
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 16),
              child: Text(_error!, style: text.titleMedium),
            ),
          Expanded(
            child: _routes.isEmpty
                ? Center(child: Text('No routes yet', style: text.titleLarge))
                : ListView.separated(
                    padding: const EdgeInsets.all(12),
                    itemCount: _routes.length,
                    separatorBuilder: (_, _) => const Divider(height: 24),
                    itemBuilder: (context, i) {
                      final r = _routes[i];
                      return Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(r.name, style: text.titleLarge),
                          Text(
                            '${InstrumentStrip.distance(r.lengthNm)} nm · '
                            '${r.points} points'
                            '${r.id == widget.activeId ? ' · ACTIVE' : ''}',
                            style: text.titleMedium,
                          ),
                          const SizedBox(height: 8),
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
                                onPressed: () => _run(() {
                                  final route = widget.api.getRoute(r.id);
                                  widget.api.activateRoute(r.id);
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
                                  () =>
                                      widget.onEdit(widget.api.getRoute(r.id)),
                                ),
                                child: const Text('Edit'),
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
