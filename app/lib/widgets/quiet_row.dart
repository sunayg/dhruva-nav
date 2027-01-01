// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// One button of an open [QuietRow]. [key] goes on the button (or, in the
/// ⋯ menu, on the menu item) so tests and pages can find it.
class QuietAction {
  const QuietAction({
    required this.key,
    required this.label,
    required this.onPressed,
  });

  final Key key;
  final String label;

  /// Null: the button is off.
  final VoidCallback? onPressed;
}

/// A list row that is quiet while closed (title, an outlined tag, a grey
/// detail line) and shows its buttons when open. Which row is open is the
/// page's job: it passes [open] and flips it in [onTap].
///
/// Open: the [body], then [actions] (the first filled unless [mainFirst] is
/// off, the rest outlined),
/// then a ⋯ menu holding [more] (only when there is something in it).
class QuietRow extends StatelessWidget {
  const QuietRow({
    required Key key,
    this.leading,
    required this.title,
    this.tag,
    required this.detail,
    this.detailLead,
    this.mainFirst = true,
    required this.open,
    required this.onTap,
    this.opens = true,
    this.body,
    this.actions = const [],
    this.more = const [],
  }) : super(key: key);

  /// The padding of a list of quiet rows: a row's own words then stand on
  /// the page's margin, and its grey reaches past them.
  static EdgeInsets listPadding(DhruvaSizes sizes) =>
      EdgeInsets.symmetric(horizontal: sizes.pagePad - sizes.gap);

  /// The line between two quiet rows, from margin to margin.
  static Widget separator(DhruvaSizes sizes) =>
      Divider(indent: sizes.gap, endIndent: sizes.gap);

  final Widget? leading;
  final String title;

  /// A short label; drawn as outlined text, never filled.
  final Widget? tag;
  final String detail;

  /// Said first on the grey line, in bold.
  final String? detailLead;

  /// The first button is the filled one; else all are outlined.
  final bool mainFirst;
  final bool open;
  final VoidCallback onTap;

  /// False for a row a press picks: it is never said to be closed.
  final bool opens;
  final Widget? body;
  final List<QuietAction> actions;
  final List<QuietAction> more;

  Widget _detail(TextStyle? style, ColorScheme scheme) {
    final lead = detailLead;
    if (lead == null) return Text(detail, style: style);
    return Text.rich(
      TextSpan(
        children: [
          TextSpan(
            text: lead,
            style: TextStyle(
              color: scheme.onSurface,
              fontWeight: FontWeight.w700,
            ),
          ),
          TextSpan(text: ' · $detail'),
        ],
      ),
      style: style,
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final text = theme.textTheme;
    final scheme = theme.colorScheme;
    final sizes = DhruvaSizes.of(context);
    final large =
        MediaQuery.textScalerOf(context).scale(10) > 10 * largeTextScale;
    final header = Semantics(
      button: true,
      expanded: opens ? open : null,
      child: InkWell(
        onTap: onTap,
        child: ConstrainedBox(
          constraints: BoxConstraints(minHeight: sizes.sheetRow),
          child: Padding(
            padding: EdgeInsets.symmetric(
              horizontal: sizes.gap,
              vertical: sizes.gapSmall,
            ),
            child: Row(
              children: [
                if (leading != null) ...[leading!, SizedBox(width: sizes.gap)],
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Flexible(
                            child: Text(
                              title,
                              style: sizes.rowTitle(text),
                              // Open, the whole name.
                              maxLines: open ? null : (large ? 2 : 1),
                              overflow: open ? null : TextOverflow.ellipsis,
                            ),
                          ),
                          if (tag != null) ...[
                            SizedBox(width: sizes.gapSmall),
                            _Tag(child: tag!),
                          ],
                        ],
                      ),
                      if (detail.isNotEmpty || detailLead != null)
                        _detail(
                          sizes
                              .rowDetail(text)
                              ?.copyWith(color: scheme.onSurfaceVariant),
                          scheme,
                        ),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
    // Three buttons and ⋯ stay in one line on a phone and in the sidebar.
    final tight = actions.length > 2;
    final size = tight
        ? Size(sizes.tapFloor, sizes.smallButton)
        : sizes.rowButton;
    final padding = tight ? EdgeInsets.symmetric(horizontal: sizes.gap) : null;
    final buttons = <Widget>[
      for (var i = 0; i < actions.length; i++)
        if (i == 0 && mainFirst)
          MainButton(
            key: actions[i].key,
            minimumSize: size,
            padding: padding,
            onPressed: actions[i].onPressed,
            label: Text(actions[i].label),
          )
        else
          OutlinedButton(
            key: actions[i].key,
            style: OutlinedButton.styleFrom(
              minimumSize: size,
              padding: padding,
            ),
            onPressed: actions[i].onPressed,
            child: Text(actions[i].label),
          ),
      if (more.isNotEmpty)
        PopupMenuButton<QuietAction>(
          tooltip: 'More',
          icon: const Icon(Icons.more_horiz),
          style: IconButton.styleFrom(minimumSize: Size.square(sizes.tapFloor)),
          onSelected: (a) => a.onPressed?.call(),
          itemBuilder: (_) => [
            for (final a in more)
              PopupMenuItem<QuietAction>(
                key: a.key,
                value: a,
                height: sizes.tapFloor,
                child: Text(a.label),
              ),
          ],
        ),
    ];
    return _ShownWhole(
      open: open,
      child: Material(
        color: open
            ? Color.alphaBlend(
                scheme.primary.withValues(alpha: 0.08),
                scheme.surface,
              )
            : const Color(0x00000000),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            header,
            if (open)
              Padding(
                padding: EdgeInsets.fromLTRB(
                  sizes.gap,
                  0,
                  sizes.gap,
                  sizes.gap,
                ),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    if (body != null) ...[body!, SizedBox(height: sizes.gap)],
                    if (buttons.isNotEmpty)
                      Wrap(
                        spacing: tight ? sizes.gapSmall : sizes.gap,
                        runSpacing: sizes.gapSmall,
                        crossAxisAlignment: WrapCrossAlignment.center,
                        children: buttons,
                      ),
                  ],
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// Scrolls the list as little as shows the whole row when the row opens:
/// one tapped at the bottom would open its buttons out of sight.
class _ShownWhole extends StatefulWidget {
  const _ShownWhole({required this.open, required this.child});

  final bool open;
  final Widget child;

  @override
  State<_ShownWhole> createState() => _ShownWholeState();
}

class _ShownWholeState extends State<_ShownWhole> {
  @override
  void didUpdateWidget(_ShownWhole old) {
    super.didUpdateWidget(old);
    if (!widget.open || old.open) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || Scrollable.maybeOf(context) == null) return;
      // The start last: a row taller than the list shows its name.
      for (final policy in const [
        ScrollPositionAlignmentPolicy.keepVisibleAtEnd,
        ScrollPositionAlignmentPolicy.keepVisibleAtStart,
      ]) {
        Scrollable.ensureVisible(context, alignmentPolicy: policy);
      }
    });
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

/// Outlined text, never a filled chip.
class _Tag extends StatelessWidget {
  const _Tag({required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return DecoratedBox(
      decoration: BoxDecoration(
        border: Border.all(color: theme.colorScheme.outline),
        borderRadius: BorderRadius.circular(sizes.gapSmall),
      ),
      child: Padding(
        padding: EdgeInsets.symmetric(
          horizontal: sizes.gapSmall,
          vertical: sizes.gapSmall / 4,
        ),
        child: DefaultTextStyle.merge(
          style: theme.textTheme.labelMedium?.copyWith(
            color: theme.colorScheme.primary,
          ),
          child: child,
        ),
      ),
    );
  }
}

/// A page's main button: filled in Day and Dusk, outlined at Night, where
/// filled red is for MOB only.
class MainButton extends StatelessWidget {
  const MainButton({
    super.key,
    required this.onPressed,
    required this.label,
    required this.minimumSize,
    this.icon,
    this.padding,
  });

  final VoidCallback? onPressed;
  final Widget label;
  final Widget? icon;
  final Size minimumSize;

  /// Null: the button's own.
  final EdgeInsets? padding;

  @override
  Widget build(BuildContext context) {
    final filled =
        Theme.of(context).extension<DhruvaColors>()?.filledButtons ?? true;
    final icon = this.icon;
    if (filled) {
      final style = FilledButton.styleFrom(
        minimumSize: minimumSize,
        padding: padding,
      );
      return icon == null
          ? FilledButton(style: style, onPressed: onPressed, child: label)
          : FilledButton.icon(
              style: style,
              onPressed: onPressed,
              icon: icon,
              label: label,
            );
    }
    final style = OutlinedButton.styleFrom(
      minimumSize: minimumSize,
      padding: padding,
    );
    return icon == null
        ? OutlinedButton(style: style, onPressed: onPressed, child: label)
        : OutlinedButton.icon(
            style: style,
            onPressed: onPressed,
            icon: icon,
            label: label,
          );
  }
}
