// SPDX-License-Identifier: GPL-3.0-or-later

/// Rows whose grey, tint and outline reach past their words.
library;

import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// Draws what [builder] makes a little wider than its place, on both sides,
/// so a row's grey does not end at its letters. The words stay on the
/// panel's margin: they are given the same width back as a padding.
class PastWords extends StatelessWidget {
  const PastWords({super.key, required this.builder, required this.child});

  /// Wraps the padded words: the ink, the tint, the outline.
  final Widget Function(Widget words) builder;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final by = DhruvaSizes.of(context).gapSmall;
    return _Wider(
      by: by,
      child: builder(
        Padding(
          padding: EdgeInsets.symmetric(horizontal: by),
          child: child,
        ),
      ),
    );
  }
}

class _Wider extends SingleChildRenderObjectWidget {
  const _Wider({required this.by, required super.child});

  final double by;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderWider(by);

  @override
  void updateRenderObject(BuildContext context, _RenderWider box) =>
      box.by = by;
}

class _RenderWider extends RenderShiftedBox {
  _RenderWider(this._by) : super(null);

  double _by;
  set by(double v) {
    if (v == _by) return;
    _by = v;
    markNeedsLayout();
  }

  BoxConstraints _inner(BoxConstraints c) => c.copyWith(
    minWidth: c.minWidth + 2 * _by,
    maxWidth: c.maxWidth + 2 * _by,
  );

  @override
  double computeMinIntrinsicWidth(double height) =>
      super.computeMinIntrinsicWidth(height) - 2 * _by;

  @override
  double computeMaxIntrinsicWidth(double height) =>
      super.computeMaxIntrinsicWidth(height) - 2 * _by;

  @override
  double computeMinIntrinsicHeight(double width) =>
      super.computeMinIntrinsicHeight(width + 2 * _by);

  @override
  double computeMaxIntrinsicHeight(double width) =>
      super.computeMaxIntrinsicHeight(width + 2 * _by);

  @override
  Size computeDryLayout(BoxConstraints constraints) {
    final s = child!.getDryLayout(_inner(constraints));
    return constraints.constrain(Size(s.width - 2 * _by, s.height));
  }

  @override
  void performLayout() {
    final c = child!..layout(_inner(constraints), parentUsesSize: true);
    size = constraints.constrain(Size(c.size.width - 2 * _by, c.size.height));
    (c.parentData! as BoxParentData).offset = Offset(-_by, 0);
  }
}
