// SPDX-License-Identifier: GPL-3.0-or-later

/// The menu of a place on the chart, opened by holding it (finger or pen) or
/// by a right click: a sheet at the bottom when held on a narrow window,
/// else a small menu at the pointer. The chart screen runs it; this file
/// holds what does not need it.
library;

import 'dart:math' as math;

import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:material_ui/material_ui.dart';

import '../anchor/anchor_watch.dart';
import '../engine/engine_api.dart';
import '../mob/mob_watch.dart';
import '../theme.dart';
import 'chart_objects_sheet.dart';
import 'tap_marker.dart';

/// Holding opens the menu with a finger or a pen; a mouse has its right
/// button, and a slow click must do nothing.
bool holdOpensMenu(PointerDeviceKind kind) =>
    kind == PointerDeviceKind.touch ||
    kind == PointerDeviceKind.stylus ||
    kind == PointerDeviceKind.invertedStylus;

/// The object's name, else the depth there, else the position.
String placeTitle(ObjectsAtDto found, LatLonDto at) {
  String? title;
  if (found.onObject) {
    title = chartObjectsTitle(found);
  } else if (found.depthMinM case final minM?) {
    title = depthText(minM, found.depthMaxM);
  }
  return title ?? placePositionText(at);
}

/// What a boat must not miss at a place, shown in the menu itself so that
/// someone who goes there without reading Info still sees it: the chart's own
/// warning, and the hazards there but for an object the title names.
class PlaceCautions extends StatelessWidget {
  const PlaceCautions({super.key, required this.found});

  final ObjectsAtDto found;

  static String? _alsoHere(ObjectsAtDto found) => alsoHereText(
    found.objects,
    found.onObject ? mainObjectOf(found.objects, found.main) : null,
  );

  static bool any(ObjectsAtDto found) =>
      found.cell?.warning != null || _alsoHere(found) != null;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (found.cell?.warning case final warning?)
          Text(
            warning,
            key: const Key('placeWarning'),
            style: theme.textTheme.bodyMedium?.copyWith(
              color: theme.colorScheme.error,
            ),
          ),
        if (_alsoHere(found) case final notices?)
          Text(
            notices,
            key: const Key('placeAlsoHere'),
            // Info has the rest.
            maxLines: 3,
            overflow: TextOverflow.ellipsis,
            style: theme.textTheme.titleMedium,
          ),
      ],
    );
  }
}

/// The alarms up at one moment: a menu closes when one starts, not while one
/// that was up already goes on.
typedef PlaceAlarms = ({
  bool anchor,
  bool anchorScreen,
  bool mob,
  bool mobScreen,
  int mobMarks,
});

PlaceAlarms placeAlarms(AnchorWatch watch, MobWatch mob) => (
  anchor: watch.state.isAlarm,
  anchorScreen: watch.showAlarmScreen,
  mob: mob.active,
  mobScreen: mob.showFullScreen,
  mobMarks: mob.state.marks.length,
);

bool alarmStarted(PlaceAlarms before, PlaceAlarms now) =>
    (now.anchor && !before.anchor) ||
    (now.anchorScreen && !before.anchorScreen) ||
    (now.mob && !before.mob) ||
    (now.mobScreen && !before.mobScreen) ||
    now.mobMarks > before.mobMarks;

/// One thing the menu of a place offers.
class PlaceAction {
  const PlaceAction({
    required this.key,
    required this.onPressed,
    this.label = '',
    this.icon,
    this.child,
  });

  final Key key;
  final String label;
  final IconData? icon;

  /// Written in place of [label]: a plugin's live values.
  final Widget? child;
  final VoidCallback onPressed;
}

/// The actions one under the other, as the menu at the pointer has them.
class PlaceActionRows extends StatelessWidget {
  const PlaceActionRows({super.key, required this.actions});

  final List<PlaceAction> actions;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (final a in actions)
          InkWell(
            key: a.key,
            onTap: a.onPressed,
            child: ConstrainedBox(
              constraints: BoxConstraints(minHeight: sizes.button),
              child: Padding(
                padding: EdgeInsets.symmetric(
                  horizontal: sizes.gap,
                  vertical: sizes.shortGap,
                ),
                child: Row(
                  children: [
                    if (a.icon case final icon?) ...[
                      Icon(icon, color: theme.colorScheme.primary),
                      SizedBox(width: sizes.gap),
                    ],
                    Expanded(
                      child: DefaultTextStyle.merge(
                        style: theme.textTheme.titleMedium,
                        child: a.child ?? Text(a.label),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
      ],
    );
  }
}

/// The actions two by two, as the sheet has them.
class PlaceActionGrid extends StatelessWidget {
  const PlaceActionGrid({super.key, required this.actions});

  final List<PlaceAction> actions;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    Widget button(PlaceAction a) => Expanded(
      child: OutlinedButton(
        key: a.key,
        style: OutlinedButton.styleFrom(
          // Desktop density must not shrink the tap target.
          visualDensity: VisualDensity.standard,
          minimumSize: Size(sizes.button, sizes.bigButton),
          padding: EdgeInsets.all(sizes.gapSmall),
        ),
        onPressed: a.onPressed,
        // The words wrap under the icon where they do not fit beside it.
        child: Wrap(
          alignment: WrapAlignment.center,
          crossAxisAlignment: WrapCrossAlignment.center,
          spacing: sizes.gapSmall,
          children: [
            if (a.icon case final icon?) Icon(icon),
            Text(a.label, textAlign: TextAlign.center),
          ],
        ),
      ),
    );
    return Column(
      mainAxisSize: MainAxisSize.min,
      spacing: sizes.gap,
      children: [
        for (var i = 0; i < actions.length; i += 2)
          IntrinsicHeight(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              spacing: sizes.gap,
              children: [
                button(actions[i]),
                if (i + 1 < actions.length) button(actions[i + 1]),
              ],
            ),
          ),
      ],
    );
  }
}

/// The open menu of one place.
class OpenPlaceMenu {
  OpenPlaceMenu({
    required this.spot,
    required this.title,
    required this.at,
    required this.found,
    required this.sheet,
    required this.alarms,
    this.onBoat = false,
    this.gpsOld = false,
  });

  /// The boat itself was held: [at] is its fix then.
  final bool onBoat;

  /// The boat drawn there is not where it is now: nothing snaps to it.
  final bool gpsOld;

  /// Where the ring is.
  final TapSpot spot;
  final String title;
  final LatLonDto at;

  /// What the chart says there, for Info.
  final ObjectsAtDto found;

  /// The name of the object held; none elsewhere.
  String? get objectName => found.onObject ? chartObjectsTitle(found) : null;

  /// A sheet at the bottom, not a menu at the pointer.
  final bool sheet;

  /// As last seen.
  PlaceAlarms alarms;

  /// Set while it is a page of the panel over the chart: what opens from it
  /// goes on top.
  BuildContext? context;

  /// Takes the sheet away, once it is up.
  VoidCallback? closeSheet;
}

/// The menu at the pointer: not a route, so man overboard and every other
/// control work at the first press while it is open. [anchor] is the place
/// in the chart's own pixels; the menu stays inside the chart, and beside
/// [keepClear].
class PlaceMenuPopup extends StatelessWidget {
  const PlaceMenuPopup({
    super.key,
    required this.anchor,
    required this.title,
    required this.away,
    required this.onOutside,
    this.cautions,
    this.children = const [],
    this.keepClear,
    this.above = false,
  });

  /// Buttons that close the menu themselves join this group of [TapRegion].
  static const group = 'placeMenu';

  final Offset anchor;
  final String title;

  /// How far and which way from the boat.
  final Widget away;

  /// Under [away]: what to watch out for there.
  final Widget? cautions;
  final List<Widget> children;

  /// A press anywhere else.
  final VoidCallback onOutside;
  final Rect? keepClear;

  /// Open upwards: something lies under the place.
  final bool above;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    return CustomSingleChildLayout(
      delegate: _AtPointer(
        anchor: anchor,
        width: sizes.placeMenuWidth,
        margin: sizes.gapSmall,
        inset: MediaQuery.paddingOf(context),
        textScale: MediaQuery.textScalerOf(context).scale(1),
        keepClear: keepClear,
        above: above,
      ),
      child: TapRegion(
        groupId: group,
        onTapOutside: (_) => onOutside(),
        child: Material(
          key: const Key('placeMenu'),
          color: theme.scaffoldBackgroundColor,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(sizes.chartCardRadius),
            side: BorderSide(
              color: theme.colorScheme.onSurface,
              width: sizes.chartCardBorder,
            ),
          ),
          clipBehavior: Clip.antiAlias,
          child: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Padding(
                  padding: EdgeInsets.all(sizes.gap),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(title, style: theme.textTheme.titleMedium),
                      away,
                      ?cautions,
                    ],
                  ),
                ),
                ...children,
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _AtPointer extends SingleChildLayoutDelegate {
  _AtPointer({
    required this.anchor,
    required this.width,
    required this.margin,
    required this.inset,
    required this.textScale,
    required this.keepClear,
    required this.above,
  });

  final Offset anchor;
  final double width;
  final double margin;
  final EdgeInsets inset;
  final double textScale;
  final Rect? keepClear;
  final bool above;

  Rect _room(Size size) => Rect.fromLTRB(
    inset.left + margin,
    inset.top + margin,
    size.width - inset.right - margin,
    size.height - inset.bottom - margin,
  );

  @override
  BoxConstraints getConstraintsForChild(BoxConstraints constraints) {
    final room = _room(constraints.biggest);
    // Wider with large text, as far as there is room: beside the map
    // buttons where that leaves enough to read.
    var wide = math.min(
      width * textScale.clamp(1.0, 1.5),
      math.max(0.0, room.width),
    );
    if (keepClear case final clear?) {
      final beside = clear.left - margin - room.left;
      if (beside >= width * 0.75) wide = math.min(wide, beside);
    }
    return BoxConstraints(
      minWidth: wide,
      maxWidth: wide,
      maxHeight: math.max(0.0, room.height),
    );
  }

  @override
  Offset getPositionForChild(Size size, Size childSize) {
    final room = _room(size);
    double held(double v, double low, double high) =>
        math.max(low, math.min(v, high));
    final y = held(
      above ? anchor.dy - childSize.height - 2 : anchor.dy + 2,
      room.top,
      room.bottom - childSize.height,
    );
    var x = held(anchor.dx + 2, room.left, room.right - childSize.width);
    final clear = keepClear;
    if (clear != null && clear.overlaps(Offset(x, y) & childSize)) {
      x = held(clear.left - margin - childSize.width, room.left, x);
    }
    return Offset(x, y);
  }

  @override
  bool shouldRelayout(_AtPointer old) =>
      anchor != old.anchor ||
      width != old.width ||
      margin != old.margin ||
      inset != old.inset ||
      textScale != old.textScale ||
      keepClear != old.keepClear ||
      above != old.above;
}
