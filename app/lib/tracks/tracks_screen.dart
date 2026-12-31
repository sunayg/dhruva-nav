// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../gpx/gpx_actions.dart';
import '../layout/sidebar.dart';
import '../map/bounds.dart';
import '../marks/mark_here.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/instrument_strip.dart';
import '../theme.dart';
import '../widgets/quiet_row.dart';
import 'recording_chip.dart';

/// "42 min", "4 h 10 min"; under a minute is "0 min".
String durationText(int ms) {
  final min = ms < 0 ? 0 : ms ~/ 60000;
  if (min < 60) return '$min min';
  return '${min ~/ 60} h ${min % 60} min';
}

final _mobName = RegExp(r'^MOB (\d{4})-(\d\d)-(\d\d) (\d\d):(\d\d)Z$');

/// A track's name as shown. The engine names a man overboard's track in
/// UTC ("MOB 2026-12-31 07:11Z"): that one is said in local time, in the
/// form other tracks have. The stored name stays; any other name, a typed
/// one too, is shown as it is.
String trackName(String stored) {
  final m = _mobName.firstMatch(stored);
  if (m == null) return stored;
  final at = [for (var i = 1; i <= 5; i++) int.parse(m.group(i)!)];
  final utc = DateTime.utc(at[0], at[1], at[2], at[3], at[4]);
  return 'MOB ${stampText(utc.toLocal())}';
}

/// Recorded tracks as quiet rows: name, length and time; a row opens to its
/// buttons (Show on chart, Export; Rename and Delete under ⋯). The top button starts
/// and stops recording; the track being recorded sits first, tagged.
class TracksScreen extends StatefulWidget {
  const TracksScreen({
    super.key,
    required this.api,
    required this.shownId,
    required this.onShow,
    required this.onHide,
    required this.onDeleted,
    required this.onToggleTrack,
    this.changes,
    this.noPosition,
    this.onRecordingMaybeChanged,
    this.files,
    this.onShowBounds,
    this.onPreview,
    this.onRenamed,
    this.recordingState,
  });

  /// What the recording is doing, as the chart's chip says it.
  final ValueListenable<RecordingState>? recordingState;

  /// A track has a new name: what the chart shows of it takes it.
  final void Function(String id, String name)? onRenamed;

  /// The files GPX needs; the real ones when null.
  final GpxFiles? files;

  /// Show the imported items on the chart.
  final ValueChanged<BoundsDto>? onShowBounds;

  /// Move the chart to a track without closing the page.
  final ValueChanged<BoundsDto>? onPreview;

  final EngineApi api;

  /// The track drawn on the chart when the page opens; the page tracks it
  /// after that.
  final String? shownId;

  /// Draw the track. Narrow: the chart closes the page.
  final void Function(TrackDto track) onShow;
  final VoidCallback onHide;
  final void Function(String id) onDeleted;

  /// Start or stop recording (the chart's own toggle).
  final FutureOr<void> Function() onToggleTrack;

  /// No current position: Start track is off (Stop never is).
  final bool Function()? noPosition;

  /// Ticks when recording, or the position, may have changed elsewhere.
  final Listenable? changes;

  /// Told after a failed delete: the recording may have stopped anyway.
  final VoidCallback? onRecordingMaybeChanged;

  @override
  State<TracksScreen> createState() => _TracksScreenState();
}

class _TracksScreenState extends State<TracksScreen> {
  List<TrackSummaryDto> _tracks = const [];
  String? _recording;
  late bool _noPosition = widget.noPosition?.call() ?? false;
  String? _shownId;
  String? _open;
  String? _error;

  /// The data file is down: no list, only that it is not available.
  bool _down = false;

  StreamSubscription<EngineEventDto>? _sub;
  late final GpxFiles _files = widget.files ?? const DefaultGpxFiles();

  /// In the sidebar the chart stays in view; as a full page it does not.
  bool _inSidebar(BuildContext context) =>
      SidebarScope.maybeOf(context) != null;

  @override
  void initState() {
    super.initState();
    _shownId = widget.shownId;
    // Subscribe first, then read: a change in between arrives as an event.
    // An import adds tracks while this page is open.
    _sub = widget.api.events().listen((e) {
      if (!mounted) return;
      if (e.kind == EngineEventKind.dataStore) {
        setState(() => _down = e.dataStore != null);
        _read();
      }
      if (e.kind == EngineEventKind.dataChanged) _read();
    });
    _down = isDataFileDown(widget.api);
    widget.changes?.addListener(_recordingMayHaveChanged);
    widget.recordingState?.addListener(_stateChanged);
    _read();
  }

  void _stateChanged() {
    if (mounted) setState(() {});
  }

  /// Recording started or stopped elsewhere: follow it. The list is read
  /// again only when the recorded track changed.
  void _recordingMayHaveChanged() {
    if (!mounted) return;
    final now = _readRecording();
    if (now == _recording) {
      // The position may have come or gone.
      final off = widget.noPosition?.call() ?? false;
      if (off != _noPosition) setState(() => _noPosition = off);
      return;
    }
    setState(() => _recording = now);
    _read();
  }

  @override
  void dispose() {
    widget.changes?.removeListener(_recordingMayHaveChanged);
    widget.recordingState?.removeListener(_stateChanged);
    _sub?.cancel();
    super.dispose();
  }

  int _readSeq = 0;

  String? _readRecording() {
    try {
      return widget.api.recordingTrack();
    } on BridgeError {
      return null;
    }
  }

  /// An unreadable list is told on the page, never a red screen.
  Future<void> _read() async {
    // Only the newest reply counts: an older one that arrives late is dropped.
    final mine = ++_readSeq;
    try {
      final tracks = await widget.api.listTracks();
      if (!mounted || mine != _readSeq) return;
      setState(() {
        _tracks = tracks;
        _recording = _readRecording();
        _error = null;
      });
    } catch (e) {
      if (!mounted || mine != _readSeq) return;
      setState(() => _error = failedText('Could not read the tracks', e));
    }
  }

  /// The rows: the recording track first, then the newest.
  List<TrackSummaryDto> get _rows {
    final rec = _recording;
    final newest = [..._tracks]
      ..sort((a, b) => b.startedMs.compareTo(a.startedMs));
    return [
      ...newest.where((t) => t.id == rec),
      ...newest.where((t) => t.id != rec),
    ];
  }

  Future<void> _toggle() async {
    await widget.onToggleTrack();
    if (!mounted) return;
    setState(() => _recording = _readRecording());
    await _read();
  }

  /// Draw the track and move the chart to it.
  int _drawSeq = 0;

  Future<void> _draw(String id, {required bool preview}) async {
    // Only the newest request counts: a slow earlier one is dropped.
    final mine = ++_drawSeq;
    try {
      final track = await widget.api.getTrack(id);
      if (!mounted || mine != _drawSeq) return;
      setState(() => _shownId = id);
      if (preview && track.points.isNotEmpty) {
        widget.onPreview?.call(
          boundsOfPoints([for (final p in track.points) p.pos]),
        );
      }
      widget.onShow(track);
    } on BridgeError catch (e) {
      if (mounted) setState(() => _error = e.message);
    }
  }

  void _hide() {
    setState(() => _shownId = null);
    widget.onHide();
  }

  Future<void> _tap(TrackSummaryDto t) async {
    if (_open == t.id) {
      setState(() => _open = null);
      return;
    }
    setState(() => _open = t.id);
    if (_inSidebar(context) && _shownId != t.id) {
      await _draw(t.id, preview: true);
    } else if (_inSidebar(context)) {
      // Already drawn: only move the chart to it.
      try {
        final track = await widget.api.getTrack(t.id);
        if (mounted && track.points.isNotEmpty) {
          widget.onPreview?.call(
            boundsOfPoints([for (final p in track.points) p.pos]),
          );
        }
      } on BridgeError catch (e) {
        if (mounted) setState(() => _error = e.message);
      }
    }
  }

  /// Recording goes on.
  Future<void> _rename(TrackSummaryDto t) async {
    final name = (await askText(
      context,
      title: 'Rename track',
      initial: trackName(t.name),
    ))?.trim();
    if (name == null || name.isEmpty || !mounted) return;
    // Unchanged: the stored name is not rewritten.
    if (name == t.name || name == trackName(t.name)) return;
    try {
      await widget.api.renameTrack(t.id, name);
    } on BridgeError catch (e) {
      if (mounted) setState(() => _error = actionErrorText(widget.api, e));
      return;
    }
    widget.onRenamed?.call(t.id, name);
    if (mounted) await _read();
  }

  Future<void> _delete(TrackSummaryDto t) async {
    final recording = t.id == _recording;
    final ok = await confirmDelete(
      context,
      title: 'Delete track?',
      body: recording
          ? 'Stop recording and delete ${trackName(t.name)}?'
          : '"${trackName(t.name)}" will be deleted. This cannot be undone.',
    );
    if (!ok || !mounted) return;
    try {
      // The engine stops a recording itself, only once the delete has
      // begun: a failed delete keeps the recording.
      // A big track takes a while: the call is async, so the page and the
      // MOB hold stay alive meanwhile.
      await widget.api.deleteTrack(t.id);
      if (_shownId == t.id) _shownId = null;
      if (_open == t.id) _open = null;
      widget.onDeleted(t.id);
      if (mounted) setState(() => _recording = _readRecording());
      await _read();
    } on BridgeError catch (e) {
      // A failure after the engine stopped the recording: show the truth.
      if (mounted) {
        setState(() {
          _error = e.message;
          _recording = _readRecording();
        });
      }
      widget.onRecordingMaybeChanged?.call();
    }
  }

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final theme = Theme.of(context);
    final red = theme.extension<DhruvaColors>()?.mob ?? theme.colorScheme.error;
    final sizes = DhruvaSizes.of(context);
    final recording = _recording != null;
    final top = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: EdgeInsets.all(sizes.pagePad),
          // Start is the page's main button; Stop is outlined, with the dot.
          child: recording
              ? OutlinedButton(
                  key: const Key('trackToggleButton'),
                  style: OutlinedButton.styleFrom(
                    minimumSize: Size(0, sizes.button),
                  ),
                  onPressed: _toggle,
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Container(
                        key: const Key('recordingDot'),
                        width: sizes.gap,
                        height: sizes.gap,
                        decoration: BoxDecoration(
                          color: red,
                          shape: BoxShape.circle,
                        ),
                      ),
                      SizedBox(width: sizes.gap),
                      const Text('Stop track'),
                    ],
                  ),
                )
              : MainButton(
                  key: const Key('trackToggleButton'),
                  minimumSize: Size(0, sizes.button),
                  onPressed: _noPosition ? null : _toggle,
                  label: const Text('Start track'),
                ),
        ),
        if (_noPosition && !recording)
          Padding(
            padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
            child: Text(
              'Start track needs GPS.',
              textAlign: TextAlign.center,
              style: sizes.rowDetail(text),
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
      title: 'Tracks',
      actions: [
        GpxMenuButton(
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
      ],
      child: TopThenList(
        top: top,
        empty: Text(
          _down ? notAvailable : 'No tracks yet',
          style: sizes.rowTitle(text),
        ),
        padding: QuietRow.listPadding(sizes),
        itemCount: _down ? 0 : rows.length,
        separatorBuilder: (_, _) => QuietRow.separator(sizes),
        itemBuilder: (context, i) {
          final t = rows[i];
          final shown = t.id == _shownId;
          final wide = _inSidebar(context);
          final ended = t.endedMs;
          final detail =
              '${InstrumentStrip.distance(t.lengthNm)} nm'
              '${ended == null ? '' : ' · ${durationText((ended - t.startedMs).toInt())}'}';
          return QuietRow(
            key: Key('trackRow_${t.id}'),
            title: trackName(t.name),
            detailLead: t.id == _recording
                ? recordingText(
                    widget.recordingState?.value ?? RecordingState.recording,
                  )
                : null,
            detail: detail,
            open: _open == t.id,
            onTap: () => _tap(t),
            actions: [
              QuietAction(
                key: Key('show_${t.id}'),
                label: wide
                    ? (shown ? 'Hide' : 'Show')
                    : (shown ? 'Hide on chart' : 'Show on chart'),
                onPressed: shown ? _hide : () => _draw(t.id, preview: true),
              ),
              QuietAction(
                key: Key('export_${t.id}'),
                label: 'Export',
                onPressed: () => exportGpx(
                  context,
                  api: widget.api,
                  files: _files,
                  sel: ExportSelectionDto(
                    waypoints: const [],
                    routes: const [],
                    tracks: [t.id],
                  ),
                  fileName: gpxExportName(trackName(t.name)),
                ),
              ),
            ],
            more: [
              QuietAction(
                key: Key('rename_${t.id}'),
                label: 'Rename',
                onPressed: () => _rename(t),
              ),
              QuietAction(
                key: Key('delete_${t.id}'),
                label: 'Delete',
                onPressed: () => _delete(t),
              ),
            ],
          );
        },
      ),
    );
  }
}
