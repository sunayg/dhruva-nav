// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/anchor/alarm_service.dart';

/// Records what the anchor watch asked of the background service.
class FakeAlarmService implements AlarmService {
  int starts = 0;
  int stops = 0;
  final alarms = <String>[];
  int clears = 0;
  bool running = false;

  /// When set, [start] fails with this message.
  String? startError;

  @override
  Future<String?> start() async {
    starts++;
    if (startError != null) return startError;
    running = true;
    return null;
  }

  @override
  Future<void> stop() async {
    stops++;
    running = false;
  }

  @override
  Future<void> showAlarm(String reason) async => alarms.add(reason);

  @override
  Future<void> clearAlarm() async => clears++;

  int backgrounds = 0;
  @override
  Future<void> moveToBackground() async => backgrounds++;
}

/// Records play and stop instead of making a sound.
class FakeAlarmPlayer implements AlarmPlayer {
  int plays = 0;
  int stops = 0;
  bool playing = false;

  @override
  Future<void> play() async {
    plays++;
    playing = true;
  }

  @override
  Future<void> stop() async {
    stops++;
    playing = false;
  }
}
