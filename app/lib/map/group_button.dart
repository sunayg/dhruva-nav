// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_sheet.dart';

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
  });

  final String name;
  final VoidCallback onPressed;
  final bool iconOnly;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final label = Text(name, maxLines: 1, overflow: TextOverflow.ellipsis);
    if (!sizes.isCompact && iconOnly) {
      return FloatingActionButton(
        heroTag: null,
        tooltip: 'Chart group: $name',
        onPressed: onPressed,
        child: const Icon(Icons.layers),
      );
    }
    if (!sizes.isCompact) {
      return ConstrainedBox(
        constraints: BoxConstraints(maxWidth: sizes.groupButtonMaxWidth),
        child: FloatingActionButton.extended(
          heroTag: null,
          tooltip: 'Chart group',
          onPressed: onPressed,
          icon: const Icon(Icons.layers),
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
        message: 'Chart group: $name',
        child: TextButton(
          style: style.copyWith(
            fixedSize: WidgetStatePropertyAll(Size(sizes.fab, sizes.fab)),
            padding: const WidgetStatePropertyAll(EdgeInsets.zero),
          ),
          onPressed: onPressed,
          child: Icon(Icons.layers, size: sizes.fabIcon),
        ),
      );
    }
    return Tooltip(
      message: 'Chart group',
      child: TextButton.icon(
        style: style,
        onPressed: onPressed,
        icon: const Icon(Icons.layers),
        label: label,
      ),
    );
  }
}

/// A bottom sheet listing "All charts" and the [groups], the [active] one
/// marked. Pops with the chosen group's id, or [allChartsChoice].
const allChartsChoice = '';

Future<String?> showGroupSheet(
  BuildContext context, {
  required List<ChartGroupDto> groups,
  required String? active,
}) {
  return showDhruvaSheet<String>(
    bodyScrolls: true,
    context: context,
    isScrollControlled: true,
    builder: (sheet) {
      Widget item(String? id, String name) {
        final current = id == active;
        final key = id ?? 'all';
        return ListTile(
          key: Key('groupChoice_$key'),
          minTileHeight: DhruvaSizes.of(sheet).sheetRow,
          selected: current,
          title: Text(name),
          trailing: current
              ? Icon(Icons.check, key: Key('groupCurrent_$key'))
              : null,
          onTap: () => Navigator.of(sheet).pop(id ?? allChartsChoice),
        );
      }

      return SafeArea(
        child: ListView(
          key: const Key('groupSheet'),
          shrinkWrap: true,
          children: [
            item(null, allChartsName),
            for (final g in groups) item(g.id, g.name),
          ],
        ),
      );
    },
  );
}
