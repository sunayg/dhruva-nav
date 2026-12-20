// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';

/// What the button and the sheet call "no group".
const allChartsName = 'All charts';

/// The chart screen's group button: the current group's name, or "All
/// charts". Tap to choose another.
class GroupButton extends StatelessWidget {
  const GroupButton({super.key, required this.name, required this.onPressed});

  final String name;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    return ConstrainedBox(
      constraints: const BoxConstraints(maxWidth: 180),
      child: FloatingActionButton.extended(
        heroTag: null,
        tooltip: 'Chart group',
        onPressed: onPressed,
        icon: const Icon(Icons.layers),
        label: Text(name, maxLines: 1, overflow: TextOverflow.ellipsis),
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
  return showModalBottomSheet<String>(
    context: context,
    showDragHandle: true,
    isScrollControlled: true,
    builder: (sheet) {
      Widget item(String? id, String name) {
        final current = id == active;
        final key = id ?? 'all';
        return ListTile(
          key: Key('groupChoice_$key'),
          minTileHeight: 56,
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
