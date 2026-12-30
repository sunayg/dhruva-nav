// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../plugins/plugin_widgets.dart' show PluginSwitchRow;
import '../plugins/time_bar.dart';
import '../settings/settings_summary.dart';
import '../theme.dart';
import '../tides/tide_prefs.dart';
import '../tides/tides_layer_switch.dart';
import '../downloads/pack_credit.dart';
import '../widgets/app_text.dart';
import '../widgets/dhruva_sheet.dart';
import 'chart_card.dart' show allHiddenText;
import 'chart_folder_list.dart';

/// The chart sheet's "Get charts" button popped it: open Get charts.
const getChartsChoice = 'get-charts';

/// The chart sheet's "Chart settings" row popped it: open Chart settings.
const chartSettingsChoice = 'chart-settings';

/// "Charts on screen" as a sheet. Pops with [chartSettingsChoice],
/// [getChartsChoice] (offered only with [getCharts]) or null. [centre],
/// [bounds] and [zoom] are the map view when it opened; the list is read for
/// that view only.
Future<String?> showChartSheet(
  BuildContext context, {
  required EngineApi api,
  required LatLng centre,
  required LatLngBounds bounds,
  required int zoom,
  required TidePrefsController tidePrefs,
  ChartTimeController? chartTime,
  ColourModeDto mode = ColourModeDto.day,
  bool getCharts = false,
  ValueChanged<bool>? onUp,
}) {
  // The sheet's view does not move while it is up: a camera that stays put.
  final camera = ValueNotifier<MapCamera>(
    MapCamera(
      crs: const Epsg3857(),
      center: centre,
      zoom: zoom.toDouble(),
      rotation: 0,
      nonRotatedSize: const Size(1, 1),
      bounds: bounds,
    ),
  );
  return showDhruvaSheet<String>(
    title: 'Charts on screen',
    bodyScrolls: true,
    context: context,
    isScrollControlled: true,
    constraints: BoxConstraints(
      maxHeight: MediaQuery.sizeOf(context).height * 0.5,
    ),
    builder: (sheet) => ChartsPanel(
      api: api,
      camera: camera,
      tidePrefs: tidePrefs,
      chartTime: chartTime,
      mode: mode,
      onUp: onUp,
      onChartSettings: () async => Navigator.of(sheet).pop(chartSettingsChoice),
      onGetCharts: getCharts
          ? () => Navigator.of(sheet).pop(getChartsChoice)
          : null,
    ),
  );
}

/// "Charts on screen": one row for each chart folder that touches the view,
/// with a switch, and the folder's single charts one tap down. Below them
/// the layers (tides and plugins), Chart settings and the chart credits. It
/// sits in a sheet (narrow) or in the sidebar (wide). The list is read for
/// the [camera]'s view, and again once the camera has been still for 300 ms.
/// With no chart in view it says so, with a "Get charts" button when there
/// is [onGetCharts].
class ChartsPanel extends StatefulWidget {
  const ChartsPanel({
    super.key,
    required this.api,
    required this.camera,
    required this.tidePrefs,
    required this.onChartSettings,
    this.onGetCharts,
    this.onUp,
    this.chartTime,
    this.mode = ColourModeDto.day,
  });

  final EngineApi api;

  /// The chart's view.
  final ValueListenable<MapCamera> camera;
  final TidePrefsController tidePrefs;

  /// The chart time, read again after a plugin is switched. The engine sends
  /// no event when a field layer is switched, so after a change the panel
  /// reads its rows again and tells this controller to read too.
  final ChartTimeController? chartTime;

  /// The colour mode the chart shows (the legend of a shaded row).
  final ColourModeDto mode;

  /// Told when the panel comes up and when it goes.
  final ValueChanged<bool>? onUp;

  /// Offers "Get charts" when no chart covers the view; null: no offer.
  final VoidCallback? onGetCharts;

  /// Opens Chart settings; done when the panel can be read again.
  final Future<void> Function() onChartSettings;

  /// How long the camera must be still before the list is read again.
  static const settle = Duration(milliseconds: 300);

  @override
  State<ChartsPanel> createState() => _ChartsPanelState();
}

class _ChartsPanelState extends State<ChartsPanel> {
  Timer? _settle;
  final _scroll = ScrollController();

  /// The folders on screen and their charts, topmost first.
  Map<String, List<ChartHereDto>> _folders = const {};

  /// How many charts each folder holds, on screen or not; null: not read.
  Map<String, int>? _totals;

  /// What lies over each covered chart, as [EngineApi.chartsUnder] says it.
  Map<String, String> _under = const {};

  /// Bumped by every read; an older answer that comes late is dropped.
  int _underGen = 0;

  /// The installed packs' credits. The chart only shows them for a moment,
  /// so they are kept here to be found.
  List<String> _credits = const [];

  /// The plugin layers of the plugins that are on (rows under "More" in
  /// Layers), the plugins stopped by a fault, and the plugins' names.
  List<PluginLayerInfoDto> _pluginLayers = const [];
  Set<String> _stopped = const {};
  Map<String, String> _pluginNames = const {};
  int _pluginGen = 0;

  /// The layer rows under "More" show.
  bool _moreOpen = false;

  /// The plugins with something on the chart, each with its one switch:
  /// id, name and whether it is on.
  List<(String, String, bool)> _switches = const [];

  /// The folder whose charts are shown, or null for the folder list.
  String? _folder;

  late final StreamSubscription<EngineEventDto> _sub;

  @override
  void initState() {
    super.initState();
    widget.camera.addListener(_cameraMoved);
    _read();
    unawaited(_loadPlugins());
    unawaited(_loadCredits());
    final up = widget.onUp;
    if (up != null) up(true);
    _sub = widget.api.events().listen((e) {
      // The safety depth is in the data file: it may be lost, or open later.
      if ((e.kind == EngineEventKind.chartsChanged ||
              e.kind == EngineEventKind.dataStore) &&
          mounted) {
        _totals = null;
        setState(_read);
      }
      final k = e.plugin?.kind;
      if (e.kind == EngineEventKind.plugins &&
          mounted &&
          (k == PluginEventKind.layerChanged ||
              k == PluginEventKind.fieldsChanged ||
              k == PluginEventKind.chartButtonsChanged ||
              k == PluginEventKind.stateChanged)) {
        unawaited(_loadPlugins());
      }
    });
  }

  @override
  void didUpdateWidget(ChartsPanel old) {
    super.didUpdateWidget(old);
    if (old.camera != widget.camera) {
      old.camera.removeListener(_cameraMoved);
      widget.camera.addListener(_cameraMoved);
    }
  }

  @override
  void dispose() {
    _settle?.cancel();
    widget.camera.removeListener(_cameraMoved);
    _sub.cancel();
    _scroll.dispose();
    widget.onUp?.call(false);
    super.dispose();
  }

  /// The chart moved: read again once it has been still.
  void _cameraMoved() {
    _settle?.cancel();
    _settle = Timer(ChartsPanel.settle, () {
      if (mounted) setState(_read);
    });
  }

  /// The installed packs' credit lines, for the foot of the sheet.
  Future<void> _loadCredits() async {
    try {
      final list = PackCredits.listOf(await widget.api.installedPacks());
      if (mounted) setState(() => _credits = list);
    } on BridgeError catch (e) {
      debugPrint('Could not read the chart credits: $e');
    }
  }

  /// The charts on screen as the engine has them now, for the view now.
  /// What covers what comes later.
  void _read() {
    final api = widget.api;
    final cam = widget.camera.value;
    final b = cam.visibleBounds;
    final (lat, lon) = (cam.center.latitude, cam.center.longitude);
    final z = cam.zoom.round();
    try {
      _folders = foldersOnScreen(
        api.chartsHere(lat, lon, b.south, b.west, b.north, b.east, z),
      );
      _totals ??= _countCharts();
    } on BridgeError {
      return; // Keep what is shown.
    }
    // The opened folder has left the view: back to the list.
    if (_folder != null && !_folders.containsKey(_folder)) _folder = null;
    final gen = ++_underGen;
    api
        .chartsUnder(lat, lon, b.south, b.west, b.north, b.east, z)
        .then(
          (under) {
            if (mounted && gen == _underGen) setState(() => _under = under);
          },
          onError: (Object e) {
            debugPrint('Could not read what covers what: $e');
          },
        );
  }

  /// A chart belongs to the deepest chart folder that holds it, or else to
  /// the folder it lies in (as the engine has it).
  Map<String, int> _countCharts() {
    final dirs = widget.api.chartDirs()
      ..sort((a, b) => b.length.compareTo(a.length));
    final n = <String, int>{};
    for (final c in widget.api.charts()) {
      if (c.kind == ChartKindDto.basemap) continue;
      var folder = c.path.substring(0, c.path.lastIndexOf('/'));
      for (final d in dirs) {
        if (c.path.startsWith('$d/')) {
          folder = d;
          break;
        }
      }
      n[folder] = (n[folder] ?? 0) + 1;
    }
    return n;
  }

  /// The plugin layers as the engine has them; an older read that
  /// finishes late is dropped.
  Future<void> _loadPlugins() async {
    final gen = ++_pluginGen;
    try {
      final layers = await widget.api.pluginLayers();
      final infos = await widget.api.plugins();
      final fields = await widget.api.fieldLayers();
      final buttons = widget.api.pluginChartButtons();
      if (!mounted || gen != _pluginGen) return;
      // A plugin that is off keeps its switch: it is how it comes back.
      final drawing = {
        for (final l in layers) l.plugin,
        for (final f in fields) f.plugin,
        for (final b in buttons) b.plugin,
      };
      setState(() {
        _pluginLayers = [
          for (final l in layers)
            if (widget.api.pluginShown(l.plugin)) l,
        ];
        // Said at the plugin's own switch, so it is seen with "More" closed.
        _stopped = {
          for (final l in layers)
            if (l.stopped) l.plugin,
        };
        _pluginNames = {for (final i in infos) i.id: i.name};
        _switches = [
          for (final i in infos)
            if (drawing.contains(i.id) || !widget.api.pluginShown(i.id))
              (i.id, i.name, widget.api.pluginShown(i.id)),
        ];
      });
    } on BridgeError {
      // Keep what is shown.
    }
  }

  Future<void> _setPluginShown(String plugin, bool on) async {
    try {
      await widget.api.setPluginShown(plugin, on);
    } on BridgeError {
      // Show what the engine has.
    }
    await _loadPlugins();
    await widget.chartTime?.refresh();
  }

  Future<void> _setPluginLayer(
    PluginLayerInfoDto l,
    bool on,
    double opacity,
  ) async {
    try {
      await widget.api.setPluginLayer(l.plugin, l.layer, on, opacity);
    } on BridgeError {
      // Show what the engine has.
    }
    await _loadPlugins();
  }

  /// Not on the UI isolate: an overlay pack's switch is saved.
  Future<void> _toggle(String path, bool on) async {
    try {
      await widget.api.setChartOn(path, on);
    } on BridgeError {
      // Show what the engine has.
    }
    if (mounted) setState(_read);
  }

  Future<void> _toggleFolder(String folder, bool on) async {
    try {
      await widget.api.setFolderOn(folder, on);
    } on BridgeError {
      // Show what the engine has.
    }
    if (mounted) setState(_read);
  }

  void _open(String? folder) {
    setState(() => _folder = folder);
    if (_scroll.hasClients) _scroll.jumpTo(0);
  }

  String _nameOf(String folder) =>
      _folders[folder]?.first.folderName ?? widget.api.chartFolderName(folder);

  Widget _folderRow(String folder, List<ChartHereDto> charts) {
    final total = math.max(_totals?[folder] ?? 0, charts.length);
    final on = charts.any((c) => c.state != ChartHereStateDto.off);
    return ChartSwitchRow(
      key: Key('folderRow_$folder'),
      name: charts.first.folderName,
      line: folderLine(charts, total, _under, _nameOf),
      value: on,
      switchKey: Key('folderSwitch_$folder'),
      // On with some hidden: a tap hides them all.
      onChanged: (v) => _toggleFolder(folder, v),
      onOpen: total > 1 ? () => _open(folder) : null,
    );
  }

  /// One folder opened: back with its name, then its charts.
  List<Widget Function(BuildContext)> _folderRows(List<ChartHereDto> charts) {
    final names = <String, int>{};
    for (final c in charts) {
      names[c.info.name] = (names[c.info.name] ?? 0) + 1;
    }
    return [
      (context) => ListTile(
        key: const Key('folderBack'),
        leading: const Icon(Icons.arrow_back, semanticLabel: 'Back'),
        title: Text(charts.first.folderName),
        onTap: () => _open(null),
      ),
      for (final c in charts)
        (context) => ChartSwitchRow(
          key: Key('chartRow_${c.info.path}'),
          name: c.info.name,
          line: chartLine(
            c,
            sharedName: names[c.info.name]! > 1,
            under: _under,
            underName: _nameOf,
          ),
          value: c.state != ChartHereStateDto.off,
          switchKey: Key('chartSwitch_${c.info.path}'),
          onChanged: (on) => _toggle(c.info.path, on),
        ),
    ];
  }

  /// No chart in view: say so, and offer to get some.
  Widget _noCharts(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    return Padding(
      key: const Key('noChartsHere'),
      padding: EdgeInsets.all(sizes.gapLarge),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text('No charts here', style: theme.textTheme.titleMedium),
          const Text('You see only the world map.'),
          if (widget.onGetCharts != null) ...[
            SizedBox(height: sizes.gap),
            FilledButton(
              key: const Key('getCharts_all'),
              style: FilledButton.styleFrom(
                minimumSize: Size.fromHeight(sizes.button),
                visualDensity: VisualDensity.standard,
                tapTargetSize: MaterialTapTargetSize.padded,
              ),
              onPressed: widget.onGetCharts,
              child: const Text('Get charts'),
            ),
          ],
        ],
      ),
    );
  }

  Widget _allHidden(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final colour = Theme.of(context).extension<DhruvaColors>()!.warning;
    return Padding(
      key: const Key('allHidden'),
      padding: EdgeInsets.all(sizes.gap),
      child: Row(
        children: [
          Icon(Icons.warning_amber, color: colour),
          SizedBox(width: sizes.gapSmall),
          Expanded(
            child: Text(
              allHiddenText,
              style: TextStyle(color: colour, fontWeight: FontWeight.w600),
            ),
          ),
        ],
      ),
    );
  }

  /// The last row, with the depth in force, or that it was not restored.
  Widget _settingsRow(BuildContext context) {
    String? line;
    Color? colour;
    try {
      if (widget.api.s52RestoreError() == null) {
        line = depthsLine(widget.api.s52Settings());
      } else {
        line = 'Back to the defaults. Check them.';
        colour = Theme.of(context).extension<DhruvaColors>()!.warning;
      }
    } on BridgeError {
      // The row still opens the page.
    }
    return ListTile(
      key: const Key('chartSettingsRow'),
      title: const Text('Chart settings'),
      subtitle: line == null
          ? null
          : Text(line, style: TextStyle(color: colour)),
      trailing: const Icon(Icons.chevron_right),
      onTap: () async {
        await widget.onChartSettings();
        if (mounted) setState(() {});
      },
    );
  }

  Widget _heading(String text) => Builder(
    builder: (context) {
      final gap = DhruvaSizes.of(context).gap;
      return Padding(
        padding: EdgeInsets.fromLTRB(gap, gap, gap, 0),
        child: Text(text, style: Theme.of(context).textTheme.titleSmall),
      );
    },
  );

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final open = _folder == null ? null : _folders[_folder];
    final credits = <Widget>[
      if (_credits.isNotEmpty) ...[
        _heading('Chart credits'),
        for (final line in [
          ..._credits,
          if (_credits.any((c) => c.contains('OpenStreetMap'))) osmLicenceNote,
          notForNavigation,
        ])
          Padding(
            padding: EdgeInsets.fromLTRB(
              sizes.gap,
              sizes.gapSmall,
              sizes.gap,
              0,
            ),
            child: Text(line, style: theme.textTheme.bodySmall),
          ),
        SizedBox(height: sizes.gap),
      ],
    ];
    final List<Widget Function(BuildContext)> rows;
    if (open != null) {
      rows = _folderRows(open);
    } else {
      final list = _folders.entries.toList();
      final allHidden =
          list.isNotEmpty &&
          list.every(
            (e) => e.value.every((c) => c.state == ChartHereStateDto.off),
          );
      rows = [
        if (list.isEmpty) _noCharts,
        if (allHidden) _allHidden,
        for (final e in list) (_) => _folderRow(e.key, e.value),
      ];
      rows.add((_) => _heading('Layers'));
      rows.add(
        (context) => ListTileTheme(
          data: ListTileTheme.of(context)
              .copyWith(minTileHeight: sizes.sheetRow),
          child: TidesLayerSwitch(prefs: widget.tidePrefs),
        ),
      );
      for (final (id, name, on) in _switches) {
        rows.add(
          (_) => Padding(
            padding: EdgeInsets.symmetric(horizontal: sizes.gap),
            child: PluginSwitchRow(
              key: Key('pluginShownRow_$id'),
              switchKey: Key('pluginShown_$id'),
              title: _stopped.contains(id) ? '$name (stopped)' : name,
              value: on,
              onChanged: (on) => _setPluginShown(id, on),
            ),
          ),
        );
      }
      if (_pluginLayers.isNotEmpty) {
        rows.add(
          (_) => ListTile(
            key: const Key('pluginLayersMore'),
            title: const Text('More'),
            trailing: Icon(_moreOpen ? Icons.expand_less : Icons.expand_more),
            onTap: () => setState(() => _moreOpen = !_moreOpen),
          ),
        );
      }
      for (final l in _moreOpen ? _pluginLayers : <PluginLayerInfoDto>[]) {
        rows.add(
          (_) => _PluginLayerRow(
            key: Key('pluginLayerRow_${l.plugin}_${l.layer}'),
            layer: l,
            pluginName: _pluginNames[l.plugin],
            onChanged: (on, opacity) => _setPluginLayer(l, on, opacity),
          ),
        );
      }
      rows.add(_settingsRow);
    }
    return SafeArea(
      child: ListTileTheme(
        // The theme's row text and colours, at the sheet's row height.
        data: ListTileTheme.of(context).copyWith(minTileHeight: sizes.sheetRow),
        child: CustomScrollView(
          key: const Key('groupSheet'),
          controller: _scroll,
          shrinkWrap: true,
          slivers: [
            SliverList.builder(
              itemCount: rows.length,
              itemBuilder: (context, i) => rows[i](context),
            ),
            if (open == null) SliverList.list(children: credits),
          ],
        ),
      ),
    );
  }
}

/// A row under "More" in Layers for a plugin layer: a switch with the layer's name
/// ("(stopped)" when the plugin was stopped by a fault), and, when it is on,
/// an opacity slider from 10% to 100%. Letting go of the slider saves it.
class _PluginLayerRow extends StatefulWidget {
  const _PluginLayerRow({
    super.key,
    required this.layer,
    required this.pluginName,
    required this.onChanged,
  });

  final PluginLayerInfoDto layer;
  final String? pluginName;
  final void Function(bool on, double opacity) onChanged;

  @override
  State<_PluginLayerRow> createState() => _PluginLayerRowState();
}

class _PluginLayerRowState extends State<_PluginLayerRow> {
  double? _drag;

  @override
  void didUpdateWidget(_PluginLayerRow old) {
    super.didUpdateWidget(old);
    if (old.layer.opacity != widget.layer.opacity) _drag = null;
  }

  @override
  Widget build(BuildContext context) {
    final l = widget.layer;
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final value = (_drag ?? l.opacity).clamp(0.1, 1.0).toDouble();
    final pct = (value * 100).round();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: EdgeInsets.symmetric(horizontal: sizes.gap),
          child: PluginSwitchRow(
            switchKey: Key('pluginLayer_${l.plugin}_${l.layer}'),
            title: l.stopped ? '${l.name} (stopped)' : l.name,
            detail: widget.pluginName,
            value: l.on_,
            onChanged: (on) => widget.onChanged(on, l.opacity),
          ),
        ),
        if (l.on_)
          Padding(
            key: Key('pluginLayerOpacity_${l.plugin}_${l.layer}'),
            padding: EdgeInsets.symmetric(horizontal: sizes.gap),
            child: SizedBox(
              height: sizes.sheetRow,
              child: Row(
                children: [
                  Text('Opacity', style: sizes.rowDetail(theme.textTheme)),
                  Expanded(
                    child: Slider(
                      value: value,
                      min: 0.1,
                      max: 1.0,
                      divisions: 9,
                      label: '$pct%',
                      onChanged: (v) => setState(() => _drag = v),
                      onChangeEnd: (v) => widget.onChanged(true, v),
                    ),
                  ),
                  SizedBox(
                    width: sizes.tile,
                    child: Text('$pct%', textAlign: TextAlign.end),
                  ),
                ],
              ),
            ),
          ),
      ],
    );
  }
}
