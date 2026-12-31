// SPDX-License-Identifier: GPL-3.0-or-later

/// The chips on the chart for plugins' long jobs, while their panels are
/// closed. The engine keeps the state and the words; this only shows them.
library;

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';

/// Whether [j] ended and its chip only waits to be read.
bool jobEnded(PluginJobDto j) =>
    j.state == PluginJobState.done || j.state == PluginJobState.failed;

/// At most two chips, top left in the room this is given, live jobs first.
/// When not one whole chip fits, none is shown.
class JobChips extends StatelessWidget {
  const JobChips({
    super.key,
    required this.jobs,
    this.names = const {},
    required this.openPanel,
    this.canOpen,
    required this.onOpen,
    required this.onCancel,
    required this.onDismiss,
    this.below,
  });

  static const maxChips = 2;

  final List<PluginJobDto> jobs;

  /// The plugins' names by id.
  final Map<String, String> names;

  /// The plugin whose panel is open: it shows its own job.
  final String? openPanel;

  /// Whether the job's panel is there to open (none: it is). A plugin that
  /// stopped offers none.
  final bool Function(PluginJobDto job)? canOpen;
  final void Function(PluginJobDto job) onOpen;
  final void Function(PluginJobDto job) onCancel;
  final void Function(PluginJobDto job) onDismiss;

  /// Shown under the chips (the chart's pointer readout).
  final Widget? below;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final shown = [
      for (final live in [true, false])
        for (final j in jobs)
          if (jobEnded(j) != live && j.plugin != openPanel) j,
    ];
    return LayoutBuilder(
      builder: (context, box) {
        final height = _JobChip.heightOf(context);
        // The chips never take more than half of the chart.
        final room = box.maxHeight / 2;
        final fits = ((room + sizes.gapSmall) / (height + sizes.gapSmall))
            .floor();
        final width = math.min(sizes.jobChipWidth, box.maxWidth);
        // Narrower than this, no words are left beside the button.
        final count = width < sizes.jobChipWidth / 2
            ? 0
            : math.min(math.max(fits, 0), maxChips);
        final chips = shown.take(count).toList();
        final column = Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            for (final j in chips)
              Padding(
                padding: EdgeInsets.only(bottom: sizes.gapSmall),
                child: SizedBox(
                  key: Key('jobChip_${j.plugin}'),
                  // At large text, as wide as the words, up to the room.
                  width: MediaQuery.textScalerOf(context).scale(1) > 1
                      ? _JobChip.widthOf(
                          context,
                          j,
                          names[j.plugin] ?? j.plugin,
                        ).clamp(width, box.maxWidth)
                      : width,
                  height: height,
                  child: _JobChip(
                    job: j,
                    name: names[j.plugin] ?? j.plugin,
                    onOpen: j.panel != null && (canOpen?.call(j) ?? true)
                        ? () => onOpen(j)
                        : null,
                    onCancel: () => onCancel(j),
                    onDismiss: () => onDismiss(j),
                  ),
                ),
              ),
          ],
        );
        if (below == null) return column;
        // Beside the layout, not in it: it may be wider than the chips' room.
        return Stack(
          clipBehavior: Clip.none,
          children: [
            column,
            Positioned(
              left: 0,
              top: chips.length * (height + sizes.gapSmall),
              child: below!,
            ),
          ],
        );
      },
    );
  }
}

class _JobChip extends StatelessWidget {
  const _JobChip({
    required this.job,
    required this.name,
    required this.onOpen,
    required this.onCancel,
    required this.onDismiss,
  });

  final PluginJobDto job;
  final String name;
  final VoidCallback? onOpen;
  final VoidCallback onCancel;
  final VoidCallback onDismiss;

  static const _bar = 4.0;
  static const _border = 2.0;

  static TextStyle? _nameStyle(BuildContext context) =>
      Theme.of(context).textTheme.titleSmall
          ?.copyWith(fontWeight: FontWeight.w800);

  static TextStyle? _textStyle(BuildContext context) =>
      DhruvaSizes.of(context).rowDetail(Theme.of(context).textTheme);

  /// Two lines at the user's text size, the bar and the edges; never under
  /// the tap floor.
  static double heightOf(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    double line(TextStyle? style) {
      final p = TextPainter(
        text: TextSpan(
          text: 'Ag',
          style: DefaultTextStyle.of(context).style.merge(style),
        ),
        textDirection: TextDirection.ltr,
        textScaler: MediaQuery.textScalerOf(context),
      )..layout();
      final h = p.height;
      p.dispose();
      return h;
    }

    final words =
        line(_nameStyle(context)) +
        line(_textStyle(context)) +
        _bar +
        3 * sizes.gapSmall;
    return (math.max(words, sizes.tapFloor) + 2 * _border).ceilToDouble();
  }

  /// The width that shows the name and the words whole, beside the button.
  static double widthOf(BuildContext context, PluginJobDto job, String name) {
    final sizes = DhruvaSizes.of(context);
    double wide(String text, TextStyle? style) {
      final p = TextPainter(
        text: TextSpan(
          text: text,
          style: DefaultTextStyle.of(context).style.merge(style),
        ),
        textDirection: TextDirection.ltr,
        textScaler: MediaQuery.textScalerOf(context),
        maxLines: 1,
      )..layout();
      final w = p.width;
      p.dispose();
      return w;
    }

    final words =
        math.max(
          wide(name, _nameStyle(context)),
          wide(job.text, _textStyle(context)),
        ) +
        2 * sizes.gapSmall;
    final button = jobEnded(job)
        ? sizes.tapFloor
        : job.state == PluginJobState.stopping
        ? 0.0
        : wide('Cancel', Theme.of(context).textTheme.labelLarge) +
              2 * sizes.gapLarge;
    return (words + math.max(button, sizes.tapFloor) + 2 * _border)
        .ceilToDouble();
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final colors = theme.extension<DhruvaColors>()!;
    final failed = job.state == PluginJobState.failed;
    final colour = failed ? colors.warning : theme.colorScheme.onSurface;
    final bar = switch (job.state) {
      PluginJobState.waiting => const LinearProgressIndicator(
        value: 0,
        minHeight: _bar,
      ),
      // No fraction: unknown, so it moves without a value.
      PluginJobState.running => LinearProgressIndicator(
        value: job.fraction,
        minHeight: _bar,
      ),
      PluginJobState.stopping => LinearProgressIndicator(
        value: job.fraction ?? 0,
        minHeight: _bar,
      ),
      PluginJobState.done ||
      PluginJobState.failed => const SizedBox(height: _bar),
    };
    final words = Padding(
      padding: EdgeInsets.all(sizes.gapSmall),
      child: Column(
        mainAxisAlignment: MainAxisAlignment.center,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            name,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: _nameStyle(context),
          ),
          // The plugin's words: plain text, one line, cut to fit.
          Text(
            job.text,
            key: Key('jobChipText_${job.plugin}'),
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: _textStyle(context)?.copyWith(
              color: colour,
              fontWeight: failed ? FontWeight.w700 : null,
            ),
          ),
          SizedBox(height: sizes.gapSmall),
          bar,
        ],
      ),
    );
    return Material(
      color: colors.panel,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(8),
        side: BorderSide(color: colour, width: _border),
      ),
      clipBehavior: Clip.antiAlias,
      child: Padding(
        padding: const EdgeInsets.all(_border),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Expanded(
              child: onOpen == null
                  ? words
                  : InkWell(
                      key: Key('jobChipOpen_${job.plugin}'),
                      onTap: onOpen,
                      child: words,
                    ),
            ),
            if (jobEnded(job))
              IconButton(
                key: Key('jobChipDismiss_${job.plugin}'),
                tooltip: 'Dismiss',
                constraints: BoxConstraints(
                  minWidth: sizes.tapFloor,
                  minHeight: sizes.tapFloor,
                ),
                icon: const Icon(Icons.close),
                onPressed: onDismiss,
              )
            else if (job.state != PluginJobState.stopping)
              TextButton(
                key: Key('jobChipCancel_${job.plugin}'),
                style: TextButton.styleFrom(
                  minimumSize: Size.square(sizes.tapFloor),
                ),
                onPressed: onCancel,
                child: const Text('Cancel'),
              ),
          ],
        ),
      ),
    );
  }
}
