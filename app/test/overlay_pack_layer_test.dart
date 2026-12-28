// SPDX-License-Identifier: GPL-3.0-or-later

// The overlay pack tile key. Where overlay packs sit in the map is now the
// folder order (see chart_bands_test.dart).

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/engine_tile_provider.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  test('chart_and_overlay_tiles_have_different_keys', () {
    final charts = EngineTileImage(
      api,
      3,
      4,
      5,
      ColourModeDto.day,
      2,
      layer: EngineTileLayer.charts,
    );
    final overlay = EngineTileImage(
      api,
      3,
      4,
      5,
      ColourModeDto.day,
      2,
      layer: EngineTileLayer.overlayPacks,
    );
    expect(charts, isNot(equals(overlay)));
    expect(charts.hashCode, isNot(overlay.hashCode));
  });
}
