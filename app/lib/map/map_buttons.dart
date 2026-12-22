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
    this.groupMarked = false,
    required this.onMenu,
    required this.onCycleMode,
    required this.onCentre,
    required this.onMob,
  });

  final ColourModeDto mode;

  /// The active chart group's name, or "All charts", and the way to choose.
  final String groupName;
  final VoidCallback onGroup;

  /// Some charts are switched off: the group button carries a mark.
  final bool groupMarked;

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
      DhruvaSizes.of(context).mapButtonGap;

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
    // A phone with banners up leaves a map too short for one column. The
    // others then shrink to the smallest touch size (48) and the gaps with
    // them, so every button, MOB first, still fits on the screen.
    final squeezed = !sizes.isCompact && height < oneColumn;
    final small = squeezed ? sizes.squeezedButton : null;
    final spacing = squeezed ? sizes.squeezedGap : gap;
    Widget fit(Widget w) =>
        small == null ? w : SizedBox.square(dimension: small, child: w);
    // MOB keeps its full size: only the others give way.
    // While a sheet or page is over the chart, the app's own MOB button
    // above everything is the one to press: this one keeps its space (so
    // nothing moves) but is not drawn, so exactly one MOB button shows.
    final covered = ModalRoute.of(context)?.isCurrent == false;
    final mob = Visibility(
      visible: !covered,
      maintainSize: true,
      maintainAnimation: true,
      maintainState: true,
      child: MobButton(onPressed: onMob),
    );
    final group = GroupButton(
      key: const Key('groupButton'),
      name: groupName,
      onPressed: onGroup,
      marked: groupMarked,
      // In two or more columns the name would push the rest off screen.
      iconOnly: height < oneColumn,
    );
    final groupFit = fit(group);
    // The runs go from the right edge to the left, so MOB, first, is in the
    // column at the screen's edge. When the chart is too narrow for all the
    // columns, the ones that spill past the chart's left edge (and are cut
    // off by it) are the others, never MOB.
    Wrap column(double gap, List<Widget> children) => Wrap(
      direction: Axis.vertical,
      textDirection: TextDirection.rtl,
      alignment: WrapAlignment.end,
      // Right-to-left, "start" is the right edge: the same look as before
      // when the columns fit.
      runAlignment: WrapAlignment.start,
      crossAxisAlignment: WrapCrossAlignment.start,
      spacing: gap,
      runSpacing: gap,
      children: children,
    );
    if (!sizes.isCompact) {
      return column(spacing, [
        mob,
        groupFit,
        for (final (key, tip, icon, onTap) in buttons)
          fit(
            FloatingActionButton(
              key: key,
              heroTag: null,
              tooltip: tip,
              onPressed: onTap,
              child: Icon(icon),
            ),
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
