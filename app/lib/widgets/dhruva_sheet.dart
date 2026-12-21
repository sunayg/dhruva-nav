// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../mob/mob_scope.dart';
import '../theme.dart';

/// A modal bottom sheet with the MOB hold button in its header, so man
/// overboard is never out of reach. Every sheet in the app goes through here.
/// A body that does not scroll gets a scroll view (see [bodyScrolls]).
Future<T?> showDhruvaSheet<T>({
  required BuildContext context,
  required WidgetBuilder builder,
  bool isScrollControlled = false,
  BoxConstraints? constraints,

  /// The body scrolls by itself (a list). When false, the body is put in a
  /// scroll view, so the header can never push it off a short screen.
  bool bodyScrolls = false,

  /// False holds the sheet open against a drag (no drag handle then).
  bool enableDrag = true,
}) => showModalBottomSheet<T>(
  context: context,
  showDragHandle: enableDrag,
  enableDrag: enableDrag,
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
      Flexible(
        child: bodyScrolls
            ? builder(sheet)
            : SingleChildScrollView(child: builder(sheet)),
      ),
    ],
  ),
);
