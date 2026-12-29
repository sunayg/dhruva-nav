// SPDX-License-Identifier: GPL-3.0-or-later

/// The draft sheet: what a plugin proposes, with Approve and Dismiss. The
/// sheet keeps the draft it opened with and approves exactly that one (by
/// its hash); if the plugin changed it meanwhile, the engine refuses and
/// the person is told. While the sheet is open the draft is drawn on the
/// chart, dashed, in the caution colour.
library;

import 'dart:async';

import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/position_text.dart';
import '../widgets/dhruva_page.dart' show errorText;
import '../widgets/dhruva_sheet.dart';
import 'panel_units.dart';

/// Up to this many points the sheet lists them all in its own column; more
/// go in a list that scrolls, so Approve and Dismiss stay in reach.
const _plainPoints = 8;

/// How much of the screen's height the scrolling list of points may take.
const _listHeightShare = 0.4;

String _kindName(DraftKindDto k) => switch (k) {
  DraftKindDto.route => 'Route',
  DraftKindDto.marks => 'Marks',
  DraftKindDto.track => 'Track',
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
    this.units = const PanelUnits(),
  });

  final DraftDto draft;

  /// The user's time zone, for the times of a route's points.
  final PanelUnits units;

  /// Approve is in flight.
  final bool busy;

  /// Why the last Approve failed, if it did.
  final String? error;
  final VoidCallback onApprove;
  final VoidCallback onDismiss;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final sizes = DhruvaSizes.of(context);
    final name = draft.name;
    final points = draft.points;
    return Padding(
      padding: EdgeInsets.all(sizes.pagePad),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(
            '${draft.sourceName} proposes',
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
          if (draft.note case final note? when note.isNotEmpty) ...[
            SizedBox(height: sizes.gapSmall),
            Text(
              '“$note” — ${draft.sourceName}',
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
          if (error case final why?) ...[
            SizedBox(height: sizes.gap),
            Text(
              why,
              key: const Key('draftError'),
              style: theme.textTheme.bodyMedium?.copyWith(
                color: scheme.error,
                fontWeight: FontWeight.w700,
              ),
            ),
          ],
          SizedBox(height: sizes.gap),
          Row(
            children: [
              Expanded(
                child: FilledButton(
                  key: const Key('draftApprove'),
                  style: FilledButton.styleFrom(
                    minimumSize: Size(sizes.buttonMinWidth, sizes.button),
                  ),
                  onPressed: busy ? null : onApprove,
                  child: const Text('Approve'),
                ),
              ),
              SizedBox(width: sizes.gap),
              Expanded(
                child: OutlinedButton(
                  key: const Key('draftDismiss'),
                  style: OutlinedButton.styleFrom(
                    minimumSize: Size(sizes.buttonMinWidth, sizes.button),
                  ),
                  onPressed: busy ? null : onDismiss,
                  child: const Text('Dismiss'),
                ),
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
  );
}

/// Open the sheet for [draft], a draft from the list: its points are asked
/// for first, off the UI thread (it can have 10,000). [onChart] is told the
/// draft, with its points, to draw while the sheet is open, and null when it
/// closes. [say] shows a short message on the chart page, and [approved] is
/// told when the person's yes was applied. [mayOpen] is asked once the points
/// are here: false, and no sheet comes (the draft stays in the strip).
/// Completes when the sheet is closed (or at once, with a message, if the
/// draft is gone).
Future<void> showDraftSheet(
  BuildContext context, {
  required EngineApi api,
  required DraftDto draft,
  required ValueChanged<DraftDto?> onChart,
  required void Function(String message) say,
  required VoidCallback approved,
  bool Function()? mayOpen,
  PanelUnits units = const PanelUnits(),
}) async {
  final List<DraftPointDto> points;
  try {
    points = await api.draftPoints(draft.id);
  } catch (e) {
    say(errorText(e));
    return;
  }
  if (!context.mounted || !(mayOpen?.call() ?? true)) return;
  if (points.isEmpty && draft.pointCount > 0) {
    say('That proposal is gone.');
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
      say: say,
      approved: approved,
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
    required this.say,
    required this.approved,
    required this.close,
    required this.units,
  });

  final EngineApi api;
  final DraftDto draft;
  final PanelUnits units;
  final void Function(String message) say;
  final VoidCallback approved;
  final VoidCallback close;

  @override
  State<_DraftSheet> createState() => _DraftSheetState();
}

class _DraftSheetState extends State<_DraftSheet> {
  StreamSubscription<EngineEventDto>? _sub;
  bool _busy = false;
  bool _closing = false;
  String? _error;

  @override
  void initState() {
    super.initState();
    _sub = widget.api.events().listen((e) {
      if (e.plugin?.kind != PluginEventKind.draftsChanged) return;
      // Its plugin was turned off, or it was applied or dismissed
      // elsewhere: nothing left to decide.
      if (!widget.api.drafts().any((d) => d.id == widget.draft.id)) {
        _close();
      }
    });
  }

  @override
  void dispose() {
    _sub?.cancel();
    super.dispose();
  }

  void _close() {
    if (_closing) return;
    _closing = true;
    widget.close();
  }

  Future<void> _approve() async {
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      // The hash of the draft shown here, never a fresh one.
      await widget.api.approveDraft(widget.draft.id, widget.draft.hash);
      _close();
      widget.approved();
    } on BridgeError catch (e) {
      // The bridge words it "invalid input: draft changed".
      final changed =
          e.kind == BridgeErrorKind.invalidInput &&
          e.message.contains('draft changed');
      if (changed || e.kind == BridgeErrorKind.notFound) {
        widget.say(
          '${widget.draft.sourceName} changed this proposal. '
          'Look at it again.',
        );
        _close();
        return;
      }
      // A check failed: the person sees why, and the proposal stays.
      if (mounted) setState(() => _error = errorText(e));
    } catch (e) {
      if (mounted) setState(() => _error = errorText(e));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  void _dismiss() {
    try {
      widget.api.dismissDraft(widget.draft.id);
    } on BridgeError {
      // Already gone.
    }
    _close();
  }

  @override
  Widget build(BuildContext context) => SizedBox(
    key: const Key('draftSheet'),
    child: DraftSheetBody(
      draft: widget.draft,
      busy: _busy,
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
