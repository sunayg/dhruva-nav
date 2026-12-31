// SPDX-License-Identifier: GPL-3.0-or-later

/// How a panel shows a control the plugin has greyed out: a dashed border
/// (so it reads at Night too, not only by a paler colour) and the reason. A
/// button that is off needs no border: see [panelButton].
library;

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// What a screen reader says for a control that is off.
String offLabel(String reason) => reason.isEmpty ? 'Off' : 'Off: $reason';

/// The reason a group is off, shown once for all of it.
class OffReason extends StatelessWidget {
  const OffReason(this.reason, {super.key});
  final String reason;

  @override
  Widget build(BuildContext context) => Padding(
    padding: EdgeInsets.only(bottom: DhruvaSizes.of(context).gapSmall),
    child: Text(
      reason,
      semanticsLabel: offLabel(reason),
      style: DhruvaSizes.of(context).rowDetail(Theme.of(context).textTheme),
    ),
  );
}

/// A control that is off, in its dashed border. [reason] sits under it;
/// empty shows no line.
class OffFrame extends StatelessWidget {
  const OffFrame({super.key, required this.reason, required this.child});
  final String reason;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final frame = CustomPaint(
      foregroundPainter: _DashedBorder(Theme.of(context).hintColor),
      child: Padding(
        padding: EdgeInsets.symmetric(horizontal: sizes.gapSmall),
        child: child,
      ),
    );
    return Semantics(
      container: true,
      enabled: false,
      label: offLabel(reason),
      child: Padding(
        padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
        child: LayoutBuilder(
          // As wide as a control that is on: the whole row in a list, its
          // own width in a row.
          builder: (context, box) => Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: box.hasTightWidth
                ? CrossAxisAlignment.stretch
                : CrossAxisAlignment.start,
            children: [
              frame,
              if (reason.isNotEmpty)
                ExcludeSemantics(
                  child: Text(
                    reason,
                    style: sizes.rowDetail(Theme.of(context).textTheme),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

class _DashedBorder extends CustomPainter {
  const _DashedBorder(this.color);
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    const dash = 5.0, gap = 4.0, width = 1.5;
    final paint = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = width;
    final path = Path()
      ..addRRect(
        RRect.fromRectAndRadius(
          (Offset.zero & size).deflate(width / 2),
          const Radius.circular(8),
        ),
      );
    for (final m in path.computeMetrics()) {
      for (var at = 0.0; at < m.length; at += dash + gap) {
        canvas.drawPath(m.extractPath(at, at + dash), paint);
      }
    }
  }

  @override
  bool shouldRepaint(_DashedBorder old) => old.color != color;
}
