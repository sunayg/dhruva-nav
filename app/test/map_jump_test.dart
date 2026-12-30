// SPDX-License-Identifier: GPL-3.0-or-later

// The app moves the chart to a place it has drawn before: the tiles come
// from the image cache, and they must still be on screen (#235).

import 'package:dhruva/app.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

/// Frames, with real time between them for the tile images to decode.
Future<void> _settle(WidgetTester tester) async {
  for (var i = 0; i < 12; i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 20)),
    );
    await tester.pump(const Duration(milliseconds: 16));
  }
}

/// (tiles on screen, tiles with no picture) in the bottom chart layer.
(int, int) _tiles(WidgetTester tester) {
  final images = tester.widgetList<RawImage>(
    find.descendant(
      of: find.byType(TileLayer).first,
      matching: find.byType(RawImage),
    ),
  );
  return (images.length, images.where((i) => i.image == null).length);
}

void main() {
  testWidgets('the chart is drawn after a jump back to a place seen before', (
    tester,
  ) async {
    // A PNG that decodes: the fake's own tile does not.
    final api = FakeEngineApi()..tileBytes = TileProvider.transparentImage;
    addTearDown(api.close);
    addTearDown(PaintingBinding.instance.imageCache.clear);
    tester.view.physicalSize = const Size(800, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final map = MapController();
    await tester.pumpWidget(DhruvaApp(api: api, mapController: map));
    await _settle(tester);

    for (final at in const [
      LatLng(19, 72.9),
      LatLng(50, -4.5),
      LatLng(19, 72.9),
      LatLng(50, -4.5),
    ]) {
      map.move(at, 10);
      await _settle(tester);
      final (shown, blank) = _tiles(tester);
      expect(shown, greaterThan(0), reason: 'at $at');
      expect(
        blank,
        0,
        reason: 'at $at: $blank of $shown tiles have no picture',
      );
    }
  });
}
