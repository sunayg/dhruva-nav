// SPDX-License-Identifier: GPL-3.0-or-later

// A tint over the chart leaves it clear around rocks, wrecks and other
// dangers (issue #259).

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

/// A draw list of one point symbol at tile units (u, v).
Uint8List _list(List<(int, double, double)> symbols) {
  final b = ByteData(8 + symbols.length * 15);
  b.buffer.asUint8List().setAll(0, 'DDL2'.codeUnits);
  b.setUint32(4, symbols.length, Endian.little);
  var at = 8;
  for (final (id, u, v) in symbols) {
    b.setUint8(at, 2);
    b.setUint16(at + 1, id, Endian.little);
    b.setFloat32(at + 3, u, Endian.little);
    b.setFloat32(at + 7, v, Endian.little);
    b.setFloat32(at + 11, 0, Endian.little);
    at += 15;
  }
  return b.buffer.asUint8List();
}

/// The middle of tile (9, 358, 228), the map's centre.
final _centre = const Epsg3857().offsetToLatLng(
  const Offset(358 * 256 + 128, 228 * 256 + 128),
  9,
);

void main() {
  const view = Size(256, 256);
  // Tile units are 4096 to 256 px: a rock 64 px left of the middle of each
  // tile, a buoy (not a danger) 64 px right of it.
  const rock = Offset(64, 128);
  const buoy = Offset(192, 128);

  for (final mode in ColourModeDto.values) {
    for (final density in [UiDensity.compact, UiDensity.comfortable]) {
      testWidgets('the wash is clear over a rock, ${mode.name} '
          '${density.name}', (tester) async {
        final api = FakeEngineApi()..s52DangerIds = [7];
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
                        tileSource: (z, x, y, ppm) async =>
                            _list([(7, 1024, 2048), (8, 3072, 2048)]),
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

        // The chart goes: so does its clear patch.
        chart = false;
        await tester.pumpWidget(page());
        await settle();
        at = await shot();
        expect(at(rock), _red);
      });
    }
  }
}
