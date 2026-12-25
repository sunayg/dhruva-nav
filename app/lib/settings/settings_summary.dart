// SPDX-License-Identifier: GPL-3.0-or-later

import 'ui_prefs.dart';

String _count(int n, String one, String many) => n == 1 ? '1 $one' : '$n $many';

/// The grey line under Charts: "3 folders · 2 groups".
String chartsSummary({required int folders, required int groups}) {
  if (folders == 0) return 'No folders';
  final f = _count(folders, 'folder', 'folders');
  return groups == 0 ? f : '$f · ${_count(groups, 'group', 'groups')}';
}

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

/// The grey line under Tides: "2 tide files · metres". The built-in set
/// counts as a file when it is on.
String tidesSummary({required int files, required bool feet}) {
  final f = files == 0
      ? 'No tide files'
      : _count(files, 'tide file', 'tide files');
  return '$f · ${feet ? 'feet' : 'metres'}';
}
