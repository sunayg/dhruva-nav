// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/instrument_strip.dart';
import 'engine_tile_provider.dart';
import 'overlays.dart';

/// The main screen: a full-screen chart with the boat, big instrument
/// numbers along the bottom and a few large buttons. No menu bar, no
/// toolbar of small icons.
class ChartScreen extends StatefulWidget {
  const ChartScreen({
    super.key,
    required this.api,
    required this.mode,
    required this.onCycleMode,
    this.mapController,
  });

  final EngineApi api;
  final ColourModeDto mode;
  final VoidCallback onCycleMode;
  final MapController? mapController;

  /// Where the chart opens before any fix: Mumbai.
  static const home = LatLng(18.92, 72.83);
  static const homeZoom = 9.0;

  @override
  State<ChartScreen> createState() => _ChartScreenState();
}

class _ChartScreenState extends State<ChartScreen> {
  late final MapController _map = widget.mapController ?? MapController();
  late final EngineTileProvider _tiles = EngineTileProvider(
    widget.api,
    () => widget.mode,
    () => _chartsGeneration,
  );
  StreamSubscription<EngineEventDto>? _sub;
  bool _mapReady = false;

  /// Bumped when the chart set changes, to rebuild the tile layer.
  int _chartsGeneration = 0;

  PositionFixDto? _fix;
  FollowStatusDto? _follow;
  // Read now and kept current for the anchor alarm UI (Task 13).
  // ignore: unused_field
  AnchorStateDto? _anchor;

  /// While true the map keeps the boat in the centre. A pan by hand ends
  /// it; the centre button turns it back on.
  bool _following = true;

  @override
  void initState() {
    super.initState();
    // There is no initial event for the current state, so it is read
    // directly; events() then only brings changes. Subscribe FIRST, then
    // read: the bridge's events() registers the engine subscription
    // synchronously and buffers until listened to, so any change made
    // after that point arrives as an event, and anything earlier is in the
    // read. A change racing the read may arrive as an event too; events
    // come in order, so the newest state always wins. Task 13's anchor
    // alarm relies on this: no Anchor state change is ever missed.
    _sub = widget.api.events().listen(_onEvent);
    _readState();
    _applySystemUi();
  }

  void _readState() {
    _anchor = widget.api.anchorState();
    _fix = widget.api.lastFix();
    _follow = widget.api.followStatus();
  }

  @override
  void didUpdateWidget(ChartScreen old) {
    super.didUpdateWidget(old);
    if (old.mode != widget.mode) _applySystemUi();
  }

  @override
  void dispose() {
    _sub?.cancel();
    if (widget.mapController == null) _map.dispose();
    super.dispose();
  }

  void _applySystemUi() {
    // Night hides the status and navigation bars so nothing bright shows.
    SystemChrome.setEnabledSystemUIMode(
      widget.mode == ColourModeDto.night
          ? SystemUiMode.immersiveSticky
          : SystemUiMode.edgeToEdge,
    );
  }

  void _onEvent(EngineEventDto e) {
    if (!mounted) return;
    switch (e.kind) {
      case EngineEventKind.fix:
        final f = e.fix;
        if (f == null) return;
        setState(() => _fix = f);
        if (_following) _centreOn(f);
      case EngineEventKind.follow:
        setState(() => _follow = e.follow);
      case EngineEventKind.anchor:
        setState(() => _anchor = e.anchor);
      case EngineEventKind.chartsChanged:
        // The generation is part of every tile's image key, so the new
        // tile layer renders afresh instead of reusing old-chart images.
        setState(() => _chartsGeneration++);
    }
  }

  void _centreOn(PositionFixDto f) {
    if (!_mapReady) return;
    _map.move(toLatLng(f.pos), _map.camera.zoom);
  }

  void _onCentrePressed() {
    if (_following) {
      setState(() => _following = false);
      return;
    }
    setState(() => _following = true);
    final f = _fix;
    if (f != null) _centreOn(f);
  }

  void _onMapMoved(MapCamera camera, bool hasGesture) {
    if (hasGesture && _following) setState(() => _following = false);
  }

  void _openMenu() {
    showModalBottomSheet<void>(
      context: context,
      showDragHandle: true,
      builder: (sheet) => SafeArea(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            for (final (icon, name) in const [
              (Icons.route, 'Routes'),
              (Icons.timeline, 'Tracks'),
              (Icons.anchor, 'Anchor'),
              (Icons.settings, 'Settings'),
            ])
              ListTile(
                leading: Icon(icon),
                title: Text(name),
                onTap: () {
                  Navigator.of(sheet).pop();
                  ScaffoldMessenger.of(context).showSnackBar(
                    SnackBar(content: Text('$name: not available yet')),
                  );
                },
              ),
          ],
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final initial = _fix == null ? ChartScreen.home : toLatLng(_fix!.pos);
    return AnnotatedRegion<SystemUiOverlayStyle>(
      value: DhruvaTheme.overlay(widget.mode),
      child: Scaffold(
        backgroundColor: theme.scaffoldBackgroundColor,
        body: Column(
          children: [
            ValueListenableBuilder<bool>(
              valueListenable: widget.api.simulating,
              builder: (context, on, _) =>
                  on ? const SimulatorBanner() : const SizedBox.shrink(),
            ),
            Expanded(
              child: Stack(
                children: [
                  FlutterMap(
                    mapController: _map,
                    options: MapOptions(
                      initialCenter: initial,
                      initialZoom: ChartScreen.homeZoom,
                      minZoom: 2,
                      maxZoom: 20,
                      backgroundColor: theme.scaffoldBackgroundColor,
                      interactionOptions: const InteractionOptions(
                        flags: InteractiveFlag.all & ~InteractiveFlag.rotate,
                      ),
                      onMapReady: () => _mapReady = true,
                      onPositionChanged: _onMapMoved,
                    ),
                    children: [
                      TileLayer(
                        // A new layer per mode and chart set: no tile of the
                        // old mode or old charts stays on screen.
                        key: ValueKey((widget.mode, _chartsGeneration)),
                        tileProvider: _tiles,
                        maxNativeZoom: 20,
                        tileDisplay: const TileDisplay.instantaneous(),
                      ),
                      BoatLayer(fix: _fix),
                    ],
                  ),
                  Positioned(
                    right: 16,
                    bottom: 16,
                    child: SafeArea(
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          FloatingActionButton(
                            key: const Key('menuButton'),
                            heroTag: null,
                            tooltip: 'Menu',
                            onPressed: _openMenu,
                            child: const Icon(Icons.menu),
                          ),
                          const SizedBox(height: 16),
                          FloatingActionButton(
                            key: const Key('colourModeButton'),
                            heroTag: null,
                            tooltip: 'Colour: ${widget.mode.name}',
                            onPressed: widget.onCycleMode,
                            child: Icon(switch (widget.mode) {
                              ColourModeDto.day => Icons.light_mode,
                              ColourModeDto.dusk => Icons.wb_twilight,
                              ColourModeDto.night => Icons.dark_mode,
                            }),
                          ),
                          const SizedBox(height: 16),
                          FloatingActionButton(
                            key: const Key('centreButton'),
                            heroTag: null,
                            tooltip: _following
                                ? 'Following boat'
                                : 'Centre on boat',
                            onPressed: _onCentrePressed,
                            child: Icon(
                              _following
                                  ? Icons.my_location
                                  : Icons.location_searching,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
                ],
              ),
            ),
            InstrumentStrip(fix: _fix, follow: _follow),
          ],
        ),
      ),
    );
  }
}

/// Shown at the top of the chart whenever the simulator is on, so a
/// simulated position is never taken for a real one.
class SimulatorBanner extends StatelessWidget {
  const SimulatorBanner({super.key});

  static const text = 'SIMULATOR — not real GPS';

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    return Material(
      color: colors.bannerBackground,
      child: SafeArea(
        bottom: false,
        child: Container(
          width: double.infinity,
          padding: const EdgeInsets.symmetric(vertical: 8, horizontal: 12),
          decoration: BoxDecoration(
            border: Border(
              bottom: BorderSide(color: colors.bannerText, width: 3),
            ),
          ),
          child: Text(
            text,
            textAlign: TextAlign.center,
            style: TextStyle(
              color: colors.bannerText,
              fontSize: 24,
              fontWeight: FontWeight.w900,
              letterSpacing: 1,
            ),
          ),
        ),
      ),
    );
  }
}
