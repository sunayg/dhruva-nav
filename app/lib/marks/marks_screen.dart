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

class _MarksScreenState extends State<MarksScreen> {
  List<WaypointDto> _marks = const [];
  String? _error;
  StreamSubscription<EngineEventDto>? _sub;
  late final GpxFiles _files = widget.files ?? const DefaultGpxFiles();

  @override
  void initState() {
    super.initState();
    // Subscribe first, then read: a change in between arrives as an event.
    _sub = widget.api.events().listen((e) {
      if (e.kind == EngineEventKind.dataChanged && mounted) {
        setState(_read);
      }
    });
    _read();
  }

  @override
  void dispose() {
    _sub?.cancel();
    super.dispose();
  }

  /// An unreadable list is told on the page, never a red screen.
  void _read() {
    try {
      _marks = widget.api.listWaypoints();
      _error = null;
    } catch (e) {
      _error = 'Could not read the marks: ${errorText(e)}';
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
      widget.api.deleteWaypoint(m.id);
      setState(_read);
    } on BridgeError catch (e) {
      setState(() => _error = e.message);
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
          Expanded(
            child: _marks.isEmpty
                ? Center(child: Text('No marks yet', style: text.titleLarge))
                : ListView.separated(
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
