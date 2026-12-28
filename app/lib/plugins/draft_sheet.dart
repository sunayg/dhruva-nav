// SPDX-License-Identifier: GPL-3.0-or-later

/// The draft sheet: what a plugin or an AI app proposes, with Approve and
/// Dismiss. The sheet approves exactly the draft it shows (by its hash). If
/// that draft changes, the new one is shown, the sheet says so and scrolls to
/// the buttons (an AI draft's warning is repeated right above them), and only
/// then does Approve wait a moment; if the engine refuses the hash, the person
/// is told. While the sheet is open
/// the draft is drawn on the chart, dashed, in the caution colour.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/position_text.dart';
import '../widgets/dhruva_page.dart' show errorText;
import '../widgets/dhruva_sheet.dart';
import 'drafts_strip.dart';
import 'panel_units.dart';

/// Up to this many points the sheet lists them all in its own column; more
/// go in a list that scrolls, so Approve and Dismiss stay in reach.
const _plainPoints = 8;

/// How much of the screen's height the scrolling list of points may take.
const _listHeightShare = 0.4;

/// How long Approve is off after the draft shown changes, so a tap meant for
/// the old text does nothing.
const _approvePause = Duration(seconds: 1);

/// Above this text scale the two answers no longer fit side by side on a
/// narrow phone.
const _stackAbove = 1.2;

const _gone = 'That proposal is gone.';
const _changedText = 'This proposal changed. Look at it again.';

String _kindName(DraftKindDto k) => switch (k) {
  DraftKindDto.route => 'Route',
  DraftKindDto.marks => 'Marks',
  DraftKindDto.track => 'Track',
  DraftKindDto.startRoute => 'Start following',
  DraftKindDto.pluginRun => 'Download',
};

/// What the sheet shows, with its two buttons.
class DraftSheetBody extends StatelessWidget {
  const DraftSheetBody({
    super.key,
    required this.draft,
    required this.busy,
    required this.error,
    required this.onApprove,
    required this.onDismiss,
    this.held = false,
    this.changed = false,
    this.decisionKey,
    this.units = const PanelUnits(),
  });

  final DraftDto draft;

  /// The user's time zone, for the times of a route's points.
  final PanelUnits units;

  /// Approve is in flight.
  final bool busy;

  /// The draft just changed: Approve waits.
  final bool held;

  /// The draft is not the one the sheet opened with.
  final bool changed;

  /// Marks what belongs to the decision (the warning and the buttons), so the
  /// sheet can scroll to it.
  final Key? decisionKey;

  /// Why the last Approve failed, if it did.
  final String? error;
  final VoidCallback onApprove;
  final VoidCallback onDismiss;

  Widget _yes(DhruvaSizes sizes, String label) => FilledButton(
    key: const Key('draftApprove'),
    style: FilledButton.styleFrom(
      minimumSize: Size(sizes.buttonMinWidth, sizes.button),
    ),
    onPressed: busy || held ? null : onApprove,
    child: Text(label),
  );

  Widget _no(DhruvaSizes sizes) => OutlinedButton(
    key: const Key('draftDismiss'),
    style: OutlinedButton.styleFrom(
      minimumSize: Size(sizes.buttonMinWidth, sizes.button),
    ),
    onPressed: busy ? null : onDismiss,
    child: const Text('Dismiss'),
  );

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final sizes = DhruvaSizes.of(context);
    final name = draft.name;
    final points = draft.points;
    final warning = draft.warning;
    final checkNote = draft.checkNote;
    // The warning is often one of the check's own lines: said once.
    final noted = warning != null && (checkNote?.contains(warning) ?? false);
    return Padding(
      padding: EdgeInsets.all(sizes.pagePad),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(
            '${draft.proposer} proposes',
            style: theme.textTheme.titleLarge?.copyWith(
              color: scheme.primary,
              fontWeight: FontWeight.w800,
            ),
          ),
          SizedBox(height: sizes.gapSmall),
          Text(
            name == null || name.isEmpty
                ? _kindName(draft.kind)
                : '${_kindName(draft.kind)}: $name',
            style: theme.textTheme.titleMedium,
          ),
          SizedBox(height: sizes.gapSmall),
          Text(draft.summary, style: theme.textTheme.bodyLarge),
          if (warning != null && !noted) ...[
            SizedBox(height: sizes.gapSmall),
            DraftWarning(warning, key: const Key('draftWarning')),
          ],
          if (checkNote != null) ...[
            SizedBox(height: sizes.gapSmall),
            if (noted)
              DraftWarning(checkNote, key: const Key('draftCheckNote'))
            else
              Text(
                checkNote,
                key: const Key('draftCheckNote'),
                style: theme.textTheme.bodyMedium,
              ),
          ],
          if (draft.note case final note? when note.isNotEmpty) ...[
            SizedBox(height: sizes.gapSmall),
            Text(
              '“$note” — ${draft.proposer}',
              style: theme.textTheme.bodyMedium?.copyWith(
                fontStyle: FontStyle.italic,
                color: scheme.onSurfaceVariant,
              ),
            ),
          ],
          SizedBox(height: sizes.gap),
          if (points.length <= _plainPoints)
            Column(
              key: const Key('draftPoints'),
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [for (final p in points) _PointRow(p, units)],
            )
          else
            // A long trip: the list scrolls, and builds only what is on
            // screen. The buttons below it stay where they are.
            SizedBox(
              height: MediaQuery.sizeOf(context).height * _listHeightShare,
              child: ListView.builder(
                key: const Key('draftPoints'),
                itemCount: points.length,
                itemBuilder: (_, i) => _PointRow(points[i], units),
              ),
            ),
          SizedBox(height: sizes.gap),
          Column(
            key: decisionKey,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (changed) ...[
                Text(
                  _changedText,
                  key: const Key('draftChanged'),
                  style: theme.textTheme.titleMedium?.copyWith(
                    fontWeight: FontWeight.w800,
                  ),
                ),
                SizedBox(height: sizes.gapSmall),
              ],
              // Again, where the eye is when Approve is tapped.
              if (draft.fromAi && warning != null) ...[
                DraftWarning(warning, key: const Key('draftWarningAtButtons')),
                SizedBox(height: sizes.gapSmall),
              ],
              if (error case final why?) ...[
                Text(
                  why,
                  key: const Key('draftError'),
                  style: theme.textTheme.bodyMedium?.copyWith(
                    color: scheme.error,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                SizedBox(height: sizes.gapSmall),
              ],
              // A word breaks in two beside another button at large text, so
              // the answers are then one under the other; a download's
              // always are.
              if (draft.kind == DraftKindDto.pluginRun ||
                  MediaQuery.textScalerOf(context).scale(16) >
                      16 * _stackAbove) ...[
                _yes(
                  sizes,
                  draft.kind == DraftKindDto.pluginRun ? 'Download' : 'Approve',
                ),
                SizedBox(height: sizes.gap),
                _no(sizes),
              ] else
                Row(
                  children: [
                    Expanded(child: _yes(sizes, 'Approve')),
                    SizedBox(width: sizes.gap),
                    Expanded(child: _no(sizes)),
                  ],
                ),
            ],
          ),
        ],
      ),
    );
  }
}

/// Where a point is, in the app's position format (degrees and minutes).
String _position(DraftPointDto p) =>
    '${formatLat(p.at.lat)} ${formatLon(p.at.lon)}';

/// One point of the draft: its name (and time, in the user's zone, if it has
/// one), where it is, and its note. A time that cannot be shown is "—".
class _PointRow extends StatelessWidget {
  const _PointRow(this.point, this.units);

  final DraftPointDto point;
  final PanelUnits units;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final p = point;
    final eta = p.etaMs;
    final note = p.note;
    return Padding(
      padding: EdgeInsets.symmetric(vertical: sizes.gapSmall / 2),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Expanded(
                child: Text(
                  p.name.isEmpty ? _position(p) : p.name,
                  style: theme.textTheme.bodyMedium?.copyWith(
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
              if (eta != null) ...[
                SizedBox(width: sizes.gapSmall),
                Text(
                  units.dateTime(eta),
                  key: const Key('draftPointEta'),
                  style: theme.textTheme.bodyMedium,
                ),
              ],
            ],
          ),
          if (p.name.isNotEmpty)
            Text(_position(p), style: theme.textTheme.bodySmall),
          if (note != null && note.isNotEmpty)
            // Plugin text is always shown in quotes, as the draft's note is.
            Text(
              '“$note”',
              style: theme.textTheme.bodySmall?.copyWith(
                fontStyle: FontStyle.italic,
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
        ],
      ),
    );
  }
}

/// A draft with its points. The list of drafts has none ([DraftDto.points]
/// is empty); the sheet and the chart ask for the points of the one draft
/// they show.
extension DraftWithPoints on DraftDto {
  DraftDto withPoints(List<DraftPointDto> points) => DraftDto(
    id: id,
    plugin: plugin,
    sourceName: sourceName,
    kind: kind,
    name: name,
    points: points,
    pointCount: pointCount,
    summary: summary,
    note: note,
    createdMs: createdMs,
    hash: hash,
    fromAi: fromAi,
    warning: warning,
    checkNote: checkNote,
  );
}

/// Open the sheet for [draft], a draft from the list: its points are asked
/// for first, off the UI thread (it can have 10,000). [onChart] is told the
/// draft, with its points, to draw while the sheet is open, and null when it
/// closes. [say] shows a short message on the chart page. Completes when the
/// sheet is closed (or at once, with a message, if the draft is gone).
Future<void> showDraftSheet(
  BuildContext context, {
  required EngineApi api,
  required DraftDto draft,
  required ValueChanged<DraftDto?> onChart,
  required void Function(String message) say,
  PanelUnits units = const PanelUnits(),
}) async {
  final List<DraftPointDto> points;
  try {
    points = await api.draftPoints(draft.id);
  } catch (e) {
    say(errorText(e));
    return;
  }
  if (!context.mounted) return;
  if (points.isEmpty && draft.pointCount > 0) {
    say(_gone);
    return;
  }
  final shown = draft.withPoints(points);
  onChart(shown);
  return showDhruvaSheet<void>(
    context: context,
    isScrollControlled: true,
    builder: (sheet) => _DraftSheet(
      api: api,
      draft: shown,
      onChart: onChart,
      say: say,
      units: units,
      close: () {
        if (sheet.mounted) Navigator.of(sheet).pop();
      },
    ),
  ).whenComplete(() => onChart(null));
}

class _DraftSheet extends StatefulWidget {
  const _DraftSheet({
    required this.api,
    required this.draft,
    required this.onChart,
    required this.say,
    required this.close,
    required this.units,
  });

  final ValueChanged<DraftDto?> onChart;

  final EngineApi api;
  final DraftDto draft;
  final PanelUnits units;
  final void Function(String message) say;
  final VoidCallback close;

  @override
  State<_DraftSheet> createState() => _DraftSheetState();
}

class _DraftSheetState extends State<_DraftSheet> {
  StreamSubscription<EngineEventDto>? _sub;

  /// The draft on screen, the only one Approve sends.
  late DraftDto _draft = widget.draft;
  bool _busy = false;
  bool _closing = false;
  bool _held = false;
  bool _changed = false;
  final _decision = GlobalKey();
  Timer? _pause;
  String? _error;

  /// The newest look at the list; an older one still waiting gives up.
  int _look = 0;

  @override
  void initState() {
    super.initState();
    _sub = widget.api.events().listen((e) {
      if (e.plugin?.kind != PluginEventKind.draftsChanged) return;
      // While Approve is in flight its answer says what happened.
      if (!_busy) unawaited(_refresh());
    });
    // It may have changed while its points were being read.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) unawaited(_refresh());
    });
  }

  @override
  void dispose() {
    _pause?.cancel();
    _sub?.cancel();
    super.dispose();
  }

  void _close() {
    if (_closing) return;
    _closing = true;
    widget.close();
  }

  DraftDto? _listed() =>
      widget.api.drafts().where((d) => d.id == _draft.id).firstOrNull;

  void _startPause() {
    _pause?.cancel();
    _pause = Timer(_approvePause, () => setState(() => _held = false));
  }

  /// Show the draft as it is now.
  Future<void> _refresh() async {
    if (_closing) return;
    final look = ++_look;
    final now = _listed();
    if (now == null) {
      // Its plugin was turned off, its app removed, or it expired or was
      // answered elsewhere: nothing left to decide.
      if (_draft.fromAi) widget.say(_gone);
      _close();
      return;
    }
    if (listEquals(now.hash, _draft.hash)) {
      // An older change was given up: end its wait. Other drafts' news
      // does not make the wait longer.
      if (_held && !(_pause?.isActive ?? false)) _startPause();
      return;
    }
    // Off at once, before the points arrive.
    _pause?.cancel();
    setState(() => _held = true);
    final List<DraftPointDto> points;
    try {
      points = await widget.api.draftPoints(now.id);
    } catch (e) {
      if (!mounted || _closing || look != _look) return;
      widget.say(errorText(e));
      _close();
      return;
    }
    if (!mounted || _closing || look != _look) return;
    final next = now.withPoints(points);
    setState(() {
      _draft = next;
      _changed = true;
    });
    widget.onChart(next);
    // Bring the warning and the buttons into view; the wait starts only
    // once they are there.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _closing || !identical(_draft, next)) return;
      final block = _decision.currentContext;
      // Its top first, if it is too tall for the screen: the warning.
      if (block != null) unawaited(Scrollable.ensureVisible(block));
      _startPause();
    });
  }

  /// What to say of a download that was approved: the engine's own word on
  /// the job it made ([before] holds the jobs there were).
  String _downloadSaid(Set<int> before) {
    final job = widget.api
        .pluginJobs()
        .where((j) => !before.contains(j.job.toInt()))
        .firstOrNull;
    return switch (job?.state) {
      PluginJobState.waiting => 'Download is waiting to start',
      PluginJobState.failed => 'Download failed: ${job!.text}',
      _ => 'Download started',
    };
  }

  Future<void> _approve() async {
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final download = _draft.kind == DraftKindDto.pluginRun;
      final before = {
        if (download)
          for (final j in widget.api.pluginJobs()) j.job.toInt(),
      };
      // The hash of the draft shown here, never a fresh one.
      await widget.api.approveDraft(_draft.id, _draft.hash);
      widget.say(download ? _downloadSaid(before) : 'Approved');
      _close();
    } catch (e) {
      if (mounted) _refused(e);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  /// Approve failed: the person sees why.
  void _refused(Object e) {
    final kind = e is BridgeError ? e.kind : null;
    // The bridge words it "invalid input: draft changed".
    final changed =
        e is BridgeError &&
        e.kind == BridgeErrorKind.invalidInput &&
        e.message.contains('draft changed');
    if (!_draft.fromAi) {
      if (changed || kind == BridgeErrorKind.notFound) {
        widget.say(
          '${_draft.proposer} changed this proposal. Look at it again.',
        );
        _close();
        return;
      }
      // A check failed: the proposal stays.
      setState(() => _error = errorText(e));
      return;
    }
    if (_listed() == null) {
      // "Not found" alone says less than that it is gone.
      final plain =
          kind == BridgeErrorKind.notFound &&
          !errorText(e).endsWith('proposal is gone.');
      widget.say(plain ? _gone : errorText(e));
      _close();
      return;
    }
    if (!changed) {
      // The reason stays, also if the draft is now another one.
      setState(() => _error = errorText(e));
      // It may have changed while Approve was in flight.
      unawaited(_refresh());
      return;
    }
    // Say why, and show the new text.
    setState(() => _changed = true);
    unawaited(_refresh());
  }

  void _dismiss() {
    try {
      widget.api.dismissDraft(_draft.id);
    } on BridgeError {
      // Already gone.
    }
    _close();
  }

  @override
  Widget build(BuildContext context) => SizedBox(
    key: const Key('draftSheet'),
    child: DraftSheetBody(
      draft: _draft,
      busy: _busy,
      held: _held,
      changed: _changed,
      decisionKey: _decision,
      error: _error,
      units: widget.units,
      onApprove: _approve,
      onDismiss: _dismiss,
    ),
  );
}

/// The draft on the chart: a route or track as a dashed line, in the
/// caution colour; marks as dots. A map layer.
class DraftChartLayer extends StatelessWidget {
  const DraftChartLayer({super.key, required this.draft});

  final DraftDto draft;

  @override
  Widget build(BuildContext context) {
    // A download has nothing to draw.
    if (draft.kind == DraftKindDto.pluginRun) return const SizedBox.shrink();
    final sizes = DhruvaSizes.of(context);
    final colour = Theme.of(context).extension<DhruvaColors>()!.warning;
    final pts = [for (final p in draft.points) LatLng(p.at.lat, p.at.lon)];
    final line = draft.kind != DraftKindDto.marks && pts.length > 1;
    return Stack(
      key: const Key('draftOnChart'),
      children: [
        if (line)
          PolylineLayer(
            polylines: [
              Polyline(
                points: pts,
                strokeWidth: sizes.outlineWidth,
                color: colour,
                pattern: StrokePattern.dashed(segments: const [14, 9]),
              ),
            ],
          ),
        if (draft.kind != DraftKindDto.track)
          MarkerLayer(
            markers: [
              for (final p in pts)
                Marker(
                  point: p,
                  width: sizes.draftMarker,
                  height: sizes.draftMarker,
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      shape: BoxShape.circle,
                      border: Border.all(
                        color: colour,
                        width: sizes.noteBorder,
                      ),
                    ),
                  ),
                ),
            ],
          ),
      ],
    );
  }
}
