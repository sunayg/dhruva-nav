// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../layout/sidebar.dart';
import '../mob/mob_button.dart';
import '../theme.dart';
import 'place_menu.dart';
import 'group_button.dart';

/// The MOB button first, the chart group button, then Menu and Centre over the chart: big
/// round buttons in Comfortable, a slim toolbar in Compact. Same keys and
/// tooltips in both.
///
/// The buttons sit in a vertical [Wrap], not a Column: on a short screen
/// (landscape, banners showing) they start another column to the left
/// instead of running off the top. Give this widget a bounded height.
class MapButtons extends StatelessWidget {
  const MapButtons({
    super.key,
    required this.following,
    this.old = false,
    this.noFix = false,
    required this.onGroup,
    required this.onMenu,
    required this.onCentre,
    required this.onMob,
    this.placing = false,
    this.lift = 0,
    this.showMob = true,
  });

  /// False while the panel over the chart carries MOB in its header.
  final bool showMob;

  /// A MOB mark is being placed by hand: the other buttons step aside, and
  /// MOB stays where it was.
  final bool placing;

  /// While [placing], how much shorter the box is than it was before (the
  /// panel is taller than the instruments), so MOB can keep its place.
  final double lift;

  final VoidCallback onGroup;

  /// Whether the chart follows the boat.
  final bool following;

  /// The boat's position is old (see [centreLook]).
  final bool old;

  /// There has never been a position: Centre is off (see [centreLook]).
  final bool noFix;
  final VoidCallback onMenu;
  final VoidCallback onCentre;

  /// The MOB button was held long enough. The button is first, outside
  /// anything that folds, and never hidden.
  final VoidCallback onMob;

  /// The width the buttons take in a box of [height] × [width] (the room
  /// [MapButtons] is given), every column included. Worked out from the
  /// same plan the layout uses, so the credit line can keep clear of the
  /// buttons in the same frame.
  static double widthFor(DhruvaSizes sizes, double height, double width) {
    final p = _Plan(sizes, height, width, _toolbar);
    if (p.scrolls) {
      return math.max(sizes.mobButton, p.small ?? sizes.fab);
    }
    if (p.wraps) {
      return _columnsWidth(sizes, height, p.spacing, p.runGap, _toolbar);
    }
    return math.max(sizes.mobButton, sizes.fab);
  }

  /// Menu and Centre: the buttons under the group button.
  static const _toolbar = 2;

  /// The top of MOB in a box of [height] × [width] (the room [MapButtons]
  /// is given): MOB is the first in the column at the right, which sits at
  /// the box's foot. At the box's top where the other buttons scroll.
  static double mobTop(DhruvaSizes sizes, double height, double width) {
    final p = _Plan(sizes, height, width, _toolbar);
    if (p.scrolls) return 0;
    if (!p.wraps) return height - _Plan.oneColumn(sizes, _toolbar);
    var column = 0.0;
    for (final (h, _) in _items(sizes, _toolbar)) {
      final next = column == 0 ? h : column + p.spacing + h;
      if (column > 0 && next > height) break;
      column = next;
    }
    return height - column;
  }

  /// Distance from the chart's right and bottom edges.
  static double inset(BuildContext context) =>
      DhruvaSizes.of(context).mapButtonGap;

  @override
  Widget build(BuildContext context) {
    final (centreLabel, centreIcon) = centreLook(
      following: following,
      old: old,
      noFix: noFix,
    );
    final buttons = <(Key, String, IconData, VoidCallback?)>[
      (const Key('menuButton'), 'Menu', Icons.menu, onMenu),
      (
        const Key('centreButton'),
        centreLabel,
        centreIcon,
        noFix ? null : onCentre,
      ),
    ];
    return LayoutBuilder(
      builder: (context, box) =>
          _build(context, buttons, box.maxHeight, box.maxWidth),
    );
  }

  /// A press on Centre is not one outside the menu of a place: the chart
  /// screen closes it, so following is not turned off by the press.
  static Widget _asMenu(Key key, Widget button) =>
      key == const Key('centreButton')
      ? TapRegion(groupId: PlaceMenuPopup.group, child: button)
      : button;

  /// The height and width of each thing in the columns, MOB first, at the
  /// sizes the buttons have when they wrap.
  static List<(double, double)> _items(DhruvaSizes sizes, int toolbar) {
    final small = sizes.isCompact ? sizes.fab : sizes.squeezedButton;
    return [
      (sizes.mobButton, sizes.mobButton),
      if (sizes.isCompact) ...[
        (small, small),
        (toolbar * sizes.fab, sizes.fab),
      ] else ...[
        for (var i = 0; i < toolbar + 1; i++) (small, small),
      ],
    ];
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
    var width = 0.0, runWidth = 0.0, used = 0.0;
    for (final (h, w) in _items(sizes, toolbar)) {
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
    List<(Key, String, IconData, VoidCallback?)> buttons,
    double height,
    double width,
  ) {
    final sizes = DhruvaSizes.of(context);
    final gap = sizes.mapButtonGap;
    final plan = _Plan(sizes, height, width, buttons.length);
    final small = plan.small;
    final spacing = plan.spacing;
    Widget fit(Widget w) =>
        small == null ? w : SizedBox.square(dimension: small, child: w);
    // MOB keeps its full size: only the others give way.
    // While a sheet, page, dialog or menu is over the chart, another MOB
    // button is the one to press (the sheet's or page's own, or the app's,
    // above a dialog, at this place): this one keeps its space (so nothing
    // moves) but is not drawn, so exactly one MOB button shows.
    final covered = ModalRoute.of(context)?.isCurrent == false;
    // The place stays marked, so the app's MOB over a dialog sits here.
    final mob = MobPlace(
      child: Visibility(
        visible: !covered,
        maintainSize: true,
        maintainAnimation: true,
        maintainState: true,
        child: MobButton(onPressed: onMob),
      ),
    );
    if (placing) {
      // Where MOB was, worked out from the box as it was; never past the
      // foot of the box (the panel is under it).
      final top = math.max(
        0.0,
        math.min(
          MapButtons.mobTop(sizes, height + lift, width),
          height - sizes.mobButton,
        ),
      );
      return Align(
        alignment: Alignment.topRight,
        child: Padding(
          padding: EdgeInsets.only(top: top),
          child: mob,
        ),
      );
    }
    final group = GroupButton(
      key: const Key('groupButton'),
      onPressed: onGroup,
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
    // The buttons under MOB: Comfortable, the group button and two round
    // ones; Compact, the group button and the toolbar of two.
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
                  _asMenu(
                    key,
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
                  ),
              ]),
            ),
          ]
        : [
            groupFit,
            for (final (key, tip, icon, onTap) in buttons)
              _asMenu(
                key,
                fit(
                  FloatingActionButton(
                    key: key,
                    heroTag: null,
                    tooltip: tip,
                    onPressed: onTap,
                    // Off: faded, or it would look ready to press.
                    foregroundColor: onTap == null
                        ? theme.colorScheme.onSurface.withValues(alpha: 0.38)
                        : null,
                    child: Icon(icon),
                  ),
                ),
              ),
          ];
    // Too short for one column and too narrow for two (a chart squeezed
    // between the strips and the screen's insets): MOB stays pinned at the
    // top and the others scroll in one column under it, each whole and
    // tappable, never cut off at the edge.
    if (plan.scrolls) {
      return Align(
        alignment: Alignment.topRight,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.end,
          children: [
            if (showMob) ...[mob, SizedBox(height: spacing)],
            Flexible(
              child: _ScrollColumn(spacing: spacing, children: rest),
            ),
          ],
        ),
      );
    }
    return Align(
      alignment: Alignment.bottomRight,
      child: column(sizes.isCompact ? gap : spacing, [
        if (showMob) mob,
        ...rest,
      ]),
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

/// How the map buttons lay out in a box of [height] × [width]: shared by
/// the layout and by [MapButtons.widthFor].
class _Plan {
  factory _Plan(DhruvaSizes sizes, double height, double width, int toolbar) {
    final gap = sizes.mapButtonGap;
    final wraps = height < oneColumn(sizes, toolbar);
    // A phone with banners up leaves a map too short for one column. The
    // others then shrink to the smallest touch size (48) and the gaps with
    // them, so every button, MOB first, still fits on the screen.
    final squeezed = !sizes.isCompact && wraps;
    final spacing = squeezed ? sizes.squeezedGap : gap;
    final runGap = sizes.isCompact ? gap : spacing;
    return _Plan._(
      wraps: wraps,
      small: squeezed ? sizes.squeezedButton : null,
      spacing: spacing,
      runGap: runGap,
      // Too short for one column and too narrow for the columns.
      scrolls:
          wraps &&
          width <
              MapButtons._columnsWidth(sizes, height, spacing, runGap, toolbar),
    );
  }

  /// The height of every button in one column. Comfortable: the group
  /// button and the toolbar as round buttons with gaps. Compact: the group
  /// button, a gap, then the toolbar.
  static double oneColumn(DhruvaSizes sizes, int toolbar) {
    final gap = sizes.mapButtonGap;
    return sizes.mobButton +
        gap +
        (sizes.isCompact
            ? (1 + toolbar) * sizes.fab + gap
            : (1 + toolbar) * sizes.fab + toolbar * gap);
  }

  const _Plan._({
    required this.wraps,
    required this.small,
    required this.spacing,
    required this.runGap,
    required this.scrolls,
  });

  /// Too short for one column: the buttons wrap into more.
  final bool wraps;

  /// The size of the buttons under MOB when squeezed; null at full size.
  final double? small;
  final double spacing;
  final double runGap;

  /// Too narrow for the columns as well: MOB pinned, the rest scroll.
  final bool scrolls;
}
