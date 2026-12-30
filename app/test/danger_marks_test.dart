// SPDX-License-Identifier: GPL-3.0-or-later

// A tint over the chart leaves it clear around rocks, wrecks and other
// dangers (issue #259).

import 'dart:async';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/vector/danger_marks.dart';
import 'package:dhruva/map/vector/vector_layer.dart';
import 'package:dhruva/plugins/field_layer.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

const _green = Color(0xFF00FF00);
const _red = Color(0xFFFF0000);

Future<Uint8List> _png(Color colour, int size) async {
  final r = ui.PictureRecorder();
  Canvas(r).drawRect(
    Rect.fromLTWH(0, 0, size.toDouble(), size.toDouble()),
    Paint()..color = colour,
  );
  final image = await r.endRecording().toImage(size, size);
  final data = await image.toByteData(format: ui.ImageByteFormat.png);
  image.dispose();
  return data!.buffer.asUint8List();
}

S52SymbolDto _symbol(int id) => S52SymbolDto(
  id: id,
  x: 0,
  y: 0,
  w: 16,
  h: 16,
  pivotX: 8,
  pivotY: 8,
  widthMm: 3,
  heightMm: 3,
);

/// A draw list: point symbols, then what is to be left clear (a disc on one
/// point, a band along more), then filled triangles come first of all.
Uint8List _list({
  List<(int, double, double)> symbols = const [],
  List<(double, List<(double, double)>)> clears = const [],
  bool fill = false,
  bool line = false,
  bool dot = false,
  // Opaque areas as the chart's: colour id and a rect in tile units.
  List<(int, Rect)> areas = const [],
}) {
  final b = BytesBuilder();
  List<int> u16(int v) =>
      (ByteData(2)..setUint16(0, v, Endian.little)).buffer.asUint8List();
  List<int> u32(int v) =>
      (ByteData(4)..setUint32(0, v, Endian.little)).buffer.asUint8List();
  List<int> f32(double v) =>
      (ByteData(4)..setFloat32(0, v, Endian.little)).buffer.asUint8List();
  List<int> points(List<(double, double)> p) => [
    ...u32(p.length),
    for (final (x, y) in p) ...[...f32(x), ...f32(y)],
  ];
  b.add('DDL3'.codeUnits);
  b.add(
    u32(
      symbols.length +
          clears.length +
          areas.length +
          (fill ? 1 : 0) +
          (dot ? 1 : 0) +
          (line ? 1 : 0),
    ),
  );
  for (final (colour, r) in areas) {
    b.add([0, ...u16(colour), 255]);
    b.add(
      points([
        (r.left, r.top),
        (r.right, r.top),
        (r.right, r.bottom),
        (r.left, r.top),
        (r.right, r.bottom),
        (r.left, r.bottom),
      ]),
    );
  }
  if (fill) {
    // The whole tile, colour 1.
    // As strong as a plugin's area may be.
    b.add([0, ...u16(1), 128]);
    b.add(
      points([
        (0, 0),
        (4096, 0),
        (4096, 4096),
        (0, 0),
        (4096, 4096),
        (0, 4096),
      ]),
    );
  }
  if (dot) {
    // A plugin's point symbol, opaque, 6 px square above the rock's middle.
    b.add([0, ...u16(2), 255]);
    b.add(
      points([
        (976, 1904),
        (1072, 1904),
        (1072, 2000),
        (976, 1904),
        (1072, 2000),
        (976, 2000),
      ]),
    );
  }
  if (line) {
    // Across the tile's middle, 4 px, colour 2.
    b.add([
      1,
      ...u16(2),
      ...f32(4),
      0,
      ...points([(0, 2048), (4096, 2048)]),
    ]);
  }
  for (final (id, u, v) in symbols) {
    b.add([2, ...u16(id), ...f32(u), ...f32(v), ...f32(0), ...f32(1)]);
  }
  for (final (radius, p) in clears) {
    b.add([7, ...f32(radius), ...points(p)]);
  }
  return b.toBytes();
}

/// The middle of tile (9, 358, 228), the map's centre.
final _centre = const Epsg3857().offsetToLatLng(
  const Offset(358 * 256 + 128, 228 * 256 + 128),
  9,
);

void main() {
  const view = Size(256, 256);
  // Tile units are 4096 to 256 px: a rock 64 px left of the middle of each
  // tile, a buoy (not a danger) 64 px right of it, and a danger line down the
  // tile at its middle.
  const rock = Offset(64, 128);
  const buoy = Offset(192, 128);
  const onLine = Offset(128, 40);

  for (final mode in ColourModeDto.values) {
    for (final density in [UiDensity.compact, UiDensity.comfortable]) {
      testWidgets('the wash is clear over a rock, ${mode.name} '
          '${density.name}', (tester) async {
        final api = FakeEngineApi();
        addTearDown(api.close);
        final marks = DangerMarks();
        addTearDown(marks.dispose);
        late Uint8List atlas, red;
        await tester.runAsync(() async {
          atlas = await _png(_green, 16);
          red = await _png(_red, 256);
        });
        api.fieldTileResult = FieldTileDto(png: true, bytes: red);
        var chart = true;
        Widget page() => MaterialApp(
          theme: DhruvaTheme.of(mode, density: density),
          home: Center(
            child: RepaintBoundary(
              key: const Key('shot'),
              child: SizedBox.fromSize(
                size: view,
                child: FlutterMap(
                  options: MapOptions(initialCenter: _centre, initialZoom: 9),
                  children: [
                    if (chart)
                      VectorChartLayer(
                        api: api,
                        mode: mode,
                        generation: 0,
                        dangerMarks: marks,
                        tileSource: (z, x, y, ppm) async => _list(
                          symbols: [(7, 1024, 2048), (8, 3072, 2048)],
                          clears: [
                            (11, [(1024, 2048)]),
                            (6, [(2048, 0), (2048, 4096)]),
                          ],
                        ),
                        colourSource: (_) => Uint8List(72),
                        atlasSource: (_) => (atlas, [_symbol(7), _symbol(8)]),
                      ),
                    FieldPngLayer(
                      api: api,
                      layer: 'x',
                      mode: mode,
                      generation: 0,
                      chartMs: 0,
                      dangerMarks: marks,
                    ),
                  ],
                ),
              ),
            ),
          ),
        );
        Future<void> settle() async {
          for (var i = 0; i < 6; i++) {
            await tester.runAsync(
              () => Future<void>.delayed(const Duration(milliseconds: 20)),
            );
            await tester.pump();
          }
        }

        Future<Color Function(Offset)> shot() async {
          final boundary = tester.renderObject<RenderRepaintBoundary>(
            find.byKey(const Key('shot')),
          );
          late ByteData data;
          await tester.runAsync(() async {
            final image = await boundary.toImage();
            data = (await image.toByteData())!;
            image.dispose();
          });
          return (p) {
            final i = (p.dy.toInt() * view.width.toInt() + p.dx.toInt()) * 4;
            return Color.fromARGB(
              255,
              data.getUint8(i),
              data.getUint8(i + 1),
              data.getUint8(i + 2),
            );
          };
        }

        await tester.pumpWidget(page());
        await settle();
        var at = await shot();
        expect(at(rock), _green, reason: 'the rock is not tinted');
        expect(at(buoy), _red, reason: 'a buoy is under the wash');
        expect(at(rock + const Offset(40, 0)), _red, reason: 'only a halo');
        expect(at(onLine), isNot(_red), reason: 'clear along a danger line');
        expect(at(onLine + const Offset(20, 0)), _red);

        // The chart goes: so does its clear patch.
        chart = false;
        await tester.pumpWidget(page());
        await settle();
        at = await shot();
        expect(at(rock), _red);
      });
    }
  }

  for (final mode in ColourModeDto.values) {
    testWidgets('a plugin fill is cut over a danger, its line is not, '
        '${mode.name}', (tester) async {
      final api = FakeEngineApi();
      addTearDown(api.close);
      final marks = DangerMarks();
      addTearDown(marks.dispose);
      late Uint8List atlas;
      await tester.runAsync(() async => atlas = await _png(_green, 16));
      // Colour 0 unused, 1 the fill (red), 2 the line (blue).
      final colours = Uint8List(72)
        ..setAll(4, [255, 0, 0, 255, 0, 0, 255, 255]);
      await tester.pumpWidget(
        MaterialApp(
          theme: DhruvaTheme.of(mode),
          home: Center(
            child: RepaintBoundary(
              key: const Key('shot'),
              child: SizedBox.fromSize(
                size: view,
                child: FlutterMap(
                  options: MapOptions(initialCenter: _centre, initialZoom: 9),
                  children: [
                    VectorChartLayer(
                      api: api,
                      mode: mode,
                      generation: 0,
                      dangerMarks: marks,
                      tileSource: (z, x, y, ppm) async => _list(
                        clears: [
                          (11, [(1024, 2048)]),
                        ],
                      ),
                      colourSource: (_) => colours,
                      atlasSource: (_) => (atlas, [_symbol(7)]),
                    ),
                    VectorChartLayer(
                      api: api,
                      mode: mode,
                      generation: 0,
                      keepClear: marks,
                      tileSource: (z, x, y, ppm) async =>
                          _list(fill: true, line: true, dot: true),
                      colourSource: (_) => colours,
                      atlasSource: (_) => (atlas, [_symbol(7)]),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      );
      for (var i = 0; i < 6; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await tester.pump();
      }
      final boundary = tester.renderObject<RenderRepaintBoundary>(
        find.byKey(const Key('shot')),
      );
      late ByteData data;
      await tester.runAsync(() async {
        final image = await boundary.toImage();
        data = (await image.toByteData())!;
        image.dispose();
      });
      (int, int, int) at(Offset p) {
        final i = (p.dy.toInt() * view.width.toInt() + p.dx.toInt()) * 4;
        return (data.getUint8(i), data.getUint8(i + 1), data.getUint8(i + 2));
      }

      final filled = at(rock + const Offset(0, -40));
      expect(filled.$1, greaterThan(100), reason: 'filled');
      expect(at(rock + const Offset(8, -6)), isNot(filled));
      expect(at(rock), (0, 0, 255), reason: 'the plugin\'s line is whole');
      expect(at(rock + const Offset(0, -5)), (
        0,
        0,
        255,
      ), reason: 'and so is its point symbol');
    });
  }

  group('the wash over shallow water', () {
    // Colour ids: 1 shallow, 2 deep, 3 land. All drawn pure blue but for
    // land, so a pixel says how much of the red wash lies on it.
    final colours = Uint8List(72)
      ..setAll(4, [0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255]);
    // Shallow over the left half with a piece of land in it, deep over the
    // third quarter, no chart in the last one. A rock in the shallow water.
    Uint8List chart() => _list(
      areas: [
        (1, const Rect.fromLTRB(0, 0, 2048, 4096)),
        (2, const Rect.fromLTRB(2048, 0, 3072, 4096)),
        (3, const Rect.fromLTRB(256, 256, 768, 768)),
      ],
      clears: [
        (11, [(1024, 2048)]),
      ],
    );
    const shallow = Offset(100, 200);
    const land = Offset(32, 32);
    const deep = Offset(160, 128);
    const outside = Offset(230, 128);

    void expectWash(Color Function(Offset) at, Offset p, double part) {
      final c = at(p);
      expect(c.r * 255, closeTo(255 * part, 2), reason: 'red at $p');
      expect(c.b * 255, closeTo(255 * (1 - part), 2), reason: 'blue at $p');
    }

    late FakeEngineApi api;
    late DangerMarks marks;
    late Uint8List atlas, red;

    setUp(() {
      api = FakeEngineApi()..shallowColours = [1];
      marks = DangerMarks();
    });
    tearDown(() {
      marks.dispose();
      api.close();
    });

    Future<void> images(WidgetTester tester) => tester.runAsync(() async {
      atlas = await _png(_green, 16);
      red = await _png(_red, 256);
      api.fieldTileResult = FieldTileDto(png: true, bytes: red);
    });

    VectorChartLayer layer(
      Future<Uint8List?> Function() tile, {
      int? band,
      int generation = 0,
    }) => VectorChartLayer(
      key: ValueKey(('chart', band)),
      api: api,
      mode: ColourModeDto.day,
      band: band,
      generation: generation,
      dangerMarks: marks,
      tileSource: (z, x, y, ppm) => tile(),
      colourSource: (_) => colours,
      atlasSource: (_) => (atlas, [_symbol(7)]),
    );

    Future<Color Function(Offset)> show(
      WidgetTester tester,
      List<Widget> charts, {
      ColourModeDto mode = ColourModeDto.day,
      UiDensity density = UiDensity.compact,
      double rotation = 0,
      int generation = 0,
    }) async {
      await tester.pumpWidget(
        MaterialApp(
          theme: DhruvaTheme.of(mode, density: density),
          home: Center(
            child: RepaintBoundary(
              key: const Key('shot'),
              child: SizedBox.fromSize(
                size: view,
                child: FlutterMap(
                  options: MapOptions(
                    initialCenter: _centre,
                    initialZoom: 9,
                    initialRotation: rotation,
                  ),
                  children: [
                    ...charts,
                    FieldPngLayer(
                      api: api,
                      layer: 'x',
                      mode: mode,
                      generation: generation,
                      chartMs: 0,
                      dangerMarks: marks,
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      );
      for (var i = 0; i < 6; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await tester.pump();
      }
      final boundary = tester.renderObject<RenderRepaintBoundary>(
        find.byKey(const Key('shot')),
      );
      late ByteData data;
      await tester.runAsync(() async {
        final image = await boundary.toImage();
        data = (await image.toByteData())!;
        image.dispose();
      });
      return (p) {
        final i = (p.dy.toInt() * view.width.toInt() + p.dx.toInt()) * 4;
        return Color.fromARGB(
          255,
          data.getUint8(i),
          data.getUint8(i + 1),
          data.getUint8(i + 2),
        );
      };
    }

    for (final mode in ColourModeDto.values) {
      for (final density in UiDensity.values) {
        testWidgets('is at half strength, ${mode.name} ${density.name}', (
          tester,
        ) async {
          await images(tester);
          final charts = [layer(() async => chart())];
          var at = await show(tester, charts, mode: mode, density: density);
          expectWash(at, shallow, 0.5);
          expectWash(at, deep, 1);
          expectWash(at, land, 1);
          expect(at(outside), _red, reason: 'no chart there');
          expectWash(at, rock, 0);

          // The chart goes: so does the fainter patch.
          at = await show(tester, const [], mode: mode, density: density);
          expect(at(shallow), _red);
        });
      }
    }

    testWidgets('a finer chart\'s deep water covers coarse shallows', (
      tester,
    ) async {
      await images(tester);
      // The coarse chart, band 1, comes last: the order is the bands', not
      // the order the tiles arrived in.
      final late = Completer<Uint8List?>();
      final charts = [
        layer(() => late.future, band: 1),
        layer(
          () async =>
              _list(areas: [(2, const Rect.fromLTRB(0, 0, 2048, 4096))]),
          band: 0,
        ),
      ];
      await show(tester, charts);
      late.complete(_list(areas: [(1, const Rect.fromLTRB(0, 0, 4096, 4096))]));
      final at = await show(tester, charts);
      expectWash(at, shallow, 1);
      expectWash(at, deep, 0.5);
    });

    testWidgets('turns with the map', (tester) async {
      await images(tester);
      // A quarter turn clockwise: the left of the chart is at the top.
      final at = await show(tester, [layer(() async => chart())], rotation: 90);
      expectWash(at, const Offset(80, 100), 0.5);
      expectWash(at, const Offset(128, 160), 1);
    });

    testWidgets('follows new settings', (tester) async {
      await images(tester);
      var at = await show(tester, [layer(() async => chart())]);
      expectWash(at, shallow, 0.5);
      // A new safety depth: the engine names other colours.
      api.shallowColours = [2];
      at = await show(tester, [layer(() async => chart(), generation: 1)]);
      expectWash(at, shallow, 1);
      expectWash(at, deep, 0.5);
    });

    testWidgets('no shallow colours: the wash is whole', (tester) async {
      await images(tester);
      api.shallowColours = [];
      final at = await show(tester, [layer(() async => chart())]);
      expectWash(at, shallow, 1);
      expectWash(at, rock, 0);
    });

    testWidgets('shallows are not dangers', (tester) async {
      await images(tester);
      await show(tester, [
        layer(
          () async =>
              _list(areas: [(1, const Rect.fromLTRB(0, 0, 4096, 4096))]),
        ),
      ]);
      expect(marks.isEmpty, isTrue, reason: 'a plugin layer keeps its cache');
      expect(marks.hasShallow, isTrue);
    });
  });
}
