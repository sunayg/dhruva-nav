// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/segments.dart';
import 'magnetic_section.dart';
import 'settings_deps.dart';
import 'settings_widgets.dart';
import 'ui_prefs.dart';

/// Settings › Display: Auto colours, the size, bearings and magnetic
/// variation.
class DisplaySettingsPage extends StatelessWidget {
  const DisplaySettingsPage({super.key, required this.deps});

  final SettingsDeps deps;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final heading = theme.textTheme.headlineSmall?.copyWith(
      fontWeight: FontWeight.w800,
    );
    return DhruvaPage(
      key: const Key('displaySettingsPage'),
      api: deps.api,
      title: 'Display',
      child: ListView(
        padding: EdgeInsets.all(sizes.pagePad),
        children: [
          if (deps.colours case final colours?) ...[
            ListenableBuilder(
              listenable: colours,
              builder: (context, _) => settingsSwitchRow(
                context,
                theme,
                switchKey: const Key('autoColoursSwitch'),
                title: 'Auto colours',
                subtitle: 'Day, Dusk and Night by the sun',
                value: colours.auto,
                onChanged: colours.setAuto,
              ),
            ),
            SizedBox(height: sizes.sectionGap),
          ],
          Text('Size', style: heading),
          SizedBox(height: sizes.gapSmall),
          _sizes(context),
          SizedBox(height: sizes.sectionGap),
          MagneticSection(
            api: deps.api,
            platform: deps.platform,
            bearings: deps.bearings,
            onBearingsChanged: deps.onBearingsChanged,
          ),
        ],
      ),
    );
  }

  Widget _sizes(BuildContext context) => ValueListenableBuilder<UiSize>(
    valueListenable: deps.size,
    builder: (context, current, _) {
      final theme = Theme.of(context);
      final here = switch (resolveUiSize(UiSize.auto, defaultTargetPlatform)) {
        UiDensity.comfortable => 'Comfortable',
        UiDensity.compact => 'Compact',
      };
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Segments<UiSize>(
            value: current,
            onChanged: deps.onSizeChanged,
            choices: const [
              (UiSize.auto, 'size_auto', 'Auto'),
              (UiSize.comfortable, 'size_comfortable', 'Comfortable'),
              (UiSize.compact, 'size_compact', 'Compact'),
            ],
          ),
          SizedBox(height: DhruvaSizes.of(context).gapSmall),
          Text(
            'Auto is $here on this device.',
            style: theme.textTheme.bodyLarge,
          ),
        ],
      );
    },
  );
}
