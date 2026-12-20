// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';

/// Menu, Colour and Centre over the chart: three big round buttons in
/// Comfortable, one slim toolbar in Compact. Same keys and tooltips in both.
class MapButtons extends StatelessWidget {
  const MapButtons({
    super.key,
    required this.mode,
    required this.following,
    required this.onMenu,
    required this.onCycleMode,
    required this.onCentre,
  });

  final ColourModeDto mode;

  /// Whether the chart follows the boat.
  final bool following;
  final VoidCallback onMenu;
  final VoidCallback onCycleMode;
  final VoidCallback onCentre;

  /// Distance from the chart's right and bottom edges.
  static double inset(BuildContext context) =>
      DhruvaSizes.of(context).isCompact ? 8 : 16;

  @override
  Widget build(BuildContext context) {
    final buttons = [
      (const Key('menuButton'), 'Menu', Icons.menu, onMenu),
      (
        const Key('colourModeButton'),
        'Colour: ${mode.name}',
        switch (mode) {
          ColourModeDto.day => Icons.light_mode,
          ColourModeDto.dusk => Icons.wb_twilight,
          ColourModeDto.night => Icons.dark_mode,
        },
        onCycleMode,
      ),
      (
        const Key('centreButton'),
        following ? 'Following boat' : 'Centre on boat',
        following ? Icons.my_location : Icons.location_searching,
        onCentre,
      ),
    ];
    final sizes = DhruvaSizes.of(context);
    if (!sizes.isCompact) {
      return Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (final (i, (key, tip, icon, onTap)) in buttons.indexed) ...[
            if (i > 0) const SizedBox(height: 16),
            FloatingActionButton(
              key: key,
              heroTag: null,
              tooltip: tip,
              onPressed: onTap,
              child: Icon(icon),
            ),
          ],
        ],
      );
    }
    final theme = Theme.of(context);
    return Material(
      color: theme.extension<DhruvaColors>()!.panel,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(8),
        side: BorderSide(color: theme.colorScheme.onSurface, width: 2),
      ),
      clipBehavior: Clip.antiAlias,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (final (key, tip, icon, onTap) in buttons)
            IconButton(
              key: key,
              tooltip: tip,
              constraints: BoxConstraints.tightFor(
                width: sizes.fab,
                height: sizes.fab,
              ),
              padding: EdgeInsets.zero,
              iconSize: sizes.fabIcon,
              onPressed: onTap,
              icon: Icon(icon),
            ),
        ],
      ),
    );
  }
}
