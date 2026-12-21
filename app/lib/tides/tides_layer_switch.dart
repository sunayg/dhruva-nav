// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import 'tide_prefs.dart';

/// The "Tides" on/off row. It reads and writes only `TidePrefs.layerOn`,
/// so it can sit in any menu or panel.
class TidesLayerSwitch extends StatelessWidget {
  const TidesLayerSwitch({super.key, required this.prefs});

  final TidePrefsController prefs;

  @override
  Widget build(BuildContext context) => ValueListenableBuilder<TidePrefs>(
    valueListenable: prefs,
    builder: (context, p, _) => SwitchListTile(
      key: const Key('tidesLayerSwitch'),
      secondary: const Icon(Icons.waves),
      title: const Text('Tides'),
      value: p.layerOn,
      onChanged: (on) => prefs.value = p.copyWith(layerOn: on),
    ),
  );
}
