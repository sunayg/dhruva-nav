// SPDX-License-Identifier: GPL-3.0-or-later

/// The map of Get charts and of a Download page: the built-in base map
/// (drawn by the engine, no network tiles) with pack outlines. In Get
/// charts what the map shows picks the packs listed below; a still map only
/// shows one pack's box.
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
import '../map/trackpad_zoom.dart';
import '../theme.dart';
import 'downloads_controller.dart';

class PackMap extends StatefulWidget {
  const PackMap({
    super.key,
    required this.api,
    required this.mode,
    required this.regions,
    this.view,
    this.onView,
    this.onTapRegions,
    this.controller,
    this.still,
  });

  final EngineApi api;
  final ValueListenable<ColourModeDto> mode;
  final List<ChartRegion> regions;

  /// What the map shows when it opens ([openingView]); a still map has
  /// [still] instead.
  final LatLngBounds? view;

  /// What the map shows now, told after the frame.
  final ValueChanged<LatLngBounds>? onView;

  /// A tap on the map: the regions under it, smallest first.
  final ValueChanged<List<ChartRegion>>? onTapRegions;
  final MapController? controller;

  /// A box to show whole, on a map that takes no touches.
  final PackBoxDto? still;

  /// What a map of [size] shows when it opens on [view] (the chart's view):
  /// its whole width (this map is much lower than a phone's chart, so
  /// fitting the height too would show far more sea than the chart did),
  /// zoom 9 at most. Without a usable view (none, or one across
  /// 180°), [centre] at zoom 6.
  static LatLngBounds openingView(
    LatLngBounds? view,
    LatLng centre,
    Size size,
  ) {
    final usable =
        view != null &&
        view.north > view.south &&
        view.longitudeWidth > 0 &&
        view.longitudeCenter - view.longitudeWidth / 2 >= -180 &&
        view.longitudeCenter + view.longitudeWidth / 2 <= 180;
    final (at, zoom) = usable ? _fitView(view, size) : (centre, 6.0);
    return MapCamera(
      crs: const Epsg3857(),
      center: at,
      zoom: zoom,
      rotation: 0,
      nonRotatedSize: size,
    ).visibleBounds;
  }

  static double _mercator(double lat) =>
      math.log(math.tan(math.pi / 4 + lat.clamp(-85, 85) * math.pi / 360));

  /// The centre and zoom that show a box whole in [size], filling [fill] of
  /// it at most. Worked out here because a box across 180° cannot be given
  /// to the map as bounds.
  static (LatLng, double) _fit({
    required double lonDeg,
    required double widthDeg,
    required double southDeg,
    required double northDeg,
    required Size size,
    required double minZoom,
    double fill = 1,
    bool byWidth = false,
  }) {
    final south = _mercator(southDeg);
    final north = _mercator(northDeg);
    final lat =
        (2 * math.atan(math.exp((south + north) / 2)) - math.pi / 2) *
        180 /
        math.pi;
    // The world is 256 px wide at zoom 0.
    final across = size.width * 360 / (256 * math.max(widthDeg, 1e-6));
    final up =
        size.height * 2 * math.pi / (256 * math.max(north - south, 1e-8));
    final zoom =
        math.log((byWidth ? across : math.min(across, up)) * fill) / math.ln2;
    return (LatLng(lat, lonDeg), zoom.clamp(minZoom, 9).toDouble());
  }

  static (LatLng, double) _fitView(LatLngBounds view, Size size) => _fit(
    lonDeg: view.longitudeCenter,
    widthDeg: view.longitudeWidth,
    southDeg: view.south,
    northDeg: view.north,
    size: size,
    minZoom: 1,
    byWidth: true,
  );

  /// The same for a pack's box, with a little left round it.
  static (LatLng, double) _fitBox(PackBoxDto box, Size size) {
    var width = box.eastDeg - box.westDeg;
    if (width < 0) width += 360;
    var lon = box.westDeg + width / 2;
    if (lon > 180) lon -= 360;
    return _fit(
      lonDeg: lon,
      widthDeg: math.max(width, 0.01),
      southDeg: box.southDeg,
      northDeg: box.northDeg,
      size: size,
      minZoom: 0,
      fill: 0.8,
    );
  }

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

  /// The camera to tell after this frame, and what was last told.
  MapCamera? _camera;
  Object? _told;

  /// The map moves while it builds, and many times a frame: tell once,
  /// after it.
  void _report(MapCamera camera) {
    if (widget.onView == null) return;
    final waiting = _camera != null;
    _camera = camera;
    if (waiting) return;
    WidgetsBinding.instance
      ..addPostFrameCallback((_) {
        final now = _camera!.visibleBounds;
        _camera = null;
        final key = (now, now.longitudeCenter, now.longitudeWidth);
        if (!mounted || key == _told) return;
        _told = key;
        widget.onView?.call(now);
      })
      ..ensureVisualUpdate();
  }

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
    final colour = theme.colorScheme.primary;
    final width = sizes.packOutline;
    const clear = Color(0x00000000);
    final text = theme.textTheme.bodyMedium ?? const TextStyle();
    final polygons = <Polygon>[];
    final lines = <Polyline>[];
    for (final r in widget.regions) {
      final box = r.bbox;
      if (box == null || r.isWorld) continue;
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
    final box = widget.still;
    return LayoutBuilder(
      builder: (context, constraints) {
        final size = constraints.biggest;
        if (box == null) {
          final (centre, zoom) = PackMap._fitView(widget.view!, size);
          return _build(context, centre, zoom);
        }
        final (centre, zoom) = PackMap._fitBox(box, size);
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
      builder: (context, mode, _) {
        final flutterMap = FlutterMap(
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
            onMapReady: () => _report(_map.camera),
            // Moves and size changes (a turned phone).
            onMapEvent: (e) => _report(e.camera),
            onTap: (_, at) => widget.onTapRegions?.call([
              for (final r in regionsAt(widget.regions, at))
                if (!r.isWorld) r,
            ]),
          ),
          children: [
            TileLayer(
              key: ValueKey((mode, _generation)),
              tileProvider: _tiles,
              maxNativeZoom: 9,
              tileDisplay: const TileDisplay.instantaneous(),
              tileUpdateTransformer: afterFrameTileUpdates,
            ),
            PolygonLayer(key: const Key('packOutlines'), polygons: outlines.$1),
            PolylineLayer(
              key: const Key('packCrossingOutlines'),
              polylines: outlines.$2,
            ),
          ],
        );
        if (still) return flutterMap;
        return TrackpadZoom(
          map: _map,
          minZoom: 1,
          maxZoom: 9,
          onZoom: _map.move,
          child: flutterMap,
        );
      },
    );
  }
}
