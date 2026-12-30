// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter/foundation.dart';
import 'package:latlong2/latlong.dart';

import '../anchor/anchor_watch.dart';
import '../downloads/downloads_controller.dart';
import '../downloads/get_charts_screen.dart' show ChartLink;
import '../downloads/network_state.dart';
import '../engine/engine_api.dart';
import '../gps/gps_off.dart';
import '../tides/tide_prefs.dart';
import 'chart_import_controller.dart';
import 'colours.dart';
import 'settings_platform.dart';
import 'ui_prefs.dart';

/// What the Settings pages share. The Settings list builds one and hands
/// it to each page; a test builds one to pump a page alone.
class SettingsDeps {
  const SettingsDeps({
    required this.api,
    required this.watch,
    required this.mode,
    required this.size,
    required this.onSizeChanged,
    required this.bearings,
    required this.onBearingsChanged,
    required this.mapCentre,
    required this.platform,
    required this.tidePrefs,
    this.colours,
    this.chartImport,
    this.downloads,
    this.network,
    this.onShowOnChart,
    this.onShowFolder,
    this.chart,
    this.gpsOff,
    this.onTurnOnGps,
  });

  final EngineApi api;
  final AnchorWatch watch;

  /// The colour mode now, for the base map in Get charts.
  final ValueListenable<ColourModeDto> mode;

  /// The colour choice; no Auto colours switch without it.
  final ColoursController? colours;

  /// The Size choice now; the app sets the theme from it.
  final ValueListenable<UiSize> size;
  final ValueChanged<UiSize> onSizeChanged;

  /// The Bearings choice now (True, Magnetic or Both); the app keeps it.
  final ValueListenable<BearingMode> bearings;
  final ValueChanged<BearingMode> onBearingsChanged;

  /// Where the simulator starts: the centre of the chart.
  final LatLng Function() mapCentre;
  final SettingsPlatform platform;

  /// The tide height unit and time zone.
  final TidePrefsController tidePrefs;

  /// The app's one chart import (Android); null elsewhere.
  final ChartImportController? chartImport;

  /// Get charts: the downloads and the network. No "Get charts" button
  /// without [downloads].
  final DownloadsController? downloads;
  final NetworkState? network;

  /// Move the chart to a pack's area (Get charts' "Show on chart").
  final void Function(PackBoxDto area, String? folder)? onShowOnChart;

  /// A chart folder's "Show": move the chart to its charts, with "Charts on
  /// screen" open.
  final void Function(PackBoxDto area, String folder)? onShowFolder;

  /// Get charts beside the chart: its view, and where to draw outlines.
  /// Asked for when Get charts opens, so the view is the current one.
  final ChartLink Function()? chart;

  /// Why the device GPS is off, and the button that can put it right.
  final ValueListenable<GpsOff?>? gpsOff;
  final VoidCallback? onTurnOnGps;
}
