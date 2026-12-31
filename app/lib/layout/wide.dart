// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../theme.dart';

/// A window this wide (logical px) or wider gets the sidebar layout.
const wideFromWidth = 900.0;

/// A wide window turns narrow only below this width. The gap between the
/// two stops the layout flipping back and forth near the cut-off.
const narrowBelowWidth = 860.0;

/// A window must also be this tall (logical px) to be wide: a phone held
/// sideways is wide enough but stays narrow.
const wideFromHeight = 480.0;

/// A wide window turns narrow when shorter than this.
const narrowBelowHeight = 460.0;

/// Decides wide or narrow from the window size, with gaps so that a
/// window resized between [narrowBelowWidth] and [wideFromWidth] (or the
/// heights) keeps whatever it was. Starts narrow inside the gap.
class WideScope extends StatefulWidget {
  const WideScope({required this.child, super.key});

  final Widget child;

  @override
  State<WideScope> createState() => _WideScopeState();
}

class _WideScopeState extends State<WideScope> {
  bool _wide = false;

  @override
  Widget build(BuildContext context) {
    final size = MediaQuery.sizeOf(context);
    if (size.width >= wideFromWidth && size.height >= wideFromHeight) {
      _wide = true;
    } else if (size.width < narrowBelowWidth ||
        size.height < narrowBelowHeight) {
      _wide = false;
    }
    return _WideInherited(wide: _wide, child: widget.child);
  }
}

class _WideInherited extends InheritedWidget {
  const _WideInherited({required this.wide, required super.child});

  final bool wide;

  @override
  bool updateShouldNotify(_WideInherited old) => wide != old.wide;
}

/// True when the window is wide. False without a [WideScope].
bool isWide(BuildContext context) =>
    context.dependOnInheritedWidgetOfExactType<_WideInherited>()?.wide ?? false;

/// Little height is left above the keyboard, and the window is not wide: a
/// phone on its side. Ask above any Scaffold, which takes the keyboard out
/// of its body's insets.
bool isLowFree(BuildContext context) =>
    !isWide(context) &&
    MediaQuery.sizeOf(context).height -
            MediaQuery.viewInsetsOf(context).bottom <
        DhruvaSizes.of(context).lowFreeHeight;

/// A phone on its side: a low screen that is not a wide window.
bool isOnItsSide(BuildContext context) {
  final size = MediaQuery.sizeOf(context);
  return !isWide(context) &&
      size.width > size.height &&
      size.height < DhruvaSizes.of(context).shortScreen;
}

/// Whether a panel over the chart goes at the right of the window, with the
/// safety strips over the chart at its left instead of in a column: a phone
/// on its side.
bool panelTakesSide(BuildContext context) {
  final size = MediaQuery.sizeOf(context);
  return !isWide(context) && stripsBeside(context) && size.width > size.height;
}

/// A wide window with height to spare: a laptop or a large screen.
bool isLargeWindow(BuildContext context) =>
    isWide(context) && MediaQuery.sizeOf(context).height >= mobLargeMinHeight;

/// How much the alarm and MOB screens' drawing and figures grow in this
/// window: never under 1, and less at large text, which has grown already.
double alarmScale(BuildContext context) {
  if (!isLargeWindow(context)) return 1;
  final size = MediaQuery.sizeOf(context);
  final byWindow = math.min(
    math.min(size.width / alarmScaleWidth, size.height / alarmScaleHeight),
    alarmScaleMost,
  );
  return math.max(1, byWindow / MediaQuery.textScalerOf(context).scale(1));
}
