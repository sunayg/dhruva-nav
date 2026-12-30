// SPDX-License-Identifier: GPL-3.0-or-later

/// A two-finger slide up or down on a trackpad zooms the map round the
/// pointer, as on web maps; a pinch zooms too. flutter_map would pan on a
/// slide and has no option to change that. Mouse and touch are left to it.
library;

import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';

/// The slide that makes one zoom level: about flutter_map's own rate for a
/// trackpad scroll (139).
const double _pixelsPerZoom = 140;

class TrackpadZoom extends StatelessWidget {
  const TrackpadZoom({
    super.key,
    required this.map,
    required this.minZoom,
    required this.maxZoom,
    required this.onZoom,
    required this.child,
  });

  final MapController map;
  final double minZoom;
  final double maxZoom;

  /// Moves [map] there.
  final void Function(LatLng center, double zoom) onZoom;
  final Widget child;

  /// [by] zoom levels, keeping what is at [at] under the pointer.
  void _zoom(Offset at, double by) {
    final camera = map.camera;
    final zoom = (camera.zoom + by).clamp(minZoom, maxZoom);
    if (zoom == camera.zoom) return;
    onZoom(camera.focusedZoomCenter(at, zoom), zoom);
  }

  @override
  Widget build(BuildContext context) => RawGestureDetector(
    excludeFromSemantics: true,
    gestures: {
      _TrackpadRecognizer:
          GestureRecognizerFactoryWithHandlers<_TrackpadRecognizer>(
            _TrackpadRecognizer.new,
            (r) => r.onZoom = _zoom,
          ),
    },
    child: child,
  );
}

/// Takes every trackpad slide and pinch at once, before the map and the
/// points on it can; never a touch or a click.
class _TrackpadRecognizer extends OneSequenceGestureRecognizer {
  void Function(Offset at, double by)? onZoom;

  double _scale = 1;

  /// Fingers never pinch without drifting: once the scale has moved, the
  /// rest of the gesture is a pinch and its slide counts for nothing.
  bool _pinch = false;

  @override
  bool isPointerAllowed(PointerDownEvent event) => false;

  @override
  void addAllowedPointerPanZoom(PointerPanZoomStartEvent event) {
    _scale = 1;
    _pinch = false;
    startTrackingPointer(event.pointer, event.transform);
    resolve(GestureDisposition.accepted);
  }

  @override
  void handleEvent(PointerEvent event) {
    if (event is PointerPanZoomUpdateEvent) {
      if (event.scale <= 0) return;
      _pinch = _pinch || (event.scale - 1).abs() > 0.01;
      final by = _pinch
          ? math.log(event.scale / _scale) / math.ln2
          : event.localPanDelta.dy / _pixelsPerZoom;
      _scale = event.scale;
      onZoom?.call(event.localPosition, by.clamp(-1.0, 1.0));
    } else if (event is PointerPanZoomEndEvent || event is PointerCancelEvent) {
      stopTrackingPointer(event.pointer);
    }
  }

  @override
  void rejectGesture(int pointer) => stopTrackingPointer(pointer);

  @override
  void didStopTrackingLastPointer(int pointer) {}

  @override
  String get debugDescription => 'trackpad zoom';
}
