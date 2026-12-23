// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// What the button and the sheet call "no group".
const allChartsName = 'All charts';

/// The chart screen's group button: the current group's name, or "All
/// charts". Tap to choose another. A big round-ended button in
/// Comfortable; in Compact a slim one in the style of the map toolbar.
/// [iconOnly] drops the name, for a screen too short for one column of map
/// buttons; the tooltip still names the group.
class GroupButton extends StatelessWidget {
  const GroupButton({
    super.key,
    required this.name,
    required this.onPressed,
    this.iconOnly = false,
    this.marked = false,
  });

  final String name;
  final VoidCallback onPressed;
  final bool iconOnly;

  /// Some charts are switched off for this session: a small dot on the icon
  /// and a line in the tooltip.
  final bool marked;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final label = Text(name, maxLines: 1, overflow: TextOverflow.ellipsis);
    const note = '. Some charts switched off';
    final tail = marked ? note : '';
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

    if (!sizes.isCompact && iconOnly) {
      return FloatingActionButton(
        heroTag: null,
        tooltip: 'Chart group: $name$tail',
        onPressed: onPressed,
        child: icon(),
      );
    }
    if (!sizes.isCompact) {
      return ConstrainedBox(
        constraints: BoxConstraints(maxWidth: sizes.groupButtonMaxWidth),
        child: FloatingActionButton.extended(
          heroTag: null,
          tooltip: 'Chart group$tail',
          onPressed: onPressed,
          icon: icon(),
          label: label,
        ),
      );
    }
    final theme = Theme.of(context);
    final text = theme.colorScheme.onSurface;
    final style = TextButton.styleFrom(
      backgroundColor: theme.extension<DhruvaColors>()!.panel,
      foregroundColor: text,
      minimumSize: Size(sizes.fab, sizes.fab),
      maximumSize: Size(sizes.groupButtonMaxWidth, sizes.fab),
      fixedSize: Size.fromHeight(sizes.fab),
      padding: const EdgeInsets.symmetric(horizontal: 10),
      textStyle: theme.textTheme.titleSmall,
      iconSize: sizes.fabIcon,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(8),
        side: BorderSide(color: text, width: 2),
      ),
    );
    if (iconOnly) {
      return Tooltip(
        message: 'Chart group: $name$tail',
        child: TextButton(
          style: style.copyWith(
            fixedSize: WidgetStatePropertyAll(Size(sizes.fab, sizes.fab)),
            padding: const WidgetStatePropertyAll(EdgeInsets.zero),
          ),
          onPressed: onPressed,
          child: icon(sizes.fabIcon),
        ),
      );
    }
    return Tooltip(
      message: 'Chart group$tail',
      child: TextButton.icon(
        style: style,
        onPressed: onPressed,
        icon: icon(),
        label: label,
      ),
    );
  }
}

/// What the chart sheet pops for "All charts" (a group id is never empty).
const allChartsChoice = '';

/// The chart sheet's "Get charts" button popped it: open Get charts.
const getChartsChoice = 'get-charts';
