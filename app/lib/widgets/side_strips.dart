// SPDX-License-Identifier: GPL-3.0-or-later

/// The safety strips' column on a short, wide screen (see `stripsBeside`):
/// a column that widens until its strips fit the height, and the width the
/// chart page's column takes, so sheets over the chart leave it clear.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';

/// Lays [child] out at the narrowest width, from [minWidth] up to
/// [maxWidth], at which it fits the height it is given. Its height is its
/// own: nothing is folded or cut. If it does not fit even at [maxWidth], it
/// takes [maxWidth] and runs past the bottom.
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

  Size _fit(BoxConstraints constraints, Size Function(double width) measure) {
    final lo0 = constraints.constrainWidth(_minWidth);
    final hi0 = constraints.constrainWidth(math.max(_minWidth, _maxWidth));
    final room = constraints.maxHeight;
    bool fits(double w) => measure(w).height <= room;
    var width = hi0;
    if (fits(lo0)) {
      width = lo0;
    } else if (hi0 > lo0 && fits(hi0)) {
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
      width = hi;
    }
    return constraints.constrain(Size(width, measure(width).height));
  }

  @override
  Size computeDryLayout(covariant BoxConstraints constraints) {
    final c = child;
    if (c == null) return constraints.smallest;
    return _fit(
      constraints,
      (w) => c.getDryLayout(BoxConstraints.tightFor(width: w)),
    );
  }

  @override
  void performLayout() {
    final c = child;
    if (c == null) {
      size = constraints.smallest;
    } else {
      size = _fit(constraints, (w) {
        c.layout(BoxConstraints.tightFor(width: w), parentUsesSize: true);
        return c.size;
      });
    }
    onWidth?.call(size.width);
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
