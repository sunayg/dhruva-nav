// SPDX-License-Identifier: GPL-3.0-or-later

/// Applies what the engine asks of the GPS: how often to deliver a fix, and
/// whether to keep it running with the screen off. The engine decides; this
/// only passes it on to [DeviceGps] and the [AlarmHub]'s service.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';

import '../alarm/alarm_hub.dart';
import '../engine/engine_api.dart';
import 'device_gps.dart';

class GpsLink {
  GpsLink(this.api, this.gps, this.hub);

  final EngineApi api;
  final DeviceGps gps;
  final AlarmHub hub;

  StreamSubscription<EngineEventDto>? _sub;

  /// Apply the engine's request now, then each change. The events are
  /// subscribed to first: a request sent between the two would be lost.
  void start() {
    _sub?.cancel();
    _sub = api.events().listen((e) {
      if (e.kind != EngineEventKind.gpsRequest) return;
      final r = e.gpsRequest;
      if (r != null) _apply(r);
    }, onError: (Object e) => debugPrint('GPS link: engine event error: $e'));
    try {
      _apply(api.gpsRequest());
    } catch (e) {
      // Events still arrive; the next request fixes it.
      debugPrint('GPS link: reading the GPS request failed: $e');
    }
  }

  void _apply(GpsRequestDto r) {
    gps.setInterval(Duration(milliseconds: r.intervalMs));
    hub.setKeepGps(recording: r.recording, following: r.following);
  }

  void dispose() {
    unawaited(_sub?.cancel());
    _sub = null;
  }
}
