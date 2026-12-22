// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/overlays.dart';
import 'package:dhruva/map/vector/draw_list.dart';
import 'package:dhruva/map/vector/symbol_atlas.dart';
import 'package:dhruva/map/vector/tile_images.dart';
import 'package:dhruva/map/vector/vector_layer.dart';
import 'package:dhruva/map/vector/vector_painter.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart' hide Path;
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_engine_api.dart';

/// A canvas that records what the painter asks of it.
class RecordingCanvas implements Canvas {
  final calls = <String>[];
  final atlasTransforms = <Float32List>[];
  final clipPaths = <Path>[];
  final clipRectAa = <bool>[];
  final paragraphs = <(ui.Paragraph, Offset)>[];
  int depth = 0;

  @override
  void save() {
    depth++;
    calls.add('save');
  }

  @override
  void restore() {
    depth--;
    calls.add('restore');
  }

  @override
  void transform(Float64List matrix4) => calls.add('transform');

  @override
  void clipRect(
    Rect rect, {
    ui.ClipOp clipOp = ui.ClipOp.intersect,
    bool doAntiAlias = true,
  }) {
    clipRectAa.add(doAntiAlias);
    calls.add('clipRect');
  }

  @override
  void clipPath(Path path, {bool doAntiAlias = true}) {
    clipPaths.add(path);
    calls.add('clipPath');
  }

  @override
  void drawVertices(ui.Vertices vertices, BlendMode blendMode, Paint paint) =>
      calls.add('vertices');

  @override
  void drawPath(Path path, Paint paint) => calls.add('path');

  @override
  void drawRawAtlas(
    ui.Image atlas,
    Float32List rstTransforms,
    Float32List rects,
    Int32List? colors,
    BlendMode? blendMode,
    Rect? cullRect,
    Paint paint,
  ) {
    atlasTransforms.add(Float32List.fromList(rstTransforms));
    calls.add('atlas');
  }

  @override
  void drawParagraph(ui.Paragraph paragraph, Offset offset) {
    paragraphs.add((paragraph, offset));
    calls.add('text');
  }

  @override
  dynamic noSuchMethod(Invocation invocation) =>
      calls.add('other:${invocation.memberName}');
}

/// A 4 x 4 atlas image, made without async decoding.
ui.Image testAtlas() {
  final r = ui.PictureRecorder();
  Canvas(r).drawRect(
    const Rect.fromLTWH(0, 0, 4, 4),
    Paint()..color = const Color(0xFF00FF00),
  );
  return r.endRecording().toImageSync(4, 4);
}

const sym = S52SymbolDto(
  id: 7,
  x: 0,
  y: 0,
  w: 4,
  h: 4,
  pivotX: 2,
  pivotY: 2,
  widthMm: 1.28,
  heightMm: 1.28,
);

/// Tile units of tile (z, x, y) to a point on the map.
LatLng tileUnitsToLatLng(int z, int x, int y, double u, double v) =>
    const Epsg3857().offsetToLatLng(
      Offset(x * 256 + u / 16, y * 256 + v / 16),
      z.toDouble(),
    );

Uint8List listBytes(List<int> body, int count) {
  final b = BytesBuilder()
    ..add('DDL2'.codeUnits)
    ..add(
      (ByteData(4)..setUint32(0, count, Endian.little)).buffer.asUint8List(),
    )
    ..add(body);
  return b.toBytes();
}

List<int> f32(double v) =>
    (ByteData(4)..setFloat32(0, v, Endian.little)).buffer.asUint8List();
List<int> u16(int v) =>
    (ByteData(2)..setUint16(0, v, Endian.little)).buffer.asUint8List();
List<int> u32(int v) =>
    (ByteData(4)..setUint32(0, v, Endian.little)).buffer.asUint8List();

List<int> symbolItem(int id, double x, double y, double rot) => [
  2,
  ...u16(id),
  ...f32(x),
  ...f32(y),
  ...f32(rot),
];

List<int> patternMarkItem(int id, double x, double y) => [
  6,
  ...u16(id),
  ...f32(x),
  ...f32(y),
];

List<int> lineItem() => [
  1,
  ...u16(1),
  ...f32(2),
  0,
  ...u32(2),
  ...f32(0),
  ...f32(2048),
  ...f32(4096),
  ...f32(2048),
];

List<int> trianglesItem() => [
  0,
  ...u16(1),
  255,
  ...u32(3),
  ...f32(0),
  ...f32(0),
  ...f32(4096),
  ...f32(0),
  ...f32(0),
  ...f32(4096),
];

void main() {
  late FakeEngineApi api;
  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  const size = Size(800, 600);
  const center = LatLng(18.92, 72.83);

  Widget mapWith(
    Widget layer, {
    ColourModeDto mode = ColourModeDto.day,
    UiDensity density = UiDensity.comfortable,
    Size view = size,
    MapController? controller,
  }) => MaterialApp(
    theme: DhruvaTheme.of(mode, density: density),
    home: Center(
      child: SizedBox.fromSize(
        size: view,
        child: FlutterMap(
          mapController: controller,
          options: const MapOptions(initialCenter: center, initialZoom: 9),
          children: [layer],
        ),
      ),
    ),
  );

  /// The tiles a 800 x 600 view at zoom 9 shows.
  Set<(int, int, int)> visibleAt9() {
    final c = const Epsg3857().latLngToOffset(center, 9);
    final x0 = ((c.dx - 400) / 256).floor(), x1 = ((c.dx + 400) / 256).floor();
    final y0 = ((c.dy - 300) / 256).floor(), y1 = ((c.dy + 300) / 256).floor();
    return {
      for (var x = x0; x <= x1; x++)
        for (var y = y0; y <= y1; y++) (9, x, y),
    };
  }

  Set<(int, int, int)> requested() => {
    for (final r in api.vectorTileRequests) (r.$1, r.$2, r.$3),
  };

  VectorPainter painterOf(WidgetTester tester) => tester
      .widgetList<CustomPaint>(find.byType(CustomPaint))
      .map((c) => c.painter)
      .whereType<VectorPainter>()
      .single;

  testWidgets('layer_requests_visible_tiles_once', (tester) async {
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
      ),
    );
    for (var i = 0; i < 5; i++) {
      await tester.pump();
    }
    expect(requested(), visibleAt9());
    expect(api.vectorTileRequests.length, visibleAt9().length);
    expect(
      api.vectorTileRequests.every((r) => r.$4 == logicalPxPerMm()),
      isTrue,
    );
    // A rebuild with the same tiles asks for nothing new.
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
      ),
    );
    await tester.pump();
    expect(api.vectorTileRequests.length, visibleAt9().length);
    expect(painterOf(tester).tiles.length, visibleAt9().length);
  });

  for (final (platform, want) in [
    (TargetPlatform.android, 160 / 25.4),
    (TargetPlatform.linux, 96 / 25.4),
  ]) {
    testWidgets('layer_asks_at_the_${platform.name}_density', (tester) async {
      // Ruling R34: Android's logical pixel is 1/160 inch, Linux's 1/96.
      debugDefaultTargetPlatformOverride = platform;
      try {
        await tester.pumpWidget(
          mapWith(
            VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
          ),
        );
        for (var i = 0; i < 5; i++) {
          await tester.pump();
        }
        expect(api.vectorTileRequests, isNotEmpty);
        for (final r in api.vectorTileRequests) {
          expect(r.$4, closeTo(want, 1e-9));
        }
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });
  }

  testWidgets('large_viewport_still_requests_tiles', (tester) async {
    // A 5200 x 4200 view at zoom 9: about 21 x 17 tiles, more than 256.
    const big = Size(5200, 4200);
    tester.view.physicalSize = big;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
        view: big,
      ),
    );
    for (var i = 0; i < 200; i++) {
      await tester.pump();
    }
    final c = const Epsg3857().latLngToOffset(center, 9);
    final nx =
        ((c.dx + big.width / 2) / 256).floor() -
        ((c.dx - big.width / 2) / 256).floor() +
        1;
    final ny =
        ((c.dy + big.height / 2) / 256).floor() -
        ((c.dy - big.height / 2) / 256).floor() +
        1;
    expect(nx * ny, greaterThan(256));
    expect(requested().length, nx * ny);
    // Every tile stays cached and painted: none pushes another out.
    expect(painterOf(tester).tiles.length, nx * ny);
    final state = tester.state<VectorChartLayerState>(
      find.byType(VectorChartLayer),
    );
    expect(state.debugCapacity, 2 * nx * ny);
    await tester.pump();
    expect(api.vectorTileRequests.length, nx * ny);
  });

  testWidgets('no_enc_tile_is_cached_and_not_asked_again', (tester) async {
    api.vectorTileBytes = null;
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
      ),
    );
    for (var i = 0; i < 5; i++) {
      await tester.pump();
    }
    final n = api.vectorTileRequests.length;
    expect(n, visibleAt9().length);
    await tester.pump();
    expect(api.vectorTileRequests.length, n);
    expect(painterOf(tester).tiles, isEmpty);
  });

  testWidgets('tile_that_fails_to_prepare_waits_for_the_back_off', (
    tester,
  ) async {
    // Not a FormatException: any error preparing a tile.
    VectorChartLayerState.debugPrepareTile = (_) => throw StateError('boom');
    addTearDown(() => VectorChartLayerState.debugPrepareTile = null);
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
      ),
    );
    for (var i = 0; i < 5; i++) {
      await tester.pump();
    }
    final n = api.vectorTileRequests.length;
    expect(n, visibleAt9().length);
    // Rebuilds (a GPS fix, a pan back) do not ask for them again.
    for (var i = 0; i < 3; i++) {
      await tester.pumpWidget(
        mapWith(
          VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
        ),
      );
      await tester.pump();
    }
    expect(api.vectorTileRequests.length, n);
    expect(painterOf(tester).tiles, isEmpty);
    // After the back-off they are asked again, once each.
    VectorChartLayerState.debugPrepareTile = null;
    await tester.pump(VectorChartLayerState.retryAfter);
    for (var i = 0; i < 5; i++) {
      await tester.pump();
    }
    expect(api.vectorTileRequests.length, 2 * n);
    expect(painterOf(tester).tiles.length, n);
  });

  testWidgets('tile_the_engine_fails_is_retried_after_a_back_off', (
    tester,
  ) async {
    var failing = true;
    api.onVectorTile = (z, x, y) => failing
        ? Future.error(StateError('cell could not be loaded'))
        : Future.value(FakeEngineApi.drawListSample);
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
      ),
    );
    for (var i = 0; i < 5; i++) {
      await tester.pump();
    }
    final n = visibleAt9().length;
    expect(api.vectorTileRequests.length, n);
    expect(painterOf(tester).tiles, isEmpty);
    // Not asked again on every frame before the back-off ...
    await tester.pump(
      VectorChartLayerState.retryAfter - const Duration(milliseconds: 100),
    );
    expect(api.vectorTileRequests.length, n);
    // ... still failing after it: asked once more, then waits again.
    await tester.pump(const Duration(milliseconds: 100));
    for (var i = 0; i < 5; i++) {
      await tester.pump();
    }
    expect(api.vectorTileRequests.length, 2 * n);
    await tester.pump(const Duration(seconds: 1));
    expect(api.vectorTileRequests.length, 2 * n);
    // The engine recovers: the next retry draws the tiles, and then
    // they are not asked again.
    failing = false;
    await tester.pump(VectorChartLayerState.retryAfter);
    for (var i = 0; i < 5; i++) {
      await tester.pump();
    }
    expect(api.vectorTileRequests.length, 3 * n);
    expect(painterOf(tester).tiles.length, n);
    await tester.pump(VectorChartLayerState.retryAfter * 2);
    expect(api.vectorTileRequests.length, 3 * n);
  });

  testWidgets('layer_paints_in_its_own_repaint_boundary', (tester) async {
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
      ),
    );
    // The layer repaints alone: a GPS fix repainting the boat does not
    // replay the vector draw.
    final boundary = find.descendant(
      of: find.byType(VectorChartLayer),
      matching: find.byType(RepaintBoundary),
    );
    expect(boundary, findsOneWidget);
    expect(
      find.descendant(
        of: boundary,
        matching: find.byWidgetPredicate(
          (w) => w is CustomPaint && w.painter is VectorPainter,
        ),
      ),
      findsOneWidget,
    );
  });

  testWidgets('new_api_symbols_are_used', (tester) async {
    api.s52SymbolList = const [sym];
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
      ),
    );
    await tester.pump();
    expect(painterOf(tester).style.symbols.keys, [7]);
    final other = FakeEngineApi();
    addTearDown(other.close);
    other.s52SymbolList = const [
      S52SymbolDto(
        id: 9,
        x: 0,
        y: 0,
        w: 4,
        h: 4,
        pivotX: 2,
        pivotY: 2,
        widthMm: 1.28,
        heightMm: 1.28,
      ),
    ];
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: other, mode: ColourModeDto.day, generation: 0),
      ),
    );
    await tester.pump();
    expect(painterOf(tester).style.symbols.keys, [9]);
  });

  testWidgets('at_most_four_requests_in_flight', (tester) async {
    final held = <Completer<Uint8List?>>[];
    api.onVectorTile = (z, x, y) {
      final c = Completer<Uint8List?>();
      held.add(c);
      return c.future;
    };
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
      ),
    );
    await tester.pump();
    expect(held.length, 4);
    held.first.complete(FakeEngineApi.drawListSample);
    await tester.pump();
    expect(held.length, 5);
  });

  testWidgets('generation_change_refetches', (tester) async {
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
      ),
    );
    for (var i = 0; i < 5; i++) {
      await tester.pump();
    }
    final first = api.vectorTileRequests.length;
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 1),
      ),
    );
    for (var i = 0; i < 5; i++) {
      await tester.pump();
    }
    expect(api.vectorTileRequests.length, first * 2);
    expect(requested(), visibleAt9());
  });

  testWidgets('stale_generation_tile_is_dropped', (tester) async {
    final held = <Completer<Uint8List?>>[];
    api.onVectorTile = (z, x, y) {
      final c = Completer<Uint8List?>();
      held.add(c);
      return c.future;
    };
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
      ),
    );
    await tester.pump();
    expect(held.length, 4);
    // Charts change while four requests are out.
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 1),
      ),
    );
    for (final c in held.toList()) {
      c.complete(FakeEngineApi.drawListSample);
    }
    await tester.pump();
    await tester.pump();
    final state = tester.state<VectorChartLayerState>(
      find.byType(VectorChartLayer),
    );
    expect(state.debugCachedKeys.where((k) => k.$4 == 0), isEmpty);
    expect(painterOf(tester).tiles, isEmpty);
    // The freed slots go to generation 1's requests.
    expect(held.length, 8);
    for (final c in held.skip(4)) {
      c.complete(FakeEngineApi.drawListSample);
    }
    await tester.pump();
    expect(state.debugCachedKeys, isNotEmpty);
    expect(state.debugCachedKeys.every((k) => k.$4 == 1), isTrue);
  });

  testWidgets('night_uses_night_colours', (tester) async {
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: api, mode: ColourModeDto.night, generation: 0),
        mode: ColourModeDto.night,
      ),
    );
    await tester.pump();
    expect(api.s52ColourRequests, [ColourModeDto.night]);
    expect(api.s52AtlasRequests, [ColourModeDto.night]);
    expect(painterOf(tester).style.mode, ColourModeDto.night);

    // A mode change fetches the new mode's colours and atlas; the tiles
    // are not fetched again.
    final n = api.vectorTileRequests.length;
    await tester.pumpWidget(
      mapWith(
        VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
      ),
    );
    await tester.pump();
    expect(api.s52ColourRequests.last, ColourModeDto.day);
    expect(api.s52AtlasRequests.last, ColourModeDto.day);
    expect(painterOf(tester).style.mode, ColourModeDto.day);
    expect(api.vectorTileRequests.length, n);
  });

  for (final density in UiDensity.values) {
    for (final platform in [TargetPlatform.android, TargetPlatform.linux]) {
      testWidgets('layer_draws_in_${density.name}_on_${platform.name}', (
        tester,
      ) async {
        debugDefaultTargetPlatformOverride = platform;
        try {
          await tester.pumpWidget(
            mapWith(
              VectorChartLayer(
                api: api,
                mode: ColourModeDto.dusk,
                generation: 0,
              ),
              mode: ColourModeDto.dusk,
              density: density,
            ),
          );
          for (var i = 0; i < 5; i++) {
            await tester.pump();
          }
          expect(tester.takeException(), isNull);
          expect(painterOf(tester).tiles.length, visibleAt9().length);
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      });
    }
  }

  group('painter', () {
    late ui.Image atlas;
    setUpAll(() {
      TestWidgetsFlutterBinding.ensureInitialized();
      atlas = testAtlas();
    });

    VectorStyle style() => VectorStyle(
      mode: ColourModeDto.day,
      rgba: Uint8List.fromList(const [0, 0, 0, 255, 10, 20, 30, 255]),
      symbols: const [sym],
      atlas: atlas,
    );

    MapCamera camera({double rotation = 0, double zoom = 9}) => MapCamera(
      crs: const Epsg3857(),
      center: center,
      zoom: zoom,
      rotation: rotation,
      nonRotatedSize: size,
    );

    (int, int, int) centreTile() {
      final c = const Epsg3857().latLngToOffset(center, 9);
      return (9, (c.dx / 256).floor(), (c.dy / 256).floor());
    }

    test('symbols_stay_upright_when_map_rotated', () {
      final (z, x, y) = centreTile();
      final list = DrawList.decode(
        listBytes([
          ...symbolItem(7, 2048, 2048, 0),
          ...symbolItem(7, 1024, 1024, 45),
        ], 2),
      );
      final cam = camera(rotation: 30);
      final canvas = RecordingCanvas();
      VectorPainter(
        camera: cam,
        tiles: [VectorTileView(z, x, y, PreparedTile(list))],
        style: style(),
      ).paint(canvas, size);

      final t = canvas.atlasTransforms.single;
      expect(t.length, 8);
      final k = 1.28 * logicalPxPerMm() / 4;
      // Plain symbol: no rotation on screen, the right size.
      expect(t[0], closeTo(k, 1e-4));
      expect(t[1], closeTo(0, 1e-4));
      // The pivot lands on the anchor, as flutter_map places that point.
      final at = cam.latLngToScreenOffset(
        tileUnitsToLatLng(z, x, y, 2048, 2048),
      );
      expect(t[0] * 2 - t[1] * 2 + t[2], closeTo(at.dx, 0.05));
      expect(t[1] * 2 + t[0] * 2 + t[3], closeTo(at.dy, 0.05));
      // A charted bearing turns with the map: 30 + 45 on screen.
      final angle = math.atan2(t[5], t[4]) * 180 / math.pi;
      expect(angle, closeTo(75, 1e-3));
      expect(math.sqrt(t[4] * t[4] + t[5] * t[5]), closeTo(k, 1e-4));
    });

    test('labels_paint_after_all_geometry', () {
      final (z, x, y) = centreTile();
      final list = DrawList.decode(
        listBytes([...trianglesItem(), ...symbolItem(7, 4090, 2048, 0)], 2),
      );
      final canvas = RecordingCanvas();
      VectorPainter(
        camera: camera(),
        tiles: [
          VectorTileView(z, x, y, PreparedTile(list)),
          VectorTileView(z, x + 1, y, PreparedTile(list)),
        ],
        style: style(),
      ).paint(canvas, size);
      final drawn = canvas.calls
          .where((c) => c == 'vertices' || c == 'atlas')
          .toList();
      expect(drawn, ['vertices', 'vertices', 'atlas', 'atlas']);
      // Tile clips are not anti-aliased, so neighbours meet without a seam.
      expect(canvas.clipRectAa, everyElement(isFalse));
      expect(canvas.depth, 0);
    });

    test('pattern_marks_paint_between_their_area_and_lines', () {
      // Issue #22: a bitmap pattern's marks are part of the area, drawn
      // after its fill and under the lines that follow, cut at the tile
      // edge; point symbols still wait for the label pass.
      final (z, x, y) = centreTile();
      final list = DrawList.decode(
        listBytes([
          ...trianglesItem(),
          ...patternMarkItem(7, 1024, 1024),
          ...patternMarkItem(7, 4094, 1024),
          ...lineItem(),
          ...symbolItem(7, 2048, 3000, 0),
        ], 5),
      );
      final canvas = RecordingCanvas();
      VectorPainter(
        camera: camera(),
        tiles: [VectorTileView(z, x, y, PreparedTile(list))],
        style: style(),
      ).paint(canvas, size);
      final drawn = canvas.calls
          .where((c) => c == 'vertices' || c == 'atlas' || c == 'path')
          .toList();
      expect(drawn, ['vertices', 'atlas', 'path', 'atlas']);
      // The marks, in one batch, then the point symbol alone.
      expect(canvas.atlasTransforms.map((t) => t.length ~/ 4), [2, 1]);
      // The marks are cut to the tile: a clip comes between the fill and
      // them.
      final marks = canvas.calls.indexOf('atlas');
      expect(
        canvas.calls.sublist(canvas.calls.indexOf('vertices'), marks),
        contains('clipRect'),
      );
      expect(canvas.depth, 0);
    });

    test('pattern_marks_wait_for_the_atlas', () {
      // A tile drawn into an image before the atlas is decoded is drawn
      // again once it is, so its marks show.
      final (z, x, y) = centreTile();
      final list = DrawList.decode(
        listBytes([...trianglesItem(), ...patternMarkItem(7, 1024, 1024)], 2),
      );
      final tile = PreparedTile(list);
      final images = VectorTileImages();
      final noAtlas = VectorStyle(
        mode: ColourModeDto.day,
        rgba: Uint8List.fromList(const [0, 0, 0, 255, 10, 20, 30, 255]),
        symbols: const [sym],
      );
      void paintWith(VectorStyle s) => VectorPainter(
        camera: camera(),
        tiles: [VectorTileView(z, x, y, tile)],
        style: s,
        images: images,
      ).paint(RecordingCanvas(), size);
      paintWith(noAtlas);
      expect(images.debugRenders, 1);
      paintWith(noAtlas);
      expect(images.debugRenders, 1);
      paintWith(style());
      expect(images.debugRenders, 2);
      images.clear();
    });

    test('clip_out_covers_view_and_reset_restores', () {
      final (z, x, y) = centreTile();
      final ring = [
        ...u32(3),
        ...f32(0),
        ...f32(0),
        ...f32(2048),
        ...f32(0),
        ...f32(2048),
        ...f32(2048),
      ];
      final list = DrawList.decode(
        listBytes([
          ...trianglesItem(),
          4, ...u32(1), ...ring, //
          ...trianglesItem(),
          5,
          ...symbolItem(7, 2048, 2048, 0),
        ], 5),
      );
      final canvas = RecordingCanvas();
      VectorPainter(
        camera: camera(),
        tiles: [VectorTileView(z, x, y, PreparedTile(list))],
        style: style(),
      ).paint(canvas, size);
      // Once, for the geometry pass: the labels come after the reset, so
      // the label pass needs no clip.
      expect(canvas.clipPaths.length, 1);
      final p = canvas.clipPaths.first;
      expect(p.fillType, PathFillType.evenOdd);
      // In tile units, far beyond the tile: it covers the whole view.
      expect(p.getBounds().left, lessThan(-100000));
      expect(p.getBounds().right, greaterThan(100000));
      // A point of the ring is cut; one outside it is not.
      expect(p.contains(const Offset(1500, 500)), isFalse);
      expect(p.contains(const Offset(3000, 3000)), isTrue);
      expect(canvas.depth, 0);
      expect(canvas.atlasTransforms.length, 1);
    });

    test('text_is_upright_and_justified', () {
      final (z, x, y) = centreTile();
      List<int> text(int hjust, int vjust) => [
        3,
        ...u32(2),
        ...'AB'.codeUnits,
        ...f32(2048),
        ...f32(2048),
        ...f32(3),
        ...f32(-2),
        ...f32(10),
        ...u16(0),
        hjust,
        vjust,
        0,
      ];
      // Left-top and right-bottom boxes only touch; the centred one would
      // overlap both (and be left out), so it is painted on its own.
      final list = DrawList.decode(
        listBytes([...text(3, 3), ...text(2, 1)], 2),
      );
      final centred = DrawList.decode(listBytes(text(1, 2), 1));
      final cam = camera(rotation: 30);
      final canvas = RecordingCanvas();
      for (final l in [list, centred]) {
        VectorPainter(
          camera: cam,
          tiles: [VectorTileView(z, x, y, PreparedTile(l))],
          style: style(),
        ).paint(canvas, size);
      }
      expect(canvas.paragraphs.length, 3);
      final at = cam.latLngToScreenOffset(
        tileUnitsToLatLng(z, x, y, 2048, 2048),
      );
      final rx = at.dx + 3, ry = at.dy - 2;
      final (p0, o0) = canvas.paragraphs[0];
      final w = p0.maxIntrinsicWidth, h = p0.height;
      // Left, top.
      expect(o0.dx, (rx).roundToDouble());
      expect(o0.dy, (ry).roundToDouble());
      // Right, bottom.
      final o1 = canvas.paragraphs[1].$2;
      expect(o1.dx, (rx - w).roundToDouble());
      expect(o1.dy, (ry - h).roundToDouble());
      // Centre, centre.
      final o2 = canvas.paragraphs[2].$2;
      expect(o2.dx, (rx - w / 2).roundToDouble());
      expect(o2.dy, (ry - h / 2).roundToDouble());
      // No canvas rotation: the text is drawn upright.
      expect(canvas.calls.where((c) => c == 'transform').length, lessThan(3));
    });

    /// A text item: [text] at (u, v), 10 px, left-top justified;
    /// [important] as the engine marks S-52 text groups under 20.
    List<int> textAt(
      double u,
      double v, {
      String text = 'WWWW',
      bool important = false,
    }) => [
      3,
      ...u32(text.length),
      ...text.codeUnits,
      ...f32(u),
      ...f32(v),
      ...f32(0),
      ...f32(0),
      ...f32(10),
      ...u16(0),
      3,
      3,
      if (important) 1 else 0,
    ];

    test('important_text_of_a_later_tile_wins_over_a_name', () {
      // Ruling R35: a name in an earlier tile overlapping a bridge
      // clearance in a later tile leaves the clearance drawn.
      final (z, x, y) = centreTile();
      final left = PreparedTile(
        DrawList.decode(listBytes(textAt(4080, 2048, text: 'Name'), 1)),
      );
      final right = PreparedTile(
        DrawList.decode(
          listBytes(textAt(16, 2048, text: 'clr 12.0', important: true), 1),
        ),
      );
      final canvas = RecordingCanvas();
      VectorPainter(
        camera: camera(),
        tiles: [
          VectorTileView(z, x, y, left),
          VectorTileView(z, x + 1, y, right),
        ],
        style: style(),
      ).paint(canvas, size);
      expect(canvas.paragraphs.length, 1);
      final at = camera().latLngToScreenOffset(
        tileUnitsToLatLng(z, x + 1, y, 16, 2048),
      );
      expect(
        canvas.paragraphs.single.$2.dx,
        closeTo(at.dx.roundToDouble(), 0.5),
      );
    });

    test('overlapping_texts_of_neighbouring_tiles_draw_once', () {
      // Ruling R33: the left tile's text runs past its edge onto the right
      // tile's text. One is drawn: the left tile's, whatever order the
      // tiles come in, on every frame.
      final (z, x, y) = centreTile();
      final left = PreparedTile(
        DrawList.decode(listBytes(textAt(4080, 2048), 1)),
      );
      final right = PreparedTile(
        DrawList.decode(
          listBytes([...textAt(16, 2048), ...symbolItem(7, 16, 2048, 0)], 2),
        ),
      );
      final at = camera().latLngToScreenOffset(
        tileUnitsToLatLng(z, x, y, 4080, 2048),
      );
      for (final order in [
        [VectorTileView(z, x, y, left), VectorTileView(z, x + 1, y, right)],
        [VectorTileView(z, x + 1, y, right), VectorTileView(z, x, y, left)],
      ]) {
        final painter = VectorPainter(
          camera: camera(),
          tiles: order,
          style: style(),
        );
        for (var frame = 0; frame < 2; frame++) {
          final canvas = RecordingCanvas();
          painter.paint(canvas, size);
          expect(canvas.paragraphs.length, 1);
          expect(
            canvas.paragraphs.single.$2.dx,
            closeTo(at.dx.roundToDouble(), 0.5),
          );
          // The symbol under the dropped text is still drawn.
          expect(canvas.atlasTransforms.length, 1);
        }
      }
    });

    test('texts_of_neighbouring_tiles_that_do_not_overlap_both_draw', () {
      final (z, x, y) = centreTile();
      final left = PreparedTile(
        DrawList.decode(listBytes(textAt(2048, 2048), 1)),
      );
      final right = PreparedTile(
        DrawList.decode(listBytes(textAt(2048, 2048), 1)),
      );
      final canvas = RecordingCanvas();
      VectorPainter(
        camera: camera(),
        tiles: [
          VectorTileView(z, x, y, left),
          VectorTileView(z, x + 1, y, right),
        ],
        style: style(),
      ).paint(canvas, size);
      expect(canvas.paragraphs.length, 2);
    });

    test('symbols_of_a_tile_draw_in_one_batch', () {
      final (z, x, y) = centreTile();
      final text = [
        3,
        ...u32(1),
        ...'A'.codeUnits,
        ...f32(100),
        ...f32(100),
        ...f32(0),
        ...f32(0),
        ...f32(10),
        ...u16(0),
        1,
        1,
        0,
      ];
      final list = DrawList.decode(
        listBytes([
          ...symbolItem(7, 100, 100, 0),
          ...text,
          ...symbolItem(7, 300, 300, 0),
          ...symbolItem(99, 300, 300, 0), // unknown: not drawn
        ], 4),
      );
      final canvas = RecordingCanvas();
      VectorPainter(
        camera: camera(),
        tiles: [VectorTileView(z, x, y, PreparedTile(list))],
        style: style(),
      ).paint(canvas, size);
      expect(canvas.calls.where((c) => c == 'atlas' || c == 'text'), [
        'atlas',
        'text',
      ]);
      expect(canvas.atlasTransforms.single.length, 8);
    });

    test('label_pass_skips_clips_a_reset_undoes', () {
      final (z, x, y) = centreTile();
      final clip = [
        4, ...u32(1), ...u32(3), //
        ...f32(0), ...f32(0), ...f32(2048), ...f32(0), ...f32(2048),
        ...f32(2048),
      ];
      // A clip with a label under it, then one with none before the
      // reset: only the first is replayed for labels.
      final list = DrawList.decode(
        listBytes([
          ...clip,
          ...symbolItem(7, 3000, 3000, 0),
          ...clip,
          ...trianglesItem(),
          5,
          ...symbolItem(7, 2048, 2048, 0),
        ], 6),
      );
      final canvas = RecordingCanvas();
      VectorPainter(
        camera: camera(),
        tiles: [VectorTileView(z, x, y, PreparedTile(list))],
        style: style(),
      ).paint(canvas, size);
      // Geometry: both clips. Labels: the first only.
      expect(canvas.clipPaths.length, 3);
      expect(canvas.atlasTransforms.length, 2);
      expect(canvas.depth, 0);
    });

    test('should_repaint_only_on_a_real_change', () {
      final (z, x, y) = centreTile();
      final list = DrawList.decode(listBytes(trianglesItem(), 1));
      final a = PreparedTile(list), b = PreparedTile(list);
      final cam = camera();
      final st = style();
      VectorPainter painter(List<VectorTileView> tiles, {MapCamera? c}) =>
          VectorPainter(camera: c ?? cam, tiles: tiles, style: st);
      final old = painter([VectorTileView(z, x, y, a)]);
      // A new list with the same tiles (every build makes one).
      expect(painter([VectorTileView(z, x, y, a)]).shouldRepaint(old), isFalse);
      expect(painter([VectorTileView(z, x, y, b)]).shouldRepaint(old), isTrue);
      expect(
        painter([VectorTileView(z, x + 1, y, a)]).shouldRepaint(old),
        isTrue,
      );
      expect(painter([]).shouldRepaint(old), isTrue);
      expect(
        painter([
          VectorTileView(z, x, y, a),
        ], c: camera(zoom: 9.5)).shouldRepaint(old),
        isTrue,
      );
      expect(
        VectorPainter(
          camera: cam,
          tiles: [VectorTileView(z, x, y, a)],
          style: style(),
        ).shouldRepaint(old),
        isTrue,
      );
    });

    test('dash_phase_runs_on_across_vertices', () {
      // A 10-unit leg then another; 4 on, 3 off.
      final runs = dashPolyline(
        Float32List.fromList([0, 0, 10, 0, 10, 10]),
        4,
        3,
      );
      expect(
        [for (final r in runs) r.toList()],
        [
          [0, 0, 4, 0],
          [7, 0, 10, 0, 10, 1],
          [10, 4, 10, 8],
        ],
      );
    });
  });

  testWidgets('layer_below_route_overlays', (tester) async {
    api.routes['r'] = RouteDto(
      id: 'r',
      name: 'Run',
      points: const [
        WaypointDto(id: 'a', name: 'A', pos: LatLonDto(lat: 18.9, lon: 72.8)),
        WaypointDto(id: 'b', name: 'B', pos: LatLonDto(lat: 18.95, lon: 72.85)),
      ],
    );
    api.activeId = 'r';
    await tester.pumpWidget(DhruvaApp(api: api));
    await tester.pump(const Duration(milliseconds: 100));
    final children = tester
        .widget<FlutterMap>(find.byType(FlutterMap))
        .children;
    int at<T>() => children.indexWhere((w) => w is T);
    expect(at<TileLayer>(), 0);
    expect(at<VectorChartLayer>(), 1);
    expect(at<ActiveRouteLayer>(), greaterThan(1));
    expect(at<BoatLayer>(), greaterThan(at<VectorChartLayer>()));
  });

  group('tile images', () {
    VectorChartLayerState stateOf(WidgetTester tester) =>
        tester.state<VectorChartLayerState>(find.byType(VectorChartLayer));

    Future<void> showTiles(WidgetTester tester) async {
      for (var i = 0; i < 8; i++) {
        await tester.pump();
      }
    }

    testWidgets('layer_draws_tiles_from_images', (tester) async {
      tester.view.devicePixelRatio = 1.5;
      addTearDown(tester.view.resetDevicePixelRatio);
      await tester.pumpWidget(
        mapWith(
          VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
        ),
      );
      await showTiles(tester);
      final p = painterOf(tester);
      expect(p.images, same(stateOf(tester).debugImages));
      expect(p.devicePixelRatio, 1.5);
      expect(p.settled, isTrue);
      expect(stateOf(tester).debugImages.length, visibleAt9().length);
    });

    testWidgets('moving_map_is_unsettled_until_it_stops', (tester) async {
      final ctl = MapController();
      await tester.pumpWidget(
        mapWith(
          VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
          controller: ctl,
        ),
      );
      await showTiles(tester);
      expect(painterOf(tester).settled, isTrue);
      ctl.move(const LatLng(18.93, 72.84), 9.2);
      await tester.pump();
      expect(painterOf(tester).settled, isFalse);
      await tester.pump(VectorChartLayerState.settleAfter ~/ 2);
      ctl.move(const LatLng(18.931, 72.84), 9.2);
      await tester.pump();
      await tester.pump(VectorChartLayerState.settleAfter ~/ 2);
      expect(painterOf(tester).settled, isFalse, reason: 'still moving');
      await tester.pump(VectorChartLayerState.settleAfter);
      expect(painterOf(tester).settled, isTrue);
    });

    testWidgets('images_left_over_are_drawn_next_frame', (tester) async {
      await tester.pumpWidget(
        mapWith(
          VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
          view: const Size(1600, 1200),
        ),
      );
      final images = stateOf(tester).debugImages;
      for (var i = 0; i < 40 && images.length < 20; i++) {
        await tester.pump();
      }
      // More tiles than one frame may draw: the layer asked for frames
      // until every tile has its image.
      expect(images.length, greaterThan(images.rendersPerFrame));
      expect(images.length, painterOf(tester).tiles.length);
      expect(images.wantsMore, isFalse);
    });

    testWidgets('generation_change_frees_the_images', (tester) async {
      await tester.pumpWidget(
        mapWith(
          VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
        ),
      );
      await showTiles(tester);
      final images = stateOf(tester).debugImages;
      expect(images.length, greaterThan(0));
      api.onVectorTile = (z, x, y) => Completer<Uint8List?>().future;
      await tester.pumpWidget(
        mapWith(
          VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 1),
        ),
      );
      await tester.pump();
      expect(images.length, 0);
      expect(images.bytes, 0);
    });

    testWidgets('dispose_frees_the_images', (tester) async {
      await tester.pumpWidget(
        mapWith(
          VectorChartLayer(api: api, mode: ColourModeDto.day, generation: 0),
        ),
      );
      await showTiles(tester);
      final images = stateOf(tester).debugImages;
      expect(images.length, greaterThan(0));
      await tester.pumpWidget(const SizedBox());
      expect(images.length, 0);
    });
  });
}
