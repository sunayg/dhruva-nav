// SPDX-License-Identifier: GPL-3.0-or-later

/// The map of Get charts and of a Download page: the built-in base map
/// (drawn by the engine, no network tiles) with pack outlines. In Get
/// charts the cross in the middle picks the packs listed below; a still map
/// only shows one pack's box.
library;

import 'dart:async';
import 'dart:math' as math;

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
    this.onCentre,
    this.onTapRegions,
    this.controller,
    this.still,
  });

  final EngineApi api;
  final ValueListenable<ColourModeDto> mode;
  final List<ChartRegion> regions;

  /// The region drawn thick: the smallest one under the cross.
  final String? selectedKey;
  final LatLng initialCentre;
  final ValueChanged<LatLng>? onCentre;

  /// A tap on the map: the regions under it, smallest first.
  final ValueChanged<List<ChartRegion>>? onTapRegions;
  final MapController? controller;

  /// A box to show whole, on a map that takes no touches and has no cross.
  final PackBoxDto? still;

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

  /// The centre and zoom that show [box] whole in [size]. Worked out here
  /// because a box across 180° cannot be given to the map as bounds.
  static (LatLng, double) _fit(PackBoxDto box, Size size) {
    var width = box.eastDeg - box.westDeg;
    if (width < 0) width += 360;
    var lon = box.westDeg + width / 2;
    if (lon > 180) lon -= 360;
    double y(double lat) =>
        math.log(math.tan(math.pi / 4 + lat.clamp(-85, 85) * math.pi / 360));
    final south = y(box.southDeg);
    final north = y(box.northDeg);
    final lat =
        (2 * math.atan(math.exp((south + north) / 2)) - math.pi / 2) *
        180 /
        math.pi;
    // The world is 256 px wide at zoom 0; a little is left round the box.
    final across = size.width * 360 / (256 * math.max(width, 0.01));
    final up =
        size.height * 2 * math.pi / (256 * math.max(north - south, 0.001));
    final zoom = math.log(math.min(across, up) * 0.8) / math.ln2;
    return (LatLng(lat, lon), zoom.clamp(0, 9).toDouble());
  }

  @override
  Widget build(BuildContext context) {
    final box = widget.still;
    if (box == null) return _build(context, widget.initialCentre, 3);
    return LayoutBuilder(
      builder: (context, constraints) {
        final (centre, zoom) = _fit(box, constraints.biggest);
        return IgnorePointer(child: _build(context, centre, zoom));
      },
    );
  }

  Widget _build(BuildContext context, LatLng centre, double zoom) {
    final theme = Theme.of(context);
    final still = widget.still != null;
    final outlines = _outlines(context);
    return ValueListenableBuilder<ColourModeDto>(
      valueListenable: widget.mode,
      builder: (context, mode, _) => Stack(
        children: [
          FlutterMap(
            mapController: _map,
            options: MapOptions(
              initialCenter: centre,
              initialZoom: zoom,
              minZoom: still ? 0 : 1,
              maxZoom: 9,
              backgroundColor: theme.scaffoldBackgroundColor,
              interactionOptions: InteractionOptions(
                flags: still
                    ? InteractiveFlag.none
                    : InteractiveFlag.all & ~InteractiveFlag.rotate,
              ),
              onPositionChanged: (camera, _) =>
                  widget.onCentre?.call(camera.center),
              onTap: (_, at) =>
                  widget.onTapRegions?.call(regionsAt(widget.regions, at)),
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
          if (!still)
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
