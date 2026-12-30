// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../settings/settings_widgets.dart';
import 'tide_prefs.dart';

/// The "Tides on the chart" row, in Settings, Tides. It reads and writes
/// only `TidePrefs.layerOn`: the change is saved and shows at once.
class TidesLayerSwitch extends StatelessWidget {
  const TidesLayerSwitch({super.key, required this.prefs});

  final TidePrefsController prefs;

  @override
  Widget build(BuildContext context) => ValueListenableBuilder<TidePrefs>(
    valueListenable: prefs,
    builder: (context, p, _) => settingsSwitchRow(
      context,
      Theme.of(context),
      switchKey: const Key('tidesLayerSwitch'),
      title: 'Tides on the chart',
      value: p.layerOn,
      onChanged: (on) => prefs.value = p.copyWith(layerOn: on),
    ),
  );
}
