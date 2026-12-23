// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../mob/mob_button.dart';
import '../theme.dart';
import '../widgets/side_strips.dart' show MeasureProbe;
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
    this.onWidth,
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

  /// Told the width the buttons take once laid out, all columns
  /// included, so the credit line can keep clear of them.
  final ValueChanged<double>? onWidth;

  Widget _measured(Widget child) => onWidth == null
      ? child
      : MeasureProbe(
          measure: (box) => box.size.width,
          onMeasured: onWidth!,
          child: child,
        );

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
      builder: (context, box) =>
          _build(context, buttons, box.maxHeight, box.maxWidth),
    );
  }

  /// The width the buttons take when they wrap into columns of [height]:
  /// each column holds what fits (as the Wrap packs them), and is as wide as
  /// its widest button.
  static double _columnsWidth(
    DhruvaSizes sizes,
    double height,
    double spacing,
    double gap,
    int toolbar,
  ) {
    final small = sizes.isCompact ? sizes.fab : sizes.squeezedButton;
    final items = <(double, double)>[
      (sizes.mobButton, sizes.mobButton),
      if (sizes.isCompact) ...[
        (small, small),
        (toolbar * sizes.fab, sizes.fab),
      ] else ...[
        for (var i = 0; i < toolbar + 1; i++) (small, small),
      ],
    ];
    var width = 0.0, runWidth = 0.0, used = 0.0;
    for (final (h, w) in items) {
      if (used > 0 && used + spacing + h > height) {
        width += runWidth + gap;
        runWidth = 0;
        used = 0;
      }
      used += (used > 0 ? spacing : 0) + h;
      runWidth = math.max(runWidth, w);
    }
    return width + runWidth;
  }

  Widget _build(
    BuildContext context,
    List<(Key, String, IconData, VoidCallback)> buttons,
    double height,
    double width,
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
      // Also when the named button (up to groupButtonMaxWidth wide) would
      // not fit the chart's width.
      iconOnly: height < oneColumn || width < sizes.groupButtonMaxWidth,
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
    // The buttons under MOB: Comfortable, the group button and four round
    // ones; Compact, the group button and the toolbar of three.
    final theme = Theme.of(context);
    final rest = sizes.isCompact
        ? [
            group,
            Material(
              color: theme.extension<DhruvaColors>()!.panel,
              shape: RoundedRectangleBorder(
                borderRadius: BorderRadius.circular(8),
                side: BorderSide(color: theme.colorScheme.onSurface, width: 2),
              ),
              clipBehavior: Clip.antiAlias,
              // A Wrap too, so even the toolbar splits on a very short
              // screen.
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
          ]
        : [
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
          ];
    // Too short for one column and too narrow for two (a chart squeezed
    // between the strips and the screen's insets): MOB stays pinned at the
    // top and the others scroll in one column under it, each whole and
    // tappable, never cut off at the edge.
    final runGap = sizes.isCompact ? gap : spacing;
    if (height < oneColumn &&
        width < _columnsWidth(sizes, height, spacing, runGap, buttons.length)) {
      return Align(
        alignment: Alignment.topRight,
        child: _measured(
          Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.end,
            children: [
              mob,
              SizedBox(height: spacing),
              Flexible(
                child: _ScrollColumn(spacing: spacing, children: rest),
              ),
            ],
          ),
        ),
      );
    }
    return Align(
      alignment: Alignment.bottomRight,
      child: _measured(column(sizes.isCompact ? gap : spacing, [mob, ...rest])),
    );
  }
}

/// The map buttons under MOB, in one column that scrolls when it is taller
/// than the room. The scroll bar is not interactive, so it never takes a tap
/// from a button.
class _ScrollColumn extends StatefulWidget {
  const _ScrollColumn({required this.spacing, required this.children});

  final double spacing;
  final List<Widget> children;

  @override
  State<_ScrollColumn> createState() => _ScrollColumnState();
}

class _ScrollColumnState extends State<_ScrollColumn> {
  final _scroll = ScrollController();

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Scrollbar(
    controller: _scroll,
    thumbVisibility: true,
    interactive: false,
    child: SingleChildScrollView(
      controller: _scroll,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.end,
        children: [
          for (var i = 0; i < widget.children.length; i++) ...[
            if (i > 0) SizedBox(height: widget.spacing),
            widget.children[i],
          ],
        ],
      ),
    ),
  );
}
