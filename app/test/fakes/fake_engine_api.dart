// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:typed_data';

import 'package:dhruva/engine/engine_api.dart';

/// In-memory [EngineApi] for widget tests. Push events with [emit].
class FakeEngineApi extends EngineApi {
  final _events = StreamController<EngineEventDto>.broadcast();

  PositionFixDto? fix;
  AnchorStateDto anchor = const AnchorStateDto(
    kind: AnchorStateKind.disarmed,
    isAlarm: false,
  );
  FollowStatusDto? follow;
  SimConfigDto? sim;
  final pushed = <PositionFixDto>[];

  /// Order of the state reads and the events() subscription.
  final calls = <String>[];
  final tileRequests = <(int, int, int, ColourModeDto)>[];

  /// A valid 1x1 transparent PNG.
  static final Uint8List tilePng = Uint8List.fromList(const [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, //
    0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
    0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00,
    0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49,
    0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
  ]);

  void emit(EngineEventDto e) {
    if (e.kind == EngineEventKind.fix) fix = e.fix;
    _events.add(e);
  }

  void emitFix(PositionFixDto f) =>
      emit(EngineEventDto(kind: EngineEventKind.fix, fix: f));

  Future<void> close() => _events.close();

  @override
  Stream<EngineEventDto> events() {
    calls.add('events');
    return _events.stream;
  }

  @override
  Future<Uint8List> renderTile(int z, int x, int y, ColourModeDto mode) {
    tileRequests.add((z, x, y, mode));
    return Future.value(tilePng);
  }

  @override
  List<String> chartDirs() => const [];
  @override
  Future<List<ChartErrorDto>> setChartDirs(List<String> dirs) =>
      Future.value(const []);
  @override
  List<ChartInfoDto> charts() => const [];
  @override
  List<ChartErrorDto> chartErrors() => const [];

  @override
  void pushFix(PositionFixDto fix) => pushed.add(fix);
  @override
  void setSimulator(SimConfigDto? cfg) {
    sim = cfg;
    simulating.value = cfg != null;
  }

  @override
  PositionFixDto? lastFix() {
    calls.add('lastFix');
    return fix;
  }

  @override
  bool? boatGps() => null;
  @override
  void setBoatGps(bool v) {}

  @override
  void armAnchor(LatLonDto? at, double radiusM) {}
  @override
  void disarmAnchor() {}
  @override
  AnchorStateDto anchorState() {
    calls.add('anchorState');
    return anchor;
  }

  @override
  String? anchorRestoreError() => null;
  @override
  AnchorConfigDto? anchorConfig() => null;

  @override
  void saveWaypoint(WaypointDto w) {}
  @override
  List<WaypointDto> listWaypoints() => const [];
  @override
  void deleteWaypoint(String id) {}
  @override
  void saveRoute(RouteDto r) {}
  @override
  RouteDto getRoute(String id) =>
      throw const BridgeError(kind: BridgeErrorKind.notFound, message: '');
  @override
  List<RouteSummaryDto> listRoutes() => const [];
  @override
  void deleteRoute(String id) {}
  @override
  void activateRoute(String id) {}
  @override
  void deactivateRoute() {}
  @override
  FollowStatusDto? followStatus() => follow;

  @override
  String startTrack(String name) => 'track';
  @override
  void stopTrack() {}
  @override
  String? recordingTrack() => null;
  @override
  TrackDto getTrack(String id) =>
      throw const BridgeError(kind: BridgeErrorKind.notFound, message: '');
  @override
  List<TrackSummaryDto> listTracks() => const [];
  @override
  void deleteTrack(String id) {}
}
