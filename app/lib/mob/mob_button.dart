// SPDX-License-Identifier: GPL-3.0-or-later

/// The man-overboard button: round, red, with the MOB symbol. Press and hold
/// for [mobHoldDuration]; a ring fills while held. Letting go early, or a
/// cancelled pointer, does nothing.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import 'mob_symbol.dart';
import 'mob_watch.dart';

export 'mob_symbol.dart';

class MobButton extends StatefulWidget {
  const MobButton({super.key, required this.onPressed});

  /// Called once per hold, when the ring is full.
  final VoidCallback onPressed;

  @override
  State<MobButton> createState() => _MobButtonState();
}

class _MobButtonState extends State<MobButton>
    with SingleTickerProviderStateMixin {
  /// Only draws the ring. The mark itself waits on [_hold], a timer, so it
  /// does not depend on frames being drawn.
  late final _ring = AnimationController(
    vsync: this,
    duration: mobHoldDuration,
  );
  Timer? _hold;

  /// The pointer that started the hold. Others are ignored.
  int? _pointer;

  @override
  void dispose() {
    _hold?.cancel();
    _ring.dispose();
    super.dispose();
  }

  void _down(int pointer) {
    if (_pointer != null) return;
    _pointer = pointer;
    _hold?.cancel();
    _ring.forward(from: 0);
    _hold = Timer(mobHoldDuration, _fire);
  }

  void _fire() {
    _hold = null;
    _pointer = null;
    _ring.value = 0;
    widget.onPressed();
  }

  void _release(int pointer) {
    if (pointer != _pointer) return;
    _pointer = null;
    _hold?.cancel();
    _hold = null;
    _ring.value = 0;
  }

  @override
  Widget build(BuildContext context) {
    final size = DhruvaSizes.of(context).mobButton;
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    return Tooltip(
      message: 'Man overboard: hold 1 s',
      child: Semantics(
        button: true,
        label: 'Man overboard: hold 1 s',
        // A screen reader's long press is the same deliberate act.
        onLongPress: widget.onPressed,
        excludeSemantics: true,
        child: Listener(
          behavior: HitTestBehavior.opaque,
          onPointerDown: (e) => _down(e.pointer),
          onPointerUp: (e) => _release(e.pointer),
          onPointerCancel: (e) => _release(e.pointer),
          child: SizedBox(
            key: const Key('mobButton'),
            width: size,
            height: size,
            child: DecoratedBox(
              decoration: BoxDecoration(
                color: colors.mob,
                shape: BoxShape.circle,
              ),
              child: AnimatedBuilder(
                animation: _ring,
                builder: (context, _) => CustomPaint(
                  painter: MobRingPainter(
                    color: colors.onMob,
                    trackColor: colors.onMob.withValues(alpha: 0.35),
                    progress: _ring.value,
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
      ),
    );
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
