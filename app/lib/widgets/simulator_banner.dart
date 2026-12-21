// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// Shown at the top of the chart whenever the simulator is on, so a
/// simulated position is never taken for a real one.
class SimulatorBanner extends StatelessWidget {
  const SimulatorBanner({super.key});

  static const text = 'SIMULATOR — not real GPS';

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    final short = isShortScreen(context);
    return Material(
      color: colors.bannerBackground,
      child: SafeArea(
        bottom: false,
        child: Container(
          width: double.infinity,
          padding: EdgeInsets.symmetric(
            vertical: short ? 3 : 8,
            horizontal: 12,
          ),
          decoration: BoxDecoration(
            border: Border(
              bottom: BorderSide(color: colors.bannerText, width: 3),
            ),
          ),
          child: Text(
            text,
            textAlign: TextAlign.center,
            style: TextStyle(
              color: colors.bannerText,
              fontSize: short ? 16 : 24,
              fontWeight: FontWeight.w900,
              letterSpacing: 1,
            ),
          ),
        ),
      ),
    );
  }
}
