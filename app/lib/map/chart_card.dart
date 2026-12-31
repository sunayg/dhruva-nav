// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/quiet_row.dart' show MainButton;

/// "No charts yet" / "No chart here", with "Get charts" and a close button.
/// Not a safety strip: the chart screen puts it away whenever something
/// else needs the chart. It takes the width it is given, up to
/// [DhruvaSizes.chartCardMaxWidth], and scrolls in a lower room.
class NoChartCard extends StatelessWidget {
  const NoChartCard({
    super.key,
    required this.kind,
    required this.maxHeight,
    required this.onGet,
    required this.onClose,
  });

  final ChartCardKind kind;

  /// The room the chart has for it.
  final double maxHeight;

  /// Null when this app has no downloads: no button.
  final VoidCallback? onGet;
  final VoidCallback onClose;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return LayoutBuilder(
      builder: (context, box) {
        // Too little room for its buttons: away, never a sliver.
        if (box.maxWidth < sizes.chartCardMinWidth ||
            maxHeight < 2 * sizes.button) {
          return const SizedBox.shrink();
        }
        final width = math.min(box.maxWidth, sizes.chartCardMaxWidth);
        final wide =
            width >=
            MediaQuery.textScalerOf(context).scale(sizes.chartCardRowWidth);
        return ConstrainedBox(
          constraints: BoxConstraints(maxHeight: maxHeight),
          child: SizedBox(width: width, child: _card(context, wide)),
        );
      },
    );
  }

  Widget _card(BuildContext context, bool wide) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final (title, line) = switch (kind) {
      ChartCardKind.noCharts => (
        'No charts yet',
        'You see only a rough world map.',
      ),
      ChartCardKind.noChartHere => (
        'No chart here',
        'You see only a rough coastline.',
      ),
    };
    final words = Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          title,
          style: theme.textTheme.titleMedium?.copyWith(
            fontWeight: FontWeight.w800,
          ),
        ),
        Text(line, style: theme.textTheme.bodyMedium),
      ],
    );
    final get = onGet == null
        ? null
        : MainButton(
            key: const Key('chartCardGet'),
            minimumSize: Size(sizes.buttonMinWidth, sizes.button),
            onPressed: onGet,
            label: const Text('Get charts'),
          );
    final close = IconButton(
      key: const Key('chartCardClose'),
      tooltip: 'Close',
      style: IconButton.styleFrom(
        minimumSize: Size.square(sizes.button),
        foregroundColor: theme.colorScheme.onSurface,
      ),
      onPressed: onClose,
      icon: const Icon(Icons.close),
    );
    return Material(
      key: const Key('noChartCard'),
      color: theme.colorScheme.surface,
      clipBehavior: Clip.antiAlias,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(sizes.chartCardRadius),
        side: BorderSide(
          color: theme.colorScheme.outline,
          width: sizes.chartCardBorder,
        ),
      ),
      child: SingleChildScrollView(
        padding: EdgeInsets.fromLTRB(
          sizes.gap,
          sizes.gap,
          sizes.gapSmall,
          sizes.gap,
        ),
        child: wide
            ? Row(
                children: [
                  Expanded(child: words),
                  if (get != null) ...[SizedBox(width: sizes.gapSmall), get],
                  close,
                ],
              )
            : Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Expanded(child: words),
                      close,
                    ],
                  ),
                  if (get != null) ...[SizedBox(height: sizes.gapSmall), get],
                ],
              ),
      ),
    );
  }
}

/// What the panel and the map say when nothing here is switched on.
const allHiddenText = 'All charts here are hidden';

/// The card on the map while every chart here is hidden, with "Show".
class HiddenChartsCard extends StatelessWidget {
  const HiddenChartsCard({
    super.key,
    required this.maxHeight,
    required this.onShow,
  });

  /// The room the chart has for it.
  final double maxHeight;
  final VoidCallback onShow;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    return ConstrainedBox(
      constraints: BoxConstraints(
        maxWidth: sizes.chartCardMaxWidth,
        maxHeight: math.max(0, maxHeight),
      ),
      child: Material(
        key: const Key('hiddenChartsCard'),
        color: theme.colorScheme.surface,
        clipBehavior: Clip.antiAlias,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(sizes.chartCardRadius),
          side: BorderSide(
            color: theme.colorScheme.outline,
            width: sizes.chartCardBorder,
          ),
        ),
        child: SingleChildScrollView(
          padding: EdgeInsets.all(sizes.gapSmall),
          // The button drops below the words when there is no room beside.
          child: Wrap(
            spacing: sizes.gap,
            runSpacing: sizes.gapSmall,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              Text(
                allHiddenText,
                style: theme.textTheme.titleMedium?.copyWith(
                  fontWeight: FontWeight.w800,
                ),
              ),
              MainButton(
                key: const Key('hiddenChartsShow'),
                minimumSize: Size(sizes.buttonMinWidth, sizes.button),
                onPressed: onShow,
                label: const Text('Show'),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
