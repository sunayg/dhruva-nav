// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/gps/gps_access.dart';

/// The platform's side of the device GPS, for tests: allowed and location on
/// unless set.
class FakeGpsAccess implements GpsAccess {
  FakeGpsAccess({
    this.permission = GpsPermission.granted,
    this.isLocationOn = true,
  });

  /// What [check] says.
  GpsPermission permission;

  /// What the person's answer to the next [request] makes of it.
  GpsPermission answer = GpsPermission.granted;

  bool isLocationOn;

  /// The calls that showed something, in order: 'request', 'location' and
  /// 'app'.
  final calls = <String>[];

  @override
  Future<GpsPermission> check() async =>
      // Android's check never says "for good".
      permission == GpsPermission.deniedForever
      ? GpsPermission.denied
      : permission;

  @override
  Future<GpsPermission> request() async {
    calls.add('request');
    if (permission != GpsPermission.deniedForever) permission = answer;
    return permission;
  }

  @override
  Future<bool> locationOn() async => isLocationOn;

  @override
  Future<void> openLocationSettings() async => calls.add('location');

  @override
  Future<void> openAppSettings() async => calls.add('app');
}
