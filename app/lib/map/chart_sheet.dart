// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../plugins/plugin_widgets.dart' show PluginSwitchRow;
import '../plugins/time_bar.dart';
import '../settings/rename_dialog.dart';
import '../settings/settings_summary.dart';
import '../theme.dart';
import '../tides/tide_prefs.dart';
import '../tides/tides_layer_switch.dart';
import '../downloads/pack_credit.dart';
import '../widgets/app_text.dart';
import '../widgets/dhruva_sheet.dart';
import 'group_button.dart';

/// The one sheet for what the chart shows, opened from the group button
/// (a [ChartsPanel] titled "On the chart"). Pops with the chosen group's
/// id, [allChartsChoice], [chartSettingsChoice], [getChartsChoice] (offered
/// only with [getCharts]) or null. [centre], [bounds] and [zoom] are the map
/// view when it opened; "Charts here" is read for that view only.
Future<String?> showChartSheet(
  BuildContext context, {
  required EngineApi api,
  required String? active,
  required LatLng centre,
  required LatLngBounds bounds,
  required int zoom,
  required TidePrefsController tidePrefs,
  ChartTimeController? chartTime,
  ColourModeDto mode = ColourModeDto.day,
  bool getCharts = false,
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
    title: 'Charts',
    bodyScrolls: true,
    context: context,
    isScrollControlled: true,
    constraints: BoxConstraints(
      maxHeight: MediaQuery.sizeOf(context).height * 0.5,
    ),
    builder: (sheet) => ChartsPanel(
      api: api,
      active: active,
      camera: camera,
      tidePrefs: tidePrefs,
      chartTime: chartTime,
      mode: mode,
      showTitle: true,
      onGroup: (id) => Navigator.of(sheet).pop(id ?? allChartsChoice),
      onChartSettings: () async => Navigator.of(sheet).pop(chartSettingsChoice),
      onGetCharts: getCharts
          ? () => Navigator.of(sheet).pop(getChartsChoice)
          : null,
    ),
  );
}

/// What the chart shows, as one panel: the group showing, the layers
/// (tides), the charts here, one row per chart folder, and the way to Chart
/// settings. It sits in a sheet (narrow) or in the sidebar (wide). The
/// Showing row swaps the panel for the choice of groups; a tap there calls
/// [onGroup] (null is "All charts") and comes back, and the host decides
/// whether the panel then closes. "Charts here" is read for the [camera]'s
/// view, and again once the camera has been still for 300 ms. With no chart
/// in view it says so, with a "Get charts" button when there is
/// [onGetCharts]. Chart and folder switches and folder names are saved.
class ChartsPanel extends StatefulWidget {
  const ChartsPanel({
    super.key,
    required this.api,
    required this.active,
    required this.camera,
    required this.tidePrefs,
    required this.onGroup,
    required this.onChartSettings,
    this.showTitle = false,
    this.onGetCharts,
    this.chartTime,
    this.mode = ColourModeDto.day,
  });

  final EngineApi api;

  /// The active group's id; null for all charts.
  final String? active;

  /// The chart's view.
  final ValueListenable<MapCamera> camera;
  final TidePrefsController tidePrefs;

  /// The chart time, read again after a plugin is switched. The engine sends
  /// no event when a field layer is switched, so after a change the panel
  /// reads its rows again and tells this controller to read too.
  final ChartTimeController? chartTime;

  /// The colour mode the chart shows (the legend of a shaded row).
  final ColourModeDto mode;

  /// A group was chosen (null: all charts).
  final ValueChanged<String?> onGroup;

  /// Offers "Get charts" when no chart covers the view; null: no offer.
  final VoidCallback? onGetCharts;

  /// Opens Chart settings; done when the panel can be read again.
  final Future<void> Function() onChartSettings;

  /// Says "On the chart" at the top: for a sheet, which has no page header.
  final bool showTitle;

  /// How long the camera must be still before "Charts here" is read again.
  static const settle = Duration(milliseconds: 300);

  @override
  State<ChartsPanel> createState() => _ChartsPanelState();
}

class _ChartsPanelState extends State<ChartsPanel> {
  late String? _active = widget.active;
  Timer? _settle;

  LatLng get _centre => widget.camera.value.center;

  List<ChartGroupDto> _groups = const [];
  List<ChartGroupDto> _auto = const [];
  List<ChartHereDto> _here = const [];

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

  /// The choice of groups shows in place of the panel.
  bool _choosing = false;
  final _covers = <String?, bool>{};
  late final StreamSubscription<EngineEventDto> _sub;

  @override
  void initState() {
    super.initState();
    widget.camera.addListener(_cameraMoved);
    _read();
    unawaited(_loadPlugins());
    unawaited(_loadCredits());
    _sub = widget.api.events().listen((e) {
      // The safety depth is in the data file: it may be lost, or open later.
      if ((e.kind == EngineEventKind.chartsChanged ||
              e.kind == EngineEventKind.dataStore) &&
          mounted) {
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
    if (old.active != widget.active) _active = widget.active;
  }

  @override
  void dispose() {
    _settle?.cancel();
    widget.camera.removeListener(_cameraMoved);
    _sub.cancel();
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

  /// Both lists as the engine has them now, for the chart's view now.
  void _read() {
    final api = widget.api;
    try {
      _auto = api.listAutoChartGroups();
      final cam = widget.camera.value;
      final b = cam.visibleBounds;
      _here = api.chartsHere(
        cam.center.latitude,
        cam.center.longitude,
        b.south,
        b.west,
        b.north,
        b.east,
        cam.zoom.round(),
      );
    } on BridgeError {
      // Keep what is shown.
    }
    unawaited(_loadGroups());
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

  /// Bumped by every [_loadGroups]; an older load that finishes late is
  /// dropped.
  int _loadGen = 0;

  /// The hand-made groups and where each covers the view come from the
  /// data file, off the UI isolate. Until they arrive the panel shows the
  /// previous list, and a group counts as covering.
  Future<void> _loadGroups() async {
    final gen = ++_loadGen;
    final api = widget.api;
    final centre = _centre;
    try {
      final groups = await api.listChartGroups();
      if (!mounted || gen != _loadGen) return;
      setState(() => _groups = groups);
      final ids = <String?>[null, for (final g in _groups) g.id];
      ids.addAll([for (final g in _auto) g.id]);
      final covers = await Future.wait([
        for (final id in ids)
          api
              .groupCovers(id, centre.latitude, centre.longitude)
              .then((c) => c, onError: (_) => true),
      ]);
      if (!mounted || gen != _loadGen) return;
      setState(() {
        for (var i = 0; i < ids.length; i++) {
          _covers[ids[i]] = covers[i];
        }
      });
    } on BridgeError {
      // Keep what is shown.
    }
  }

  bool _covered(String? id) => _covers[id] ?? true;

  /// Not on the UI isolate: an overlay pack's switch is saved.
  Future<void> _toggle(String path, bool on) async {
    try {
      await widget.api.setChartOn(
        path,
        on,
        _centre.latitude,
        _centre.longitude,
      );
    } on BridgeError {
      // Show what the engine has.
    }
    if (mounted) setState(_read);
  }

  Future<void> _toggleFolder(String folder, bool on) async {
    try {
      await widget.api.setFolderOn(
        folder,
        on,
        _centre.latitude,
        _centre.longitude,
      );
    } on BridgeError {
      // Show what the engine has.
    }
    if (mounted) setState(_read);
  }

  Future<void> _rename(String folder, String name) async {
    final newName = await askFolderName(context, name);
    if (newName == null) return;
    try {
      await widget.api.renameChartFolder(folder, newName);
    } on BridgeError {
      // Show what the engine has.
    }
    if (mounted) setState(_read);
  }

  static String _kind(ChartKindDto k) => switch (k) {
    ChartKindDto.bsb => 'KAP',
    ChartKindDto.enc => 'vector',
    ChartKindDto.cm93 => 'CM93',
    ChartKindDto.mbTiles || ChartKindDto.basemap => 'pack',
  };

  static String? _stateText(ChartHereStateDto s) => switch (s) {
    ChartHereStateDto.on_ => null,
    ChartHereStateDto.onlyChartHere => 'Only chart here',
    ChartHereStateDto.notDrawnAtThisZoom => 'Not drawn at this zoom',
    ChartHereStateDto.off => 'Switched off',
    ChartHereStateDto.hiddenInSettings => 'Hidden in Settings',
  };

  static bool _isOn(ChartHereDto c) =>
      c.state != ChartHereStateDto.off &&
      c.state != ChartHereStateDto.hiddenInSettings;

  /// One folder in "Charts here": an eye to show or hide all of its charts,
  /// its name, how many charts and the most detailed scale, and a handle to
  /// drag it up or down the draw order. Tapping the row opens the folder.
  Widget _folderRow(
    String folder,
    List<ChartHereDto> charts,
    int index,
    bool canDrag,
  ) {
    final sizes = DhruvaSizes.of(context);
    final scale = charts
        .map((c) => c.info.scale)
        .reduce((a, b) => a < b ? a : b);
    final n = charts.length;
    final switchable = charts
        .where((c) => c.state != ChartHereStateDto.hiddenInSettings)
        .toList();
    final on = switchable.any(_isOn);
    // Off would take away every chart on at the centre (the engine says
    // which folder holds them all).
    final locked = charts.any(
      (c) => c.folderHoldsLast || c.state == ChartHereStateDto.onlyChartHere,
    );
    final lockedOn = on && locked;
    // The row's own height, so the eye and the handle fill it.
    final box = Size(sizes.sheetRow, sizes.sheetRow);
    return ListTile(
      key: Key('folderRow_$folder'),
      leading: IconButton(
        key: Key('folderEye_$folder'),
        tooltip: on ? 'Hide' : 'Show',
        style: IconButton.styleFrom(
          minimumSize: box,
          fixedSize: box,
          visualDensity: VisualDensity.standard,
          tapTargetSize: MaterialTapTargetSize.padded,
        ),
        icon: Icon(on ? Icons.visibility : Icons.visibility_off),
        onPressed: switchable.isEmpty || lockedOn
            ? null
            : () => _toggleFolder(folder, !on),
      ),
      title: Text(charts.first.folderName),
      subtitle: Text(
        lockedOn
            ? 'The only charts here, so they stay on'
            : '$n ${n == 1 ? 'chart' : 'charts'} · 1:$scale'
                  '${on ? '' : ' · hidden'}',
      ),
      onTap: () => setState(() => _folder = folder),
      trailing: canDrag
          ? ReorderableDragStartListener(
              index: index,
              child: SizedBox.fromSize(
                key: Key('folderHandle_$folder'),
                size: box,
                child: const Icon(Icons.drag_indicator),
              ),
            )
          : null,
    );
  }

  /// A folder was dragged: show the new order at once, tell the engine, then
  /// read what it has (the old order again if it refused).
  Future<void> _reorder(List<String> order, int from, int to) async {
    if (from == to) return;
    final moved = [...order];
    moved.insert(to, moved.removeAt(from));
    setState(() {
      final rank = {for (var i = 0; i < moved.length; i++) moved[i]: i};
      _here = [..._here]
        ..sort((a, b) => rank[a.folder]!.compareTo(rank[b.folder]!));
    });
    try {
      await widget.api.setChartFolderOrder(moved);
    } on BridgeError {
      // Show what the engine has.
    }
    if (mounted) setState(_read);
  }

  /// One folder opened: back, its name with Rename, then its charts.
  List<Widget Function(BuildContext)> _folderRows(List<ChartHereDto> charts) {
    final folder = charts.first.folder;
    final name = charts.first.folderName;
    return [
      (context) => ListTile(
        key: const Key('folderBack'),
        leading: const Icon(Icons.arrow_back),
        title: Text(name),
        onTap: () => setState(() => _folder = null),
        trailing: IconButton(
          key: const Key('folderRename'),
          tooltip: 'Rename folder',
          icon: const Icon(Icons.edit),
          onPressed: () => _rename(folder, name),
        ),
      ),
      for (final c in charts)
        (context) {
          final state = _stateText(c.state);
          final hidden = c.state == ChartHereStateDto.hiddenInSettings;
          final subtitle =
              '${_kind(c.info.kind)} · 1:${c.info.scale}'
              '${c.onTop ? ' · on top' : ''}'
              '${state == null ? '' : ' · $state'}';
          final title = Text(c.info.path.split('/').last);
          if (hidden) {
            return ListTile(
              key: Key('chartRow_${c.info.path}'),
              title: title,
              subtitle: Text(subtitle),
            );
          }
          return SwitchListTile(
            key: Key('chartRow_${c.info.path}'),
            title: title,
            subtitle: Text(subtitle),
            value: c.state != ChartHereStateDto.off,
            onChanged: c.state == ChartHereStateDto.onlyChartHere
                ? null
                : (on) => _toggle(c.info.path, on),
          );
        },
    ];
  }

  /// The group's name; "All charts" for none.
  String get _activeName {
    for (final g in [..._groups, ..._auto]) {
      if (g.id == _active) return g.name;
    }
    return allChartsName;
  }

  /// No chart in view: say so, and offer to get some when it is not just the
  /// group that has none.
  Widget _noCharts(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final all = _active == null;
    return Padding(
      key: const Key('noChartsHere'),
      padding: EdgeInsets.all(sizes.gapLarge),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            all ? 'No charts here' : 'No charts in $_activeName here',
            style: theme.textTheme.titleMedium,
          ),
          if (all) const Text('You see only a rough world map.'),
          if (all && widget.onGetCharts != null) ...[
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

  /// The group that shows; a tap swaps the panel for the choice.
  Widget _showingRow() => ListTile(
    key: const Key('showingRow'),
    title: const Text('Showing'),
    subtitle: Text(_activeName),
    trailing: const Icon(Icons.chevron_right),
    onTap: () => setState(() => _choosing = true),
  );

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

  /// The choice of groups: back, "All charts", the hand-made groups, then
  /// one per chart folder, in the order of the number keys.
  List<Widget Function(BuildContext)> _choiceRows() {
    final linux = defaultTargetPlatform == TargetPlatform.linux;

    // The row's place in the group list is fixed here, not when the lazy
    // list builds the row, so scrolling cannot change the key hints.
    Widget groupItem(BuildContext context, String? id, String name, int n) {
      final current = id == _active;
      final key = id ?? 'all';
      final here = _covered(id);
      final grey = here ? null : Theme.of(context).disabledColor;
      return ListTile(
        key: Key('groupChoice_$key'),
        minTileHeight: DhruvaSizes.of(context).sheetRow,
        selected: current,
        leading: linux && n < 10
            ? Text('$n', key: Key('groupKeyHint_$n'))
            : null,
        title: Text(name, style: grey == null ? null : TextStyle(color: grey)),
        subtitle: here
            ? null
            : Text('No charts here', style: TextStyle(color: grey)),
        trailing: current
            ? Icon(Icons.check, key: Key('groupCurrent_$key'))
            : null,
        onTap: () {
          setState(() {
            _active = id;
            _choosing = false;
          });
          widget.onGroup(id);
        },
      );
    }

    var index = 0;
    final rows = <Widget Function(BuildContext)>[
      (_) => ListTile(
        key: const Key('showingBack'),
        leading: const Icon(Icons.arrow_back),
        title: const Text('Showing'),
        onTap: () => setState(() => _choosing = false),
      ),
      (context) => groupItem(context, null, allChartsName, 0),
    ];
    for (final g in _groups) {
      final n = ++index;
      rows.add((context) => groupItem(context, g.id, g.name, n));
    }
    if (_auto.isNotEmpty) {
      rows.add((_) => _heading('From chart folders'));
      for (final g in _auto) {
        final n = ++index;
        rows.add((context) => groupItem(context, g.id, g.name, n));
      }
    }
    return rows;
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    // The engine sends the charts in draw order, top first; the map keeps
    // that order.
    final folders = <String, List<ChartHereDto>>{};
    for (final c in _here) {
      folders.putIfAbsent(c.folder, () => []).add(c);
    }
    final open = _folder == null ? null : folders[_folder];
    final here = folders.entries.toList();
    final order = [for (final e in here) e.key];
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
    final none = _here.isEmpty && !_covered(_active);

    final List<Widget Function(BuildContext)> rows;
    if (_choosing) {
      rows = _choiceRows();
    } else {
      rows = [
        if (widget.showTitle)
          (_) => Padding(
            padding: EdgeInsets.symmetric(horizontal: sizes.gapLarge),
            child: Text(
              'On the chart',
              style: sizes.pageTitle(theme.textTheme),
            ),
          ),
        if (none) _noCharts,
        if (!none || _active != null) (_) => _showingRow(),
      ];
      rows.add((_) => _heading('Layers'));
      rows.add(
        (_) => ListTileTheme(
          data: ListTileThemeData(minTileHeight: sizes.sheetRow),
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
      if (here.isNotEmpty) rows.add((_) => _heading('Charts here'));
      if (open != null) rows.addAll(_folderRows(open));
    }
    return SafeArea(
      child: ListTileTheme(
        data: ListTileThemeData(minTileHeight: sizes.sheetRow),
        // One scroll area: the rows above, then the folder rows.
        child: CustomScrollView(
          key: const Key('groupSheet'),
          shrinkWrap: true,
          slivers: [
            SliverList.builder(
              itemCount: rows.length,
              itemBuilder: (context, i) => rows[i](context),
            ),
            if (!_choosing && open == null)
              SliverReorderableList(
                itemCount: here.length,
                onReorderItem: (from, to) => _reorder(order, from, to),
                // The dragged row floats in the overlay, outside the sheet's
                // Material.
                proxyDecorator: (child, index, animation) => Material(
                  color: theme.colorScheme.surface,
                  elevation: 4,
                  child: child,
                ),
                itemBuilder: (context, i) =>
                    _folderRow(here[i].key, here[i].value, i, here.length > 1),
              ),
            if (!_choosing) SliverToBoxAdapter(child: _settingsRow(context)),
            if (!_choosing) SliverList.list(children: credits),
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
