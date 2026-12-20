// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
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
  });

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

  @override
  void initState() {
    super.initState();
    // An unreadable list is told on the page, never a red screen.
    try {
      _tracks = widget.api.listTracks();
    } catch (e) {
      _error = 'Could not read the tracks: ${errorText(e)}';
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
      widget.api.deleteTrack(t.id);
      widget.onDeleted(t.id);
      setState(() {
        _tracks = widget.api.listTracks();
        _error = null;
      });
    } on BridgeError catch (e) {
      setState(() => _error = e.message);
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
                                onPressed: () {
                                  if (shown) {
                                    widget.onHide();
                                  } else {
                                    try {
                                      widget.onShow(widget.api.getTrack(t.id));
                                    } on BridgeError catch (e) {
                                      setState(() => _error = e.message);
                                    }
                                  }
                                },
                                child: Text(
                                  shown ? 'Hide on chart' : 'Show on chart',
                                ),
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
