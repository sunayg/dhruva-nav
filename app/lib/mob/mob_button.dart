// SPDX-License-Identifier: GPL-3.0-or-later

/// The man-overboard button: round, red, with the MOB symbol. Press and hold
/// for [mobHoldDuration]; a ring fills while held. Letting go early, or a
/// cancelled pointer, does nothing.
library;

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import 'hold_detector.dart';
import 'mob_symbol.dart';

export 'mob_symbol.dart';

class MobButton extends StatelessWidget {
  const MobButton({super.key, required this.onPressed, this.tooltip = true});

  /// Called once per hold, when the ring is full.
  final VoidCallback onPressed;

  /// Show the hover tooltip. Off where there is no Overlay above the button
  /// (the anchor alarm screen sits above the app's Navigator).
  final bool tooltip;

  static const _label = 'Man overboard: hold 1 s';

  @override
  Widget build(BuildContext context) {
    final size = DhruvaSizes.of(context).mobButton;
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    final button = Semantics(
      button: true,
      label: _label,
      // A screen reader's long press is the same deliberate act.
      onLongPress: onPressed,
      excludeSemantics: true,
      child: HoldDetector(
        onHold: onPressed,
        builder: (context, ring) => SizedBox(
          key: const Key('mobButton'),
          width: size,
          height: size,
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: colors.mob,
              shape: BoxShape.circle,
            ),
            child: AnimatedBuilder(
              animation: ring,
              builder: (context, _) => CustomPaint(
                painter: MobRingPainter(
                  color: colors.onMob,
                  trackColor: colors.onMob.withValues(alpha: 0.35),
                  progress: ring.value,
                ),
                child: Padding(
                  padding: EdgeInsets.all(size * 0.2),
                  child: CustomPaint(painter: MobSymbolPainter(colors.onMob)),
                ),
              ),
            ),
          ),
        ),
      ),
    );
    return tooltip ? Tooltip(message: _label, child: button) : button;
  }
}

/// The ring round the edge: a faint track, and an arc that fills clockwise
/// from the top as the button is held.
class MobRingPainter extends CustomPainter {
  const MobRingPainter({
    required this.color,
    required this.trackColor,
    required this.progress,
  });

  final Color color;
  final Color trackColor;

  /// 0 to 1.
  final double progress;

  @override
  void paint(Canvas canvas, Size size) {
    final stroke = size.shortestSide * 0.08;
    final rect = (Offset.zero & size).deflate(stroke / 2);
    final paint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = stroke
      ..strokeCap = StrokeCap.round;
    canvas.drawArc(rect, 0, 2 * math.pi, false, paint..color = trackColor);
    if (progress > 0) {
      canvas.drawArc(
        rect,
        -math.pi / 2,
        2 * math.pi * progress.clamp(0, 1),
        false,
        paint..color = color,
      );
    }
  }

  @override
  bool shouldRepaint(MobRingPainter o) =>
      o.color != color || o.trackColor != trackColor || o.progress != progress;
}
