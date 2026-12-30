// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// A row of choices as one control: the chosen one filled. A label is never
/// broken inside a word, cut or shrunk: where an equal share is too narrow
/// for one, each choice gets a width in proportion to what its label needs,
/// and where they do not fit in a row they stand one under another.
class Segments<T> extends StatelessWidget {
  const Segments({
    super.key,
    required this.value,
    required this.choices,
    required this.onChanged,
  });

  final T value;

  /// Each choice: its value, key name and label.
  final List<(T, String, String)> choices;
  final ValueChanged<T> onChanged;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final scheme = theme.colorScheme;
    return Container(
      decoration: BoxDecoration(
        border: Border.all(color: scheme.primary, width: sizes.noteBorder),
        borderRadius: BorderRadius.circular(sizes.noticeRadius),
      ),
      clipBehavior: Clip.antiAlias,
      child: _Choices(
        least: sizes.button,
        padding: sizes.gapSmall,
        textDirection: Directionality.of(context),
        children: [
          for (final (v, name, label) in choices)
            MergeSemantics(
              child: Semantics(
                button: true,
                selected: v == value,
                inMutuallyExclusiveGroup: true,
                child: Material(
                  key: Key(name),
                  color: v == value ? scheme.primary : scheme.surface,
                  child: InkWell(
                    onTap: () => onChanged(v),
                    child: Center(
                      child: Text(
                        label,
                        textAlign: TextAlign.center,
                        style: theme.textTheme.titleMedium?.copyWith(
                          color: v == value ? scheme.onPrimary : scheme.primary,
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

/// Lays the choices out in a row, or in a column. A render object of its own
/// (not a LayoutBuilder), so a parent can ask for its intrinsic size.
class _Choices extends MultiChildRenderObjectWidget {
  const _Choices({
    required this.least,
    required this.padding,
    required this.textDirection,
    required super.children,
  });

  /// The least height and width of a choice.
  final double least;

  /// The room wanted at each side of a label. A choice as wide as the whole
  /// control gives it up before its label takes a second line.
  final double padding;
  final TextDirection textDirection;

  @override
  _RenderChoices createRenderObject(BuildContext context) =>
      _RenderChoices(least, padding, textDirection);

  @override
  void updateRenderObject(BuildContext context, _RenderChoices renderObject) {
    renderObject
      ..least = least
      ..padding = padding
      ..textDirection = textDirection;
  }
}

class _ChoiceParentData extends ContainerBoxParentData<RenderBox> {}

class _RenderChoices extends RenderBox
    with
        ContainerRenderObjectMixin<RenderBox, _ChoiceParentData>,
        RenderBoxContainerDefaultsMixin<RenderBox, _ChoiceParentData> {
  _RenderChoices(this._least, this._padding, this._textDirection);

  double _least;
  set least(double value) {
    if (value == _least) return;
    _least = value;
    markNeedsLayout();
  }

  double _padding;
  set padding(double value) {
    if (value == _padding) return;
    _padding = value;
    markNeedsLayout();
  }

  TextDirection _textDirection;
  set textDirection(TextDirection value) {
    if (value == _textDirection) return;
    _textDirection = value;
    markNeedsLayout();
  }

  @override
  void setupParentData(RenderBox child) {
    if (child.parentData is! _ChoiceParentData) {
      child.parentData = _ChoiceParentData();
    }
  }

  /// The width each choice needs for its label on one line, and padding.
  List<double> _needs() => [
    for (final c in getChildrenAsList())
      math.max(
        _least,
        (c.getMaxIntrinsicWidth(double.infinity) + 2 * _padding).ceilToDouble(),
      ),
  ];

  /// Where each choice goes in [width].
  List<Rect> _places(double width) {
    final children = getChildrenAsList();
    final needs = _needs();
    final n = children.length;
    final equal = width / n;
    final total = needs.fold(0.0, (a, b) => a + b);
    final List<double>? shares = needs.every((w) => w <= equal)
        ? List.filled(n, equal)
        : total <= width
        ? [for (final w in needs) w * width / total]
        : null;

    double heightAt(RenderBox c, double w) =>
        math.max(_least, c.getMaxIntrinsicHeight(w));

    final places = <Rect>[];
    if (shares == null) {
      var y = 0.0;
      for (final c in children) {
        places.add(Rect.fromLTWH(0, y, width, heightAt(c, width)));
        y = places.last.bottom;
      }
      return places;
    }
    var height = 0.0;
    for (var i = 0; i < n; i++) {
      height = math.max(height, heightAt(children[i], shares[i]));
    }
    var x = 0.0;
    for (final w in shares) {
      final left = _textDirection == TextDirection.ltr ? x : width - x - w;
      places.add(Rect.fromLTWH(left, 0, w, height));
      x += w;
    }
    return places;
  }

  Size _sizeFor(BoxConstraints constraints, List<Rect> Function(double) at) {
    final width = constraints.hasBoundedWidth
        ? constraints.maxWidth
        : constraints.constrainWidth(computeMaxIntrinsicWidth(double.infinity));
    final height = at(width).fold(0.0, (h, r) => math.max(h, r.bottom));
    return constraints.constrain(Size(width, height));
  }

  /// One under another, at the narrowest.
  @override
  double computeMinIntrinsicWidth(double height) =>
      _needs().fold(0.0, math.max);

  /// In a row of equal shares, at the widest.
  @override
  double computeMaxIntrinsicWidth(double height) =>
      _needs().fold(0.0, math.max) * childCount;

  @override
  double computeMinIntrinsicHeight(double width) =>
      computeMaxIntrinsicHeight(width);

  @override
  double computeMaxIntrinsicHeight(double width) => _places(
    width.isFinite ? width : computeMaxIntrinsicWidth(double.infinity),
  ).fold(0.0, (h, r) => math.max(h, r.bottom));

  @override
  Size computeDryLayout(BoxConstraints constraints) =>
      _sizeFor(constraints, _places);

  @override
  void performLayout() {
    late List<Rect> places;
    size = _sizeFor(constraints, (width) => places = _places(width));
    var child = firstChild;
    for (final place in places) {
      child!.layout(BoxConstraints.tight(place.size));
      final data = child.parentData! as _ChoiceParentData
        ..offset = place.topLeft;
      child = data.nextSibling;
    }
  }

  @override
  void paint(PaintingContext context, Offset offset) =>
      defaultPaint(context, offset);

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) =>
      defaultHitTestChildren(result, position: position);
}
