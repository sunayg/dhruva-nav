// SPDX-License-Identifier: GPL-3.0-or-later

/// Widgetbook spike: clickable prototypes of Dhruva screens on the web,
/// fed only by the app's fake engine (app/test/fakes, linked as lib/fakes).
library;

import 'package:material_ui/material_ui.dart';
import 'package:widgetbook/widgetbook.dart';

import 'look.dart';
import 'use_cases.dart';

void main() => runApp(const DhruvaWidgetbook());

class DhruvaWidgetbook extends StatelessWidget {
  const DhruvaWidgetbook({super.key});

  @override
  Widget build(BuildContext context) => Widgetbook.material(
    directories: directories,
    addons: [
      ColourModeAddon(),
      DensityAddon(),
      ViewportAddon([phone, laptop]),
    ],
  );
}
