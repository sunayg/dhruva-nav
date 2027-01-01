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

  /// The app's own strips (MOB), which the chart page shows over the chart
  /// while a panel is open at its side (see [overChart]).
  List<Widget> Function(BuildContext context)? mobStrips;

  /// Whether the strips now go over what a panel at the side leaves of the
  /// chart (set by the app, which leaves out its own column then).
  bool Function(BuildContext context)? overChart;

  /// Whether the chart page now has the figures in a column at its right,
  /// with the strips across the chart beside it (set by the chart).
  bool Function(BuildContext context)? figuresAtSide;

  /// The full page on top of the chart now (set by the app), if any.
  Route<dynamic>? top;

  final _anchorPages = <Route<dynamic>>{};

  /// The Anchor page shows the watch's own notices (sound may be on,
  /// restore error, monitor lost, sound player) in its body; over it the
  /// app leaves those out, so none is shown twice.
  void anchorPageIn(Route<dynamic> route) {
    if (_anchorPages.add(route)) changed();
  }

  void anchorPageOut(Route<dynamic> route) {
    if (_anchorPages.remove(route)) changed();
  }

  /// The Anchor page is the full page on top: its strips' taps that open
  /// it again do nothing.
  bool get anchorOnTop => top != null && _anchorPages.contains(top);

  final _gpsPages = <Object>{};

  /// Settings › GPS is open: the strip's "Set up" must not open it again.
  bool get gpsPageOpen => _gpsPages.isNotEmpty;

  void gpsPageIn(Object page) => _gpsPages.add(page);

  void gpsPageOut(Object page) => _gpsPages.remove(page);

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

  /// The link for [context]; null outside the app (tests of one widget).
  static ChartStripsLink? maybeOf(BuildContext context) =>
      context.getInheritedWidgetOfExactType<ChartStripsScope>()?.link;

  @override
  void dispose() {
    _disposed = true;
    super.dispose();
  }
}

/// Gives the pages the app's [ChartStripsLink].
class ChartStripsScope extends InheritedWidget {
  const ChartStripsScope({super.key, required this.link, required super.child});

  final ChartStripsLink link;

  @override
  bool updateShouldNotify(ChartStripsScope old) => link != old.link;
}
