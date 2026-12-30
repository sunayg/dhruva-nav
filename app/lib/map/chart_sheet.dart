// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../plugins/plugin_widgets.dart' show PluginSwitchRow;
import '../plugins/time_bar.dart';
import '../theme.dart';
import '../tides/tide_prefs.dart';
import '../tides/tides_layer_switch.dart';
import '../downloads/pack_credit.dart';
import '../widgets/app_text.dart';
import '../widgets/clear_dialog.dart';
import '../widgets/dhruva_sheet.dart';
import 'group_button.dart';

/// The one sheet for what the chart shows, opened from the group button:
/// the groups, the layers (tides) and the charts here, one row per chart
/// folder (a [ChartsPanel]). Pops with the chosen group's id,
/// [allChartsChoice], or null. [centre], [bounds] and [zoom] are the map
/// view when it opened; "Charts here" is read for that view only. With [getCharts], "All charts" says "No charts
/// here" with a "Get charts" button when no chart covers the view; it pops
/// [getChartsChoice].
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
      onGroup: (id) => Navigator.of(sheet).pop(id ?? allChartsChoice),
      onGetCharts: getCharts
          ? () => Navigator.of(sheet).pop(getChartsChoice)
          : null,
    ),
  );
}

/// What the chart shows, as one panel: the groups, the layers (tides) and
/// the charts here, one row per chart folder. It sits in the Charts sheet
/// (narrow) or in the sidebar (wide). A tap on a group calls [onGroup]
/// (null is "All charts") and moves the tick; the host decides whether the
/// panel then closes. "Charts here" is read for the [camera]'s view, and
/// again once the camera has been still for 300 ms. With [onGetCharts],
/// "All charts" says "No charts here" with a "Get charts" button when no
/// chart covers the view. Chart and folder switches and folder names are
/// saved.
class ChartsPanel extends StatefulWidget {
  const ChartsPanel({
    super.key,
    required this.api,
    required this.active,
    required this.camera,
    required this.tidePrefs,
    required this.onGroup,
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

  /// The plugin layers (rows under Layers) and the names of their plugins.
  List<PluginLayerInfoDto> _pluginLayers = const [];
  Map<String, String> _pluginNames = const {};
  int _pluginGen = 0;

  /// The plugins with something on the chart, each with its one switch:
  /// id, name and whether it is on.
  List<(String, String, bool)> _switches = const [];

  /// The folder whose charts are shown, or null for the folder list.
  String? _folder;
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
      if (e.kind == EngineEventKind.chartsChanged && mounted) {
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

  /// Both lists as the engine has them now, for the chart's view now.
  Future<void> _loadCredits() async {
    try {
      final list = PackCredits.listOf(await widget.api.installedPacks());
      if (mounted) setState(() => _credits = list);
    } on BridgeError catch (e) {
      debugPrint('Could not read the chart credits: $e');
    }
  }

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
      _covers.clear();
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
        _pluginLayers = layers;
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
    final newName = await showClearDialog<String>(
      context: context,
      builder: (context) => _RenameDialog(name: name),
    );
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
        icon: Icon(
          lockedOn
              ? Icons.lock
              : on
              ? Icons.visibility
              : Icons.visibility_off,
        ),
        onPressed: switchable.isEmpty || lockedOn
            ? null
            : () => _toggleFolder(folder, !on),
      ),
      title: Text(charts.first.folderName),
      subtitle: Text(
        '$n ${n == 1 ? 'chart' : 'charts'} · 1:$scale'
        '${on ? '' : ' · hidden'}'
        '${lockedOn ? (n == 1 ? ' · only chart here' : ' · only charts here') : ''}',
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

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final linux = defaultTargetPlatform == TargetPlatform.linux;
    final rows = <Widget Function(BuildContext)>[];

    Widget heading(String text) => Padding(
      padding: EdgeInsets.fromLTRB(sizes.gap, sizes.gap, sizes.gap, 0),
      child: Text(text, style: theme.textTheme.titleSmall),
    );

    // The row's place in the group list is fixed here, not when the lazy
    // list builds the row, so scrolling cannot change the key hints.
    Widget groupItem(String? id, String name, int n) {
      final current = id == _active;
      final key = id ?? 'all';
      final here = _covered(id);
      final grey = here ? null : theme.disabledColor;
      return ListTile(
        key: Key('groupChoice_$key'),
        minTileHeight: sizes.sheetRow,
        selected: current,
        leading: linux && n < 10
            ? Text('$n', key: Key('groupKeyHint_$n'))
            : null,
        title: Text(name, style: grey == null ? null : TextStyle(color: grey)),
        subtitle: here
            ? null
            : id == null && widget.onGetCharts != null
            // Nothing at all covers this view: offer to get charts.
            ? Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text('No charts here', style: TextStyle(color: grey)),
                  TextButton(
                    key: const Key('getCharts_all'),
                    style: TextButton.styleFrom(
                      minimumSize: Size(sizes.tapFloor, sizes.tapFloor),
                      padding: EdgeInsets.symmetric(horizontal: sizes.gapSmall),
                    ),
                    onPressed: widget.onGetCharts,
                    child: const Text('Get charts'),
                  ),
                ],
              )
            : Text('No charts here', style: TextStyle(color: grey)),
        trailing: current
            ? Icon(Icons.check, key: Key('groupCurrent_$key'))
            : null,
        onTap: () {
          setState(() => _active = id);
          widget.onGroup(id);
        },
      );
    }

    var index = 0;
    rows.add((_) => groupItem(null, allChartsName, 0));
    for (final g in _groups) {
      final n = ++index;
      rows.add((_) => groupItem(g.id, g.name, n));
    }
    if (_auto.isNotEmpty) {
      rows.add((_) => heading('From chart folders'));
      for (final g in _auto) {
        final n = ++index;
        rows.add((_) => groupItem(g.id, g.name, n));
      }
    }
    rows.add((_) => heading('Layers'));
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
            title: name,
            value: on,
            onChanged: (on) => _setPluginShown(id, on),
          ),
        ),
      );
    }
    for (final l in _pluginLayers) {
      rows.add(
        (_) => _PluginLayerRow(
          key: Key('pluginLayerRow_${l.plugin}_${l.layer}'),
          layer: l,
          pluginName: _pluginNames[l.plugin],
          onChanged: (on, opacity) => _setPluginLayer(l, on, opacity),
        ),
      );
    }
    rows.add((_) => heading('Charts here'));
    // The engine sends the charts in draw order, top first; the map keeps
    // that order.
    final folders = <String, List<ChartHereDto>>{};
    for (final c in _here) {
      folders.putIfAbsent(c.folder, () => []).add(c);
    }
    final open = _folder == null ? null : folders[_folder];
    final here = folders.entries.toList();
    if (open != null) rows.addAll(_folderRows(open));
    final order = [for (final e in here) e.key];
    final credits = <Widget>[
      if (_credits.isNotEmpty) ...[
        heading('Chart credits'),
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
    return SafeArea(
      child: ListTileTheme(
        data: ListTileThemeData(minTileHeight: sizes.sheetRow),
        // One scroll area: the groups and layers, then the folder rows.
        child: CustomScrollView(
          key: const Key('groupSheet'),
          shrinkWrap: true,
          slivers: [
            SliverList.builder(
              itemCount: rows.length,
              itemBuilder: (context, i) => rows[i](context),
            ),
            if (open == null)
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
            SliverList.list(children: credits),
          ],
        ),
      ),
    );
  }
}

/// A row under Layers for a plugin layer: a switch with the layer's name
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

/// Asks for a folder's new name; pops with it, or null.
class _RenameDialog extends StatefulWidget {
  const _RenameDialog({required this.name});

  final String name;

  @override
  State<_RenameDialog> createState() => _RenameDialogState();
}

class _RenameDialogState extends State<_RenameDialog> {
  late final _controller = TextEditingController(text: widget.name);

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final style = TextButton.styleFrom(
      minimumSize: Size(sizes.buttonMinWidth, sizes.button),
    );
    return AlertDialog(
      scrollable: true,
      title: const Text('Rename folder'),
      content: TextField(
        key: const Key('folderNameField'),
        controller: _controller,
        autofocus: true,
        decoration: const InputDecoration(labelText: 'Name'),
        onSubmitted: (v) => Navigator.of(context).pop(v),
      ),
      actions: [
        TextButton(
          style: style,
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Cancel'),
        ),
        TextButton(
          key: const Key('folderNameSave'),
          style: style,
          onPressed: () => Navigator.of(context).pop(_controller.text),
          child: const Text('Save'),
        ),
      ],
    );
  }
}
