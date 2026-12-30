// SPDX-License-Identifier: GPL-3.0-or-later

/// For a dialog too big to stay clear of the MOB button the app draws over
/// dialogs (the date picker covered it, or it covered days, #237): such a
/// dialog carries the button itself and takes the room that is left.
library;

import 'package:material_ui/material_ui.dart';

import '../layout/sidebar.dart';
import '../layout/wide.dart';
import '../mob/mob_scope.dart';
import '../theme.dart';

/// What to give `showDatePicker` or `showTimePicker`: the route settings and
/// the builder. Both null where the app's MOB is clear of the dialog anyway
/// (a wide window, where it is in the sidebar) or there is none.
({RouteSettings? settings, TransitionBuilder? builder}) pickerWithMob(
  BuildContext context,
) {
  final onChart = ModalRoute.of(context)?.isFirst ?? true;
  if (MobScope.maybeOf(context) == null ||
      SidebarScope.maybeOf(context) != null ||
      (isWide(context) && onChart)) {
    return (settings: null, builder: null);
  }
  return (
    settings: const RouteSettings(name: sheetWithMobRoute),
    builder: (dialog, child) {
      final size = MediaQuery.sizeOf(dialog);
      // Above the dialog on an upright screen, beside it on one on its side.
      final upright = size.height >= size.width;
      final mob = Padding(
        padding: EdgeInsets.all(DhruvaSizes.of(dialog).gapSmall),
        child: const Align(
          alignment: Alignment.topRight,
          widthFactor: 1,
          heightFactor: 1,
          child: MobHeaderButton(),
        ),
      );
      final rest = Expanded(
        child: MediaQuery.removePadding(
          context: dialog,
          removeTop: true,
          removeRight: !upright,
          child: child!,
        ),
      );
      return SafeArea(
        child: Flex(
          direction: upright ? Axis.vertical : Axis.horizontal,
          crossAxisAlignment: upright
              ? CrossAxisAlignment.stretch
              : CrossAxisAlignment.start,
          children: upright ? [mob, rest] : [rest, mob],
        ),
      );
    },
  );
}
