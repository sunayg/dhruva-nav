// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// The soft end of a list: [child]'s lower edge fades into what is behind
/// it while its scroll view has more below, so that a row cut in half reads
/// as "there is more" and not as the end.
class FadeEdge extends StatefulWidget {
  const FadeEdge({super.key, this.on = true, required this.child});

  final Widget child;

  /// False shows no fade, and the child keeps its state.
  final bool on;

  @override
  State<FadeEdge> createState() => _FadeEdgeState();
}

class _FadeEdgeState extends State<FadeEdge> {
  bool _more = false;

  bool _see(ScrollMetrics m) {
    if (m.axis != Axis.vertical) return false;
    final more = m.extentAfter > 0.5;
    void set() {
      if (mounted && more != _more) setState(() => _more = more);
    }

    // Some of these come while the tree is being laid out.
    if (SchedulerBinding.instance.schedulerPhase ==
        SchedulerPhase.persistentCallbacks) {
      WidgetsBinding.instance.addPostFrameCallback((_) => set());
    } else {
      set();
    }
    return false;
  }

  @override
  Widget build(BuildContext context) {
    final more = widget.on && _more;
    final fade = DhruvaSizes.of(context).tapFloor;
    return NotificationListener<ScrollMetricsNotification>(
      onNotification: (n) => n.depth == 0 && _see(n.metrics),
      child: NotificationListener<ScrollUpdateNotification>(
        onNotification: (n) => n.depth == 0 && _see(n.metrics),
        // The mask stays in the tree either way, so that the list under it
        // keeps its state.
        child: Stack(
          fit: StackFit.passthrough,
          children: [
            ShaderMask(
              blendMode: BlendMode.dstIn,
              // Only how see-through these are is used, never their colour.
              shaderCallback: (rect) => LinearGradient(
                begin: Alignment.topCenter,
                end: Alignment.bottomCenter,
                colors: [
                  const Color(0xFF000000),
                  const Color(0xFF000000),
                  Color(more ? 0x00000000 : 0xFF000000),
                ],
                stops: [0, 1 - math.min(1, fade / math.max(1, rect.height)), 1],
              ).createShader(rect),
              child: widget.child,
            ),
            if (more) const SizedBox.shrink(key: Key('moreBelow')),
          ],
        ),
      ),
    );
  }
}
