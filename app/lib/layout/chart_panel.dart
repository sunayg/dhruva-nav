// SPDX-License-Identifier: GPL-3.0-or-later

/// The panel over the live chart on a narrow window: not modal, so the chart
/// behind it pans, zooms and takes taps. It has three heights and its own
/// Navigator, so a sheet's content works in it as it is.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';

import '../mob/mob_scope.dart';
import '../theme.dart';
import '../widgets/dhruva_sheet.dart';
import '../widgets/fade_edge.dart';
import 'chart_panel_size.dart';

const _slide = Duration(milliseconds: 200);

/// What one page of the panel shows.
class ChartPanelEntry<T> {
  const ChartPanelEntry({
    required this.builder,
    this.title,
    this.summary,
    this.pinned,
    this.ownHeader = false,
    this.bodyScrolls = false,
    this.start = PanelHeight.half,
    this.lowest = PanelHeight.low,
    this.keepFree = 0,
    this.sideWidth = 0,
    this.onCovers,
    this.onClose,
    this.wholeTitle = false,
  });

  /// The title is never cut: two lines even where one is the rule, and under
  /// the buttons where a word of it would not fit beside them.
  final bool wholeTitle;

  /// Told when the header's Close is pressed, before the panel closes.
  final VoidCallback? onClose;

  /// The body. `Navigator.of(context).pop` in it closes this page.
  final WidgetBuilder builder;
  final String? title;

  /// One line of figures, under the title while the panel is low.
  final String? summary;

  /// The main button, under the body and in view at every height.
  final WidgetBuilder? pinned;

  /// The body draws its own header, wrapped in [ChartPanelHandle], and hides
  /// the rest by itself while low (see [ChartPanelScope]). What it shows at
  /// low is that header and [pinned], nothing else.
  final bool ownHeader;

  /// The body scrolls by itself (a list). When false, it is put in a scroll
  /// view and the panel is no taller than it needs.
  final bool bodyScrolls;

  /// The height it opens at, and the least it goes to.
  final PanelHeight start;
  final PanelHeight lowest;

  /// The share of the page a full panel leaves to the chart, for a page that
  /// is worked with the chart.
  final double keepFree;

  /// The least width beside the chart, for a body in two columns.
  final double sideWidth;

  /// Told the part of the screen the panel covers, when that changes.
  final void Function(Rect panel)? onCovers;
}

class _Open<T> {
  _Open(this.entry)
    : height = _atLeast(entry.start, entry.lowest),
      open = entry.start == PanelHeight.low ? PanelHeight.half : entry.start,
      lowest = entry.lowest,
      keepFree = entry.keepFree;

  final ChartPanelEntry<T> entry;
  final _done = Completer<T?>();
  PanelHeight height;

  /// The last height that was not low: what a panel beside the chart, which
  /// is only low or open, opens to, and what it has when upright again.
  PanelHeight open;

  /// As the entry asked, until [ChartPanelController.limit].
  PanelHeight lowest;
  double keepFree;

  /// Its route is in the Navigator.
  bool routed = false;

  /// As measured; null before the first layout.
  double? header;
  double pinned = 0;
  double? content;
  double keep = 0;

  /// Measured and drawn once, so a change of height may now slide.
  bool settled = false;

  void complete(Object? result) {
    if (!_done.isCompleted) _done.complete(result as T?);
  }
}

PanelHeight _atLeast(PanelHeight h, PanelHeight least) =>
    h.index < least.index ? least : h;

/// What is open in the panel. Every call is safe at any time, also during a
/// drag or a build: an alarm closes the panel whatever it is doing.
class ChartPanelController extends ChangeNotifier {
  final _pages = <_Open<Object?>>[];
  final _navigator = GlobalKey<NavigatorState>();
  bool _held = false;
  bool _disposed = false;

  _Open<Object?>? get _top => _pages.isEmpty ? null : _pages.last;

  bool get isOpen => _pages.isNotEmpty;

  /// The entry of the page on top.
  Object? get entry => _top?.entry;
  bool get canGoBack => _pages.length > 1;

  /// The least width beside the chart that the page on top asks for.
  double get sideWidth => _top?.entry.sideWidth ?? 0;

  /// The height of the page on top; [PanelHeight.half] while closed.
  PanelHeight get height {
    final top = _top;
    if (top == null) return PanelHeight.half;
    return _held ? top.lowest : top.height;
  }

  set height(PanelHeight h) {
    final top = _top;
    if (top == null) return;
    final to = _atLeast(h, top.lowest);
    // A held panel is at its lowest already: a small pull down is not a
    // choice, and the height it had is kept.
    if (_held ? to == top.lowest : to == top.height) return;
    // A height chosen during a pick is the one to keep.
    _held = false;
    top.height = to;
    if (to != PanelHeight.low) top.open = to;
    _changed();
  }

  /// Changes what the page on top may be, while it stays open.
  void limit({PanelHeight lowest = PanelHeight.low, double keepFree = 0}) {
    final top = _top;
    if (top == null) return;
    top
      ..lowest = lowest
      ..keepFree = keepFree
      ..height = _atLeast(top.height, lowest);
    _changed();
  }

  /// Replaces what is open, or goes on top of it with [over]. Completes when
  /// the page goes, however it goes: with what it popped, else null.
  Future<T?> open<T>(ChartPanelEntry<T> entry, {bool over = false}) {
    final page = _Open<T>(entry);
    if (!over) _drop(0);
    _held = false;
    _pages.add(page);
    _changed();
    return page._done.future;
  }

  /// One page back; false when there was none.
  bool back() {
    if (!canGoBack) return false;
    final navigator = _navigator.currentState;
    if (navigator != null && _pages.last.routed) {
      // As Back anywhere: the page's PopScope decides.
      unawaited(navigator.maybePop());
    } else {
      _popped(_pages.last, null);
    }
    return true;
  }

  /// Takes away the page of [entry], and any over it; those under it stay.
  void drop(ChartPanelEntry<Object?> entry) {
    final i = _pages.indexWhere((p) => identical(p.entry, entry));
    if (i < 0) return;
    _held = false;
    _drop(i);
    _changed();
  }

  void close() {
    _held = false;
    if (_pages.isEmpty) return;
    _drop(0);
    _changed();
  }

  /// Low while a pick runs; [release] gives the height back.
  void holdLow() {
    if (_held || _pages.isEmpty) return;
    _held = true;
    _changed();
  }

  void release() {
    if (!_held) return;
    _held = false;
    _changed();
  }

  void _popped(_Open<Object?> page, Object? result) {
    final i = _pages.indexOf(page);
    if (i < 0) return;
    page.complete(result);
    _held = false;
    _drop(i);
    _changed();
  }

  /// Takes away the pages from [from] up, the top one first.
  void _drop(int from) {
    while (_pages.length > from) {
      _pages.removeLast().complete(null);
    }
  }

  void _changed() {
    // Listeners rebuild, which they may not while a frame is being built.
    if (SchedulerBinding.instance.schedulerPhase ==
        SchedulerPhase.persistentCallbacks) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!_disposed) notifyListeners();
      });
    } else {
      notifyListeners();
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _drop(0);
    super.dispose();
  }
}

/// What a body in the panel can read about it.
class ChartPanelScope extends InheritedWidget {
  const ChartPanelScope._({
    required this.controller,
    required this.isLow,
    required this.canGoBack,
    required this._panel,
    required this._bodyRoom,
    required this.fullRoom,
    required super.child,
  });

  final ChartPanelController controller;

  /// Only the header and the main button show.
  final bool isLow;

  /// There is a page under this one.
  final bool canGoBack;

  final _ChartPanelState _panel;

  /// The height a hidden body is laid out at, so it keeps its place.
  final double _bodyRoom;

  /// The height under the header and above the system's bar at full.
  final double fullRoom;

  static ChartPanelScope? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<ChartPanelScope>();

  /// The first [height] of the body's list must not be cut at half: a panel
  /// that cannot show it there opens taller.
  static void keep(BuildContext context, double height) {
    final panel = maybeOf(context)?._panel;
    final page = _PageScope.maybeOf(context);
    if (panel == null || page == null || page.keep == height) return;
    panel._measured(page, () => page.keep = height);
  }

  @override
  bool updateShouldNotify(ChartPanelScope old) =>
      isLow != old.isLow ||
      canGoBack != old.canGoBack ||
      _bodyRoom != old._bodyRoom ||
      fullRoom != old.fullRoom ||
      controller != old.controller;
}

/// The page a part of a body belongs to.
class _PageScope extends InheritedWidget {
  const _PageScope({required this.page, required super.child});

  final _Open<Object?> page;

  static _Open<Object?>? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<_PageScope>()?.page;

  @override
  bool updateShouldNotify(_PageScope old) => page != old.page;
}

/// A message of the chart page, which lies under the panel: how high it is
/// above the page's foot, and how far from its right edge.
typedef ChartNotice = ({
  WidgetBuilder builder,
  double bottom,
  double height,
  double right,
});

/// The panel, in the chart page's own Stack. It fills the Stack and takes no
/// pointers outside itself.
class ChartPanel extends StatefulWidget {
  const ChartPanel({
    super.key,
    required this.controller,
    required this.bars,
    required this.onSize,
    this.rider,
    this.riderFoot = 0,
    this.notice,
    this.leave = 0,
  });

  final ChartPanelController controller;

  /// What must stay in use whatever the panel's height: on its top edge from
  /// half up, else [riderFoot] above the foot of the page, left of a panel
  /// beside the chart.
  final Widget? rider;
  final double riderFoot;

  /// The width a panel beside the chart leaves at its left, for the strips.
  final double leave;

  /// Shown again over the page while the panel lies on it.
  final ChartNotice? notice;

  /// The height of the time bar and the figures at the foot of the page,
  /// which stay in view under a low panel.
  final double bars;

  /// Told the panel's sizes after layout, when they or the page change.
  final ValueChanged<ChartPanelSize> onSize;

  @override
  State<ChartPanel> createState() => _ChartPanelState();
}

class _ChartPanelState extends State<ChartPanel> {
  ChartPanelSize? _size;
  ChartPanelSize? _reported;
  _Open<Object?>? _reportedFor;
  Rect? _covered;
  _Open<Object?>? _coveredFor;

  /// Keeps MOB's state, and so a hold on it, when the header is another
  /// page's.
  final _mobKey = GlobalKey();

  /// The height under the finger; null when no finger is on the panel.
  double? _drag;
  _Open<Object?>? _dragged;

  /// How far the finger has gone up, also past where the panel can go.
  double _moved = 0;

  double _riderHeight = 0;

  /// The page as last laid out.
  Size? _page;

  /// The height drawn just now, part way while it slides.
  double _shown = 0;

  ChartPanelController get _panel => widget.controller;

  @override
  Widget build(BuildContext context) => Positioned.fill(
    child: ListenableBuilder(
      listenable: _panel,
      builder: (context, _) => LayoutBuilder(
        builder: (context, box) => _build(context, box.biggest),
      ),
    ),
  );

  Widget _build(BuildContext context, Size page) {
    final top = _panel._top;
    if (top == null) {
      _drag = null;
      _reported = null;
      _covered = null;
      return const SizedBox.shrink();
    }
    if (_dragged != top) _drag = null;
    // A keyboard or a turn: no slide, so that the field in use is brought
    // into view in the panel as it will be.
    final resized = _page != null && _page != page;
    _page = page;
    final sizes = DhruvaSizes.of(context);
    final media = MediaQuery.of(context);
    // A keyboard takes height from the page: it does not turn the phone.
    final side = page.width > page.height + media.viewInsets.bottom;
    final header = top.header ?? 0;
    final chrome = math.max(
      (side ? 0 : sizes.chartPanelGrip) + header + top.pinned,
      sizes.tapFloor,
    );
    var content = top.content;
    if (!top.entry.bodyScrolls) {
      // An own header is inside the scroll view here, and so in the content.
      content = math.max(
        0,
        (content ?? 0) - (top.entry.ownHeader ? header : 0),
      );
    }
    final size = _size = ChartPanelSize.of(
      page: page,
      safe: media.padding,
      bars: widget.bars,
      chrome: chrome,
      content: content,
      sizes: sizes,
      side: side,
      rider: widget.rider == null ? 0 : _riderHeight,
      keep: top.keep,
      keepFree: top.keepFree,
      sideWidth: top.entry.sideWidth,
      leave: widget.leave,
    );
    final state = _panel.height;
    final target =
        _drag?.clamp(size.heightOf(top.lowest), size.full) ??
        size.heightOf(state);
    final low = _drag == null
        ? state == PanelHeight.low
        : top.lowest == PanelHeight.low && target <= size.low + 0.5;
    if (top.header != null) {
      _report(top, size, size.heightOf(state), chrome, low);
    }

    return TweenAnimationBuilder<double>(
      tween: Tween(end: target),
      duration:
          _drag != null || !top.settled || resized || media.disableAnimations
          ? Duration.zero
          : _slide,
      curve: Curves.easeOut,
      builder: (context, height, _) {
        _shown = math.min(height, page.height);
        final rect = _rect(size, _shown, chrome, low);
        return Stack(
          children: [
            if (widget.rider case final rider?)
              Positioned(
                left: 0,
                right: size.side ? page.width - rect.left : 0,
                bottom: size.side || low
                    ? math.max(0, widget.riderFoot)
                    : page.height - rect.top,
                child: _Measure(
                  onHeight: (h) {
                    if (mounted) setState(() => _riderHeight = h);
                  },
                  child: rider,
                ),
              ),
            Positioned.fromRect(
              rect: rect,
              child: _surface(context, top, size, rect, chrome, low),
            ),
            if (widget.notice case final notice?)
              ?_notice(context, notice, size, rect, low),
          ],
        );
      },
    );
  }

  /// The message where it can be read and its button pressed: beside the
  /// panel, above it, or over its foot, clear of the header and MOB. None
  /// while the panel is not on the one on the page.
  Widget? _notice(
    BuildContext context,
    ChartNotice notice,
    ChartPanelSize size,
    Rect rect,
    bool low,
  ) {
    final page = size.page;
    final gap = DhruvaSizes.of(context).gapSmall;
    final rider = low || size.side || widget.rider == null ? 0.0 : _riderHeight;
    final top = page.height - rect.top + rider;
    final covered = size.side
        ? rect.left < page.width - notice.right - 0.5
        : notice.bottom < top - 0.5 &&
              notice.bottom + notice.height > page.height - rect.bottom + 0.5;
    if (!covered) return null;
    var right = gap;
    double bottom;
    if (size.side) {
      // Left of the panel, over the time bar.
      right = page.width - rect.left + gap;
      bottom = math.max(0, widget.riderFoot) + _riderHeight + gap;
    } else if (top + notice.height + gap <= page.height) {
      bottom = top + gap;
      right = math.max(gap, notice.right);
    } else {
      bottom = math.max(page.height - rect.bottom, size.safe.bottom) + gap;
    }
    return Positioned(
      left: size.safe.left + gap,
      right: right,
      bottom: bottom,
      // Built here, so that it has the colours of the moment.
      child: Builder(builder: notice.builder),
    );
  }

  /// Where the panel is when its top edge is [height] above the foot of the
  /// page. Low, it ends above the bars; from half up it covers them.
  Rect _rect(ChartPanelSize size, double height, double chrome, bool low) {
    final span = size.half - size.low;
    final up = span > 0.5
        ? ((height - size.low) / span).clamp(0.0, 1.0)
        : (low ? 0.0 : 1.0);
    // Never so far up that the header and button do not fit.
    // Beside the chart the card may reach the system's bar at the top,
    // which takes room inside it.
    final intruding = size.side
        ? math.max(0.0, size.safe.top - (size.page.height - height))
        : 0.0;
    final lift = math.min(
      (size.safe.bottom + widget.bars) * (1 - up),
      math.max(0.0, height - chrome - intruding),
    );
    final left = size.side
        ? size.page.width - size.safe.right - size.width
        : size.safe.left;
    return Rect.fromLTRB(
      left,
      size.page.height - height,
      left + size.width,
      size.page.height - lift,
    );
  }

  /// Tells the parent and the entry what the panel takes, once it is laid out.
  void _report(
    _Open<Object?> top,
    ChartPanelSize size,
    double height,
    double chrome,
    bool low,
  ) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _panel._top != top) return;
      // Also a new page of the same size: it may need the chart moved.
      if (size != _reported || top != _reportedFor) {
        _reported = size;
        _reportedFor = top;
        widget.onSize(size);
      }
      final covers = top.entry.onCovers;
      final box = context.findRenderObject();
      if (covers == null || box is! RenderBox || !box.hasSize) return;
      final rect = _rect(
        size,
        height,
        chrome,
        low,
      ).shift(box.localToGlobal(Offset.zero));
      if (rect == _covered && top == _coveredFor) return;
      _covered = rect;
      _coveredFor = top;
      covers(rect);
    });
  }

  void _measured(_Open<Object?> page, VoidCallback set) {
    if (!mounted) return;
    setState(set);
    WidgetsBinding.instance.addPostFrameCallback((_) => page.settled = true);
  }

  Widget _surface(
    BuildContext context,
    _Open<Object?> top,
    ChartPanelSize size,
    Rect rect,
    double chrome,
    bool low,
  ) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final colors = theme.extension<DhruvaColors>()!;
    final safe = size.safe;
    final lift = size.page.height - rect.bottom;
    // Before the header is measured, lay out with all the room there is.
    // Never more than the panel can ever show: past that the body scrolls.
    final most = size.side
        ? size.page.height - safe.top - safe.bottom
        : size.page.height;
    final need = top.header == null
        ? size.page.height
        : math.max(0.0, math.min(chrome, most));

    Widget content(double height) => Flex(
      direction: size.side ? Axis.horizontal : Axis.vertical,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _grip(context, size.side, top),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (!top.entry.ownHeader)
                ConstrainedBox(
                  constraints: BoxConstraints(
                    maxHeight: math.max(
                      0,
                      height - (size.side ? 0 : sizes.chartPanelGrip),
                    ),
                  ),
                  child: SingleChildScrollView(
                    child: _Measure(
                      key: ObjectKey(top),
                      onHeight: (h) => _measured(top, () => top.header = h),
                      child: _header(context, top, low),
                    ),
                  ),
                ),
              Expanded(
                // A route hides from a screen reader what was painted before
                // it, up to here: not the handle, the header and MOB.
                child: Semantics(
                  container: true,
                  explicitChildNodes: true,
                  child: Navigator(
                    key: _panel._navigator,
                    pages: [
                      _PanelPage(null, null),
                      for (final p in _panel._pages) _PanelPage(_panel, p),
                    ],
                    onDidRemovePage: (_) {},
                  ),
                ),
              ),
            ],
          ),
        ),
      ],
    );

    return Material(
      key: const Key('chartPanel'),
      color: colors.panel.withValues(alpha: 1),
      shape: RoundedRectangleBorder(
        borderRadius: size.side
            ? BorderRadius.zero
            : BorderRadius.vertical(top: Radius.circular(sizes.dialogRadius)),
        side: BorderSide(color: theme.colorScheme.outlineVariant),
      ),
      clipBehavior: Clip.antiAlias,
      child: Padding(
        padding: EdgeInsets.only(
          top: math.max(0, safe.top - rect.top),
          bottom: math.max(0, safe.bottom - lift),
        ),
        // The panel is clear of the system's bars: nothing in it adds more.
        child: MediaQuery.removePadding(
          context: context,
          removeLeft: true,
          removeTop: true,
          removeRight: true,
          removeBottom: true,
          child: ChartPanelScope._(
            controller: _panel,
            isLow: low,
            canGoBack: _panel.canGoBack,
            panel: this,
            bodyRoom: math.max(
              sizes.tapFloor,
              size.half - chrome - safe.bottom,
            ),
            fullRoom: math.max(0, size.full - chrome - safe.bottom),
            child: LayoutBuilder(
              builder: (context, box) {
                final height = math.max(box.maxHeight, need);
                return ClipRect(
                  child: OverflowBox(
                    alignment: Alignment.topCenter,
                    minHeight: height,
                    maxHeight: height,
                    child: content(height),
                  ),
                );
              },
            ),
          ),
        ),
      ),
    );
  }

  /// The handle: a bar along the top, or down the left edge beside the chart.
  /// Upright its strip is thin: the header under it takes the same taps.
  Widget _grip(BuildContext context, bool side, _Open<Object?> top) {
    final sizes = DhruvaSizes.of(context);
    final t = Theme.of(context).bottomSheetTheme;
    final bar = t.dragHandleSize ?? const Size(32, 4);
    final low = _panel.height == PanelHeight.low;
    return Semantics(
      key: const Key('chartPanelHandle'),
      container: true,
      button: true,
      label: 'Panel size',
      onTap: _tap,
      // Beside the chart there are two heights: only what does something.
      customSemanticsActions: {
        if (!side || low) const CustomSemanticsAction(label: 'Larger'): _larger,
        if (!side || (!low && top.lowest == PanelHeight.low))
          const CustomSemanticsAction(label: 'Smaller'): _smaller,
      },
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        excludeFromSemantics: true,
        onTap: _tap,
        onVerticalDragStart: (_) => _dragStart(),
        onVerticalDragUpdate: (d) => _dragBy(-d.delta.dy),
        onVerticalDragEnd: (d) => _dragEnd(-d.velocity.pixelsPerSecond.dy),
        onVerticalDragCancel: _dragCancel,
        // Beside the chart a swipe across does the same: left is larger.
        onHorizontalDragStart: side ? (_) => _dragStart() : null,
        onHorizontalDragUpdate: side ? (d) => _dragBy(-d.delta.dx) : null,
        onHorizontalDragEnd: side
            ? (d) => _dragEnd(-d.velocity.pixelsPerSecond.dx)
            : null,
        onHorizontalDragCancel: side ? _dragCancel : null,
        child: SizedBox(
          width: side ? sizes.tapFloor : null,
          height: side ? null : sizes.chartPanelGrip,
          child: Center(
            child: Container(
              width: side ? bar.height : bar.width,
              height: side ? bar.width : bar.height,
              decoration: BoxDecoration(
                color: t.dragHandleColor,
                borderRadius: BorderRadius.circular(bar.height / 2),
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _header(BuildContext context, _Open<Object?> top, bool low) {
    final sizes = DhruvaSizes.of(context);
    final mob = MobScope.maybeOf(context) != null;
    final button = BoxConstraints.tightFor(
      width: sizes.button,
      height: sizes.button,
    );
    return _DragArea(
      panel: this,
      child: Padding(
        padding: EdgeInsets.fromLTRB(
          sizes.gapSmall,
          0,
          sizes.gapSmall,
          sizes.gapSmall,
        ),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            LayoutBuilder(
              builder: (context, box) {
                final back = _panel.canGoBack
                    ? IconButton(
                        key: const Key('chartPanelBack'),
                        tooltip: 'Back',
                        constraints: button,
                        padding: EdgeInsets.zero,
                        onPressed: _panel.back,
                        icon: const Icon(Icons.chevron_left),
                      )
                    : SizedBox(width: sizes.gapSmall);
                final title = ConstrainedBox(
                  constraints: BoxConstraints(minHeight: sizes.button),
                  child: Align(
                    alignment: Alignment.centerLeft,
                    heightFactor: 1,
                    // Two lines also on its side, where a mark's name is soon too
                    // long; one at large text, to leave the content room.
                    child: SheetTitle(
                      top.entry.title ?? '',
                      lines:
                          !top.entry.wholeTitle &&
                              MediaQuery.textScalerOf(context).scale(1) >
                                  largeTextScale
                          ? null
                          : 2,
                    ),
                  ),
                );
                final close = IconButton(
                  key: const Key('chartPanelClose'),
                  tooltip: 'Close',
                  constraints: button,
                  padding: EdgeInsets.zero,
                  onPressed: () {
                    top.entry.onClose?.call();
                    _panel.close();
                  },
                  icon: const Icon(Icons.close),
                );
                final buttons =
                    (_panel.canGoBack ? sizes.button : sizes.gapSmall) +
                    sizes.button +
                    (mob ? sizes.gap + sizes.mobButton : 0);
                // The title grows with the text, to the size it stops at.
                final least = MediaQuery.textScalerOf(context)
                    .clamp(maxScaleFactor: 1.5)
                    .scale(sizes.tapFloor);
                // Nor is a word of a title that must be whole.
                final words = TextPainter(
                  text: TextSpan(
                    text: top.entry.title ?? '',
                    style: Theme.of(context).textTheme.headlineSmall,
                  ),
                  textDirection: Directionality.of(context),
                  textScaler: MediaQuery.textScalerOf(context)
                      .clamp(maxScaleFactor: 1.5),
                )..layout();
                final longest = top.entry.wholeTitle
                    ? words.minIntrinsicWidth
                    : 0.0;
                words.dispose();
                // Too narrow for both: the title goes under the buttons,
                // so that MOB is never what is pushed out.
                final under = box.maxWidth - buttons < math.max(least, longest);
                final row = Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    back,
                    if (under) const Spacer() else Expanded(child: title),
                    close,
                    if (mob) ...[
                      SizedBox(width: sizes.gap),
                      MobHeaderButton(key: _mobKey),
                    ],
                  ],
                );
                if (!under) return row;
                return Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    row,
                    Padding(
                      padding: EdgeInsets.only(left: sizes.gapSmall),
                      child: title,
                    ),
                  ],
                );
              },
            ),
            if (top.entry.summary case final summary? when low)
              Padding(
                padding: EdgeInsets.only(left: sizes.gapSmall),
                // Wraps, never cut; the largest text stops growing as the
                // title's does.
                child: MediaQuery.withClampedTextScaling(
                  maxScaleFactor: 1.5,
                  child: Text(
                    summary,
                    style: Theme.of(context).textTheme.titleMedium,
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }

  /// Beside the chart the panel is only low or open.
  void _tapBeside() {
    final top = _panel._top;
    if (top == null) return;
    if (_panel.height == PanelHeight.low) {
      _panel.height = top.open;
    } else if (top.lowest == PanelHeight.low) {
      _panel.height = PanelHeight.low;
    }
  }

  void _tap() {
    final size = _size;
    if (size == null) return;
    if (size.side) return _tapBeside();
    // Half to full, full to half. Where the two are one height (short
    // content, or beside the chart) a tap there goes low.
    _panel.height = switch (_panel.height) {
      PanelHeight.low => PanelHeight.half,
      PanelHeight.half when size.full > size.half => PanelHeight.full,
      PanelHeight.full when size.full > size.half => PanelHeight.half,
      _ => PanelHeight.low,
    };
  }

  void _larger() {
    final size = _size;
    if (size == null) return;
    if (size.side) {
      if (_panel.height == PanelHeight.low) _tapBeside();
      return;
    }
    if (_panel.height == PanelHeight.low) {
      _panel.height = PanelHeight.half;
    } else if (size.full > size.half) {
      _panel.height = PanelHeight.full;
    }
  }

  void _smaller() {
    final size = _size;
    if (size == null) return;
    if (size.side) {
      if (_panel.height != PanelHeight.low) _tapBeside();
      return;
    }
    _panel.height = _panel.height == PanelHeight.full && size.full > size.half
        ? PanelHeight.half
        : PanelHeight.low;
  }

  void _dragStart() {
    if (!mounted || !_panel.isOpen) return;
    setState(() {
      _dragged = _panel._top;
      _drag = _shown;
      _moved = 0;
    });
  }

  void _dragBy(double up) {
    final drag = _drag;
    final size = _size;
    final top = _panel._top;
    if (!mounted || drag == null || size == null) return;
    if (top == null || top != _dragged) return;
    _moved += up;
    setState(() {
      _drag = (drag + up).clamp(size.heightOf(top.lowest), size.full);
    });
  }

  void _dragEnd(double velocity) {
    final drag = _drag;
    final size = _size;
    final top = _panel._top;
    _drag = null;
    if (!mounted || drag == null || size == null) return;
    if (top == null || top != _dragged) return;
    var to = size.snap(drag, velocity);
    final from = _panel.height;
    if (velocity.abs() <= panelFlingVelocity) {
      // A slow drag that lands on the same height changes nothing.
      if (size.heightOf(to) == size.heightOf(from)) to = from;
      // Short content, or a page made low by a strip and the time bar, can
      // make half no taller than low: the panel cannot follow the finger
      // between the two, so the finger's way decides. Not where it was
      // drawn up past them: that is full.
      final far = _moved.abs() > DhruvaSizes.of(context).tapFloor;
      if (far && size.half <= size.low && size.heightOf(to) <= size.half) {
        to = _moved < 0 ? PanelHeight.low : PanelHeight.half;
      }
    }
    // Beside the chart half and full look the same: a drag never changes
    // which of the two is kept for upright.
    if (size.side && to != PanelHeight.low) to = top.open;
    setState(() {});
    _panel.height = to;
  }

  void _dragCancel() {
    if (_drag == null) return;
    _drag = null;
    // Also called while the panel is being taken away, mid build.
    if (mounted &&
        SchedulerBinding.instance.schedulerPhase !=
            SchedulerPhase.persistentCallbacks) {
      setState(() {});
    }
  }
}

/// A route of the panel's own Navigator; the bottom one is empty.
class _PanelPage extends Page<Object?> {
  const _PanelPage._(this.panel, this.page, {super.key, super.onPopInvoked});

  factory _PanelPage(ChartPanelController? panel, _Open<Object?>? page) =>
      page == null
      ? const _PanelPage._(null, null, key: ValueKey('chartPanelBase'))
      : _PanelPage._(
          panel,
          page,
          key: ObjectKey(page),
          onPopInvoked: (didPop, result) {
            if (didPop) panel!._popped(page, result);
          },
        );

  final ChartPanelController? panel;
  final _Open<Object?>? page;

  @override
  Route<Object?> createRoute(BuildContext context) {
    final page = this.page;
    page?.routed = true;
    return PageRouteBuilder<Object?>(
      settings: this,
      // The panel itself moves; its pages change in place.
      transitionDuration: Duration.zero,
      reverseTransitionDuration: Duration.zero,
      pageBuilder: (_, _, _) =>
          page == null ? const SizedBox.shrink() : _PageBody(page),
    );
  }
}

/// One page's body and main button.
class _PageBody extends StatelessWidget {
  const _PageBody(this.page);

  final _Open<Object?> page;

  @override
  Widget build(BuildContext context) {
    final scope = ChartPanelScope.maybeOf(context)!;
    final sizes = DhruvaSizes.of(context);
    final entry = page.entry;
    final panel = scope._panel;
    final index = scope.controller._pages.indexOf(page);
    // A page under another is not low: it is out of sight as it was.
    final low = scope.isLow && page == scope.controller._top;
    final hidden = low && !entry.ownHeader;

    Widget body = Builder(builder: entry.builder);
    if (!entry.bodyScrolls) {
      body = SingleChildScrollView(child: ChartPanelContent(child: body));
    }

    return _PageScope(
      page: page,
      child: ChartPanelScope._(
        controller: scope.controller,
        isLow: low,
        canGoBack: index > 0,
        panel: panel,
        bodyRoom: scope._bodyRoom,
        fullRoom: scope.fullRoom,
        child: LayoutBuilder(
          builder: (context, box) => Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(
                child: LayoutBuilder(
                  builder: (context, area) {
                    // Never squeezed to less than its header or a row while
                    // the panel slides past.
                    final height = hidden
                        ? scope._bodyRoom
                        : math.max(
                            area.maxHeight,
                            !entry.ownHeader
                                ? sizes.tapFloor
                                : page.header == null
                                ? area.maxHeight
                                : page.header! + page.pinned,
                          );
                    return ClipRect(
                      child: OverflowBox(
                        alignment: Alignment.topCenter,
                        minHeight: height,
                        maxHeight: height,
                        child: Offstage(
                          offstage: hidden,
                          child: ExcludeFocus(
                            excluding: hidden,
                            child: TickerMode(
                              enabled: !hidden,
                              // An own header's body fades its list
                              // itself: not the main button under it.
                              child: entry.ownHeader
                                  ? body
                                  : FadeEdge(child: body),
                            ),
                          ),
                        ),
                      ),
                    );
                  },
                ),
              ),
              if (entry.pinned case final pinned?)
                ConstrainedBox(
                  constraints: BoxConstraints(maxHeight: box.maxHeight),
                  child: SingleChildScrollView(
                    child: _Measure(
                      onHeight: (h) =>
                          panel._measured(page, () => page.pinned = h),
                      child: Padding(
                        padding: EdgeInsets.all(sizes.gapSmall),
                        child: Builder(builder: pinned),
                      ),
                    ),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

/// The header's drag area, for entries with [ChartPanelEntry.ownHeader]. Its
/// height is what the panel keeps for the header, so padding goes inside.
/// Outside the panel it is just [child].
class ChartPanelHandle extends StatelessWidget {
  const ChartPanelHandle({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final panel = ChartPanelScope.maybeOf(context)?._panel;
    final page = _PageScope.maybeOf(context);
    if (panel == null || page == null) return child;
    return _Measure(
      onHeight: (h) => panel._measured(page, () => page.header = h),
      child: _DragArea(panel: panel, child: child),
    );
  }
}

/// The main button of an [ChartPanelEntry.ownHeader] body, when the body
/// draws it itself: a low panel keeps room for it under the header. While not
/// [shown] it takes no room but is still measured, so that the low height is
/// right before the panel gets there. Keep it in the tree, empty, while there
/// is no button. Outside the panel it is just [child].
class ChartPanelPinned extends StatelessWidget {
  const ChartPanelPinned({super.key, this.shown = true, required this.child});

  final bool shown;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final panel = ChartPanelScope.maybeOf(context)?._panel;
    final page = _PageScope.maybeOf(context);
    if (panel == null || page == null) return child;
    return Offstage(
      offstage: !shown,
      child: ExcludeFocus(
        excluding: !shown,
        child: _Measure(
          onHeight: (h) => panel._measured(page, () => page.pinned = h),
          child: child,
        ),
      ),
    );
  }
}

/// The content of a list in a body that scrolls by itself: put it inside the
/// scroll view, and the panel is no taller than the content needs. Outside
/// the panel it is just [child].
class ChartPanelContent extends StatelessWidget {
  const ChartPanelContent({super.key, required this.child, this.whole = true});

  final Widget child;

  /// False for a list built as it scrolls: how long it is is not known.
  final bool whole;

  @override
  Widget build(BuildContext context) {
    final panel = ChartPanelScope.maybeOf(context)?._panel;
    final page = _PageScope.maybeOf(context);
    if (panel == null || page == null) return child;
    if (!whole && page.content != null) {
      WidgetsBinding.instance.addPostFrameCallback(
        (_) => panel._measured(page, () => page.content = null),
      );
    }
    return _Measure(
      onHeight: (h) =>
          panel._measured(page, () => page.content = whole ? h : null),
      child: child,
    );
  }
}

class _DragArea extends StatelessWidget {
  const _DragArea({required this.panel, required this.child});

  final _ChartPanelState panel;
  final Widget child;

  @override
  Widget build(BuildContext context) => GestureDetector(
    behavior: HitTestBehavior.opaque,
    // The grip is what a screen reader uses.
    excludeFromSemantics: true,
    // Upright, a tap here is a tap on the thin handle above. The buttons in
    // the header win their own.
    onTap: () {
      if (panel._size?.side == false) panel._tap();
    },
    onVerticalDragStart: (_) => panel._dragStart(),
    onVerticalDragUpdate: (d) => panel._dragBy(-d.delta.dy),
    onVerticalDragEnd: (d) => panel._dragEnd(-d.velocity.pixelsPerSecond.dy),
    onVerticalDragCancel: panel._dragCancel,
    child: child,
  );
}

/// Says its height after layout, when that changes.
class _Measure extends SingleChildRenderObjectWidget {
  const _Measure({super.key, required this.onHeight, required super.child});

  final ValueChanged<double> onHeight;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderMeasure(onHeight);

  @override
  void updateRenderObject(BuildContext context, _RenderMeasure box) =>
      box.onHeight = onHeight;
}

class _RenderMeasure extends RenderProxyBox {
  _RenderMeasure(this.onHeight);

  ValueChanged<double> onHeight;
  double? _said;

  @override
  void performLayout() {
    super.performLayout();
    final height = size.height;
    if (height == _said) return;
    _said = height;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (attached) onHeight(height);
    });
  }
}
