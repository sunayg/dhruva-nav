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

  /// Asked about a tap behind the sheet, at its place on the screen; true
  /// keeps the sheet open. With it the chart behind is not dimmed.
  Future<bool> Function(Offset at)? takeTap,
}) {
  final inset = SideStripsScope.maybeOf(context)?.value ?? 0;
  // The app draws edge to edge: every sheet keeps its last row above the
  // phone's gesture bar.
  final body = builder;
  builder = (sheet) =>
      SafeArea(top: false, left: false, right: false, child: body(sheet));
  Future<T?> show({
    required WidgetBuilder builder,
    required BoxConstraints? constraints,
    bool showDragHandle = false,
    Color? backgroundColor,
    double? elevation,
  }) {
    if (takeTap == null) {
      return showModalBottomSheet<T>(
        context: context,
        routeSettings: const RouteSettings(name: sheetWithMobRoute),
        barrierColor: barrierColor,
        showDragHandle: showDragHandle,
        enableDrag: enableDrag,
        isScrollControlled: isScrollControlled,
        backgroundColor: backgroundColor,
        elevation: elevation,
        constraints: constraints,
        builder: builder,
      );
    }
    final navigator = Navigator.of(context);
    final words = MaterialLocalizations.of(context);
    return navigator.push(
      _TapSheetRoute<T>(
        takeTap: takeTap,
        settings: const RouteSettings(name: sheetWithMobRoute),
        capturedThemes: InheritedTheme.capture(
          from: context,
          to: navigator.context,
        ),
        barrierLabel: words.scrimLabel,
        barrierOnTapHint: words.scrimOnTapHint(words.bottomSheetLabel),
        showDragHandle: showDragHandle,
        enableDrag: enableDrag,
        isScrollControlled: isScrollControlled,
        backgroundColor: backgroundColor,
        elevation: elevation,
        constraints: constraints,
        builder: builder,
      ),
    );
  }

  if (inset <= 0) {
    return show(
      showDragHandle: showDragHandle,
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
  return show(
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

/// A modal sheet over an undimmed page, whose barrier says where it was
/// tapped. It closes as ever unless [takeTap] uses the tap.
class _TapSheetRoute<T> extends ModalBottomSheetRoute<T> {
  _TapSheetRoute({
    required this.takeTap,
    required super.builder,
    required super.isScrollControlled,
    super.settings,
    super.capturedThemes,
    super.barrierLabel,
    super.barrierOnTapHint,
    super.showDragHandle,
    super.enableDrag,
    super.backgroundColor,
    super.elevation,
    super.constraints,
  }) : super(modalBarrierColor: const Color(0x00000000));

  final Future<bool> Function(Offset at) takeTap;

  /// Where the finger went down; null for a dismissal that is no tap (a
  /// screen reader's).
  Offset? _down;

  @override
  Widget buildModalBarrier() {
    // With no colour it is a plain barrier; only what a tap does changes.
    final barrier = super.buildModalBarrier();
    if (barrier is! ModalBarrier) return barrier;
    return Listener(
      behavior: HitTestBehavior.translucent,
      onPointerDown: (e) => _down = e.position,
      child: ModalBarrier(
        dismissible: barrier.dismissible,
        semanticsLabel: barrier.semanticsLabel,
        barrierSemanticsDismissible: barrier.barrierSemanticsDismissible,
        clipDetailsNotifier: barrier.clipDetailsNotifier,
        semanticsOnTapHint: barrier.semanticsOnTapHint,
        onDismiss: () async {
          final at = _down;
          _down = null;
          if (at != null && await takeTap(at)) return;
          // As a plain barrier does it.
          if (isCurrent) await navigator?.maybePop();
        },
      ),
    );
  }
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
