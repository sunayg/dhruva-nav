// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// A title with a decorative [icon] before it. The title matters more than
/// the icon: where the icon would take room the title needs (it would wrap
/// onto more lines, break a word or, with [maxLines] 1, be cut), the title
/// shows alone.
class IconTitle extends StatelessWidget {
  const IconTitle({
    super.key,
    required this.icon,
    required this.title,
    this.titleKey,
    this.style,
    this.semanticsLabel,
    this.maxLines,
    this.mayWrap = false,
  });

  /// Null: the title alone.
  final IconData? icon;
  final String title;
  final Key? titleKey;
  final TextStyle? style;
  final String? semanticsLabel;
  final int? maxLines;

  /// The icon stays though the title takes another line for it; a word is
  /// still never broken.
  final bool mayWrap;

  @override
  Widget build(BuildContext context) {
    final text = Text(
      title,
      key: titleKey,
      semanticsLabel: semanticsLabel,
      maxLines: maxLines,
      overflow: maxLines == null ? null : TextOverflow.ellipsis,
      style: style,
    );
    final icon = this.icon;
    if (icon == null) return text;
    return LayoutBuilder(
      builder: (context, box) {
        final sizes = DhruvaSizes.of(context);
        final room = box.maxWidth - sizes.icon - sizes.gapSmall;
        if (!_fits(context, room, box.maxWidth)) return text;
        return Row(
          children: [
            Icon(icon, size: sizes.icon),
            SizedBox(width: sizes.gapSmall),
            Expanded(child: text),
          ],
        );
      },
    );
  }

  /// Whether the title lays out in [room] as it does in [full].
  bool _fits(BuildContext context, double room, double full) {
    if (room <= 0) return false;
    var merged = DefaultTextStyle.of(context).style.merge(style);
    if (MediaQuery.boldTextOf(context)) {
      merged = merged.merge(const TextStyle(fontWeight: FontWeight.bold));
    }
    final painter = TextPainter(
      text: TextSpan(text: title, style: merged),
      textDirection: Directionality.of(context),
      textScaler: MediaQuery.textScalerOf(context),
    )..layout();
    final word = painter.minIntrinsicWidth;
    final line = painter.maxIntrinsicWidth;
    int lines(double width) {
      painter.layout(maxWidth: width);
      return painter.computeLineMetrics().length;
    }

    final fits = maxLines == 1
        ? line <= room
        : word <= room && (mayWrap || lines(room) == lines(full));
    painter.dispose();
    return fits;
  }
}
