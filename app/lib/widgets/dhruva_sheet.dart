// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../layout/places.dart';
import '../layout/sidebar.dart';
import '../mob/mob_scope.dart';
import '../theme.dart';
import 'side_strips.dart';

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

  /// Over what is behind the sheet; null dims it as usual.
  Color? barrierColor,
}) {
  // Wide window: the sheet's content opens in the sidebar, under a ‹.
  final inSidebar = openSheetInSidebar<T>(
    context,
    builder,
    bodyScrolls: bodyScrolls,
  );
  if (inSidebar != null) return inSidebar;
  return _showSheet<T>(
    context: context,
    builder: builder,
    isScrollControlled: isScrollControlled,
    constraints: constraints,
    bodyScrolls: bodyScrolls,
    enableDrag: enableDrag,
    barrierColor: barrierColor,
  );
}

Future<T?> _showSheet<T>({
  required BuildContext context,
  required WidgetBuilder builder,
  required bool isScrollControlled,
  required BoxConstraints? constraints,
  required bool bodyScrolls,
  required bool enableDrag,
  required Color? barrierColor,
}) => showBesideStrips<T>(
  context: context,
  barrierColor: barrierColor,
  showDragHandle: enableDrag,
  enableDrag: enableDrag,
  isScrollControlled: isScrollControlled,
  constraints: constraints,
  builder: (sheet) => Column(
    mainAxisSize: MainAxisSize.min,
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      if (MobScope.maybeOf(sheet) != null &&
          SidebarScope.maybeOf(sheet) == null)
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

/// [showModalBottomSheet], but clear of the chart page's strip column when
/// the strips are beside the chart (see [SideStripsInset]): the sheet
/// starts right of it, so the strips stay in view. The sheet draws its own
/// MOB button, so the app draws none over it (see [sheetWithMobRoute]).
Future<T?> showBesideStrips<T>({
  required BuildContext context,
  required WidgetBuilder builder,
  bool isScrollControlled = false,
  BoxConstraints? constraints,
  bool showDragHandle = false,
  bool enableDrag = true,
  Color? barrierColor,
}) {
  final inset = SideStripsScope.maybeOf(context)?.value ?? 0;
  if (inset <= 0) {
    return showModalBottomSheet<T>(
      context: context,
      routeSettings: const RouteSettings(name: sheetWithMobRoute),
      barrierColor: barrierColor,
      showDragHandle: showDragHandle,
      enableDrag: enableDrag,
      isScrollControlled: isScrollControlled,
      constraints: constraints,
      builder: builder,
    );
  }
  // The sheet's own ground is see-through; its body is drawn right of the
  // strips, with the drag handle on it.
  final theme = Theme.of(context);
  final sheetTheme = theme.bottomSheetTheme;
  final colour =
      sheetTheme.modalBackgroundColor ??
      sheetTheme.backgroundColor ??
      theme.colorScheme.surfaceContainerLow;
  final c = constraints ?? const BoxConstraints();
  return showModalBottomSheet<T>(
    context: context,
    routeSettings: const RouteSettings(name: sheetWithMobRoute),
    showDragHandle: false,
    barrierColor: barrierColor,
    enableDrag: enableDrag,
    isScrollControlled: isScrollControlled,
    backgroundColor: const Color(0x00000000),
    elevation: 0,
    constraints: c.copyWith(maxWidth: double.infinity),
    builder: (sheet) => Padding(
      padding: EdgeInsets.only(left: inset),
      child: Material(
        key: const Key('sheetBesideStrips'),
        color: colour,
        shape: const RoundedRectangleBorder(
          borderRadius: BorderRadius.vertical(top: Radius.circular(28)),
        ),
        clipBehavior: Clip.antiAlias,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (showDragHandle) const _DragHandle(),
            Flexible(child: builder(sheet)),
          ],
        ),
      ),
    ),
  );
}

/// The bar at the top of a sheet that can be dragged, as Material draws it.
class _DragHandle extends StatelessWidget {
  const _DragHandle();

  @override
  Widget build(BuildContext context) {
    final t = Theme.of(context).bottomSheetTheme;
    final size = t.dragHandleSize ?? const Size(32, 4);
    return SizedBox(
      height: kMinInteractiveDimension,
      child: Center(
        child: Container(
          width: size.width,
          height: size.height,
          decoration: BoxDecoration(
            color: t.dragHandleColor,
            borderRadius: BorderRadius.circular(size.height / 2),
          ),
        ),
      ),
    );
  }
}
