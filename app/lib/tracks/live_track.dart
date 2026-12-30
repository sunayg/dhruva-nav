// SPDX-License-Identifier: GPL-3.0-or-later

/// The path of the track being recorded, drawn behind the boat.
library;

import 'package:flutter_map/flutter_map.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../map/overlays.dart' show trackLines;
import '../theme.dart';

/// The newest points of the recording: read from the engine once for each
/// recording, then grown by the fixes. Only a drawing; the track itself is
/// the engine's, and so is the rule for its gaps.
class LiveTrack extends ChangeNotifier {
  LiveTrack(this.api);

  final EngineApi api;

  static const _max = 2000;
  static const _stepM = 10.0;

  /// The engine's TRACK_GAP_AFTER: longer than this with nothing recorded is
  /// a gap.
  static const _gapMs = 30000;

  /// The engine's MAX_NAV_ACCURACY_M (`usable_for_nav`).
  static const _maxAccuracyM = 100.0;

  String? _id;
  List<TrackPointDto> _points = [];

  /// The fixes that came while the engine was still being asked.
  List<PositionFixDto>? _early;

  /// The time of the last fix that could be recorded, drawn or not.
  int? _lastMs;

  /// Counts the recordings: a reply for an older one is dropped.
  int _read = 0;

  /// The track being recorded; null: none.
  String? get recordingId => _id;

  /// Oldest first.
  List<TrackPointDto> get points => _points;

  /// The engine records [recordingId] now (null: nothing).
  Future<void> sync(String? recordingId) async {
    if (recordingId == _id) return;
    final read = ++_read;
    _id = recordingId;
    _points = [];
    _lastMs = null;
    _early = recordingId == null ? null : [];
    notifyListeners();
    if (recordingId == null) return;
    List<TrackPointDto> before = const [];
    try {
      before = await api.recordingPath(_max);
    } on BridgeError {
      // Not read: the line starts with the fixes from here on.
    }
    if (read != _read) return;
    final early = _early!;
    _early = null;
    _points = [...before];
    _lastMs = before.lastOrNull?.timeMs?.toInt();
    early.forEach(_append);
    notifyListeners();
  }

  /// Whether the engine records [fix]: the same rule as its own.
  static bool _recorded(PositionFixDto fix) {
    final accuracy = fix.accuracyM;
    return fix.pos.lat.isFinite &&
        fix.pos.lon.isFinite &&
        (accuracy == null || (accuracy.isFinite && accuracy <= _maxAccuracyM));
  }

  void onFix(PositionFixDto fix) {
    if (_id == null || !_recorded(fix)) return;
    final early = _early;
    if (early != null) {
      early.add(fix);
    } else if (_append(fix)) {
      notifyListeners();
    }
  }

  /// A point starts a new segment when the fix before it that could be
  /// recorded is more than [_gapMs] older: a boat at rest adds no points,
  /// but it is not a gap. Such a point is drawn however near it is.
  bool _append(PositionFixDto fix) {
    final ms = fix.timeMs.toInt();
    final before = _lastMs;
    _lastMs = ms;
    final gap = before != null && (ms - before).abs() > _gapMs;
    final last = _points.lastOrNull;
    if (last != null &&
        !gap &&
        api.rangeBearing(last.pos, fix.pos).distanceNm * 1852 < _stepM) {
      return false;
    }
    final segment = last == null ? 0 : last.segment + (gap ? 1 : 0);
    _points.add(
      TrackPointDto(pos: fix.pos, timeMs: fix.timeMs, segment: segment),
    );
    if (_points.length > _max) _points.removeAt(0);
    return true;
  }

  @override
  void dispose() {
    _read++;
    super.dispose();
  }
}

/// The dotted line of [live]. With the recorded track also shown whole
/// ([from] is the newest point it had), only what came after it, so that
/// nothing is drawn twice.
class LiveTrackLayer extends StatelessWidget {
  const LiveTrackLayer({super.key, required this.live, this.from});

  final LiveTrack live;
  final TrackPointDto? from;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: live,
    builder: (context, _) {
      var points = live.points;
      final at = from;
      if (at != null) {
        final i = points.lastIndexWhere((p) => identical(p, at));
        if (i >= 0) points = points.sublist(i);
      }
      final lines = trackLines(points);
      if (lines.isEmpty) return const SizedBox.shrink();
      return PolylineLayer(
        key: const Key('liveTrack'),
        polylines: [
          for (final line in lines)
            Polyline(
              points: line,
              strokeWidth: DhruvaSizes.of(context).outlineWidth,
              color: Theme.of(context).extension<DhruvaColors>()!.boat,
              pattern: const StrokePattern.dotted(),
            ),
        ],
      );
    },
  );
}
