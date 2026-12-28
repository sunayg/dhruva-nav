// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../anchor/anchor_watch.dart';
import '../downloads/downloads_controller.dart';
import '../downloads/get_charts_screen.dart' show ChartLink;
import '../downloads/network_state.dart';
import '../engine/engine_api.dart';
import '../layout/places.dart';
import '../plugins/plugins_screen.dart';
import '../tides/tide_prefs.dart';
import '../tides/tide_settings_screen.dart';
import '../widgets/dhruva_page.dart';
import 'about_page.dart';
import 'chart_import_controller.dart';
import 'chart_settings_page.dart';
import 'connected_apps_page.dart';
import 'display_settings_page.dart';
import 'gps_settings_page.dart';
import 'settings_deps.dart';
import 'settings_platform.dart';
import 'settings_summary.dart';
import 'settings_widgets.dart';
import 'ui_prefs.dart';

/// Settings: a short list of pages (Charts, GPS, Display, Tides, Plugins,
/// Connected apps on Linux, and About), each with one grey line of what is
/// set.
class SettingsScreen extends StatefulWidget {
  const SettingsScreen({
    super.key,
    required this.api,
    required this.watch,
    required this.mode,
    required this.size,
    required this.onSizeChanged,
    this.bearings,
    this.onBearingsChanged,
    required this.mapCentre,
    this.platform,
    this.tidePrefs,
    this.chartImport,
    this.downloads,
    this.network,
    this.onShowOnChart,
    this.chart,
  });

  final EngineApi api;
  final AnchorWatch watch;

  /// The colour mode now, for the base map in Get charts.
  final ValueListenable<ColourModeDto> mode;

  /// The Size choice now; the app sets the theme from it.
  final ValueListenable<UiSize> size;
  final ValueChanged<UiSize> onSizeChanged;

  /// The Bearings choice now (True, Magnetic or Both); the app keeps it.
  /// Without it the pages keep their own, for a screen shown alone.
  final ValueListenable<BearingMode>? bearings;
  final ValueChanged<BearingMode>? onBearingsChanged;

  /// Where the simulator starts: the centre of the chart.
  final LatLng Function() mapCentre;
  final SettingsPlatform? platform;

  /// The tide height unit and time zone; the Tides page edits them.
  final TidePrefsController? tidePrefs;

  /// The app's one chart import (Android); null elsewhere.
  final ChartImportController? chartImport;

  /// Get charts: the downloads and the network. No "Get charts" button
  /// without [downloads].
  final DownloadsController? downloads;
  final NetworkState? network;

  /// Move the chart to a pack's area (Get charts' "Show on chart").
  final void Function(PackBoxDto area)? onShowOnChart;

  /// Get charts beside the chart (see [SettingsDeps.chart]).
  final ChartLink Function()? chart;

  @override
  State<SettingsScreen> createState() => _SettingsScreenState();
}

class _SettingsScreenState extends State<SettingsScreen> {
  final _ownBearings = ValueNotifier(BearingMode.trueOnly);
  late final _ownTidePrefs = TidePrefsController();
  late final SettingsPlatform _platform =
      widget.platform ?? DefaultSettingsPlatform();
  late final Future<String> _version = _platform.version();
  StreamSubscription<EngineEventDto>? _sub;
  int _groups = 0;
  int _sets = 0;
  int _plugins = 0;
  int _apps = 0;

  late final SettingsDeps _deps = SettingsDeps(
    api: widget.api,
    watch: widget.watch,
    mode: widget.mode,
    size: widget.size,
    onSizeChanged: widget.onSizeChanged,
    bearings: widget.bearings ?? _ownBearings,
    onBearingsChanged:
        widget.onBearingsChanged ?? (b) => _ownBearings.value = b,
    mapCentre: widget.mapCentre,
    platform: _platform,
    tidePrefs: widget.tidePrefs ?? _ownTidePrefs,
    chartImport: widget.chartImport,
    downloads: widget.downloads,
    network: widget.network,
    onShowOnChart: widget.onShowOnChart,
    chart: widget.chart,
  );

  @override
  void initState() {
    super.initState();
    _sub = widget.api.events().listen((e) {
      if (!mounted) return;
      if (e.kind == EngineEventKind.chartsChanged ||
          e.kind == EngineEventKind.tidesChanged ||
          e.kind == EngineEventKind.plugins) {
        _refresh();
      }
    });
    unawaited(_loadGroups());
  }

  @override
  void dispose() {
    _sub?.cancel();
    _ownBearings.dispose();
    _ownTidePrefs.dispose();
    super.dispose();
  }

  void _refresh() {
    setState(() {});
    unawaited(_loadGroups());
  }

  Future<void> _loadGroups() async {
    try {
      final n = (await widget.api.listChartGroups()).length;
      if (mounted && n != _groups) setState(() => _groups = n);
    } catch (e) {
      debugPrint('Dhruva: no chart group count: $e');
    }
    try {
      final n = (await widget.api.librarySets()).length;
      if (mounted && n != _sets) setState(() => _sets = n);
    } catch (e) {
      debugPrint('Dhruva: no chart set count: $e');
    }
    try {
      final n = (await widget.api.plugins()).length;
      if (mounted && n != _plugins) setState(() => _plugins = n);
    } catch (e) {
      debugPrint('Dhruva: no plugin count: $e');
    }
    try {
      if (!widget.api.connectedAppsSupported) return;
      final n = (await widget.api.connectedApps()).length;
      if (mounted && n != _apps) setState(() => _apps = n);
    } catch (e) {
      // A damaged list lets nobody in: the page says so.
      debugPrint('Dhruva: no connected app count: $e');
      if (mounted && _apps != 0) setState(() => _apps = 0);
    }
  }

  Future<void> _open(Widget page) =>
      openPlace<void>(context, (_) => page).then((_) {
        if (mounted) _refresh();
      });

  int _folders() {
    try {
      return widget.api.chartDirs().length + _sets;
    } catch (_) {
      return 0;
    }
  }

  bool _boatGps() {
    try {
      return widget.api.boatGps() ?? false;
    } catch (_) {
      return false;
    }
  }

  int _tideFiles() {
    try {
      return [
        for (final s in widget.api.tideSources())
          if (!s.builtin || s.enabled) s,
      ].length;
    } catch (_) {
      return 0;
    }
  }

  @override
  Widget build(BuildContext context) {
    final tidePrefs = _deps.tidePrefs;
    return DhruvaPage(
      key: const Key('settingsPage'),
      api: widget.api,
      title: 'Settings',
      child: ListView(
        children: [
          _row(
            'charts',
            'Charts',
            Text(
              chartsSummary(folders: _folders(), groups: _groups),
              key: const Key('settingsRowLine_charts'),
            ),
            () => _open(ChartSettingsPage(deps: _deps)),
          ),
          _row(
            'gps',
            'GPS',
            ValueListenableBuilder<bool>(
              valueListenable: widget.api.simulating,
              builder: (context, on, _) => Text(
                gpsSummary(simulating: on, boatGps: _boatGps()),
                key: const Key('settingsRowLine_gps'),
              ),
            ),
            () => _open(GpsSettingsPage(deps: _deps)),
          ),
          _row(
            'display',
            'Display',
            ListenableBuilder(
              listenable: Listenable.merge([widget.size, _deps.bearings]),
              builder: (context, _) => Text(
                displaySummary(
                  density: resolveUiSize(
                    widget.size.value,
                    defaultTargetPlatform,
                  ),
                  bearings: _deps.bearings.value,
                ),
                key: const Key('settingsRowLine_display'),
              ),
            ),
            () => _open(DisplaySettingsPage(deps: _deps)),
          ),
          _row(
            'tides',
            'Tides',
            ListenableBuilder(
              listenable: tidePrefs,
              builder: (context, _) => Text(
                tidesSummary(
                  files: _tideFiles(),
                  feet: tidePrefs.value.unit == HeightUnit.feet,
                ),
                key: const Key('settingsRowLine_tides'),
              ),
            ),
            () => _open(
              TideSettingsScreen(
                api: widget.api,
                prefs: tidePrefs,
                platform: _platform,
              ),
            ),
          ),
          _row(
            'plugins',
            'Plugins',
            Text(
              pluginsSummary(_plugins),
              key: const Key('settingsRowLine_plugins'),
            ),
            () => _open(PluginsScreen(api: widget.api, platform: _platform)),
          ),
          if (widget.api.connectedAppsSupported)
            _row(
              'apps',
              'Connected apps',
              Text(
                connectedAppsSummary(_apps),
                key: const Key('settingsRowLine_apps'),
              ),
              () => _open(ConnectedAppsPage(api: widget.api)),
            ),
          _row(
            'about',
            'About',
            FutureBuilder<String>(
              future: _version,
              builder: (context, snap) => Text(
                'Version ${snap.data ?? ''}'.trim(),
                key: const Key('settingsRowLine_about'),
              ),
            ),
            () => _open(AboutPage(deps: _deps)),
          ),
        ],
      ),
    );
  }

  /// A row: the title, one grey line under it and an arrow.
  Widget _row(String id, String title, Widget line, VoidCallback onTap) =>
      SettingsRow(
        key: Key('settingsRow_$id'),
        title: title,
        line: line,
        onTap: onTap,
      );
}
