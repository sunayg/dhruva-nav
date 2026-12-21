// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../gpx/gpx_actions.dart';
import '../engine/ids.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/instrument_strip.dart';
import '../theme.dart';

/// Recorded tracks: name, start, length; show on the chart; delete.
class TracksScreen extends StatefulWidget {
  const TracksScreen({
    super.key,
    required this.api,
    required this.shownId,
    required this.onShow,
    required this.onHide,
    required this.onDeleted,
    this.files,
    this.onShowBounds,
  });

  /// The files GPX needs; the real ones when null.
  final GpxFiles? files;

  /// Show the imported items on the chart.
  final ValueChanged<BoundsDto>? onShowBounds;

  final EngineApi api;

  /// The track now drawn on the chart, if any.
  final String? shownId;
  final void Function(TrackDto track) onShow;
  final VoidCallback onHide;
  final void Function(String id) onDeleted;

  @override
  State<TracksScreen> createState() => _TracksScreenState();
}

class _TracksScreenState extends State<TracksScreen> {
  List<TrackSummaryDto> _tracks = const [];
  String? _error;

  StreamSubscription<EngineEventDto>? _sub;
  late final GpxFiles _files = widget.files ?? const DefaultGpxFiles();

  @override
  void initState() {
    super.initState();
    // Subscribe first, then read: a change in between arrives as an event.
    // An import adds tracks while this page is open.
    _sub = widget.api.events().listen((e) {
      if (e.kind == EngineEventKind.dataChanged && mounted) _read();
    });
    _read();
  }

  @override
  void dispose() {
    _sub?.cancel();
    super.dispose();
  }

  int _readSeq = 0;

  /// An unreadable list is told on the page, never a red screen.
  Future<void> _read() async {
    // Only the newest reply counts: an older one that arrives late is dropped.
    final mine = ++_readSeq;
    try {
      final tracks = await widget.api.listTracks();
      if (!mounted || mine != _readSeq) return;
      setState(() {
        _tracks = tracks;
        _error = null;
      });
    } catch (e) {
      if (!mounted || mine != _readSeq) return;
      setState(() => _error = 'Could not read the tracks: ${errorText(e)}');
    }
  }

  Future<void> _delete(TrackSummaryDto t) async {
    final ok = await confirmDelete(
      context,
      title: 'Delete track?',
      body: '"${t.name}" will be deleted. This cannot be undone.',
    );
    if (!ok || !mounted) return;
    try {
      // A big track takes a while: the call is async, so the page and the
      // MOB hold stay alive meanwhile.
      await widget.api.deleteTrack(t.id);
      widget.onDeleted(t.id);
      await _read();
    } on BridgeError catch (e) {
      if (mounted) setState(() => _error = e.message);
    }
  }

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    return DhruvaPage(
      api: widget.api,
      title: 'Tracks',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: EdgeInsets.fromLTRB(
              DhruvaSizes.of(context).pagePad,
              DhruvaSizes.of(context).pagePad,
              DhruvaSizes.of(context).pagePad,
              0,
            ),
            child: Align(
              alignment: Alignment.centerLeft,
              child: GpxButtons(
                api: widget.api,
                files: _files,
                onShowBounds: widget.onShowBounds,
                exportName: 'tracks',
                export: const ExportSelectionDto(
                  waypoints: [],
                  routes: [],
                  tracks: null,
                ),
              ),
            ),
          ),
          if (_error != null)
            Padding(
              padding: const EdgeInsets.all(16),
              child: Text(_error!, style: text.titleMedium),
            ),
          Expanded(
            child: _tracks.isEmpty
                ? Center(child: Text('No tracks yet', style: text.titleLarge))
                : ListView.separated(
                    padding: const EdgeInsets.all(12),
                    itemCount: _tracks.length,
                    separatorBuilder: (_, _) => const Divider(height: 24),
                    itemBuilder: (context, i) {
                      final t = _tracks[i];
                      final shown = t.id == widget.shownId;
                      return Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(t.name, style: text.titleLarge),
                          Text(
                            '${dateTimeStamp(DateTime.fromMillisecondsSinceEpoch(t.startedMs.toInt()))}'
                            ' · ${InstrumentStrip.distance(t.lengthNm)} nm',
                            style: text.titleMedium,
                          ),
                          const SizedBox(height: 8),
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            children: [
                              FilledButton(
                                key: Key('show_${t.id}'),
                                style: FilledButton.styleFrom(
                                  minimumSize: Size(
                                    140,
                                    DhruvaSizes.of(context).smallButton,
                                  ),
                                ),
                                onPressed: () async {
                                  if (shown) {
                                    widget.onHide();
                                  } else {
                                    try {
                                      final track = await widget.api.getTrack(
                                        t.id,
                                      );
                                      if (mounted) widget.onShow(track);
                                    } on BridgeError catch (e) {
                                      if (mounted) {
                                        setState(() => _error = e.message);
                                      }
                                    }
                                  }
                                },
                                child: Text(
                                  shown ? 'Hide on chart' : 'Show on chart',
                                ),
                              ),
                              OutlinedButton(
                                key: Key('export_${t.id}'),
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
                                    routes: const [],
                                    tracks: [t.id],
                                  ),
                                  fileName: gpxExportName(t.name),
                                ),
                                child: const Text('Export'),
                              ),
                              OutlinedButton(
                                key: Key('delete_${t.id}'),
                                style: OutlinedButton.styleFrom(
                                  minimumSize: DhruvaSizes.of(context)
                                      .rowButton,
                                ),
                                onPressed: () => _delete(t),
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
