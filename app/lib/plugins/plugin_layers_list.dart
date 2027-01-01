// SPDX-License-Identifier: GPL-3.0-or-later

/// What a person sets about one plugin's drawing on the chart: "Show on the
/// chart", then its layers, folded under "Layers", each with on/off and
/// opacity. It shows at the top of the plugin's own screen; a plugin with no
/// Menu panel has no screen, so it shows on its page under Plugins.
library;

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import 'plugin_widgets.dart';

class PluginChartControls extends StatefulWidget {
  const PluginChartControls({
    super.key,
    required this.api,
    required this.plugin,
  });

  final EngineApi api;
  final String plugin;

  @override
  State<PluginChartControls> createState() => _PluginChartControlsState();
}

class _PluginChartControlsState extends State<PluginChartControls> {
  StreamSubscription<EngineEventDto>? _sub;
  List<PluginLayerInfoDto> _layers = const [];

  /// Fields, layers or chart buttons: what the switch is for.
  bool _draws = false;
  bool _open = false;
  String? _error;
  int _gen = 0;

  @override
  void initState() {
    super.initState();
    _sub = widget.api.events().listen((e) {
      final k = e.plugin?.kind;
      if (e.kind == EngineEventKind.plugins &&
          (k == PluginEventKind.layerChanged ||
              k == PluginEventKind.fieldsChanged ||
              k == PluginEventKind.chartButtonsChanged ||
              k == PluginEventKind.stateChanged)) {
        unawaited(_load());
      }
    });
    unawaited(_load());
  }

  @override
  void didUpdateWidget(PluginChartControls old) {
    super.didUpdateWidget(old);
    if (old.plugin != widget.plugin || !identical(old.api, widget.api)) {
      _layers = const [];
      _draws = false;
      _open = false;
      _error = null;
      unawaited(_load());
    }
  }

  @override
  void dispose() {
    _sub?.cancel();
    super.dispose();
  }

  /// An older read that finishes late is dropped.
  Future<void> _load() async {
    final gen = ++_gen;
    final plugin = widget.plugin;
    try {
      final api = widget.api;
      final layers = [
        for (final l in await api.pluginLayers())
          if (l.plugin == plugin) l,
      ];
      final draws =
          layers.isNotEmpty ||
          api.pluginChartButtons().any((b) => b.plugin == plugin) ||
          (await api.fieldLayers()).any((f) => f.plugin == plugin);
      if (!mounted || gen != _gen) return;
      setState(() {
        _layers = layers;
        _draws = draws;
      });
    } catch (e) {
      debugPrint('Could not read what the plugin shows: $e');
    }
  }

  /// Run an engine call; say why it was refused; read again.
  Future<void> _run(Future<void> Function() call) async {
    String? failed;
    try {
      await call();
    } on BridgeError catch (e) {
      failed = e.message;
    }
    if (!mounted) return;
    setState(() => _error = failed);
    await _load();
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    var shown = true;
    // One whose drawing goes with its panel has no switch.
    var goes = false;
    try {
      shown = widget.api.pluginShown(widget.plugin);
      goes = widget.api.pluginGoesWithPanel(widget.plugin);
    } catch (e) {
      debugPrint('Could not read the switch: $e');
    }
    // Off keeps the switch: it is how the plugin comes back.
    if (shown && !_draws) return const SizedBox.shrink();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (!goes)
          SwitchListTile(
            key: const Key('pluginPanelShown'),
            contentPadding: EdgeInsets.zero,
            minTileHeight: sizes.button,
            materialTapTargetSize: MaterialTapTargetSize.padded,
            title: const Text('Show on the chart'),
            value: shown,
            onChanged: (on) =>
                _run(() => widget.api.setPluginShown(widget.plugin, on)),
          ),
        if (_error != null)
          plainNotice(context, _error!, key: const Key('pluginShownError')),
        if (shown && _layers.isNotEmpty) ...[
          // They come last then, after the plugin's own rows.
          if (goes) const Divider(height: 1),
          ListTile(
            key: const Key('pluginLayers'),
            contentPadding: EdgeInsets.zero,
            minTileHeight: sizes.button,
            title: const Text('Layers'),
            trailing: Icon(_open ? Icons.expand_less : Icons.expand_more),
            onTap: () => setState(() => _open = !_open),
          ),
          if (_open)
            for (final l in _layers)
              _LayerRow(
                key: Key('pluginLayerRow_${l.plugin}_${l.layer}'),
                layer: l,
                detail: sizes.rowDetail(theme.textTheme),
                onChanged: (on, opacity) => _run(
                  () =>
                      widget.api.setPluginLayer(l.plugin, l.layer, on, opacity),
                ),
              ),
        ],
      ],
    );
  }
}

/// One layer: a switch with its name ("(stopped)" when its plugin was stopped
/// by a fault) and, when on, an opacity slider from 10% to 100%. Letting go
/// of the slider saves it.
class _LayerRow extends StatefulWidget {
  const _LayerRow({
    super.key,
    required this.layer,
    required this.detail,
    required this.onChanged,
  });

  final PluginLayerInfoDto layer;
  final TextStyle? detail;
  final void Function(bool on, double opacity) onChanged;

  @override
  State<_LayerRow> createState() => _LayerRowState();
}

class _LayerRowState extends State<_LayerRow> {
  double? _drag;

  @override
  void didUpdateWidget(_LayerRow old) {
    super.didUpdateWidget(old);
    if (old.layer.opacity != widget.layer.opacity) _drag = null;
  }

  @override
  Widget build(BuildContext context) {
    final l = widget.layer;
    final sizes = DhruvaSizes.of(context);
    final value = (_drag ?? l.opacity).clamp(0.1, 1.0).toDouble();
    final pct = (value * 100).round();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        PluginSwitchRow(
          switchKey: Key('pluginLayer_${l.plugin}_${l.layer}'),
          title: l.stopped ? '${l.name} (stopped)' : l.name,
          value: l.on_,
          onChanged: (on) => widget.onChanged(on, l.opacity),
        ),
        if (l.on_)
          ConstrainedBox(
            key: Key('pluginLayerOpacity_${l.plugin}_${l.layer}'),
            constraints: BoxConstraints(minHeight: sizes.sheetRow),
            // Under each other when large text leaves no room beside.
            child: Wrap(
              crossAxisAlignment: WrapCrossAlignment.center,
              alignment: WrapAlignment.spaceBetween,
              children: [
                Text('Opacity $pct%', style: widget.detail),
                Slider(
                  value: value,
                  min: 0.1,
                  max: 1.0,
                  divisions: 9,
                  label: '$pct%',
                  onChanged: (v) => setState(() => _drag = v),
                  onChangeEnd: (v) => widget.onChanged(true, v),
                ),
              ],
            ),
          ),
      ],
    );
  }
}
