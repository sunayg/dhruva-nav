// SPDX-License-Identifier: GPL-3.0-or-later

/// What the device GPS asks of the platform before it can start, behind one
/// interface so tests can replace it.
library;

import 'package:flutter/foundation.dart';
import 'package:geolocator/geolocator.dart';

enum GpsPermission { granted, denied, deniedForever }

abstract class GpsAccess {
  /// What is allowed now. Never shows a dialog.
  Future<GpsPermission> check();

  /// Ask the person. Android answers [GpsPermission.deniedForever] once it
  /// will not ask again.
  Future<GpsPermission> request();

  /// Whether location is turned on for the device.
  Future<bool> locationOn();

  Future<void> openLocationSettings();

  /// The app's own page in the system settings.
  Future<void> openAppSettings();
}

class DeviceGpsAccess implements GpsAccess {
  @override
  Future<GpsPermission> check() async => permissionFrom(
    await Geolocator.checkPermission(),
    platform: defaultTargetPlatform,
  );

  @override
  Future<GpsPermission> request() async => permissionFrom(
    await Geolocator.requestPermission(),
    platform: defaultTargetPlatform,
  );

  /// Linux has no permission to give: geolocator cannot say
  /// (`unableToDetermine`), and GeoClue is simply tried.
  @visibleForTesting
  static GpsPermission permissionFrom(
    LocationPermission p, {
    required TargetPlatform platform,
  }) => switch (p) {
    LocationPermission.whileInUse ||
    LocationPermission.always => GpsPermission.granted,
    LocationPermission.unableToDetermine
        when platform == TargetPlatform.linux =>
      GpsPermission.granted,
    LocationPermission.deniedForever => GpsPermission.deniedForever,
    LocationPermission.denied ||
    LocationPermission.unableToDetermine => GpsPermission.denied,
  };

  @override
  Future<bool> locationOn() => Geolocator.isLocationServiceEnabled();

  @override
  Future<void> openLocationSettings() async {
    await Geolocator.openLocationSettings();
  }

  @override
  Future<void> openAppSettings() async {
    await Geolocator.openAppSettings();
  }
}
