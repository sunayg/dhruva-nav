// SPDX-License-Identifier: GPL-3.0-or-later

/// The Get charts map: the built-in base map (drawn by the engine, no
/// network tiles) with an outline for every pack that has a box. The cross
/// in the middle picks the packs listed below.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../map/engine_tile_provider.dart';
import '../map/tile_updates.dart';
import '../theme.dart';
import 'downloads_controller.dart';

class PackMap extends StatefulWidget {
  const PackMap({
    super.key,
    required this.api,
    required this.mode,
    required this.regions,
    required this.selectedKey,
    required this.initialCentre,
    required this.onCentre,
    required this.onTapRegions,
    this.controller,
  });

  final EngineApi api;
  final ValueListenable<ColourModeDto> mode;
  final List<ChartRegion> regions;

  /// The region drawn thick: the smallest one under the cross.
  final String? selectedKey;
  final LatLng initialCentre;
  final ValueChanged<LatLng> onCentre;

  /// A tap on the map: the regions under it, smallest first.
  final ValueChanged<List<ChartRegion>> onTapRegions;
  final MapController? controller;

  @override
  State<PackMap> createState() => _PackMapState();
}

class _PackMapState extends State<PackMap> {
  late final MapController _map = widget.controller ?? MapController();
  late final EngineTileProvider _tiles = EngineTileProvider(
    widget.api,
    () => widget.mode.value,
    () => _generation,
  );

  /// Changes whenever the chart set does (a finer base map may have been
  /// downloaded); part of each tile's key, so old tiles are not reused.
  int _generation = 0;
  StreamSubscription<EngineEventDto>? _sub;

  @override
  void initState() {
    super.initState();
    _sub = widget.api.events().listen((e) {
      if (e.kind == EngineEventKind.chartsChanged && mounted) {
        setState(() => _generation++);
      }
    }, onError: (Object _) {});
  }

  @override
  void dispose() {
    unawaited(_sub?.cancel());
    if (widget.controller == null) _map.dispose();
    super.dispose();
  }

  /// Outlines: a closed box for each region; a box across 180° as two
  /// open paths that meet at the date line, plus a see-through, labelled
  /// half so the name shows.
  (List<Polygon>, List<Polyline>) _outlines(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final colours = theme.extension<DhruvaColors>();
    final plain = theme.colorScheme.primary;
    final chosen = colours?.boat ?? plain;
    const clear = Color(0x00000000);
    final text = theme.textTheme.bodyMedium ?? const TextStyle();
    final polygons = <Polygon>[];
    final lines = <Polyline>[];
    // The selected one last, so it is drawn on top.
    final regions = [
      ...widget.regions.where((r) => r.key != widget.selectedKey),
      ...widget.regions.where((r) => r.key == widget.selectedKey),
    ];
    for (final r in regions) {
      final box = r.bbox;
      if (box == null) continue;
      final selected = r.key == widget.selectedKey;
      final colour = selected ? chosen : plain;
      final width = selected ? sizes.packOutlineSelected : sizes.packOutline;
      if (box.westDeg > box.eastDeg) {
        final parts = crossingParts(box);
        for (final part in parts) {
          lines.add(Polyline(points: part, color: colour, strokeWidth: width));
        }
        polygons.add(
          Polygon(
            points: [...parts[0], LatLng(box.northDeg, 180)],
            color: clear,
            borderStrokeWidth: 0,
            label: r.title,
            labelStyle: text.copyWith(color: colour),
          ),
        );
      } else {
        polygons.add(
          Polygon(
            points: outlineOf(box),
            color: clear,
            borderColor: colour,
            borderStrokeWidth: width,
            label: r.title,
            labelStyle: text.copyWith(color: colour),
          ),
        );
      }
    }
    return (polygons, lines);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final outlines = _outlines(context);
    return ValueListenableBuilder<ColourModeDto>(
      valueListenable: widget.mode,
      builder: (context, mode, _) => Stack(
        children: [
          FlutterMap(
            mapController: _map,
            options: MapOptions(
              initialCenter: widget.initialCentre,
              initialZoom: 3,
              minZoom: 1,
              maxZoom: 9,
              backgroundColor: theme.scaffoldBackgroundColor,
              interactionOptions: const InteractionOptions(
                flags: InteractiveFlag.all & ~InteractiveFlag.rotate,
              ),
              onPositionChanged: (camera, _) => widget.onCentre(camera.center),
              onTap: (_, at) =>
                  widget.onTapRegions(regionsAt(widget.regions, at)),
            ),
            children: [
              TileLayer(
                key: ValueKey((mode, _generation)),
                tileProvider: _tiles,
                maxNativeZoom: 9,
                tileDisplay: const TileDisplay.instantaneous(),
                tileUpdateTransformer: afterFrameTileUpdates,
              ),
              PolygonLayer(
                key: const Key('packOutlines'),
                polygons: outlines.$1,
              ),
              PolylineLayer(
                key: const Key('packCrossingOutlines'),
                polylines: outlines.$2,
              ),
            ],
          ),
          IgnorePointer(
            child: Center(
              child: Icon(
                Icons.add,
                key: const Key('packCross'),
                size: DhruvaSizes.of(context).icon,
                color: theme.colorScheme.primary,
              ),
            ),
          ),
        ],
      ),
    );
  }
}
