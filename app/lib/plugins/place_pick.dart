// SPDX-License-Identifier: GPL-3.0-or-later

/// Picking a place on the chart for a plugin's position field: one tap takes
/// a mark near it, with its name, or else the point itself. The chart screen
/// runs the mode; this file holds what does not need it.
library;

import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/quiet_row.dart';
import 'area_pick.dart' show wrapLon;

/// The place a person picked. [name] is the mark's, when they tapped one.
typedef PickedPlaceResult = ({LatLonDto at, String? name});

/// Asks for a place for the position field [node]; null when cancelled.
typedef PickPlace = Future<PickedPlaceResult?> Function(String node);

/// The longest place name the engine takes.
const maxPlaceName = 200;

/// A mark's name as the place's: none when empty, cut to what the engine
/// takes.
String? placeName(String name) {
  if (name.isEmpty) return null;
  final runes = name.runes;
  return runes.length <= maxPlaceName
      ? name
      : String.fromCharCodes(runes.take(maxPlaceName));
}

/// The place at the tapped point [at]: the nearest mark within [radius]
/// pixels, else the point. Marks that cannot be read never stop a pick.
Future<PickedPlaceResult> placeAtTap(
  EngineApi api,
  MapCamera camera,
  LatLng at, {
  required double radius,
  required double cellPx,
}) async {
  final PickedPlaceResult point = (
    at: LatLonDto(
      lat: at.latitude.clamp(-90.0, 90.0),
      lon: wrapLon(at.longitude),
    ),
    name: null,
  );
  final best = await markAtTap(api, camera, at, radius: radius, cellPx: cellPx);
  if (best == null) return point;
  return (at: best.pos, name: placeName(best.name));
}

/// The nearest mark within [radius] pixels of [at]; none if the marks cannot
/// be read.
Future<WaypointDto?> markAtTap(
  EngineApi api,
  MapCamera camera,
  LatLng at, {
  required double radius,
  required double cellPx,
}) async {
  final tap = camera.latLngToScreenOffset(at);
  final nw = camera.screenOffsetToLatLng(tap - Offset(radius, radius));
  final se = camera.screenOffsetToLatLng(tap + Offset(radius, radius));
  final List<MarkItemDto> items;
  try {
    items = (await api.marksInView(
      se.latitude,
      wrapLon(nw.longitude),
      nw.latitude,
      wrapLon(se.longitude),
      camera.zoom,
      cellPx,
    )).items;
  } catch (e) {
    debugPrint('Could not read the marks for a pick: $e');
    return null;
  }
  WaypointDto? best;
  var bestPx = radius;
  for (final item in items) {
    final m = item.mark;
    if (m == null) continue;
    // The copy of the world the tap was on.
    final lon =
        m.pos.lon + 360 * ((at.longitude - m.pos.lon) / 360).roundToDouble();
    final px =
        (camera.latLngToScreenOffset(LatLng(m.pos.lat, lon)) - tap).distance;
    if (px <= bestPx) {
      best = m;
      bestPx = px;
    }
  }
  return best;
}

/// The bar at the bottom while a place is picked.
class PlacePickBar extends StatelessWidget {
  const PlacePickBar({
    super.key,
    required this.onCancel,
    this.label = '',
    this.click = false,
    this.onMarks,
  });

  final VoidCallback onCancel;

  /// The field's own label, so the bar says which place is picked.
  final String label;

  /// Opens the list of saved marks; null: no button.
  final VoidCallback? onMarks;

  /// "click" (with a pointer) rather than "tap".
  final bool click;

  String get _words {
    final how = click ? 'click' : 'tap';
    return label.isEmpty
        ? '${how[0].toUpperCase()}${how.substring(1)} the chart or a mark'
        : '$label: $how the chart or a mark';
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final size = Size(sizes.buttonMinWidth, sizes.button);
    final cancel = OutlinedButton(
      key: const Key('placePickCancel'),
      style: OutlinedButton.styleFrom(minimumSize: size),
      onPressed: onCancel,
      child: const Text('Cancel'),
    );
    final marks = onMarks == null
        ? null
        : MainButton(
            key: const Key('placePickMarks'),
            minimumSize: size,
            onPressed: onMarks,
            label: const Text('Marks'),
          );
    final words = Padding(
      padding: EdgeInsets.symmetric(horizontal: sizes.gapSmall),
      child: Text(
        _words,
        textAlign: TextAlign.center,
        style: theme.textTheme.titleMedium,
      ),
    );
    return Material(
      key: const Key('placePickBar'),
      color: theme.scaffoldBackgroundColor,
      child: SafeArea(
        top: false,
        child: Padding(
          padding: EdgeInsets.all(sizes.gap),
          child: LayoutBuilder(
            builder: (context, box) {
              // No room for the words between two buttons, or beside one
              // when the text is large: over them.
              final scaler = MediaQuery.textScalerOf(context);
              final stacked =
                  box.maxWidth < scaler.scale(sizes.panelWidth) &&
                  (marks != null || scaler.scale(1) > largeTextScale);
              if (!stacked) {
                return Row(
                  children: [
                    cancel,
                    Expanded(child: words),
                    ?marks,
                  ],
                );
              }
              return Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  words,
                  SizedBox(height: sizes.gapSmall),
                  Row(
                    children: [
                      cancel,
                      if (marks != null) ...[
                        SizedBox(width: sizes.gap),
                        Expanded(child: marks),
                      ],
                    ],
                  ),
                ],
              );
            },
          ),
        ),
      ),
    );
  }
}
