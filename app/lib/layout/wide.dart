// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter/widgets.dart';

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
