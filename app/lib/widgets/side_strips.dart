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
    super.child,
  });

  final double minWidth;
  final double maxWidth;

  /// Told the width chosen, at each layout.
  final ValueChanged<double>? onWidth;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      RenderFitWidth(minWidth, maxWidth, onWidth);

  @override
  void updateRenderObject(BuildContext context, RenderFitWidth renderObject) {
    renderObject
      ..minWidth = minWidth
      ..maxWidth = maxWidth
      ..onWidth = onWidth;
  }
}

/// The render object of [FitWidth].
class RenderFitWidth extends RenderProxyBox {
  RenderFitWidth(this._minWidth, this._maxWidth, this.onWidth);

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

  BoxConstraints _childConstraints(BoxConstraints constraints, double w) =>
      BoxConstraints(
        minWidth: w,
        maxWidth: w,
        maxHeight: constraints.maxHeight,
      );

  @override
  Size computeDryLayout(covariant BoxConstraints constraints) {
    final c = child;
    if (c == null) return constraints.smallest;
    final w = _width(constraints, c);
    return constraints.constrain(
      c.getDryLayout(_childConstraints(constraints, w)),
    );
  }

  @override
  void performLayout() {
    final c = child;
    if (c == null) {
      size = constraints.smallest;
    } else {
      final w = _width(constraints, c);
      c.layout(_childConstraints(constraints, w), parentUsesSize: true);
      size = constraints.constrain(c.size);
    }
    onWidth?.call(size.width);
  }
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
  });

  final Widget child;

  /// Take only the height [child] needs (up to the room given) instead of
  /// all of it. For strips across the top, above the chart.
  final bool shrinkWrap;

  /// Show the "More below" bar. Off for the instrument strip, where the bar
  /// would cover the numbers it is squeezed to; the scroll bar still shows.
  final bool showCue;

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
            if (_more && widget.showCue)
              Positioned(
                left: 0,
                right: 0,
                bottom: 0,
                child: Material(
                  key: const Key('moreBelowCue'),
                  color: bg,
                  child: InkWell(
                    onTap: _scrollOn,
                    child: ConstrainedBox(
                      constraints: BoxConstraints(minHeight: sizes.tapFloor),
                      child: Center(
                        child: Text(
                          '▼ More below — scroll',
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
          ],
        ),
      ),
    );
  }
}

/// How much of the chart page's left side its strip column takes, so a
/// sheet over the chart leaves the strips in view. Zero when the strips
/// are across the top, or there are none.
class SideStripsInset {
  double value = 0;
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
