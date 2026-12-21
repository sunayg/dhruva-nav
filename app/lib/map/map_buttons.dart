// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../mob/mob_button.dart';
import '../theme.dart';
import 'group_button.dart';

/// The MOB button first, the chart group button, then Menu, Colour and Centre over the chart: big
/// round buttons in Comfortable, a slim toolbar in Compact. Same keys and
/// tooltips in both.
///
/// The buttons sit in a vertical [Wrap], not a Column: on a short screen
/// (landscape, banners showing) they start another column to the left
/// instead of running off the top. Give this widget a bounded height.
class MapButtons extends StatelessWidget {
  const MapButtons({
    super.key,
    required this.mode,
    required this.following,
    required this.groupName,
    required this.onGroup,
    required this.onMenu,
    required this.onCycleMode,
    required this.onCentre,
    required this.onMob,
  });

  final ColourModeDto mode;

  /// The active chart group's name, or "All charts", and the way to choose.
  final String groupName;
  final VoidCallback onGroup;

  /// Whether the chart follows the boat.
  final bool following;
  final VoidCallback onMenu;
  final VoidCallback onCycleMode;
  final VoidCallback onCentre;

  /// The MOB button was held long enough. The button is first, outside
  /// anything that folds, and never hidden.
  final VoidCallback onMob;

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
    return LayoutBuilder(
      builder: (context, box) => _build(context, buttons, box.maxHeight),
    );
  }

  Widget _build(
    BuildContext context,
    List<(Key, String, IconData, VoidCallback)> buttons,
    double height,
  ) {
    final sizes = DhruvaSizes.of(context);
    final gap = sizes.mapButtonGap;
    // Comfortable: four round buttons with gaps. Compact: the group button,
    // a gap, then the toolbar of three.
    final oneColumn =
        sizes.mobButton +
        gap +
        (sizes.isCompact ? 4 * sizes.fab + gap : 4 * sizes.fab + 3 * gap);
    final mob = MobButton(onPressed: onMob);
    final group = GroupButton(
      key: const Key('groupButton'),
      name: groupName,
      onPressed: onGroup,
      // In two or more columns the name would push the rest off screen.
      iconOnly: height < oneColumn,
    );
    Wrap column(double gap, List<Widget> children) => Wrap(
      direction: Axis.vertical,
      alignment: WrapAlignment.end,
      runAlignment: WrapAlignment.end,
      crossAxisAlignment: WrapCrossAlignment.end,
      spacing: gap,
      runSpacing: gap,
      children: children,
    );
    if (!sizes.isCompact) {
      return column(gap, [
        mob,
        group,
        for (final (key, tip, icon, onTap) in buttons)
          FloatingActionButton(
            key: key,
            heroTag: null,
            tooltip: tip,
            onPressed: onTap,
            child: Icon(icon),
          ),
      ]);
    }
    final theme = Theme.of(context);
    return column(gap, [
      mob,
      group,
      Material(
        color: theme.extension<DhruvaColors>()!.panel,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(8),
          side: BorderSide(color: theme.colorScheme.onSurface, width: 2),
        ),
        clipBehavior: Clip.antiAlias,
        // A Wrap too, so even the toolbar splits on a very short screen.
        child: column(0, [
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
        ]),
      ),
    ]);
  }
}
