// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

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
/// above, nothing otherwise.
class MobHeaderButton extends StatelessWidget {
  const MobHeaderButton({super.key});

  @override
  Widget build(BuildContext context) {
    final scope = MobScope.maybeOf(context);
    if (scope == null) return const SizedBox.shrink();
    return MobButton(onPressed: scope.onPress);
  }
}
