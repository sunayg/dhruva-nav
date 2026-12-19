// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter_map/flutter_map.dart';
import 'package:material_ui/material_ui.dart';

import 'engine/engine_api.dart';
import 'map/chart_screen.dart';
import 'theme.dart';

/// The app once the engine is open. Owns the colour mode, since it sets
/// the whole theme.
class DhruvaApp extends StatefulWidget {
  const DhruvaApp({super.key, required this.api, this.mapController});

  final EngineApi api;
  final MapController? mapController;

  @override
  State<DhruvaApp> createState() => _DhruvaAppState();
}

class _DhruvaAppState extends State<DhruvaApp> {
  ColourModeDto _mode = ColourModeDto.day;

  void _cycleMode() => setState(() {
    _mode = switch (_mode) {
      ColourModeDto.day => ColourModeDto.dusk,
      ColourModeDto.dusk => ColourModeDto.night,
      ColourModeDto.night => ColourModeDto.day,
    };
  });

  @override
  Widget build(BuildContext context) => MaterialApp(
    title: 'Dhruva',
    debugShowCheckedModeBanner: false,
    theme: DhruvaTheme.of(_mode),
    home: ChartScreen(
      api: widget.api,
      mode: _mode,
      onCycleMode: _cycleMode,
      mapController: widget.mapController,
    ),
  );
}
