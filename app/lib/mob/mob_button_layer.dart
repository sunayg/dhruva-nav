// SPDX-License-Identifier: GPL-3.0-or-later

/// The one MOB button for the whole app, above the Navigator: it shows on
/// the chart, on every pushed page, above every modal sheet and above both
/// alarm screens. It sits at the bottom right, above the chart's instrument
/// strip, so it never covers the chart's own buttons or numbers.
library;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../map/map_buttons.dart';
import 'mob_button.dart';

class MobButtonLayer extends StatefulWidget {
  const MobButtonLayer({
    super.key,
    required this.onPressed,
    required this.chartBottom,
    required this.changes,
    required this.coveredByScreen,
  });

  /// The button was held long enough.
  final VoidCallback onPressed;

  /// How far above the screen's bottom edge the chart's map area ends (the
  /// instrument strip, the route edit bar). The button keeps clear of it.
  final ValueListenable<double> chartBottom;

  /// Fires when [coveredByScreen] may have changed.
  final Listenable changes;

  /// A full-screen alarm covers the chart: the button then sits in the
  /// screen's bottom corner, which those screens leave free.
  final bool Function() coveredByScreen;

  @override
  State<MobButtonLayer> createState() => _MobButtonLayerState();
}

class _MobButtonLayerState extends State<MobButtonLayer> {
  late final OverlayEntry _entry = OverlayEntry(builder: _build);

  Widget _build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([widget.changes, widget.chartBottom]),
    builder: (context, _) {
      final pad = MediaQuery.paddingOf(context);
      final inset = MapButtons.inset(context);
      final lift = widget.coveredByScreen() ? 0.0 : widget.chartBottom.value;
      return Stack(
        children: [
          Positioned(
            right: inset + pad.right,
            bottom: inset + pad.bottom + lift,
            // This Overlay is what lets the button's tooltip show.
            child: MobButton(onPressed: widget.onPressed),
          ),
        ],
      );
    },
  );

  @override
  Widget build(BuildContext context) =>
      Overlay(clipBehavior: Clip.none, initialEntries: [_entry]);
}
