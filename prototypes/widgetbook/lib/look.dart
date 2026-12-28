// SPDX-License-Identifier: GPL-3.0-or-later

/// The look toggles in Widgetbook's side panel: Day / Dusk / Night and
/// Comfortable / Compact. Each addon puts its value in an inherited widget;
/// a use case reads both with [Look.of] and gives them to the app.
library;

import 'package:dhruva/engine/engine_api.dart' show ColourModeDto;
import 'package:dhruva/settings/ui_prefs.dart' show UiDensity, UiSize;
import 'package:dhruva/theme.dart';
import 'package:material_ui/material_ui.dart';
import 'package:widgetbook/widgetbook.dart';

class Look {
  const Look(this.mode, this.density);
  final ColourModeDto mode;
  final UiDensity density;

  UiSize get size =>
      density == UiDensity.compact ? UiSize.compact : UiSize.comfortable;

  ThemeData get theme => DhruvaTheme.of(mode, density: density);

  /// A key that changes when the look does, to rebuild the app with it.
  String get id => '${mode.name}-${density.name}';

  static Look of(BuildContext context) => Look(
    context.dependOnInheritedWidgetOfExactType<_ModeScope>()?.mode ??
        ColourModeDto.day,
    context.dependOnInheritedWidgetOfExactType<_DensityScope>()?.density ??
        UiDensity.comfortable,
  );
}

class _ModeScope extends InheritedWidget {
  const _ModeScope({required this.mode, required super.child});
  final ColourModeDto mode;
  @override
  bool updateShouldNotify(_ModeScope old) => old.mode != mode;
}

class _DensityScope extends InheritedWidget {
  const _DensityScope({required this.density, required super.child});
  final UiDensity density;
  @override
  bool updateShouldNotify(_DensityScope old) => old.density != density;
}

class ColourModeAddon extends WidgetbookAddon<ColourModeDto> {
  ColourModeAddon() : super(name: 'Colour');

  @override
  List<Field> get fields => [
    ObjectDropdownField<ColourModeDto>(
      name: 'mode',
      values: ColourModeDto.values,
      initialValue: ColourModeDto.day,
      labelBuilder: (m) => m.name,
    ),
  ];

  @override
  ColourModeDto valueFromQueryGroup(Map<String, String> group) =>
      valueOf<ColourModeDto>('mode', group)!;

  @override
  Widget buildUseCase(BuildContext context, Widget child, ColourModeDto s) =>
      _ModeScope(mode: s, child: child);
}

class DensityAddon extends WidgetbookAddon<UiDensity> {
  DensityAddon() : super(name: 'Size');

  @override
  List<Field> get fields => [
    ObjectDropdownField<UiDensity>(
      name: 'size',
      values: UiDensity.values,
      initialValue: UiDensity.comfortable,
      labelBuilder: (d) => d.name,
    ),
  ];

  @override
  UiDensity valueFromQueryGroup(Map<String, String> group) =>
      valueOf<UiDensity>('size', group)!;

  @override
  Widget buildUseCase(BuildContext context, Widget child, UiDensity s) =>
      _DensityScope(density: s, child: child);
}

/// A phone held upright and a laptop window (wide: the sidebar shows).
const phone = ViewportData(
  name: 'Phone',
  width: 393,
  height: 851,
  pixelRatio: 2.75,
  platform: TargetPlatform.android,
  safeAreas: EdgeInsets.only(top: 24),
);

const laptop = ViewportData(
  name: 'Laptop',
  width: 1280,
  height: 800,
  pixelRatio: 1,
  platform: TargetPlatform.linux,
);
