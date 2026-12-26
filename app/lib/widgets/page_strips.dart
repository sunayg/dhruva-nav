// SPDX-License-Identifier: GPL-3.0-or-later

/// The chart's safety strips, shown above the pages too (#124). On the
/// chart they sit in the chart page's own strip area (with the instrument
/// strip); while a full page covers the chart, the app draws the same
/// strips above that page, in the row (or column) the MOB strip uses. Only
/// one of the two is ever on screen: the chart under a full page is
/// offstage.
library;

import 'package:flutter/scheduler.dart' show SchedulerPhase;
import 'package:material_ui/material_ui.dart';

/// How the app reaches the chart's safety strips.
class ChartStripsLink extends ChangeNotifier {
  List<Widget> Function()? _build;

  /// The chart gives the way to build its strips (with its own taps).
  void attach(List<Widget> Function() build) => _build = build;

  void detach(List<Widget> Function() build) {
    if (_build == build) _build = null;
  }

  /// The chart's strips now, in their order; none without a chart.
  List<Widget> strips() => _build?.call() ?? const [];

  /// Something only the chart knows changed (a chart-only strip came or
  /// went). While the tree is building the app is told after the frame.
  void changed() {
    void tell() {
      if (_disposed) return;
      notifyListeners();
    }

    if (WidgetsBinding.instance.schedulerPhase ==
        SchedulerPhase.persistentCallbacks) {
      WidgetsBinding.instance.addPostFrameCallback((_) => tell());
    } else {
      tell();
    }
  }

  bool _disposed = false;

  @override
  void dispose() {
    _disposed = true;
    super.dispose();
  }
}
