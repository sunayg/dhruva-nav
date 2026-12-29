// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:ui' show Offset;

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';

/// A clear patch: its centre in world pixels at zoom 0 and its radius in
/// logical pixels on screen.
typedef DangerMark = (Offset, double);

/// Where the chart layers on screen show a danger (a rock, a wreck), so that
/// a tint drawn over the chart can leave each one clear (issue #259). The
/// vector layers say where; the tint reads it as it paints.
class DangerMarks extends ChangeNotifier {
  final _by = <Object, List<DangerMark>>{};
  bool _told = true;
  bool _gone = false;

  Iterable<DangerMark> get all => _by.values.expand((m) => m);

  /// What [owner] shows now: an empty list takes its patches away. Safe to
  /// call while widgets build: listeners hear of a change after the frame.
  void set(Object owner, List<DangerMark> marks) {
    if (_gone || listEquals(_by[owner] ?? const [], marks)) return;
    if (marks.isEmpty) {
      _by.remove(owner);
    } else {
      _by[owner] = marks;
    }
    if (!_told) return;
    _told = false;
    SchedulerBinding.instance
      ..addPostFrameCallback((_) {
        _told = true;
        if (!_gone) notifyListeners();
      })
      ..ensureVisualUpdate();
  }

  @override
  void dispose() {
    _gone = true;
    super.dispose();
  }
}
