// SPDX-License-Identifier: GPL-3.0-or-later

// #110: a tile the engine drew while a chart failed is shown, but not kept
// in the image cache, so the next draw asks the engine again and shows the
// chart once it draws.

import 'dart:async';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/engine_tile_provider.dart';
import 'package:flutter/painting.dart';
import 'package:flutter_map/flutter_map.dart' show TileProvider;
import 'package:flutter_test/flutter_test.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

void main() {
  late FakeEngineApi api;

  // A PNG that decodes.
  setUp(() => api = FakeEngineApi()..tileBytes = TileProvider.transparentImage);
  tearDown(() async {
    PaintingBinding.instance.imageCache.clear();
    await api.close();
  });

  /// Load [p] as the map does, until its image is there; then let the
  /// eviction (a microtask) run.
  Future<void> load(WidgetTester tester, EngineTileImage p) async {
    await tester.runAsync(() async {
      final done = Completer<void>();
      final stream = p.resolve(ImageConfiguration.empty);
      final l = ImageStreamListener(
        (_, _) => done.complete(),
        onError: (e, _) => done.completeError(e),
      );
      stream.addListener(l);
      await done.future;
      stream.removeListener(l);
      await Future<void>.delayed(Duration.zero);
    });
  }

  bool cached(EngineTileImage p) =>
      PaintingBinding.instance.imageCache.containsKey(p);

  for (final band in [null, 0]) {
    final what = band == null ? 'tile' : 'band_tile';
    testWidgets('failed_then_drawn_${what}_is_asked_again', (tester) async {
      // The first draw had a chart fail; the second drew it.
      api.tileComplete = [false, true];
      final tile = EngineTileImage(
        api,
        3,
        4,
        5,
        ColourModeDto.day,
        1,
        band: band,
      );
      await load(tester, tile);
      expect(api.tileRequests, hasLength(1));
      expect(cached(tile), isFalse, reason: 'a tile with a failed chart');
      // The next draw asks again, and that tile is kept.
      await load(tester, tile);
      expect(api.tileRequests, hasLength(2));
      expect(cached(tile), isTrue);
      await load(tester, tile);
      expect(api.tileRequests, hasLength(2), reason: 'kept: not asked');
    });
  }

  testWidgets('failed_overlay_tile_is_asked_again', (tester) async {
    api.overlayTileBytes = TileProvider.transparentImage;
    api.tileComplete = [false, true];
    final tile = EngineTileImage(
      api,
      3,
      4,
      5,
      ColourModeDto.day,
      1,
      layer: EngineTileLayer.overlayPacks,
    );
    await load(tester, tile);
    expect(cached(tile), isFalse);
    await load(tester, tile);
    expect(api.overlayTileRequests, hasLength(2));
    expect(cached(tile), isTrue);
  });
}
