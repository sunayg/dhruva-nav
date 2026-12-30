// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// What the chart sheet and the "No charts in …" message call "no group".
const allChartsName = 'All charts';

/// The chart screen's group button: the layers icon only, in every size.
/// Tap to choose a chart group. A round button in Comfortable; in Compact a
/// slim one in the style of the map toolbar.
class GroupButton extends StatelessWidget {
  const GroupButton({super.key, required this.onPressed, this.marked = false});

  final VoidCallback onPressed;

  /// Some charts are switched off for this session: a small dot on the icon
  /// and a line in the tooltip.
  final bool marked;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final tip = marked ? 'Charts. Some charts switched off' : 'Charts';
    Widget icon([double? size]) {
      final i = Icon(Icons.layers, size: size);
      return marked
          ? Badge(
              smallSize: sizes.markDot,
              backgroundColor: Theme.of(context).colorScheme.onSurface,
              child: i,
            )
          : i;
    }

    if (!sizes.isCompact) {
      return FloatingActionButton(
        heroTag: null,
        tooltip: tip,
        onPressed: onPressed,
        child: icon(),
      );
    }
    final theme = Theme.of(context);
    final text = theme.colorScheme.onSurface;
    return Tooltip(
      message: tip,
      child: TextButton(
        style: TextButton.styleFrom(
          backgroundColor: theme.extension<DhruvaColors>()!.panel,
          foregroundColor: text,
          minimumSize: Size(sizes.fab, sizes.fab),
          fixedSize: Size(sizes.fab, sizes.fab),
          padding: EdgeInsets.zero,
          iconSize: sizes.fabIcon,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(8),
            side: BorderSide(color: text, width: 2),
          ),
        ),
        onPressed: onPressed,
        child: icon(sizes.fabIcon),
      ),
    );
  }
}

/// What the chart sheet pops for "All charts" (a group id is never empty).
const allChartsChoice = '';

/// The chart sheet's "Get charts" button popped it: open Get charts.
const getChartsChoice = 'get-charts';

/// The chart sheet's "Chart settings" row popped it: open Chart settings.
const chartSettingsChoice = 'chart-settings';
