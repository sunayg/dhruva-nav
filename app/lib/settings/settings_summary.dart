// SPDX-License-Identifier: GPL-3.0-or-later

import '../engine/engine_api.dart';
import 'ui_prefs.dart';

String _count(int n, String one, String many) => n == 1 ? '1 $one' : '$n $many';

/// The grey line under My charts: "3 folders".
String chartsSummary({required int folders}) =>
    folders == 0 ? 'No folders' : _count(folders, 'folder', 'folders');

/// The grey line under GPS.
String gpsSummary({required bool simulating, required bool boatGps}) =>
    simulating
    ? 'Simulator on'
    : boatGps
    ? 'Boat GPS'
    : 'Device GPS';

/// The grey line under Display: "Compact · True bearings".
String displaySummary({
  required UiDensity density,
  required BearingMode bearings,
}) {
  final size = switch (density) {
    UiDensity.comfortable => 'Comfortable',
    UiDensity.compact => 'Compact',
  };
  final b = switch (bearings) {
    BearingMode.trueOnly => 'True bearings',
    BearingMode.magnetic => 'Magnetic bearings',
    BearingMode.both => 'True and magnetic',
  };
  return '$size · $b';
}

/// The grey line under Tides: whether they show on the chart.
String tidesSummary({required bool on}) => on ? 'On' : 'Off';

/// The grey line under Plugins: "2 plugins".
String pluginsSummary(int installed) =>
    installed == 0 ? 'No plugins' : _count(installed, 'plugin', 'plugins');

/// A depth in metres as the engine has it: "3", "2.75".
String depthText(double m) {
  final t = '$m';
  return t.endsWith('.0') ? t.substring(0, t.length - 2) : t;
}

/// The safety depth in force: "Safety depth 3 m". The spaces are no-break
/// ones: a line wraps before the value, never inside it.
String depthsLine(S52SettingsDto s) =>
    'Safety\u00a0depth\u00a0${depthText(s.safetyM)}\u00a0m';

/// The grey line under Chart settings.
String chartLookLine(S52SettingsDto s) {
  final detail = switch (s.category) {
    DisplayCategoryDto.base => 'Least',
    DisplayCategoryDto.standard => 'Standard',
    DisplayCategoryDto.other => 'All',
  };
  return '$detail detail · ${depthsLine(s)}';
}
