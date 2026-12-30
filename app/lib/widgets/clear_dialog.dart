// SPDX-License-Identifier: GPL-3.0-or-later

// A dialog that never lies under the man overboard button. The app draws MOB
// over a dialog at the covered button's place (`DialogMob`), and a centred
// dialog on a phone would be under it.

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../layout/sidebar.dart';
import '../theme.dart';

/// [showDialog], with the dialog kept to a part of the screen free of the MOB
/// button. MOB does not move. The dialog's content must scroll
/// (`AlertDialog.scrollable`, or a `SimpleDialog`): the part may be small.
Future<T?> showClearDialog<T>({
  required BuildContext context,
  required WidgetBuilder builder,
  bool barrierDismissible = true,
}) {
  // No app round it (a page shown alone in a test): there is no MOB.
  if (SidebarMobLinkScope.maybeOf(context) == null) {
    return showDialog<T>(
      context: context,
      barrierDismissible: barrierDismissible,
      builder: builder,
    );
  }
  return showDialog<T>(
    context: context,
    barrierDismissible: barrierDismissible,
    // The safe area is taken off below, together with the keyboard.
    useSafeArea: false,
    builder: (_) => _ClearOfMob(builder: builder),
  );
}

/// What the dialog keeps off each edge of the screen; [confined] when MOB
/// pushed it aside.
typedef _Room = ({EdgeInsets insets, bool confined});

class _ClearOfMob extends StatefulWidget {
  const _ClearOfMob({required this.builder});

  final WidgetBuilder builder;

  @override
  State<_ClearOfMob> createState() => _ClearOfMobState();
}

class _ClearOfMobState extends State<_ClearOfMob> {
  _Room? _room;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback(_follow);
  }

  /// The keyboard, a rotation or a safety strip moves MOB and the screen
  /// under an open dialog: it follows them, frame by frame. This asks for no
  /// frame of its own.
  void _follow(Duration _) {
    if (!mounted) return;
    // Not while closing: the cover is gone and the dialog must not jump.
    if (ModalRoute.of(context)?.isActive ?? false) {
      final next = _measure();
      if (next != null && next != _room) setState(() => _room = next);
    }
    WidgetsBinding.instance.addPostFrameCallback(_follow);
  }

  _Room? _measure() {
    final screen = Navigator.of(context).context;
    final area = screen.findRenderObject();
    final media = screen.getInheritedWidgetOfExactType<MediaQuery>()?.data;
    if (area is! RenderBox || !area.hasSize || media == null) return null;
    // The strips above or beside the pages move the screen's origin.
    final mob = dialogMobRect(
      context,
      screen,
    )?.shift(-area.localToGlobal(Offset.zero));
    return _roomFor(
      area.size,
      media.padding + media.viewInsets,
      mob,
      DhruvaSizes.of(context),
    );
  }

  static _Room _roomFor(
    Size size,
    EdgeInsets taken,
    Rect? mobRect,
    DhruvaSizes sizes,
  ) {
    final _Room centred = (insets: taken, confined: false);
    if (mobRect == null) return centred;
    final safe = taken.deflateRect(Offset.zero & size);
    final mob = mobRect.inflate(sizes.gapSmall);
    // All a centred dialog could cover, with Flutter's space round it.
    final most = const EdgeInsets.symmetric(
      horizontal: 40,
      vertical: 24,
    ).deflateRect(safe);
    final reach = Rect.fromCenter(
      center: most.center,
      width: math.max(0, math.min(most.width, sizes.dialogMaxWidth)),
      height: math.max(0, most.height),
    );
    if (!reach.overlaps(mob)) return centred;

    Rect part(double left, double top, double right, double bottom) =>
        Rect.fromLTRB(left, top, math.max(left, right), math.max(top, bottom));
    final left = part(safe.left, safe.top, mob.left, safe.bottom);
    final above = part(safe.left, safe.top, safe.right, mob.top);
    final below = part(safe.left, mob.bottom, safe.right, safe.bottom);
    final tall = above.height >= below.height ? above : below;
    final beside =
        left.width >= sizes.dialogComfortWidth ||
        // Too low above and below (the keyboard is up): narrow beside it.
        (tall.height < sizes.dialogLeastHeight &&
            left.width >= sizes.dialogLeastWidth &&
            left.height > tall.height);
    final room = beside ? left : tall;
    return (
      insets: EdgeInsets.fromLTRB(
        room.left,
        room.top,
        size.width - room.right,
        size.height - room.bottom,
      ),
      confined: true,
    );
  }

  @override
  Widget build(BuildContext context) {
    final room = _room ??= _measure();
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final media = MediaQuery.of(context);
    return MediaQuery(
      // [Dialog] keeps off the view insets: here they are all it must keep
      // off.
      data: media.copyWith(
        padding: EdgeInsets.zero,
        viewPadding: EdgeInsets.zero,
        viewInsets: room?.insets ?? media.padding + media.viewInsets,
      ),
      child: Theme(
        data: theme.copyWith(
          dialogTheme: theme.dialogTheme.copyWith(
            constraints: BoxConstraints(
              minWidth: 280,
              maxWidth: sizes.dialogMaxWidth,
            ),
            // Every bit counts in a part of the screen.
            insetPadding: (room?.confined ?? false)
                ? EdgeInsets.all(sizes.gapSmall)
                : null,
          ),
        ),
        child: Builder(builder: widget.builder),
      ),
    );
  }
}
