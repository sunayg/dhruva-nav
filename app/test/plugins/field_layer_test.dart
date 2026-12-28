// SPDX-License-Identifier: GPL-3.0-or-later

// The forecast layers on the chart: a layer that is on and has a forecast at
// the chart time asks the engine for its tiles, again when the time moves;
// one that is off, or has no forecast then, asks for nothing.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/field_layer.dart';
import 'package:dhruva/plugins/time_bar.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../fakes/fake_engine_api.dart';
import 'weather_support.dart' as w;

void main() {
  late FakeEngineApi api;
  late ChartTimeController time;

  setUp(() {
    api = w.forecastApi();
    time = ChartTimeController(api: api, nowMs: () => w.nowMs);
  });
  tearDown(() => api.close());

  Future<void> pump(WidgetTester tester) async {
    addTearDown(time.dispose);
    await time.refresh();
    tester.view.physicalSize = const Size(400, 400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        home: FlutterMap(
          options: const MapOptions(
            initialCenter: LatLng(15, 73.8),
            initialZoom: 8,
          ),
          children: [
            FieldLayers(api: api, mode: ColourModeDto.day, controller: time),
          ],
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 200));
  }

  testWidgets('an off layer asks for nothing', (tester) async {
    api.fieldLayerList = [w.windLayer(on: false)];
    await pump(tester);
    expect(api.fieldTileRequests, isEmpty);
  });

  testWidgets('a layer that is on asks for tiles, again when time moves', (
    tester,
  ) async {
    await pump(tester);
    expect(api.fieldTileRequests, isNotEmpty);
    expect(api.fieldTileRequests.first.$1, w.windLayer().id);
    final first = api.fieldTileRequests.length;
    time.seek(w.nowMs + 3 * w.hourMs);
    await tester.pump(const Duration(milliseconds: 200));
    expect(api.fieldTileRequests.length, greaterThan(first));
  });

  testWidgets('a shaded layer asks for PNG tiles through a tile layer', (
    tester,
  ) async {
    api.fieldLayerList = [w.windLayer(look: FieldLookDto.shading)];
    await pump(tester);
    expect(find.byType(TileLayer), findsOneWidget);
    expect(api.fieldTileRequests, isNotEmpty);
  });

  testWidgets('no forecast at the chart time asks for nothing', (tester) async {
    await pump(tester);
    expect(api.fieldTileRequests, isNotEmpty);
    // The forecast ended 6 h ago: the chart time (now) is past its steps.
    api.fieldLayerList = [w.windLayer(run: w.nowMs - 10 * w.hourMs, hours: 4)];
    await time.refresh();
    await tester.pump(const Duration(milliseconds: 200));
    api.fieldTileRequests.clear();
    await tester.pump(const Duration(seconds: 2));
    expect(api.fieldTileRequests, isEmpty);
  });
}
