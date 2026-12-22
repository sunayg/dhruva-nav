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
import '../widgets/dhruva_page.dart' show errorText;
import '../widgets/dhruva_sheet.dart';

/// How many points the sheet lists before "and n more".
const _listedPoints = 8;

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
  });

  final DraftDto draft;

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
    final shown = draft.points.take(_listedPoints).toList();
    final rest = draft.points.length - shown.length;
    final name = draft.name;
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
          for (final p in shown)
            Text(
              [
                if (p.name.isNotEmpty) p.name,
                '${p.at.lat.toStringAsFixed(4)}, ${p.at.lon.toStringAsFixed(4)}',
              ].join('  '),
              style: theme.textTheme.bodySmall,
            ),
          if (rest > 0)
            Text('and $rest more', style: theme.textTheme.bodySmall),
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

/// Open the sheet for [draft]. [onChart] is told the draft to draw while
/// the sheet is open, and null when it closes. [say] shows a short message
/// on the chart page. Completes when the sheet is closed.
Future<void> showDraftSheet(
  BuildContext context, {
  required EngineApi api,
  required DraftDto draft,
  required ValueChanged<DraftDto?> onChart,
  required void Function(String message) say,
}) {
  onChart(draft);
  return showDhruvaSheet<void>(
    context: context,
    isScrollControlled: true,
    builder: (sheet) => _DraftSheet(
      api: api,
      draft: draft,
      say: say,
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
    required this.close,
  });

  final EngineApi api;
  final DraftDto draft;
  final void Function(String message) say;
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
      widget.say('Approved');
      _close();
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
                strokeWidth: 4,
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
                  width: 16,
                  height: 16,
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      shape: BoxShape.circle,
                      border: Border.all(color: colour, width: 3),
                    ),
                  ),
                ),
            ],
          ),
      ],
    );
  }
}
