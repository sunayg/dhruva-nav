// SPDX-License-Identifier: GPL-3.0-or-later

/// A small world for the prototypes: the app's fake engine, fake alarm
/// sound, a GPS-off switch, and a boat that moves (one fix a second).
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/gps_off.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show PlatformInt64Util;
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_gpx_files.dart';
import 'package:dhruva_fakes/fake_network_state.dart';
import 'package:dhruva_fakes/fake_notice_sound.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'look.dart';
import 'plugin_sim.dart';
import 'routing_sim.dart';
import 'weather_sim.dart';

const _start = LatLonDto(lat: 50.80, lon: -1.30);
const _nmPerDegLat = 60.0;

class World {
  World() {
    _fix();
    _clock = Timer.periodic(const Duration(seconds: 1), (_) => _tick());
  }

  final api = PluginApi();
  final alarmService = FakeAlarmService();
  final alarmPlayer = FakeAlarmPlayer();
  final gpsOff = ValueNotifier<GpsOff?>(null);

  // The real ones of these ask dart:io's Platform, which throws on the web.
  final noticeSound = FakeNoticeSound();
  final settingsPlatform = FakeSettingsPlatform();
  final gpxFiles = FakeGpxFiles();
  final networkState = FakeNetworkState();
  late final Timer _clock;

  LatLonDto boat = _start;
  double sogKn = 5;
  double cogDeg = 80;

  /// The plugins played in Dart, when a use case adds them.
  WeatherSim? weather;
  RoutingSim? routing;

  /// Adds the weather plugin (its panel is in the Menu).
  void addWeather({bool routeActive = true}) => unawaited(
    api.addSim(weather = WeatherSim(boat: boat, routeActive: routeActive)),
  );

  /// Adds the weather routing plugin.
  void addRouting() => unawaited(api.addSim(routing = RoutingSim(boat: boat)));

  /// Where the MOB mark is (where the boat was at the press).
  LatLonDto? mobAt;

  void _tick() {
    if (sogKn > 0) {
      final d = sogKn / 3600;
      final r = cogDeg * math.pi / 180;
      boat = LatLonDto(
        lat: boat.lat + d * math.cos(r) / _nmPerDegLat,
        lon:
            boat.lon +
            d *
                math.sin(r) /
                (_nmPerDegLat * math.cos(boat.lat * math.pi / 180)),
      );
    }
    if (gpsOff.value == null) _fix();
    if (api.mob.active) {
      // Also a press on the app's own MOB button, which the fake engine
      // takes without guidance.
      mobAt ??= boat;
      api.emitMob(_withGuidance(api.mob, tick: true));
    } else {
      mobAt = null;
    }
  }

  void _fix() => api.emitFix(
    PositionFixDto(
      pos: boat,
      sogKn: sogKn,
      cogDeg: cogDeg,
      accuracyM: 4,
      timeMs: PlatformInt64Util.from(DateTime.now().millisecondsSinceEpoch),
      source: FixSourceDto.device,
    ),
  );

  /// The crew pressed MOB (from the app or the script): keep where it was,
  /// and give the state guidance as the engine would.
  void markedMob() {
    mobAt ??= boat;
    api.emitMob(_withGuidance(api.mob));
  }

  MobStateDto _withGuidance(MobStateDto s, {bool tick = false}) {
    final at = mobAt ?? boat;
    final dLat = (at.lat - boat.lat) * _nmPerDegLat;
    final dLon =
        (at.lon - boat.lon) * _nmPerDegLat * math.cos(boat.lat * math.pi / 180);
    final dist = math.sqrt(dLat * dLat + dLon * dLon);
    final brg = (math.atan2(dLon, dLat) * 180 / math.pi + 360) % 360;
    return MobStateDto(
      active: s.active,
      marks: s.marks,
      targetId: s.targetId,
      guidance: MobGuidanceDto(
        distanceNm: dist,
        bearingDeg: brg,
        boat: boat,
        cogDeg: cogDeg,
        sogKn: sogKn,
      ),
      causes: s.causes,
      sounding: s.sounding,
      elapsedS: tick ? s.elapsedS + 1 : s.elapsedS,
      tickSeq: tick ? s.tickSeq + 1 : s.tickSeq,
      saveError: s.saveError,
      restored: s.restored,
      simulatorNote: s.simulatorNote,
      suspendedRoute: s.suspendedRoute,
    );
  }

  /// An armed anchor watch on a Boat GPS, here, 40 m.
  void armAnchor() {
    sogKn = 0;
    api.boat = true;
    api.config = AnchorConfigDto(anchor: boat, radiusM: 40);
    api.anchor = const AnchorStateDto(
      kind: AnchorStateKind.watching,
      isAlarm: false,
      distanceM: 6,
      bearingDeg: 200,
    );
  }

  void dispose() {
    _clock.cancel();
    api.disposeSims();
    gpsOff.dispose();
    unawaited(api.close());
  }
}

/// The whole app, as it runs on a device, fed by [world]. It is rebuilt
/// with a new look (the app reads the look only at start); the fake engine
/// keeps its state, so a MOB or a watch stays up across a toggle.
class WorldApp extends StatelessWidget {
  const WorldApp({super.key, required this.world});
  final World world;

  @override
  Widget build(BuildContext context) {
    final look = Look.of(context);
    return DhruvaApp(
      key: ValueKey((world, look.id)),
      api: world.api,
      alarmService: world.alarmService,
      alarmPlayer: world.alarmPlayer,
      gpsOff: world.gpsOff,
      noticeSound: world.noticeSound,
      settingsPlatform: world.settingsPlatform,
      gpxFiles: world.gpxFiles,
      networkState: world.networkState,
      initialMode: look.mode,
      initialSize: look.size,
    );
  }
}
