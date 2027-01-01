// SPDX-License-Identifier: GPL-3.0-or-later

/// The safety strips' column on a short, wide screen (see `stripsBeside`):
/// a column that widens until its strips fit the height, and the width the
/// chart page's column takes, so sheets over the chart leave it clear.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// Lays [child] out at the narrowest width, from [minWidth] up to
/// [maxWidth], at which its full height fits the height it is given. It is
/// measured by its intrinsic height, then laid out no taller than the
/// room, so a child that does not fit even at [maxWidth] must scroll its
/// rest (see [ScrollWithCue]) rather than be cut.
class FitWidth extends SingleChildRenderObjectWidget {
  const FitWidth({
    super.key,
    required this.minWidth,
    required this.maxWidth,
    this.onWidth,
    this.shrinkHeight = false,
    super.child,
  });

  /// Take only the height the child needs (up to the room), not all of it.
  final bool shrinkHeight;

  final double minWidth;
  final double maxWidth;

  /// Told the width chosen, at each layout.
  final ValueChanged<double>? onWidth;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      RenderFitWidth(minWidth, maxWidth, onWidth, shrinkHeight);

  @override
  void updateRenderObject(BuildContext context, RenderFitWidth renderObject) {
    renderObject
      ..minWidth = minWidth
      ..maxWidth = maxWidth
      ..onWidth = onWidth
      ..shrinkHeight = shrinkHeight;
  }
}

/// The render object of [FitWidth].
class RenderFitWidth extends RenderProxyBox {
  RenderFitWidth(
    this._minWidth,
    this._maxWidth,
    this.onWidth,
    this._shrinkHeight,
  );

  bool _shrinkHeight;
  set shrinkHeight(bool v) {
    if (v == _shrinkHeight) return;
    _shrinkHeight = v;
    markNeedsLayout();
  }

  /// Widths closer than this are not worth another try.
  static const _step = 8.0;

  double _minWidth;
  set minWidth(double v) {
    if (v == _minWidth) return;
    _minWidth = v;
    markNeedsLayout();
  }

  double _maxWidth;
  set maxWidth(double v) {
    if (v == _maxWidth) return;
    _maxWidth = v;
    markNeedsLayout();
  }

  ValueChanged<double>? onWidth;

  double _width(BoxConstraints constraints, RenderBox c) {
    final lo0 = constraints.constrainWidth(_minWidth);
    final hi0 = constraints.constrainWidth(math.max(_minWidth, _maxWidth));
    final room = constraints.maxHeight;
    bool fits(double w) => c.getMaxIntrinsicHeight(w) <= room;
    if (fits(lo0)) return lo0;
    if (hi0 <= lo0 || !fits(hi0)) return hi0;
    var lo = lo0;
    var hi = hi0;
    while (hi - lo > _step) {
      final mid = (lo + hi) / 2;
      if (fits(mid)) {
        hi = mid;
      } else {
        lo = mid;
      }
    }
    return hi;
  }

  BoxConstraints _childConstraints(
    BoxConstraints constraints,
    double w,
    RenderBox c,
  ) => BoxConstraints(
    minWidth: w,
    maxWidth: w,
    maxHeight: _shrinkHeight
        ? math.min(constraints.maxHeight, c.getMaxIntrinsicHeight(w))
        : constraints.maxHeight,
  );

  @override
  Size computeDryLayout(covariant BoxConstraints constraints) {
    final c = child;
    if (c == null) return constraints.smallest;
    final w = _width(constraints, c);
    return constraints.constrain(
      c.getDryLayout(_childConstraints(constraints, w, c)),
    );
  }

  @override
  void performLayout() {
    final c = child;
    if (c == null) {
      size = constraints.smallest;
    } else {
      final w = _width(constraints, c);
      c.layout(_childConstraints(constraints, w, c), parentUsesSize: true);
      size = constraints.constrain(c.size);
    }
    onWidth?.call(size.width);
  }
}

/// Measures [child] after each layout with [measure] (told the child's
/// render box) and reports the result through [onMeasured] once the frame is
/// done, when it changed. For sizes that depend on real text layout (fonts,
/// text scale), which no theme number can give.
class MeasureProbe extends SingleChildRenderObjectWidget {
  const MeasureProbe({
    super.key,
    required this.measure,
    required this.onMeasured,
    super.child,
  });

  final double Function(RenderBox child) measure;
  final ValueChanged<double> onMeasured;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      RenderMeasureProbe(measure, onMeasured);

  @override
  void updateRenderObject(
    BuildContext context,
    RenderMeasureProbe renderObject,
  ) {
    renderObject
      ..measure = measure
      ..onMeasured = onMeasured;
  }
}

/// The render object of [MeasureProbe].
class RenderMeasureProbe extends RenderProxyBox {
  RenderMeasureProbe(this.measure, this.onMeasured);

  double Function(RenderBox child) measure;
  ValueChanged<double> onMeasured;
  double? _last;
  bool _scheduled = false;

  /// The sizes of descendants may only be read once layout is done, so the
  /// measure is taken after the frame.
  @override
  void performLayout() {
    super.performLayout();
    if (_scheduled) return;
    _scheduled = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _scheduled = false;
      if (!attached || debugNeedsLayout) return;
      final v = measure(this);
      if (v == _last) return;
      _last = v;
      onMeasured(v);
    });
  }
}

/// The height of the first row of an instrument strip, up to and including
/// the row that holds its [through]th cell: the bottom of those cells,
/// seen from the top of [root], plus [below] (the strip's bottom padding).
/// Finds the strip's [RenderWrap]; with none (a folded bar) it is the
/// whole height of [root].
double wrapRowsHeight(RenderBox root, int through, double below) {
  RenderWrap? wrap;
  void find(RenderObject o) {
    if (wrap != null) return;
    if (o is RenderWrap) {
      wrap = o;
      return;
    }
    o.visitChildren(find);
  }

  root.visitChildren(find);
  final w = wrap;
  if (w == null) return root.size.height;
  final kids = <RenderBox>[];
  w.visitChildren((c) => kids.add(c as RenderBox));
  if (kids.isEmpty) return root.size.height;
  final i = through.clamp(0, kids.length - 1);
  final base = w.localToGlobal(Offset.zero, ancestor: root).dy;
  double top(RenderBox k) => (k.parentData! as WrapParentData).offset.dy;
  final runTop = top(kids[i]);
  var bottom = 0.0;
  for (final k in kids) {
    if ((top(k) - runTop).abs() < 0.5) {
      bottom = math.max(bottom, top(k) + k.size.height);
    }
  }
  return base + bottom + below;
}

/// The tallest of [root]'s children (a column's strips).
double tallestChild(RenderBox root) {
  var tallest = 0.0;
  void visit(RenderObject o) {
    if (o is RenderBox) tallest = math.max(tallest, o.size.height);
  }

  RenderObject? column;
  root.visitChildren((c) => column ??= c);
  column?.visitChildren(visit);
  return tallest;
}

/// The soft lower edge of a list that goes on. A tap goes through it.
class MoreBelowFade extends StatelessWidget {
  const MoreBelowFade({super.key, required this.background});

  final Color background;

  @override
  Widget build(BuildContext context) => IgnorePointer(
    child: DecoratedBox(
      key: const Key('moreBelowFade'),
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [background.withValues(alpha: 0), background],
        ),
      ),
    ),
  );
}

/// [child] in a scroll view that shows, while there is more below, a
/// scroll bar and a "More below" cue at the bottom (a tap on it scrolls
/// on). Only used where safety lines would otherwise not fit: nothing is
/// ever cut, and the crew can see that there is more. Used for the strips
/// beside the chart and, with [shrinkWrap], across the top.
class ScrollWithCue extends StatefulWidget {
  const ScrollWithCue({
    super.key,
    required this.child,
    this.background,
    this.foreground,
    this.shrinkWrap = false,
    this.showCue = true,
    this.fade = false,
  });

  final Widget child;

  /// Take only the height [child] needs (up to the room given) instead of
  /// all of it. For strips across the top, above the chart.
  final bool shrinkWrap;

  /// Show the "More below" bar. Off for the instrument strip, where the bar
  /// would cover the numbers it is squeezed to; the scroll bar still shows.
  final bool showCue;

  /// Instead of the bar, fade the lower edge into [background] while there
  /// is more: for the menu, whose rows the bar would cover. A tap goes
  /// through it. Never for safety strips or alarms.
  final bool fade;

  /// The cue's colours; the theme's primary and on-primary by default.
  final Color? background;
  final Color? foreground;

  @override
  State<ScrollWithCue> createState() => _ScrollWithCueState();
}

class _ScrollWithCueState extends State<ScrollWithCue> {
  final _scroll = ScrollController();
  bool _more = false;

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  bool _onMetrics(ScrollMetrics m) {
    WidgetsBinding.instance.addPostFrameCallback((_) => _check());
    return false;
  }

  /// After layout (the first one sends no notification): show or hide
  /// the cue. It shows on the next frame.
  void _check() {
    if (!mounted || !_scroll.hasClients) return;
    final p = _scroll.position;
    if (!p.hasContentDimensions) return;
    final more = p.extentAfter > 0.5;
    if (more != _more) setState(() => _more = more);
  }

  void _scrollOn() {
    final p = _scroll.position;
    _scroll.animateTo(
      math.min(p.pixels + p.viewportDimension * 0.8, p.maxScrollExtent),
      duration: const Duration(milliseconds: 200),
      curve: Curves.easeOut,
    );
  }

  @override
  Widget build(BuildContext context) {
    WidgetsBinding.instance.addPostFrameCallback((_) => _check());
    final scheme = Theme.of(context).colorScheme;
    final sizes = DhruvaSizes.of(context);
    final bg = widget.background ?? scheme.primary;
    final fg = widget.foreground ?? scheme.onPrimary;
    return NotificationListener<ScrollMetricsNotification>(
      onNotification: (n) => _onMetrics(n.metrics),
      child: NotificationListener<ScrollNotification>(
        onNotification: (n) => _onMetrics(n.metrics),
        // Clipped: in a sliver of a scroll area (the pinned parts above it
        // use the room) the cue is cut to the area, never drawn over them.
        child: ClipRect(
          child: Stack(
            children: [
              Scrollbar(
                controller: _scroll,
                thumbVisibility: _more,
                child: widget.shrinkWrap
                    ? ListView(
                        controller: _scroll,
                        shrinkWrap: true,
                        padding: EdgeInsets.zero,
                        children: [widget.child],
                      )
                    : SingleChildScrollView(
                        controller: _scroll,
                        child: widget.child,
                      ),
              ),
              if (_more && widget.fade)
                Positioned(
                  left: 0,
                  right: 0,
                  bottom: 0,
                  height: sizes.tapFloor,
                  child: MoreBelowFade(background: bg),
                ),
              if (_more && widget.showCue && !widget.fade)
                // Not a Positioned with the bar's own size: that would let a
                // bar of the tap floor stand in a cut-down area and be
                // clipped to a sliver. The bar is given the area's height
                // as its most, and its words shrink to fit it.
                Positioned.fill(
                  child: Align(
                    alignment: Alignment.bottomCenter,
                    child: SizedBox(
                      width: double.infinity,
                      child: Material(
                        key: const Key('moreBelowCue'),
                        color: bg,
                        child: InkWell(
                          onTap: _scrollOn,
                          child: ConstrainedBox(
                            constraints: BoxConstraints(
                              minHeight: sizes.tapFloor,
                            ),
                            child: Center(
                              heightFactor: 1,
                              child: FittedBox(
                                fit: BoxFit.scaleDown,
                                child: Text(
                                  '▼ More below — scroll',
                                  maxLines: 1,
                                  softWrap: false,
                                  style: TextStyle(
                                    color: fg,
                                    fontWeight: FontWeight.w900,
                                  ),
                                ),
                              ),
                            ),
                          ),
                        ),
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

/// How much of the chart page's left side its strip column takes, so a
/// sheet over the chart leaves the strips in view. Zero when the strips
/// are across the top, or there are none.
class SideStripsInset {
  double _value = 0;
  bool _telling = false;

  double get value => _value;

  /// Set while the page is built and laid out; [shown] follows the frame.
  set value(double v) {
    _value = v;
    if (_telling) return;
    _telling = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _telling = false;
      shown.value = _value;
    });
  }

  /// [value] as last laid out, for a sheet that is up.
  final shown = ValueNotifier<double>(0);
}

/// Gives the chart page, and the sheets opened from it, one
/// [SideStripsInset].
class SideStripsScope extends StatefulWidget {
  const SideStripsScope({super.key, required this.child});

  final Widget child;

  /// The inset for [context]; null outside a scope.
  static SideStripsInset? maybeOf(BuildContext context) =>
      context.getInheritedWidgetOfExactType<_SideStripsInherited>()?.inset;

  @override
  State<SideStripsScope> createState() => _SideStripsScopeState();
}

class _SideStripsScopeState extends State<SideStripsScope> {
  final _inset = SideStripsInset();

  @override
  Widget build(BuildContext context) =>
      _SideStripsInherited(inset: _inset, child: widget.child);
}

class _SideStripsInherited extends InheritedWidget {
  const _SideStripsInherited({required this.inset, required super.child});

  final SideStripsInset inset;

  @override
  bool updateShouldNotify(_SideStripsInherited old) => inset != old.inset;
}

/// Two strips stacked in a column of bounded height, where [first] comes
/// first: it gets all the height it needs but [secondFloor] (or less, if
/// [second] needs less), and [second] the rest. For the MOB strip over the
/// other safety strips beside a page: the MOB's numbers stay whole, and the
/// others keep a slice to scroll in, never nothing.
class PriorityColumn extends MultiChildRenderObjectWidget {
  PriorityColumn({
    super.key,
    required Widget first,
    required Widget second,
    required this.secondFloor,
  }) : super(children: [first, second]);

  final double secondFloor;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      RenderPriorityColumn(secondFloor);

  @override
  void updateRenderObject(
    BuildContext context,
    RenderPriorityColumn renderObject,
  ) => renderObject.secondFloor = secondFloor;
}

class _PriorityParentData extends ContainerBoxParentData<RenderBox> {}

/// The render object of [PriorityColumn].
class RenderPriorityColumn extends RenderBox
    with
        ContainerRenderObjectMixin<RenderBox, _PriorityParentData>,
        RenderBoxContainerDefaultsMixin<RenderBox, _PriorityParentData> {
  RenderPriorityColumn(this._secondFloor);

  double _secondFloor;
  set secondFloor(double v) {
    if (v == _secondFloor) return;
    _secondFloor = v;
    markNeedsLayout();
  }

  @override
  void setupParentData(RenderBox child) {
    if (child.parentData is! _PriorityParentData) {
      child.parentData = _PriorityParentData();
    }
  }

  double _sum(double Function(RenderBox) f) {
    var total = 0.0;
    var c = firstChild;
    while (c != null) {
      total += f(c);
      c = childAfter(c);
    }
    return total;
  }

  double _max(double Function(RenderBox) f) {
    var most = 0.0;
    var c = firstChild;
    while (c != null) {
      most = math.max(most, f(c));
      c = childAfter(c);
    }
    return most;
  }

  @override
  double computeMinIntrinsicHeight(double width) =>
      _sum((c) => c.getMinIntrinsicHeight(width));

  @override
  double computeMaxIntrinsicHeight(double width) =>
      _sum((c) => c.getMaxIntrinsicHeight(width));

  @override
  double computeMinIntrinsicWidth(double height) =>
      _max((c) => c.getMinIntrinsicWidth(height));

  @override
  double computeMaxIntrinsicWidth(double height) =>
      _max((c) => c.getMaxIntrinsicWidth(height));

  @override
  void performLayout() {
    final first = firstChild!;
    final second = childAfter(first)!;
    final w = constraints.maxWidth;
    final room = constraints.maxHeight;
    final keep = room.isFinite
        ? math.min(_secondFloor, second.getMaxIntrinsicHeight(w))
        : 0.0;
    first.layout(
      BoxConstraints.tightFor(width: w)
          .copyWith(maxHeight: math.max(0, room - keep)),
      parentUsesSize: true,
    );
    second.layout(
      BoxConstraints.tightFor(width: w)
          .copyWith(maxHeight: math.max(0, room - first.size.height)),
      parentUsesSize: true,
    );
    (first.parentData! as _PriorityParentData).offset = Offset.zero;
    (second.parentData! as _PriorityParentData).offset = Offset(
      0,
      first.size.height,
    );
    size = constraints.constrain(
      Size(w, first.size.height + second.size.height),
    );
  }

  @override
  void paint(PaintingContext context, Offset offset) =>
      defaultPaint(context, offset);

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) =>
      defaultHitTestChildren(result, position: position);
}
