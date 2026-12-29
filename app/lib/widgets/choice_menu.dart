// SPDX-License-Identifier: GPL-3.0-or-later

// A drop-down list that never lies under the man overboard button (#236).
// Flutter's own drop-down is placed over its button, wherever MOB is.

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../layout/sidebar.dart';
import '../theme.dart';

/// The value picked from [options], with an arrow; a tap opens the list.
class ChoiceButton extends StatelessWidget {
  const ChoiceButton({
    super.key,
    required this.options,
    required this.selected,
    required this.onChanged,
  });

  final List<String> options;

  /// The picked option, or null.
  final int? selected;

  /// Null: the control is off.
  final ValueChanged<int>? onChanged;

  Future<void> _open(BuildContext context) async {
    final navigator = Navigator.of(context, rootNavigator: true);
    final overlay = navigator.context.findRenderObject()! as RenderBox;
    final box = context.findRenderObject()! as RenderBox;
    Rect onOverlay(Rect global) =>
        global.shift(-overlay.localToGlobal(Offset.zero));
    final mob = coveredMobRect(context);
    final picked = await navigator.push(
      _ChoiceRoute(
        options: options,
        selected: selected,
        button: onOverlay(box.localToGlobal(Offset.zero) & box.size),
        mob: mob == null ? null : onOverlay(mob),
        screen: MediaQuery.sizeOf(context),
        themes: InheritedTheme.capture(from: context, to: navigator.context),
      ),
    );
    if (picked != null) onChanged?.call(picked);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final off = onChanged == null;
    final colour = off ? theme.disabledColor : theme.colorScheme.onSurface;
    final value = selected;
    return InkWell(
      onTap: off ? null : () => _open(context),
      focusColor: theme.focusColor,
      child: Container(
        constraints: BoxConstraints(minHeight: sizes.smallButton),
        decoration: BoxDecoration(
          border: Border(bottom: BorderSide(color: theme.colorScheme.outline)),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Flexible(
              child: Text(
                value == null ? '' : options[value],
                style: theme.textTheme.titleMedium?.copyWith(color: colour),
              ),
            ),
            Icon(Icons.arrow_drop_down, color: colour),
          ],
        ),
      ),
    );
  }
}

class _ChoiceRoute extends PopupRoute<int> {
  _ChoiceRoute({
    required this.options,
    required this.selected,
    required this.button,
    required this.mob,
    required this.screen,
    required this.themes,
  });

  final List<String> options;
  final int? selected;
  final Rect button;
  final Rect? mob;

  /// The screen the places above were measured on.
  final Size screen;
  final CapturedThemes themes;

  @override
  Color? get barrierColor => null;

  @override
  bool get barrierDismissible => true;

  @override
  String get barrierLabel => 'Close the list';

  @override
  Duration get transitionDuration => const Duration(milliseconds: 150);

  @override
  Widget buildPage(
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
  ) {
    // Turned or resized: the places measured are stale, so the list closes.
    if (MediaQuery.sizeOf(context) != screen) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (isActive) navigator?.removeRoute(this);
      });
    }
    return FadeTransition(
      opacity: animation,
      child: themes.wrap(
        Builder(
          builder: (context) => CustomSingleChildLayout(
            delegate: _ClearOfMob(
              button: button,
              mob: mob,
              padding: MediaQuery.paddingOf(context),
              gap: DhruvaSizes.of(context).gapSmall,
            ),
            child: _List(options: options, selected: selected),
          ),
        ),
      ),
    );
  }
}

/// Puts the list by its button, inside the safe area, and in the space beside
/// MOB when it would cross it.
class _ClearOfMob extends SingleChildLayoutDelegate {
  const _ClearOfMob({
    required this.button,
    required this.mob,
    required this.padding,
    required this.gap,
  });

  final Rect button;
  final Rect? mob;
  final EdgeInsets padding;
  final double gap;

  Rect _safe(Size size) => padding.deflateRect(Offset.zero & size).deflate(gap);

  /// The wider of the two full-height lanes beside MOB.
  Rect _lane(Rect safe) {
    final m = mob;
    if (m == null) return safe;
    final left = Rect.fromLTRB(safe.left, safe.top, m.left - gap, safe.bottom);
    final right = Rect.fromLTRB(
      m.right + gap,
      safe.top,
      safe.right,
      safe.bottom,
    );
    return left.width >= right.width ? left : right;
  }

  @override
  BoxConstraints getConstraintsForChild(BoxConstraints constraints) {
    final safe = _safe(constraints.biggest);
    return BoxConstraints(
      maxWidth: math.max(0, _lane(safe).width),
      maxHeight: math.max(0, safe.height),
    );
  }

  @override
  Offset getPositionForChild(Size size, Size child) {
    var area = _safe(size);
    double within(double v, double lo, double hi) =>
        v.clamp(lo, math.max(lo, hi)).toDouble();
    final y = within(button.top, area.top, area.bottom - child.height);
    var x = within(
      button.right - child.width,
      area.left,
      area.right - child.width,
    );
    final m = mob;
    if (m != null && m.inflate(gap / 2).overlaps(Offset(x, y) & child)) {
      area = _lane(area);
      x = within(x, area.left, area.right - child.width);
    }
    return Offset(x, y);
  }

  @override
  bool shouldRelayout(_ClearOfMob old) =>
      old.button != button ||
      old.mob != mob ||
      old.padding != padding ||
      old.gap != gap;
}

class _List extends StatefulWidget {
  const _List({required this.options, required this.selected});

  final List<String> options;
  final int? selected;

  @override
  State<_List> createState() => _ListState();
}

class _ListState extends State<_List> {
  final _picked = GlobalKey();

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final at = _picked.currentContext;
      if (at != null) Scrollable.ensureVisible(at, alignment: 0.5);
    });
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return Material(
      key: const Key('choiceMenu'),
      color: theme.extension<DhruvaColors>()!.panel,
      elevation: 8,
      borderRadius: BorderRadius.circular(4),
      clipBehavior: Clip.antiAlias,
      child: IntrinsicWidth(
        child: SingleChildScrollView(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              for (var i = 0; i < widget.options.length; i++)
                InkWell(
                  key: i == widget.selected ? _picked : null,
                  autofocus: i == (widget.selected ?? 0),
                  focusColor: theme.focusColor,
                  onTap: () => Navigator.of(context).pop(i),
                  child: Container(
                    color: i == widget.selected ? theme.focusColor : null,
                    constraints: BoxConstraints(minHeight: sizes.smallButton),
                    padding: EdgeInsets.symmetric(
                      horizontal: sizes.gap,
                      vertical: sizes.gapSmall,
                    ),
                    alignment: Alignment.centerLeft,
                    child: Text(
                      widget.options[i],
                      style: theme.textTheme.titleMedium,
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
