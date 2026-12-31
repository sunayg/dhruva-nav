// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// Where − (below 0) or + (above 0) takes [value]: the next multiple of
/// [step] in that direction.
double steppedBy(double value, double step, int direction) {
  const slack = 1e-9;
  return direction > 0
      ? ((value / step + slack).floorToDouble() + 1) * step
      : ((value / step - slack).ceilToDouble() - 1) * step;
}

/// A number with −, a box to type in, its unit and +, like the depths of
/// Chart settings. It saves nothing itself: [onStep] and [onSubmitted] say
/// what the person did.
class StepBox extends StatelessWidget {
  const StepBox({
    super.key,
    required this.name,
    required this.fieldKey,
    required this.controller,
    required this.focus,
    required this.onStep,
    required this.onSubmitted,
    this.unit,
  });

  /// What the number is, for the buttons' tooltips and a screen reader.
  final String name;
  final String fieldKey;
  final TextEditingController controller;
  final FocusNode focus;
  final ValueChanged<int> onStep;
  final VoidCallback onSubmitted;

  /// Written after the number.
  final String? unit;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    Widget step(int direction) {
      final less = direction < 0;
      return IconButton.outlined(
        key: Key('$fieldKey${less ? 'Minus' : 'Plus'}'),
        tooltip: '$name ${less ? 'less' : 'more'}',
        constraints: BoxConstraints.tightFor(
          width: sizes.button,
          height: sizes.button,
        ),
        onPressed: () => onStep(direction),
        icon: Icon(less ? Icons.remove : Icons.add),
      );
    }

    // A tap on − or + is not a tap outside the box: the box must not save
    // just before the step.
    return TextFieldTapRegion(
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          step(-1),
          SizedBox(width: sizes.shortGap),
          Flexible(
            child: SizedBox(
              width: math.min(
                MediaQuery.textScalerOf(context).scale(sizes.depthFieldWidth),
                sizes.depthFieldWidth * 1.8,
              ),
              child: Semantics(
                label: unit == null ? name : '$name in $unit',
                child: TextField(
                  key: Key(fieldKey),
                  controller: controller,
                  focusNode: focus,
                  keyboardType: const TextInputType.numberWithOptions(
                    decimal: true,
                    signed: true,
                  ),
                  textInputAction: TextInputAction.done,
                  textAlign: TextAlign.center,
                  style: sizes.rowTitle(theme.textTheme),
                  onSubmitted: (_) => onSubmitted(),
                  decoration: InputDecoration(
                    isDense: true,
                    constraints: BoxConstraints(minHeight: sizes.button),
                    contentPadding: EdgeInsets.symmetric(
                      horizontal: sizes.gapSmall,
                      vertical: sizes.gap,
                    ),
                    border: const OutlineInputBorder(),
                  ),
                ),
              ),
            ),
          ),
          if (unit != null) ...[
            SizedBox(width: sizes.shortGap),
            Text(unit!, style: theme.textTheme.titleMedium),
          ],
          SizedBox(width: sizes.shortGap),
          step(1),
        ],
      ),
    );
  }
}
