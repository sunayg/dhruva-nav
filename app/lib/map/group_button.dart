// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// The chart screen's group button: the layers icon only, in every size.
/// Tap for "Charts on screen". A round button in Comfortable; in Compact a
/// slim one in the style of the map toolbar.
class GroupButton extends StatelessWidget {
  const GroupButton({super.key, required this.onPressed});

  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    if (!sizes.isCompact) {
      return FloatingActionButton(
        heroTag: null,
        tooltip: 'Charts',
        onPressed: onPressed,
        child: const Icon(Icons.layers),
      );
    }
    final theme = Theme.of(context);
    final text = theme.colorScheme.onSurface;
    return Tooltip(
      message: 'Charts',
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
        child: Icon(Icons.layers, size: sizes.fabIcon),
      ),
    );
  }
}
