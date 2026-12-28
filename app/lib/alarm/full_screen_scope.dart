// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

/// Tells a page that the full-screen anchor alarm or MOB screen covers it.
/// Those are drawn above the Navigator, so the page's route stays current.
class FullScreenAlarmScope extends InheritedWidget {
  const FullScreenAlarmScope({
    super.key,
    required this.up,
    required super.child,
  });

  final bool up;

  static bool upOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<FullScreenAlarmScope>()?.up ??
      false;

  @override
  bool updateShouldNotify(FullScreenAlarmScope old) => up != old.up;
}
