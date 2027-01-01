// SPDX-License-Identifier: GPL-3.0-or-later

/// Press and hold: fires once after [duration], with a progress value for a
/// ring or a fill. Letting go early or a cancelled pointer does nothing.
/// Shared by the MOB button and the Clear MOB button.
library;

import 'dart:async';

import 'package:flutter/gestures.dart' show kTouchSlop;
import 'package:material_ui/material_ui.dart';

import 'mob_watch.dart' show mobHoldDuration;

class HoldDetector extends StatefulWidget {
  const HoldDetector({
    super.key,
    required this.onHold,
    required this.builder,
    this.duration = mobHoldDuration,
  });

  /// Called once per hold, when the progress is full.
  final VoidCallback onHold;

  /// Draws the control; [progress] runs from 0 to 1 while held.
  final Widget Function(BuildContext context, Animation<double> progress)
  builder;

  final Duration duration;

  @override
  State<HoldDetector> createState() => _HoldDetectorState();
}

class _HoldDetectorState extends State<HoldDetector>
    with SingleTickerProviderStateMixin {
  /// Only draws the progress. The hold itself waits on [_hold], a timer, so
  /// it does not depend on frames being drawn.
  late final _ring = AnimationController(
    vsync: this,
    duration: widget.duration,
  );
  Timer? _hold;

  /// The pointer that started the hold. Others are ignored.
  int? _pointer;
  Offset _start = Offset.zero;

  @override
  void dispose() {
    _hold?.cancel();
    _ring.dispose();
    super.dispose();
  }

  void _down(int pointer, Offset at) {
    if (_pointer != null) return;
    _pointer = pointer;
    _start = at;
    _hold?.cancel();
    _ring.forward(from: 0);
    _hold = Timer(widget.duration, _fire);
  }

  void _fire() {
    _hold = null;
    _pointer = null;
    _ring.value = 0;
    widget.onHold();
  }

  /// A pan or a scroll that starts here is not a hold.
  void _move(int pointer, Offset at) {
    if (pointer != _pointer) return;
    if ((at - _start).distance > kTouchSlop) _release(pointer);
  }

  void _release(int pointer) {
    // The control can go mid-hold (an alarm takes its place); the finger
    // still lifts afterwards.
    if (!mounted || pointer != _pointer) return;
    _pointer = null;
    _hold?.cancel();
    _hold = null;
    _ring.value = 0;
  }

  @override
  Widget build(BuildContext context) => Listener(
    behavior: HitTestBehavior.opaque,
    onPointerDown: (e) => _down(e.pointer, e.position),
    onPointerMove: (e) => _move(e.pointer, e.position),
    onPointerUp: (e) => _release(e.pointer),
    onPointerCancel: (e) => _release(e.pointer),
    child: widget.builder(context, _ring),
  );
}
