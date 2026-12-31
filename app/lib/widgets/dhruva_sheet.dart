// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../layout/places.dart';
import '../layout/sidebar.dart';
import '../mob/mob_scope.dart';
import '../theme.dart';
import 'side_strips.dart';

/// A sheet (in the sidebar, or the panel over the chart) or else a modal
/// bottom sheet, with the MOB hold button in its header, so man
/// overboard is never out of reach. Every sheet in the app goes through here.
/// The [title] shares that row, and stays there while the body scrolls.
/// A body that does not scroll gets a scroll view (see [bodyScrolls]).
Future<T?> showDhruvaSheet<T>({
  required BuildContext context,
  required WidgetBuilder builder,
  String? title,
  bool isScrollControlled = false,
  BoxConstraints? constraints,

  /// The body scrolls by itself (a list). When false, the body is put in a
  /// scroll view, so the header can never push it off a short screen.
  bool bodyScrolls = false,

  /// False holds the sheet open against a drag (no drag handle then).
  bool enableDrag = true,

  /// Little height: no drag handle (a drag still closes it) and no space
  /// round the header.
  bool tight = false,

  /// Over what is behind the sheet; null dims it as usual.
  Color? barrierColor,

  /// A modal sheet also on the chart, never the panel over it.
  bool modal = false,
}) {
  // Wide window: the sheet's content opens in the sidebar, under a ‹.
  final inSidebar = openSheetInSidebar<T>(
    context,
    builder,
    title: title,
    bodyScrolls: bodyScrolls,
  );
  if (inSidebar != null) return inSidebar;
  // Narrow window, from the chart: over the live chart, not dimmed.
  final inPanel = modal
      ? null
      : openSheetInChartPanel<T>(
          context,
          builder,
          title: title,
          bodyScrolls: bodyScrolls,
        );
  if (inPanel != null) return inPanel;
  return _showSheet<T>(
    context: context,
    builder: builder,
    title: title,
    isScrollControlled: isScrollControlled,
    constraints: constraints,
    bodyScrolls: bodyScrolls,
    enableDrag: enableDrag,
    tight: tight,
    barrierColor: barrierColor,
  );
}

Future<T?> _showSheet<T>({
  required BuildContext context,
  required WidgetBuilder builder,
  required String? title,
  required bool isScrollControlled,
  required BoxConstraints? constraints,
  required bool bodyScrolls,
  required bool enableDrag,
  required bool tight,
  required Color? barrierColor,
}) => showBesideStrips<T>(
  context: context,
  barrierColor: barrierColor,
  showDragHandle: enableDrag && !tight,
  enableDrag: enableDrag,
  isScrollControlled: isScrollControlled,
  constraints: constraints,
  builder: (sheet) => Column(
    mainAxisSize: MainAxisSize.min,
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      _SheetHeader(title: title, tight: tight),
      Flexible(
        child: bodyScrolls
            ? builder(sheet)
            : SingleChildScrollView(child: builder(sheet)),
      ),
    ],
  ),
);

/// A sheet's one header row: the title, and the MOB button where the sheet
/// has its own. The MOB button stays at the top of the row, whatever the
/// title's length.
class _SheetHeader extends StatelessWidget {
  const _SheetHeader({required this.title, required this.tight});

  final String? title;
  final bool tight;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final mob =
        MobScope.maybeOf(context) != null &&
        SidebarScope.maybeOf(context) == null;
    final title = this.title;
    if (title == null && !mob) return const SizedBox.shrink();
    return Padding(
      padding: EdgeInsets.only(
        left: sizes.gapLarge * 1.5,
        right: mob ? sizes.gap : sizes.gapLarge * 1.5,
        top: tight ? sizes.shortGap : 0,
        bottom: tight ? sizes.shortGap : sizes.gapSmall,
      ),
      child: Row(
        mainAxisAlignment: MainAxisAlignment.end,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (title != null)
            Expanded(
              child: ConstrainedBox(
                // One line sits level with the middle of the button.
                constraints: BoxConstraints(
                  minHeight: mob ? sizes.mobButton : 0,
                ),
                child: Align(
                  alignment: Alignment.centerLeft,
                  heightFactor: 1,
                  child: SheetTitle(title),
                ),
              ),
            ),
          if (mob) ...[
            if (title != null) SizedBox(width: sizes.gap),
            const MobHeaderButton(),
          ],
        ],
      ),
    );
  }
}

/// A sheet's title: two lines at most, one on a short screen (a phone held
/// sideways). Very large text stops growing here. Both leave the sheet's
/// content some room under the title.
class SheetTitle extends StatelessWidget {
  const SheetTitle(this.text, {super.key, this.lines});

  final String text;

  /// The most lines; null: one on a short screen, else two.
  final int? lines;

  @override
  Widget build(BuildContext context) => MediaQuery.withClampedTextScaling(
    maxScaleFactor: 1.5,
    child: Text(
      text,
      key: const Key('sheetTitle'),
      maxLines:
          lines ??
          (MediaQuery.sizeOf(context).height <
                  DhruvaSizes.of(context).shortScreen
              ? 1
              : 2),
      overflow: TextOverflow.ellipsis,
      style: Theme.of(context).textTheme.headlineSmall,
    ),
  );
}

/// Says, once laid out and again when [child] changes size, what part of
/// the screen the bottom sheet around it covers when it has slid in. Says nothing outside one.
class SheetCovers extends StatefulWidget {
  const SheetCovers({super.key, required this.onCovers, required this.child});

  final void Function(Rect sheet)? onCovers;
  final Widget child;

  @override
  State<SheetCovers> createState() => _SheetCoversState();
}

class _SheetCoversState extends State<SheetCovers> {
  @override
  void initState() {
    super.initState();
    _measure();
  }

  void _measure() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      final sheet = context.findAncestorStateOfType<State<BottomSheet>>();
      final box = sheet?.context.findRenderObject();
      if (box is! RenderBox || !box.hasSize) return;
      final screen = MediaQuery.sizeOf(context).height;
      // It slides up from below, so only its height and sides are final.
      widget.onCovers?.call(
        Rect.fromLTWH(
          box.localToGlobal(Offset.zero).dx,
          screen - box.size.height,
          box.size.width,
          box.size.height,
        ),
      );
    });
  }

  @override
  Widget build(BuildContext context) =>
      NotificationListener<SizeChangedLayoutNotification>(
        onNotification: (_) {
          _measure();
          return true;
        },
        child: SizeChangedLayoutNotifier(child: widget.child),
      );
}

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
  final strips = SideStripsScope.maybeOf(context);
  final inset = strips?.value ?? 0;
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
    // The strips can move while the sheet is up: with it over a panel at the
    // side, the MOB strip goes back to its own column.
    builder: (sheet) => ValueListenableBuilder<double>(
      valueListenable: strips!.shown,
      builder: (_, inset, child) => Padding(
        padding: EdgeInsets.only(left: inset),
        child: child,
      ),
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
