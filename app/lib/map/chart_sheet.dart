// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../plugins/plugin_widgets.dart' show PluginSwitchRow;
import '../theme.dart';
import '../tides/tide_prefs.dart';
import '../tides/tides_layer_switch.dart';
import '../widgets/dhruva_sheet.dart';
import 'group_button.dart';

/// The one sheet for what the chart shows, opened from the group button:
/// the groups, the overlays and the charts here. Pops with the chosen
/// group's id, [allChartsChoice], or null. Chart switches in it last until
/// the app closes. [centre], [bounds] and [zoom] are the map view when it
/// opened; "Charts here" is read for that view only.
Future<String?> showChartSheet(
  BuildContext context, {
  required EngineApi api,
  required String? active,
  required LatLng centre,
  required LatLngBounds bounds,
  required int zoom,
  required TidePrefsController tidePrefs,
}) {
  return showDhruvaSheet<String>(
    bodyScrolls: true,
    context: context,
    isScrollControlled: true,
    constraints: BoxConstraints(
      maxHeight: MediaQuery.sizeOf(context).height * 0.5,
    ),
    builder: (sheet) => _ChartSheet(
      api: api,
      active: active,
      centre: centre,
      bounds: bounds,
      zoom: zoom,
      tidePrefs: tidePrefs,
    ),
  );
}

class _ChartSheet extends StatefulWidget {
  const _ChartSheet({
    required this.api,
    required this.active,
    required this.centre,
    required this.bounds,
    required this.zoom,
    required this.tidePrefs,
  });

  final EngineApi api;
  final String? active;
  final LatLng centre;
  final LatLngBounds bounds;
  final int zoom;
  final TidePrefsController tidePrefs;

  @override
  State<_ChartSheet> createState() => _ChartSheetState();
}

class _ChartSheetState extends State<_ChartSheet> {
  List<ChartGroupDto> _groups = const [];
  List<ChartGroupDto> _auto = const [];
  List<ChartHereDto> _here = const [];
  bool _anySwitched = false;

  /// The plugin layers (Overlays rows) and the names of their plugins.
  List<PluginLayerInfoDto> _pluginLayers = const [];
  Map<String, String> _pluginNames = const {};
  int _pluginGen = 0;
  final _covers = <String?, bool>{};
  late final StreamSubscription<EngineEventDto> _sub;

  @override
  void initState() {
    super.initState();
    _read();
    unawaited(_loadPlugins());
    _sub = widget.api.events().listen((e) {
      if (e.kind == EngineEventKind.chartsChanged && mounted) {
        setState(_read);
      }
      final k = e.plugin?.kind;
      if (e.kind == EngineEventKind.plugins &&
          mounted &&
          (k == PluginEventKind.layerChanged ||
              k == PluginEventKind.stateChanged)) {
        unawaited(_loadPlugins());
      }
    });
  }

  @override
  void dispose() {
    _sub.cancel();
    super.dispose();
  }

  /// Both lists as the engine has them now, for the view the sheet opened
  /// at.
  void _read() {
    final api = widget.api;
    try {
      _auto = api.listAutoChartGroups();
      _anySwitched = api.anyChartSwitched();
      final b = widget.bounds;
      _here = api.chartsHere(
        widget.centre.latitude,
        widget.centre.longitude,
        b.south,
        b.west,
        b.north,
        b.east,
        widget.zoom,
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
      if (!mounted || gen != _pluginGen) return;
      setState(() {
        _pluginLayers = layers;
        _pluginNames = {for (final i in infos) i.id: i.name};
      });
    } on BridgeError {
      // Keep what is shown.
    }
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
  /// data file, off the UI isolate. Until they arrive the sheet shows the
  /// previous list, and a group counts as covering.
  Future<void> _loadGroups() async {
    final gen = ++_loadGen;
    final api = widget.api;
    try {
      final groups = await api.listChartGroups();
      if (!mounted || gen != _loadGen) return;
      setState(() => _groups = groups);
      final ids = <String?>[null, for (final g in _groups) g.id];
      ids.addAll([for (final g in _auto) g.id]);
      final covers = await Future.wait([
        for (final id in ids)
          api
              .groupCovers(id, widget.centre.latitude, widget.centre.longitude)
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

  void _toggle(String path, bool on) {
    try {
      widget.api.setChartOn(
        path,
        on,
        widget.centre.latitude,
        widget.centre.longitude,
      );
    } on BridgeError {
      // Show what the engine has.
    }
    setState(_read);
  }

  void _allBack() {
    try {
      widget.api.switchAllBackOn();
    } on BridgeError {
      // Show what the engine has.
    }
    setState(_read);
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
    ChartHereStateDto.offThisSession => 'Switched off',
    ChartHereStateDto.hiddenInSettings => 'Hidden in Settings',
  };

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
      final current = id == widget.active;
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
            : Text('No charts here', style: TextStyle(color: grey)),
        trailing: current
            ? Icon(Icons.check, key: Key('groupCurrent_$key'))
            : null,
        onTap: () => Navigator.of(context).pop(id ?? allChartsChoice),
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
    rows.add((_) => heading('Overlays'));
    rows.add(
      (_) => ListTileTheme(
        data: ListTileThemeData(minTileHeight: sizes.sheetRow),
        child: TidesLayerSwitch(prefs: widget.tidePrefs),
      ),
    );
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
    if (_anySwitched) {
      rows.add(
        (_) => ListTile(
          key: const Key('switchAllBackOn'),
          minTileHeight: sizes.sheetRow,
          leading: const Icon(Icons.restart_alt),
          title: const Text('Switch all back on'),
          onTap: _allBack,
        ),
      );
    }
    for (final c in _here) {
      rows.add((_) {
        final state = _stateText(c.state);
        final hidden = c.state == ChartHereStateDto.hiddenInSettings;
        final subtitle =
            '${_kind(c.info.kind)} · 1:${c.info.scale}'
            '${state == null ? '' : ' · $state'}';
        if (hidden) {
          return ListTile(
            key: Key('chartRow_${c.info.path}'),
            minTileHeight: sizes.sheetRow,
            title: Text(c.info.name),
            subtitle: Text(subtitle),
          );
        }
        return SwitchListTile(
          key: Key('chartRow_${c.info.path}'),
          title: Text(c.info.name),
          subtitle: Text(subtitle),
          value: c.state != ChartHereStateDto.offThisSession,
          onChanged: c.state == ChartHereStateDto.onlyChartHere
              ? null
              : (on) => _toggle(c.info.path, on),
        );
      });
    }

    return SafeArea(
      child: ListTileTheme(
        data: ListTileThemeData(minTileHeight: sizes.sheetRow),
        child: ListView.builder(
          key: const Key('groupSheet'),
          shrinkWrap: true,
          itemCount: rows.length,
          itemBuilder: (context, i) => rows[i](context),
        ),
      ),
    );
  }
}

/// An Overlays row of a plugin layer: a switch with the layer's name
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
