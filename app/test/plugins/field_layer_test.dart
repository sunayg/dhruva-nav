// SPDX-License-Identifier: GPL-3.0-or-later

// The forecast layers on the chart: a layer that is on and has a forecast at
// the chart time asks the engine for its tiles, again when the time moves;
// one that is off, or has no forecast then, asks for nothing.

import 'dart:typed_data';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/field_layer.dart';
import 'package:dhruva/plugins/time_bar.dart';
import 'package:dhruva/map/vector/vector_layer.dart';
import 'package:dhruva/map/vector/vector_painter.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'weather_support.dart' as w;

void main() {
  late FakeEngineApi api;
  late ChartTimeController time;

  setUp(() {
    api = w.forecastApi();
    time = ChartTimeController(api: api, nowMs: () => w.nowMs);
  });
  tearDown(() => api.close());

  Widget app(ColourModeDto mode) => MaterialApp(
    home: FlutterMap(
      options: const MapOptions(
        initialCenter: LatLng(15, 73.8),
        initialZoom: 8,
      ),
      children: [FieldLayers(api: api, mode: mode, controller: time)],
    ),
  );

  Future<void> pump(WidgetTester tester) async {
    addTearDown(time.dispose);
    await time.refresh();
    tester.view.physicalSize = const Size(400, 400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(app(ColourModeDto.day));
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

  testWidgets('new data with the same run asks for the tiles again', (
    tester,
  ) async {
    api.fieldTileResult = FieldTileDto(
      png: false,
      bytes: FakeEngineApi.drawListSample,
    );
    await pump(tester);
    await tester.pump(const Duration(milliseconds: 300));
    final first = api.fieldTileRequests.length;
    expect(first, greaterThan(0));
    // A resumed download adds steps to the same run: a new generation.
    api.fieldLayerList = [w.windLayer(generation: 2)];
    await time.refresh();
    await tester.pump(const Duration(milliseconds: 300));
    expect(api.fieldTileRequests.length, greaterThan(first));
  });

  testWidgets('at now the tiles are asked for the minute', (tester) async {
    // The clock is 20 s into a minute.
    api.pluginNowMs = w.nowMs + 20000;
    await pump(tester);
    expect(api.fieldTileTimes, isNotEmpty);
    expect(api.fieldTileTimes.toSet(), {w.nowMs});
    final first = api.fieldTileRequests.length;
    // A read later in the same minute (a plugin event, say): no new tiles.
    api.pluginNowMs = w.nowMs + 50000;
    await time.refresh();
    await tester.pump(const Duration(milliseconds: 300));
    expect(api.fieldTileRequests.length, first);
    // The next minute: new tiles, for that minute.
    api.pluginNowMs = w.nowMs + 61000;
    await time.refresh();
    await tester.pump(const Duration(milliseconds: 300));
    expect(api.fieldTileRequests.length, greaterThan(first));
    expect(api.fieldTileTimes.last, w.nowMs + 60000);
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

  group('PNG shading tiles', () {
    FieldPngLayerState state(WidgetTester tester) =>
        tester.state<FieldPngLayerState>(find.byType(FieldPngLayer));
    // Real decoding needs real time.
    Future<void> step(WidgetTester tester, [int ms = 100]) async {
      await tester.pump(Duration(milliseconds: ms));
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 50)),
      );
    }

    testWidgets('answers out of order: each tile is of the time it shows', (
      tester,
    ) async {
      api.fieldLayerList = [w.windLayer(look: FieldLookDto.shading)];
      api.fieldTileResult = FieldTileDto(
        png: true,
        bytes: TileProvider.transparentImage,
      );
      await pump(tester);
      for (var i = 0; i < 6; i++) {
        await step(tester);
      }
      final t1 = w.nowMs + 3 * w.hourMs;
      final t2 = w.nowMs + 6 * w.hourMs;
      // The tiles of t1 are slow and come after those of t2.
      api.fieldTileDelayFor = (t) => t == t1
          ? const Duration(milliseconds: 800)
          : const Duration(milliseconds: 50);
      time.seek(t1);
      await step(tester, 20);
      time.seek(t2);
      for (var i = 0; i < 15; i++) {
        await step(tester);
      }
      expect(api.fieldTileTimes, contains(t1), reason: 't1 was asked');
      expect(state(tester).debugShownTimes.values.toSet(), {t2});
      // Back a step: what is shown is of t1, asked for t1.
      api.fieldTileDelayFor = null;
      time.seek(t1);
      for (var i = 0; i < 8; i++) {
        await step(tester);
      }
      expect(state(tester).debugShownTimes.values.toSet(), {t1});
    });

    testWidgets('the tiles kept stay within the cap across many pans', (
      tester,
    ) async {
      api.fieldLayerList = [w.windLayer(look: FieldLookDto.shading)];
      api.fieldTileResult = FieldTileDto(
        png: true,
        bytes: TileProvider.transparentImage,
      );
      addTearDown(time.dispose);
      await time.refresh();
      // A big view: about 7 by 7 tiles at a time.
      tester.view.physicalSize = const Size(1600, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(app(ColourModeDto.day));
      for (var i = 0; i < 4; i++) {
        await step(tester);
      }
      // Pans of up to 700 px each way: the tiles at the centre stay in
      // view throughout, while some 150 places are visited.
      const moves = [
        Offset(700, 0),
        Offset(0, 700),
        Offset(-700, 0),
        Offset(-700, 0),
        Offset(0, -700),
        Offset(0, -700),
        Offset(700, 0),
        Offset(700, 0),
        Offset(0, 700),
      ];
      var most = 0;
      for (var round = 0; round < 2; round++) {
        for (final m in moves) {
          await tester.timedDrag(
            find.byType(FlutterMap),
            m,
            const Duration(milliseconds: 400),
          );
          for (var i = 0; i < 3; i++) {
            await step(tester);
          }
          final n = state(tester).debugTileCount;
          if (n > most) most = n;
        }
      }
      expect(most, lessThanOrEqualTo(FieldPngLayerState.maxTiles));
      expect(api.fieldTileRequests.length, greaterThan(100));
    });
  });

  group('PNG shading that fails or changes mode', () {
    FieldPngLayerState state(WidgetTester tester) =>
        tester.state<FieldPngLayerState>(find.byType(FieldPngLayer));
    int generation(WidgetTester tester) =>
        tester.widget<FieldPngLayer>(find.byType(FieldPngLayer)).generation;
    // Real decoding needs real time.
    Future<void> step(WidgetTester tester, [int ms = 100]) async {
      await tester.pump(Duration(milliseconds: ms));
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 50)),
      );
    }

    Future<void> shaded(WidgetTester tester) async {
      api.fieldLayerList = [w.windLayer(look: FieldLookDto.shading)];
      api.fieldTileResult = FieldTileDto(
        png: true,
        bytes: TileProvider.transparentImage,
      );
      await pump(tester);
      for (var i = 0; i < 6; i++) {
        await step(tester);
      }
      expect(state(tester).debugShown, isNotEmpty);
    }

    Future<void> failsAfterStep(WidgetTester tester) async {
      final before = generation(tester);
      time.seek(w.nowMs + 3 * w.hourMs);
      for (var i = 0; i < 8; i++) {
        await step(tester);
      }
      expect(generation(tester), isNot(before));
      expect(
        state(tester).debugShown,
        isEmpty,
        reason: "an older step's shading is left under the new time",
      );
    }

    testWidgets("the new step's tile fails: the old shading goes", (
      tester,
    ) async {
      await shaded(tester);
      api.fieldTileError = const BridgeError(
        kind: BridgeErrorKind.notFound,
        message: 'plugin crashed',
      );
      await failsAfterStep(tester);
    });

    testWidgets("the new step's tile is not an image: the old shading goes", (
      tester,
    ) async {
      await shaded(tester);
      api.fieldTileResult = FieldTileDto(
        png: true,
        bytes: Uint8List.fromList([1, 2, 3, 4]),
      );
      await failsAfterStep(tester);
    });

    testWidgets('Day to Night: no Day shading is ever painted in Night', (
      tester,
    ) async {
      await shaded(tester);
      api.fieldTileDelay = const Duration(milliseconds: 150);
      // A Day step is still on its way when the mode changes.
      time.seek(w.nowMs + 3 * w.hourMs);
      await tester.pump(const Duration(milliseconds: 20));
      await tester.pumpWidget(app(ColourModeDto.night));
      final night = generation(tester);
      void check() => expect(
        state(tester).debugShown.values.toSet().difference({night}),
        isEmpty,
        reason: 'a Day image is painted in Night',
      );
      check();
      for (var i = 0; i < 10; i++) {
        await step(tester);
        check();
      }
      // The Night tiles came.
      expect(state(tester).debugShown, isNotEmpty);
    });

    testWidgets('Day to Night when the Night tile fails: no Day shading', (
      tester,
    ) async {
      await shaded(tester);
      api.fieldTileError = const BridgeError(
        kind: BridgeErrorKind.notFound,
        message: 'plugin crashed',
      );
      await tester.pumpWidget(app(ColourModeDto.night));
      for (var i = 0; i < 6; i++) {
        expect(state(tester).debugShown, isEmpty);
        await step(tester);
      }
      expect(state(tester).debugShown, isEmpty);
    });

    testWidgets('a failing tile is not asked again on every frame', (
      tester,
    ) async {
      api.fieldTileError = const BridgeError(
        kind: BridgeErrorKind.notFound,
        message: 'plugin crashed',
      );
      // A wash with nothing over it, so each tile is asked by one layer.
      api.fieldLayerList = [
        w.windLayer(
          quantity: FieldQuantityDto.gust,
          look: FieldLookDto.shading,
        ),
      ];
      await pump(tester);
      await step(tester);
      final first = api.fieldTileRequests.length;
      expect(first, greaterThan(0));
      // Small pans rebuild the layer many times within the back-off.
      for (var i = 0; i < 10; i++) {
        await tester.timedDrag(
          find.byType(FlutterMap),
          Offset(i.isEven ? 30 : -30, 0),
          const Duration(milliseconds: 300),
        );
        await step(tester);
      }
      final asked = <(int, int, int), int>{};
      for (final r in api.fieldTileRequests) {
        final k = (r.$2, r.$3, r.$4);
        asked[k] = (asked[k] ?? 0) + 1;
      }
      expect(
        asked.values.where((n) => n > 1),
        isEmpty,
        reason: 'a failed tile was asked again within the back-off',
      );
      // After the back-off the tiles in view are asked again.
      await tester.pump(VectorChartLayerState.retryAfter);
      await step(tester);
      expect(api.fieldTileRequests.length, greaterThan(asked.length));
    });
  });
}
