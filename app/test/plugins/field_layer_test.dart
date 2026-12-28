// SPDX-License-Identifier: GPL-3.0-or-later

// The forecast layers on the chart: a layer that is on and has a forecast at
// the chart time asks the engine for its tiles, again when the time moves;
// one that is off, or has no forecast then, asks for nothing.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/field_layer.dart';
import 'package:dhruva/plugins/time_bar.dart';
import 'package:dhruva/map/vector/vector_layer.dart';
import 'package:dhruva/map/vector/vector_painter.dart';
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

  testWidgets('a shaded layer asks for PNG tiles', (tester) async {
    api.fieldLayerList = [w.windLayer(look: FieldLookDto.shading)];
    await pump(tester);
    expect(find.byType(FieldPngLayer), findsOneWidget);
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

  group('while the chart time moves', () {
    VectorPainter painter(WidgetTester tester) => tester
        .widgetList<CustomPaint>(find.byType(CustomPaint))
        .map((c) => c.painter)
        .whereType<VectorPainter>()
        .single;

    testWidgets('draw lists: no blank frame between steps, newest wins', (
      tester,
    ) async {
      api.fieldTileResult = FieldTileDto(
        png: false,
        bytes: FakeEngineApi.drawListSample,
      );
      api.fieldTileDelay = const Duration(milliseconds: 150);
      await pump(tester);
      // The first tiles arrive.
      await tester.pump(const Duration(milliseconds: 300));
      expect(painter(tester).tiles, isNotEmpty);
      // Play: a step every 0.5 s, each tile taking 150 ms.
      time.togglePlay();
      var blank = 0;
      for (var i = 0; i < 40; i++) {
        await tester.pump(const Duration(milliseconds: 100));
        if (painter(tester).tiles.isEmpty) blank++;
      }
      expect(blank, 0, reason: 'frames with no field tile while playing');
      expect(time.time.utcMs, greaterThan(w.nowMs + 3 * w.hourMs));
      // Stop and let the last step's tiles arrive: only they are kept.
      time.stopPlay();
      await tester.pump(const Duration(milliseconds: 500));
      await tester.pump(const Duration(milliseconds: 500));
      final state = tester.state<VectorChartLayerState>(
        find.byType(VectorChartLayer),
      );
      final gens = {for (final k in state.debugCachedKeys) k.$4};
      expect(gens, hasLength(1), reason: 'no tile of an older step is left');
      expect(painter(tester).tiles, isNotEmpty);
      // The last tiles were asked at the last step.
      expect(api.fieldTileTimes.last, time.time.utcMs);
    });

    testWidgets('PNG shading: no blank frame between steps either', (
      tester,
    ) async {
      api.fieldLayerList = [w.windLayer(look: FieldLookDto.shading)];
      api.fieldTileResult = FieldTileDto(
        png: true,
        bytes: TileProvider.transparentImage,
      );
      api.fieldTileDelay = const Duration(milliseconds: 150);
      await pump(tester);
      Future<void> settle() => tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 50)),
      );
      // Real decoding needs real time.
      for (var i = 0; i < 6; i++) {
        await tester.pump(const Duration(milliseconds: 100));
        await settle();
      }
      final state = tester.state<FieldPngLayerState>(
        find.byType(FieldPngLayer),
      );
      expect(state.debugShown, isNotEmpty);
      time.togglePlay();
      var blank = 0;
      for (var i = 0; i < 30; i++) {
        await tester.pump(const Duration(milliseconds: 100));
        await settle();
        if (state.debugShown.isEmpty) blank++;
      }
      expect(blank, 0);
      time.stopPlay();
      for (var i = 0; i < 8; i++) {
        await tester.pump(const Duration(milliseconds: 100));
        await settle();
      }
      final latest = tester
          .widget<FieldPngLayer>(find.byType(FieldPngLayer))
          .generation;
      expect(state.debugShown.values.toSet(), {latest});
    });
  });
}
