// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../mob/mob_scope.dart';
import '../theme.dart';

/// A modal bottom sheet with the MOB hold button in its header, so man
/// overboard is never out of reach. Every sheet in the app goes through here.
Future<T?> showDhruvaSheet<T>({
  required BuildContext context,
  required WidgetBuilder builder,
  bool isScrollControlled = false,
  BoxConstraints? constraints,
}) => showModalBottomSheet<T>(
  context: context,
  showDragHandle: true,
  isScrollControlled: isScrollControlled,
  constraints: constraints,
  builder: (sheet) => Column(
    mainAxisSize: MainAxisSize.min,
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      if (MobScope.maybeOf(sheet) != null)
        Padding(
          padding: EdgeInsets.only(
            right: DhruvaSizes.of(sheet).gap,
            bottom: DhruvaSizes.of(sheet).gapSmall,
          ),
          child: const Align(
            alignment: Alignment.centerRight,
            child: MobHeaderButton(),
          ),
        ),
      Flexible(child: builder(sheet)),
    ],
  ),
);
