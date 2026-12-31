// SPDX-License-Identifier: GPL-3.0-or-later

/// Clickable prototypes of Dhruva screens on the web, in Widgetbook,
/// fed only by the app's fake engine (package dhruva_fakes).
library;

import 'package:material_ui/material_ui.dart';
import 'package:widgetbook/widgetbook.dart';

import 'look.dart';
import 'panel_use_cases.dart';
import 'plugin_use_cases.dart';
import 'use_cases.dart';

void main() => runApp(const DhruvaWidgetbook());

class DhruvaWidgetbook extends StatelessWidget {
  const DhruvaWidgetbook({super.key});

  @override
  Widget build(BuildContext context) => Widgetbook.material(
    directories: [...directories, ...pluginDirectories, ...panelDirectories],
    addons: [
      ColourModeAddon(),
      DensityAddon(),
      ViewportAddon([phone, laptop]),
    ],
  );
}
