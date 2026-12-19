// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter_map/flutter_map.dart';
import 'package:material_ui/material_ui.dart';

import 'anchor/alarm_screen.dart';
import 'anchor/alarm_service.dart';
import 'anchor/anchor_watch.dart';
import 'engine/engine_api.dart';
import 'map/chart_screen.dart';
import 'settings/colour_mode_store.dart';
import 'theme.dart';

/// The app once the engine is open. Owns the colour mode, since it sets
/// the whole theme.
class DhruvaApp extends StatefulWidget {
  const DhruvaApp({
    super.key,
    required this.api,
    this.mapController,
    this.alarmService,
    this.alarmPlayer,
    this.gpsOff,
    this.initialMode = ColourModeDto.day,
    this.modeStore,
  });

  /// The colour mode to open in (the one saved last time).
  final ColourModeDto initialMode;

  /// Where a changed colour mode is saved; none in tests.
  final ColourModeStore? modeStore;

  final EngineApi api;

  /// Why the device GPS is off, if it is (DeviceGps.off); shown on the
  /// chart. Null in tests that do not use it.
  final ValueListenable<String?>? gpsOff;
  final AlarmService? alarmService;
  final AlarmPlayer? alarmPlayer;
  final MapController? mapController;

  @override
  State<DhruvaApp> createState() => _DhruvaAppState();
}

class _DhruvaAppState extends State<DhruvaApp> {
  late ColourModeDto _mode = widget.initialMode;
  late final _modeNotifier = ValueNotifier(widget.initialMode);

  /// Lives as long as the app, whichever page is open, so the alarm sounds
  /// from anywhere. Started at once, not at first use: a restored armed
  /// watch must restart the background service and sound any alarm.
  late final AnchorWatch _watch;

  @override
  void initState() {
    super.initState();
    _watch = AnchorWatch(
      api: widget.api,
      service: widget.alarmService ?? defaultAlarmService(),
      player: widget.alarmPlayer ?? defaultAlarmPlayer(),
    )..start();
  }

  @override
  void dispose() {
    _watch.dispose();
    _modeNotifier.dispose();
    super.dispose();
  }

  void _setMode(ColourModeDto m) {
    setState(() => _mode = m);
    _modeNotifier.value = m;
    final store = widget.modeStore;
    if (store != null) {
      unawaited(
        store.save(m).catchError((Object e) {
          debugPrint('Colour mode not saved: $e');
        }),
      );
    }
  }

  void _cycleMode() => _setMode(switch (_mode) {
    ColourModeDto.day => ColourModeDto.dusk,
    ColourModeDto.dusk => ColourModeDto.night,
    ColourModeDto.night => ColourModeDto.day,
  });

  @override
  Widget build(BuildContext context) => MaterialApp(
    title: 'Dhruva',
    debugShowCheckedModeBanner: false,
    theme: DhruvaTheme.of(_mode),
    // The alarm screen sits above every page and dialog.
    builder: (context, child) => Stack(
      children: [
        ?child,
        Positioned.fill(
          child: AlarmOverlay(watch: _watch, api: widget.api, mode: _mode),
        ),
      ],
    ),
    home: ChartScreen(
      api: widget.api,
      watch: _watch,
      mode: _mode,
      onCycleMode: _cycleMode,
      modeListenable: _modeNotifier,
      onSetMode: _setMode,
      mapController: widget.mapController,
      gpsOff: widget.gpsOff,
    ),
  );
}
