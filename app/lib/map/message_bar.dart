// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// The words of a message and its button, in one line as low as the button.
/// Long words wrap and are never cut; the button goes under them only where
/// a whole word no longer fits beside it.
class MessageLine extends StatelessWidget {
  const MessageLine({
    super.key,
    required this.text,
    this.action,
    this.maxHeight = double.infinity,
  });

  final String text;
  final ({String label, VoidCallback onPressed})? action;

  /// The most room there is; words that need more (huge text) scroll.
  final double maxHeight;

  /// The bar's own padding: none above or below.
  static EdgeInsets barPadding(DhruvaSizes sizes, {required bool action}) =>
      EdgeInsets.only(
        left: sizes.gap,
        right: action ? sizes.gapSmall : sizes.gap,
      );

  /// How [text] and a button [label] lie in [width]: the height, whether the
  /// button is beside the words, and the width they would take unwrapped.
  static ({
    bool beside,
    double height,
    double naturalWidth,
    double buttonHeight,
  })
  measure(
    BuildContext context,
    String text,
    String? label, {
    double width = double.infinity,
  }) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final scaler = MediaQuery.textScalerOf(context);
    final direction = Directionality.of(context);
    TextPainter painter(String s, TextStyle? style) => TextPainter(
      text: TextSpan(text: s, style: style),
      textScaler: scaler,
      textDirection: direction,
    );
    final words = painter(text, theme.snackBarTheme.contentTextStyle);
    final button = painter(label ?? '', theme.textTheme.labelLarge);
    final padV = 2 * sizes.gapSmall;
    words.layout();
    // A pixel to spare, so rounding never wraps a line that fits.
    var natural = words.maxIntrinsicWidth.ceilToDouble() + 1;
    final longestWord = words.minIntrinsicWidth;
    var beside = true;
    var buttonWidth = 0.0;
    var buttonHeight = 0.0;
    if (label != null) {
      button.layout();
      final labelWidth = button.maxIntrinsicWidth.ceilToDouble();
      buttonWidth = math.max(
        sizes.buttonMinWidth,
        labelWidth + 2 * sizes.textButtonPadH,
      );
      natural += sizes.gapSmall + buttonWidth;
      beside = width - buttonWidth - sizes.gapSmall >= longestWord;
      button.layout(
        maxWidth: math.max(
          0,
          (beside ? buttonWidth : width) - 2 * sizes.textButtonPadH,
        ),
      );
      buttonHeight = math.max(sizes.button, button.height);
    }
    words.layout(
      maxWidth: math.max(
        0,
        label != null && beside ? width - buttonWidth - sizes.gapSmall : width,
      ),
    );
    final wordsHeight = words.height + padV;
    words.dispose();
    button.dispose();
    return (
      beside: beside,
      height: beside
          ? math.max(sizes.button, math.max(wordsHeight, buttonHeight))
          : wordsHeight + buttonHeight,
      naturalWidth: natural,
      buttonHeight: buttonHeight,
    );
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final act = action;
    return LayoutBuilder(
      builder: (context, box) {
        final shape = measure(context, text, act?.label, width: box.maxWidth);
        Widget words(double most) => ConstrainedBox(
          constraints: BoxConstraints(maxHeight: math.max(0, most)),
          child: SingleChildScrollView(
            child: Padding(
              padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
              child: Text(text),
            ),
          ),
        );
        final button = act == null
            ? null
            : TextButton(
                key: const Key('messageAction'),
                style: TextButton.styleFrom(
                  foregroundColor: Theme.of(context)
                      .snackBarTheme
                      .actionTextColor,
                  minimumSize: Size(sizes.buttonMinWidth, sizes.button),
                  padding: EdgeInsets.symmetric(
                    horizontal: sizes.textButtonPadH,
                  ),
                ),
                onPressed: act.onPressed,
                child: Text(act.label, textAlign: TextAlign.center),
              );
        return ConstrainedBox(
          constraints: BoxConstraints(minHeight: sizes.button),
          child: shape.beside
              ? Row(
                  children: [
                    Expanded(child: words(maxHeight)),
                    if (button != null) ...[
                      SizedBox(width: sizes.gapSmall),
                      button,
                    ],
                  ],
                )
              : Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    words(maxHeight - shape.buttonHeight),
                    Align(
                      alignment: AlignmentDirectional.centerEnd,
                      child: button,
                    ),
                  ],
                ),
        );
      },
    );
  }
}
