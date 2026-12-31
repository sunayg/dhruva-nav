// SPDX-License-Identifier: GPL-3.0-or-later

/// The plugin chart layers: each layer that is on is a [VectorChartLayer]
/// whose tiles come from the engine's plugin tile pool and whose colours are
/// the plugin palette. Tiles are kept per plugin, layer and data version.
/// New data (a plugin may replace a layer once a second) keeps the tiles of
/// the data before, each until its new tile arrives, so the layer does not
/// blink. The engine bakes the layer's opacity and the Night fill cap into
/// the draw list, so a change of opacity or colour mode keeps no tile, and
/// nothing is dimmed twice here. Drawn above the charts and packs and below
/// the track.
///
/// A time-based layer is drawn the same way: the engine draws only the
/// features whose time holds now, and says which set that is
/// ([PluginLayerInfoDto.timeState]). The widget asks again once a minute,
/// only while a layer that is on is time-based, and asks that layer's tiles
/// again only when the set changed (the old set stays drawn meanwhile).
/// Nothing runs for plain layers.
///
/// With a [PluginLayers.chartTime] the layers follow the chart time (the
/// time bar): when it moves, the layers are read again, and a time-based
/// layer's tiles are asked for again when its set changed (the engine draws
/// a time-based layer for the chart time and counts the set from it).
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../engine/engine_api.dart';
import '../map/vector/danger_marks.dart';
import '../map/vector/vector_layer.dart';
import 'field_layer.dart' show fieldOutlineColour;

class PluginLayers extends StatefulWidget {
  const PluginLayers({
    super.key,
    required this.api,
    required this.mode,
    this.chartTime,
    this.dangerMarks,
  });

  /// Where the chart marks dangers: filled areas leave them clear.
  final DangerMarks? dangerMarks;

  final EngineApi api;
  final ColourModeDto mode;

  /// Told when the chart time moves; null: the layers stay at now.
  final Listenable? chartTime;

  /// The clock the minute timer reads (a test sets it).
  @visibleForTesting
  static DateTime Function() now = DateTime.now;

  @override
  State<PluginLayers> createState() => _PluginLayersState();
}

class _PluginLayersState extends State<PluginLayers> {
  List<PluginLayerInfoDto> _layers = const [];

  /// Fires at the start of the next minute while a layer that is on is
  /// time-based; none otherwise.
  Timer? _minute;

  /// Raised by each change event of a layer; part of its tiles' key.
  final _versions = <(String, String), int>{};
  StreamSubscription<EngineEventDto>? _sub;
  int _loadGen = 0;

  @override
  void initState() {
    super.initState();
    // Told before any tile is asked, so the engine draws for this mode.
    _tellMode();
    _sub = widget.api.events().listen(_onEvent);
    widget.chartTime?.addListener(_timeMoved);
    _load();
  }

  /// The chart time moved: read the layers again (only a time-based layer
  /// that is on can have changed).
  void _timeMoved() {
    if (mounted && _layers.any((l) => l.on_ && l.timed)) _load();
  }

  @override
  void didUpdateWidget(PluginLayers old) {
    super.didUpdateWidget(old);
    if (old.mode != widget.mode || !identical(old.api, widget.api)) {
      _tellMode();
    }
    if (old.chartTime != widget.chartTime) {
      old.chartTime?.removeListener(_timeMoved);
      widget.chartTime?.addListener(_timeMoved);
    }
    if (!identical(old.api, widget.api)) {
      _sub?.cancel();
      _sub = widget.api.events().listen(_onEvent);
      _load();
    }
  }

  @override
  void dispose() {
    _sub?.cancel();
    _minute?.cancel();
    widget.chartTime?.removeListener(_timeMoved);
    super.dispose();
  }

  /// Keeps the minute timer for as long as a layer that is on is time-based.
  void _syncMinute() {
    final timed = _layers.any((l) => l.on_ && l.timed);
    if (!timed) {
      _minute?.cancel();
      _minute = null;
      return;
    }
    if (_minute != null) return;
    // To the start of the next minute (and a moment past it, so the engine
    // is already in it).
    final ms = PluginLayers.now().millisecondsSinceEpoch;
    final wait = 60000 - ms % 60000 + 20;
    _minute = Timer(Duration(milliseconds: wait), () {
      _minute = null;
      if (mounted) _load();
    });
  }

  void _tellMode() {
    try {
      widget.api.pluginSetColourMode(widget.mode);
    } catch (e) {
      debugPrint('Could not tell the plugins the colour mode: $e');
    }
  }

  void _onEvent(EngineEventDto e) {
    if (e.kind != EngineEventKind.plugins || !mounted) return;
    final p = e.plugin;
    if (p == null) return;
    switch (p.kind) {
      case PluginEventKind.layerChanged:
        final plugin = p.plugin, layer = p.layer;
        if (plugin != null && layer != null) {
          final k = (plugin, layer);
          _versions[k] = (_versions[k] ?? 0) + 1;
        }
        _load();
      case PluginEventKind.stateChanged || PluginEventKind.hostRestarted:
        _load();
      default:
        break;
    }
  }

  Future<void> _load() async {
    final gen = ++_loadGen;
    try {
      final list = await widget.api.pluginLayers();
      if (!mounted || gen != _loadGen) return;
      setState(() => _layers = list);
      _syncMinute();
    } catch (e) {
      // Keep what is shown; the chart is unaffected. A timed layer must
      // still look again next minute, or it would stay stale until the next
      // plugin event.
      debugPrint('Could not read the plugin layers: $e');
      if (mounted && gen == _loadGen) _syncMinute();
    }
  }

  @override
  Widget build(BuildContext context) {
    final on = [
      for (final l in _layers)
        if (l.on_) l,
    ];
    if (on.isEmpty) return const SizedBox.shrink();
    return Stack(
      fit: StackFit.expand,
      children: [
        for (final l in on)
          PluginLayer(
            key: ValueKey((l.plugin, l.layer)),
            api: widget.api,
            plugin: l.plugin,
            layer: l.layer,
            mode: widget.mode,
            opacity: l.opacity,
            version: _versions[(l.plugin, l.layer)] ?? 0,
            timeState: l.timeState,
            keepClear: widget.dangerMarks,
          ),
      ],
    );
  }
}

/// One plugin layer.
class PluginLayer extends StatelessWidget {
  const PluginLayer({
    super.key,
    required this.api,
    required this.plugin,
    required this.layer,
    required this.mode,
    required this.opacity,
    required this.version,
    this.timeState = 0,
    this.keepClear,
  });

  /// The layer's filled areas are cut out here.
  final DangerMarks? keepClear;

  final EngineApi api;
  final String plugin;
  final String layer;
  final ColourModeDto mode;

  /// 0.1 to 1: the engine applies it when it draws.
  final double opacity;

  /// Raised when the plugin changed the layer's data.
  final int version;

  /// Which set of features a time-based layer shows now (the engine's
  /// number; 0 for a plain layer). A new one asks for fresh tiles.
  final int timeState;

  /// How long to wait before each new try when the engine says its plugin
  /// tile pool is busy. After the last the tile is left for the layer to ask
  /// again later; it is never kept as empty.
  static const defaultBackoff = [
    Duration(milliseconds: 100),
    Duration(milliseconds: 300),
    Duration(seconds: 1),
  ];

  @visibleForTesting
  static List<Duration> backoff = defaultBackoff;

  static bool _isBusy(Object e) =>
      e is BridgeError &&
      e.kind == BridgeErrorKind.invalidInput &&
      e.message.contains('busy');

  Future<Uint8List?> _tile(int z, int x, int y, double pxPerMm) async {
    final waits = backoff;
    for (var i = 0; ; i++) {
      try {
        return await api.pluginLayerTile(plugin, layer, z, x, y, pxPerMm);
      } catch (e) {
        if (!_isBusy(e)) rethrow;
        if (i >= waits.length) throw const TileBusy();
        await Future<void>.delayed(waits[i]);
      }
    }
  }

  /// The tiles' generation: data version and the time-based set shown. The
  /// tiles of the one before stay drawn until the new ones arrive.
  int get _generation => version * 1000003 + timeState;

  @override
  Widget build(BuildContext context) {
    return VectorChartLayer(
      // The engine draws opacity and colour mode into a tile: a new one
      // starts an empty layer, so no tile of the old one is left.
      key: ValueKey(((opacity * 100).round(), mode)),
      api: api,
      mode: mode,
      generation: _generation,
      tileSource: _tile,
      colourSource: (m) => api.fieldPalette(m),
      // On small labels, so places and names read on any chart.
      textOutline: fieldOutlineColour,
      textPlates: true,
      inFlight: 2,
      keepClear: keepClear,
      keepStale: true,
    );
  }
}
