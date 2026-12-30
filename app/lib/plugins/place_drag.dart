// SPDX-License-Identifier: GPL-3.0-or-later

/// Places of plugin panels that can be dragged on the chart (hint `chart` on
/// a position). The plugin's own mark is what is seen: a handle lies over
/// it, unseen at rest. A tap or a pinch starting on a handle is the chart's.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../map/tap_marker.dart';
import '../routes/route_edit_mode.dart' show PointDragRecognizer;
import '../theme.dart';
import 'area_pick.dart' show lonNear, wrapLon;
import 'view_area.dart' show lonsUnder;

/// The handles and, while one is dragged, the ring at the new place.
class PlaceDragLayer extends StatefulWidget {
  const PlaceDragLayer({
    super.key,
    required this.api,
    required this.mode,
    required this.places,
    required this.blocked,
    required this.onMove,
  });

  final EngineApi api;
  final ColourModeDto mode;
  final List<PluginPlaceDto> places;

  /// Something else has the chart, or an alarm the screen: no handles, and a
  /// drag under way ends with nothing sent. Asked again on release.
  final bool Function() blocked;

  /// The person put [place] at [to]. False: it was refused.
  final Future<bool> Function(PluginPlaceDto place, LatLonDto to) onMove;

  /// How long the ring waits at the new place for the panel to say so.
  static const ringStays = Duration(seconds: 2);

  @override
  State<PlaceDragLayer> createState() => _PlaceDragLayerState();
}

typedef _Drag = ({
  PluginPlaceDto place,
  // From the pointer to the place, on screen.
  Offset grab,
  // The pointer, in the chart.
  Offset at,
});

bool _same(PluginPlaceDto a, PluginPlaceDto b) =>
    a.plugin == b.plugin && a.panel == b.panel && a.node == b.node;

class _PlaceDragLayerState extends State<PlaceDragLayer> {
  _Drag? _drag;

  /// What was sent, until the panel shows it.
  ({PluginPlaceDto place, LatLng to})? _sent;
  Timer? _wait;

  /// The screen is going: a recogniser disposed with it sends nothing.
  bool _gone = false;

  MapCamera? _camera;

  @override
  void activate() {
    super.activate();
    _gone = false;
  }

  @override
  void deactivate() {
    _gone = true;
    super.deactivate();
  }

  @override
  void dispose() {
    _wait?.cancel();
    super.dispose();
  }

  @override
  void didUpdateWidget(PlaceDragLayer old) {
    super.didUpdateWidget(old);
    final blocked = widget.blocked();
    // Gone or changed: the drag is over.
    if (_drag case final d? when blocked || !widget.places.contains(d.place)) {
      _drag = null;
    }
    if (_sent case final s?
        when blocked ||
            widget.places.any((p) => _same(p, s.place) && p.at != s.place.at)) {
      _forget();
    }
  }

  void _forget() {
    _wait?.cancel();
    _sent = null;
  }

  Offset _onScreen(LatLonDto p) => _camera!.latLngToScreenOffset(
    LatLng(p.lat, lonNear(p.lon, _camera!.center.longitude)),
  );

  /// The place under the pointer.
  LatLng _under(_Drag d) {
    final on = d.at + d.grab;
    // The camera's own longitude stops at 180°: from the pixels instead.
    final lon = lonsUnder(_camera!, Rect.fromPoints(on, on)).west;
    final lat = _camera!.screenOffsetToLatLng(on).latitude;
    return LatLng(lat.clamp(-90.0, 90.0), wrapLon(lon));
  }

  Offset _inChart(Offset global) =>
      (context.findRenderObject()! as RenderBox).globalToLocal(global);

  void _start(PluginPlaceDto place, Offset global) {
    if (_gone || widget.blocked()) return;
    final at = _inChart(global);
    setState(() {
      _forget();
      _drag = (place: place, grab: _onScreen(place.at) - at, at: at);
    });
  }

  void _update(Offset global) {
    final d = _drag;
    if (_gone || d == null) return;
    setState(() {
      _drag = (place: d.place, grab: d.grab, at: _inChart(global));
    });
  }

  Future<void> _end() async {
    final d = _drag;
    if (_gone || d == null) return;
    // Held and let go where it was: nothing to send.
    final still = (d.at + d.grab - _onScreen(d.place.at)).distance < 1;
    if (still || widget.blocked()) {
      setState(() => _drag = null);
      return;
    }
    final to = _under(d);
    final sent = (place: d.place, to: to);
    setState(() {
      _drag = null;
      _sent = sent;
    });
    _wait = Timer(PlaceDragLayer.ringStays, () {
      if (mounted) setState(_forget);
    });
    final ok = await widget.onMove(
      d.place,
      LatLonDto(lat: to.latitude, lon: to.longitude),
    );
    if (!ok && mounted && identical(_sent, sent)) setState(_forget);
  }

  void _cancel() {
    if (_gone || _drag == null) return;
    setState(() => _drag = null);
  }

  Widget _handle(PluginPlaceDto place) {
    final gestures = MediaQuery.maybeGestureSettingsOf(context);
    return Semantics(
      container: true,
      label: place.label,
      hint: 'Drag to move',
      child: MouseRegion(
        cursor: defaultTargetPlatform == TargetPlatform.linux
            ? SystemMouseCursors.move
            : MouseCursor.defer,
        opaque: false,
        hitTestBehavior: HitTestBehavior.translucent,
        child: RawGestureDetector(
          key: Key('placeHandle_${place.plugin}/${place.panel}/${place.node}'),
          // What is under it still gets the tap.
          behavior: HitTestBehavior.translucent,
          excludeFromSemantics: true,
          gestures: {
            _PlaceDragRecognizer:
                GestureRecognizerFactoryWithHandlers<_PlaceDragRecognizer>(
                  _PlaceDragRecognizer.new,
                  (r) {
                    r
                      ..gestureSettings = gestures
                      // The place moves by all the pointer does.
                      ..dragStartBehavior = DragStartBehavior.down
                      ..onStart = ((d) => _start(place, d.globalPosition))
                      ..onUpdate = ((d) => _update(d.globalPosition))
                      // A pointer taken away ends an accepted drag too.
                      ..onEnd = ((_) =>
                          r.cancelled ? _cancel() : unawaited(_end()))
                      ..onCancel = _cancel;
                  },
                ),
          },
          child: const SizedBox.expand(),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    _camera = MapCamera.of(context);
    final sizes = DhruvaSizes.of(context);
    final blocked = widget.blocked();
    final d = _drag;
    final ring = blocked
        ? null
        : d != null
        ? _under(d)
        : _sent?.to;
    return Stack(
      children: [
        // The last is on top: of two on one spot it takes the drag.
        if (!blocked && widget.places.isNotEmpty)
          MarkerLayer(
            markers: [
              for (final p in widget.places)
                Marker(
                  point: LatLng(p.at.lat, wrapLon(p.at.lon)),
                  width: sizes.tapFloor,
                  height: sizes.tapFloor,
                  child: _handle(p),
                ),
            ],
          ),
        if (ring != null)
          MarkerLayer(
            markers: [
              Marker(
                point: ring,
                width: TapMarker.sizeOf(sizes),
                height: TapMarker.sizeOf(sizes),
                child: TapMarker(
                  key: const Key('placeDragMarker'),
                  api: widget.api,
                  mode: widget.mode,
                ),
              ),
            ],
          ),
      ],
    );
  }
}

/// A [PointDragRecognizer] a mouse can use (the chart takes a mouse drag
/// after a far shorter way than a finger's), and one that gives way when a
/// second finger comes down before the drag: that is a pinch. A hold takes the
/// place too, before the chart's own long press would.
class _PlaceDragRecognizer extends PointDragRecognizer {
  int? _first;
  bool _watching = false;
  bool _dragging = false;

  static const _holdTime = Duration(milliseconds: 400);
  Timer? _hold;

  /// The pointer was taken away, not lifted.
  bool cancelled = false;
  Offset _from = Offset.zero, _to = Offset.zero;

  @override
  void addAllowedPointer(PointerDownEvent event) {
    if (_first == null) {
      _first = event.pointer;
      _dragging = false;
      cancelled = false;
      _from = _to = event.position;
      _watching = true;
      GestureBinding.instance.pointerRouter.addGlobalRoute(_watch);
      _hold = Timer(_holdTime, () => resolve(GestureDisposition.accepted));
    }
    super.addAllowedPointer(event);
  }

  void _watch(PointerEvent e) {
    if (e is PointerDownEvent && e.pointer != _first && !_dragging) {
      _hold?.cancel();
      resolve(GestureDisposition.rejected);
    }
  }

  @override
  void handleEvent(PointerEvent event) {
    _to = event.position;
    if (event is PointerCancelEvent) cancelled = true;
    super.handleEvent(event);
  }

  @override
  bool hasSufficientGlobalDistanceToAccept(
    PointerDeviceKind pointerDeviceKind,
    double? deviceTouchSlop,
  ) => pointerDeviceKind == PointerDeviceKind.mouse
      ? (_to - _from).distance >
            computePanSlop(pointerDeviceKind, gestureSettings)
      : super.hasSufficientGlobalDistanceToAccept(
          pointerDeviceKind,
          deviceTouchSlop,
        );

  @override
  void acceptGesture(int pointer) {
    _dragging = true;
    super.acceptGesture(pointer);
  }

  void _unwatch() {
    _first = null;
    _hold?.cancel();
    _hold = null;
    if (!_watching) return;
    _watching = false;
    GestureBinding.instance.pointerRouter.removeGlobalRoute(_watch);
  }

  @override
  void didStopTrackingLastPointer(int pointer) {
    _unwatch();
    super.didStopTrackingLastPointer(pointer);
  }

  @override
  void dispose() {
    _unwatch();
    super.dispose();
  }
}
