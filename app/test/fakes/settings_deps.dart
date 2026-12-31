// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/downloads/network_state.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/chart_import_controller.dart';
import 'package:dhruva/settings/settings_deps.dart';
import 'package:dhruva/settings/settings_platform.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:latlong2/latlong.dart';

import 'package:dhruva_fakes/fake_settings_platform.dart';

/// The shared inputs of the Settings pages, with test defaults. Each page
/// can be pumped alone with this.
SettingsDeps settingsDeps({
  required EngineApi api,
  required AnchorWatch watch,
  ValueListenable<ColourModeDto>? mode,
  ValueListenable<UiSize>? size,
  ValueChanged<UiSize>? onSizeChanged,
  ValueListenable<BearingMode>? bearings,
  ValueChanged<BearingMode>? onBearingsChanged,
  LatLng Function()? mapCentre,
  SettingsPlatform? platform,
  TidePrefsController? tidePrefs,
  ChartImportController? chartImport,
  DownloadsController? downloads,
  NetworkState? network,
  void Function(PackBoxDto area, String? folder)? onShowOnChart,
  void Function(PackBoxDto area, String folder)? onShowFolder,
}) {
  final ownBearings = ValueNotifier(BearingMode.trueOnly);
  return SettingsDeps(
    api: api,
    watch: watch,
    mode: mode ?? ValueNotifier(ColourModeDto.day),
    size: size ?? ValueNotifier(UiSize.auto),
    onSizeChanged: onSizeChanged ?? (_) {},
    bearings: bearings ?? ownBearings,
    onBearingsChanged: onBearingsChanged ?? (b) => ownBearings.value = b,
    mapCentre: mapCentre ?? () => const LatLng(10.5, 70.25),
    platform: platform ?? FakeSettingsPlatform(),
    tidePrefs: tidePrefs ?? TidePrefsController(),
    chartImport: chartImport,
    downloads: downloads,
    network: network,
    onShowOnChart: onShowOnChart,
    onShowFolder: onShowFolder,
  );
}
