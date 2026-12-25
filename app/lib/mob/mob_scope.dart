// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../layout/sidebar.dart';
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
/// (its own top MOB is the one), nothing on the chart page itself while a
/// sidebar is up (a sheet in the chart's column: the sidebar's MOB is the
/// one), and nothing while a dialog is open over a sidebar (the app then
/// draws the one MOB, above the dialog).
class MobHeaderButton extends StatelessWidget {
  const MobHeaderButton({super.key});

  @override
  Widget build(BuildContext context) {
    final scope = MobScope.maybeOf(context);
    if (scope == null || SidebarScope.maybeOf(context) != null) {
      return const SizedBox.shrink();
    }
    final button = MobButton(onPressed: scope.onPress);
    final link = SidebarMobLinkScope.maybeOf(context);
    if (link == null) return button;
    final mine = ModalRoute.of(context);
    // On the chart page's own route (not on a page or sheet over it): the
    // sidebar's MOB is showing, so this one would be a second.
    final route = ModalRoute.of(context);
    final onChart = route != null && route.isFirst && route.isCurrent;
    return ListenableBuilder(
      listenable: Listenable.merge([
        link.sidebarUp,
        link.dialogOpen,
        link.under,
      ]),
      builder: (context, _) {
        if (link.sidebarUp.value) {
          return link.dialogOpen.value || onChart
              ? const SizedBox.shrink()
              : button;
        }
        // Narrow: the app's MOB over a dialog, menu or sheet without its own
        // takes this one's place (marked here), so this one is not drawn.
        final covered =
            link.dialogOpen.value && mine != null && link.under.value == mine;
        return MobPlace(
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
