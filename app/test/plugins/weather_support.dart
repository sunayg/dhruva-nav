// SPDX-License-Identifier: GPL-3.0-or-later

// What the weather tests share: a fake engine with a forecast in it, and a
// fixed clock and zone so times read the same everywhere.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/panel_units.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    as frb;

import 'package:dhruva_fakes/fake_engine_api.dart';

const hourMs = 3600000;

/// Tue 2026-12-29 14:00 UTC: "now" in these tests.
final nowMs = DateTime.utc(2026, 12, 29, 14).millisecondsSinceEpoch;

/// Times are shown in UTC offset 0 (no " UTC" suffix: that is a setting).
const units = PanelUnits(deviceOffset: _zero);
Duration _zero(DateTime _) => Duration.zero;

/// The run: Tue 06Z, so "run 06Z, 8 h ago" at [nowMs].
final runMs = DateTime.utc(2026, 12, 29, 6).millisecondsSinceEpoch;

/// Hourly steps from the run for [hours] hours.
frb.Int64List stepsFrom(int from, int hours) => frb.Int64List.fromList([
  for (var h = 0; h <= hours; h++) from + h * hourMs,
]);

FieldLayerDto windLayer({
  bool on = true,
  int? run,
  int hours = 72,
  FieldLookDto look = FieldLookDto.barbs,
  FieldQuantityDto quantity = FieldQuantityDto.wind,
  String source = 'GFS 0.25° · NOAA · US government work',
  String id = 'org.example.buoys/gfs/WindMps/surface',
  List<FieldLookDto>? looks,
  bool stopped = false,
  int generation = 1,
}) => FieldLayerDto(
  wash:
      look == FieldLookDto.shading ||
      (quantity == FieldQuantityDto.current && look == FieldLookDto.arrows),
  marks:
      look != FieldLookDto.shading ||
      quantity == FieldQuantityDto.wind ||
      quantity == FieldQuantityDto.current,
  id: id,
  plugin: 'org.example.buoys',
  quantity: quantity,
  source: source,
  runMs: run ?? runMs,
  validTimes: stepsFrom(run ?? runMs, hours),
  on_: on,
  look: look,
  looks:
      looks ??
      const [
        FieldLookDto.barbs,
        FieldLookDto.shading,
        FieldLookDto.arrows,
        FieldLookDto.numbers,
      ],
  inRangeAtChartTime: true,
  stopped: stopped,
  generation: generation,
);

/// A fake engine whose clock is [nowMs], with one wind forecast.
FakeEngineApi forecastApi({List<FieldLayerDto>? layers}) {
  final api = FakeEngineApi();
  api.pluginNowMs = nowMs;
  api.fieldLayerList = layers ?? [windLayer()];
  return api;
}
