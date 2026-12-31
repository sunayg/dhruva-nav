// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../layout/chart_panel.dart';
import '../layout/sidebar.dart';
import '../layout/wide.dart';
import 'mob_button.dart';

/// Lets a page or a sheet put the MOB hold button in its own header, without
/// knowing the MOB watch. The app provides it above the Navigator. Without
/// one (a page shown alone in a test) there is no button.
class MobScope extends InheritedWidget {
  const MobScope({super.key, required this.onPress, required super.child});

  /// A completed hold on the button marks a MOB.
  final VoidCallback onPress;

  static MobScope? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<MobScope>();

  @override
  bool updateShouldNotify(MobScope old) => onPress != old.onPress;
}

/// The MOB hold button for a header: the real button when a [MobScope] is
/// above, nothing otherwise. Nothing either inside the wide layout's sidebar
/// (its own top MOB is the one), and nothing on the chart page itself while
/// a sidebar is up (a sheet in the chart's column: the sidebar's MOB is the
/// one). While a dialog, menu or sheet without its own MOB is open over it,
/// it keeps its place unseen and the app draws the one MOB there, above the
/// barrier.
class MobHeaderButton extends StatelessWidget {
  const MobHeaderButton({super.key});

  @override
  Widget build(BuildContext context) {
    final scope = MobScope.maybeOf(context);
    if (scope == null || SidebarScope.maybeOf(context) != null) {
      return const SizedBox.shrink();
    }
    Widget button = MobButton(onPressed: scope.onPress);
    // The panel's header takes taps: not one let go on MOB.
    if (ChartPanelScope.maybeOf(context) != null) {
      button = GestureDetector(
        excludeFromSemantics: true,
        onTap: () {},
        child: button,
      );
    }
    final link = SidebarMobLinkScope.maybeOf(context);
    if (link == null) return button;
    // On the chart page's own route (not on a page or sheet over it): the
    // sidebar's MOB is showing, so this one would be a second.
    var route = ModalRoute.of(context);
    // In the panel over the chart the route is the panel's own: dialogs and
    // menus cover the page the panel is on.
    if (route != null && ChartPanelScope.maybeOf(context) != null) {
      route = ModalRoute.of(route.navigator!.context);
    }
    final onChart = route != null && route.isFirst && route.isCurrent;
    return ListenableBuilder(
      listenable: Listenable.merge([link.dialogOpen, link.under]),
      builder: (context, _) {
        // A wide window has its sidebar in the same frame, so this reads
        // the width, not a flag set after the frame: a crossing never has
        // a frame with none or two.
        if (isWide(context) && onChart) return const SizedBox.shrink();
        // The app's MOB over a dialog, menu or sheet without its own takes
        // this one's place (marked here), so this one is not drawn.
        final covered =
            link.dialogOpen.value && route != null && link.under.value == route;
        return MobPlace(
          inHeader: true,
          child: Visibility(
            visible: !covered,
            maintainSize: true,
            maintainAnimation: true,
            maintainState: true,
            child: button,
          ),
        );
      },
    );
  }
}
