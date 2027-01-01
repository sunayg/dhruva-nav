// SPDX-License-Identifier: GPL-3.0-or-later

/// The three buttons of a plugin panel: filled for the main action, outlined
/// for the others, outlined in red for deleting. A button that is off is
/// plain grey with no border, so it reads as off by its shape too.
library;

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

enum PanelButtonKind { main, other, delete }

/// A button of [kind]. [onPressed] null: off.
Widget panelButton(
  BuildContext context, {
  required Key key,
  required String label,
  required VoidCallback? onPressed,
  PanelButtonKind kind = PanelButtonKind.other,
  Size? minimumSize,
}) {
  final theme = Theme.of(context);
  final sizes = DhruvaSizes.of(context);
  final colors = theme.extension<DhruvaColors>()!;
  final size = minimumSize ?? sizes.dialogButton;
  final grey = theme.colorScheme.onSurface.withValues(alpha: 0.14);
  final off = theme.disabledColor;
  final child = Text(label);
  // At Night filled red is for MOB only: the main button has a thick line.
  if (kind == PanelButtonKind.main && colors.filledButtons) {
    return FilledButton(
      key: key,
      style: FilledButton.styleFrom(
        minimumSize: size,
        disabledBackgroundColor: grey,
        disabledForegroundColor: off,
      ),
      onPressed: onPressed,
      child: child,
    );
  }
  final delete = kind == PanelButtonKind.delete;
  return OutlinedButton(
    key: key,
    style: OutlinedButton.styleFrom(
      minimumSize: size,
      foregroundColor: delete ? colors.mob : null,
      disabledBackgroundColor: grey,
      disabledForegroundColor: off,
      side: onPressed == null
          ? BorderSide.none
          : delete
          ? BorderSide(color: colors.mob)
          : kind == PanelButtonKind.main
          ? BorderSide(
              color: theme.colorScheme.primary,
              width: sizes.outlineWidth,
            )
          : null,
    ),
    onPressed: onPressed,
    child: child,
  );
}
