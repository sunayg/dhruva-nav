// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'magnetic_section.dart';
import 'settings_deps.dart';
import 'ui_prefs.dart';

/// Settings › Display: the size, bearings and magnetic variation.
class DisplaySettingsPage extends StatelessWidget {
  const DisplaySettingsPage({super.key, required this.deps});

  final SettingsDeps deps;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final heading = theme.textTheme.headlineSmall?.copyWith(
      fontWeight: FontWeight.w800,
    );
    return DhruvaPage(
      key: const Key('displaySettingsPage'),
      api: deps.api,
      title: 'Display',
      child: ListView(
        padding: const EdgeInsets.all(24),
        children: [
          Text('Size', style: heading),
          const SizedBox(height: 8),
          _sizes(),
          const SizedBox(height: 32),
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

  Widget _sizes() => _choice(
    listenable: deps.size,
    values: UiSize.values,
    keyPrefix: 'size',
    name: _sizeName,
    onChanged: deps.onSizeChanged,
  );

  /// One button per value; the current one filled.
  Widget _choice<T extends Enum>({
    required ValueListenable<T> listenable,
    required List<T> values,
    required String keyPrefix,
    required String Function(T) name,
    required ValueChanged<T> onChanged,
  }) => ValueListenableBuilder<T>(
    valueListenable: listenable,
    builder: (context, current, _) => Row(
      children: [
        for (final v in values) ...[
          if (v != values.first) const SizedBox(width: 12),
          Expanded(
            child: SizedBox(
              height: DhruvaSizes.of(context).button,
              child: v == current
                  ? FilledButton(
                      key: Key('${keyPrefix}_${v.name}'),
                      onPressed: () => onChanged(v),
                      // Shrinks to fit a narrow phone, never wraps or clips.
                      child: FittedBox(
                        fit: BoxFit.scaleDown,
                        child: Text(name(v), maxLines: 1),
                      ),
                    )
                  : OutlinedButton(
                      key: Key('${keyPrefix}_${v.name}'),
                      onPressed: () => onChanged(v),
                      // Shrinks to fit a narrow phone, never wraps or clips.
                      child: FittedBox(
                        fit: BoxFit.scaleDown,
                        child: Text(name(v), maxLines: 1),
                      ),
                    ),
            ),
          ),
        ],
      ],
    ),
  );

  String _sizeName(UiSize s) => switch (s) {
    UiSize.auto => switch (resolveUiSize(s, defaultTargetPlatform)) {
      UiDensity.comfortable => 'Auto (Comfortable)',
      UiDensity.compact => 'Auto (Compact)',
    },
    UiSize.comfortable => 'Comfortable',
    UiSize.compact => 'Compact',
  };
}
