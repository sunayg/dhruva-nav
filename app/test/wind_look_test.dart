// SPDX-License-Identifier: GPL-3.0-or-later

// The wind look (docs/superpowers/specs/2026-12-29-wind-look-design.md): the
// wash under the marks, barbs the same size at every zoom, and the slim key.

import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/vector/draw_list.dart';
import 'package:dhruva/map/vector/symbol_atlas.dart';
import 'package:dhruva/map/vector/vector_painter.dart';
import 'package:dhruva/plugins/chart_buttons.dart';
import 'package:dhruva/plugins/field_layer.dart';
import 'package:dhruva/plugins/panel_units.dart';
import 'package:dhruva/plugins/time_bar.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';

import 'plugin_ui_support.dart';
import 'plugins/weather_support.dart';

/// A PNG of one opaque pixel block.
Future<Uint8List> _png(int w, int h) async {
  final recorder = ui.PictureRecorder();
  Canvas(recorder).drawRect(
    Rect.fromLTWH(0, 0, w.toDouble(), h.toDouble()),
    Paint()..color = const Color(0xFF102030),
  );
  final image = await recorder.endRecording().toImage(w, h);
  final data = await image.toByteData(format: ui.ImageByteFormat.png);
  image.dispose();
  return data!.buffer.asUint8List();
}

/// The key of a washed field as the engine gives it: seven flat steps.
List<FieldLegendBandDto> _washBands([
  List<double> from = const [5, 10, 15, 20, 25, 34, 48],
]) => [
  for (final (i, lo) in from.indexed)
    FieldLegendBandDto(
      lo: lo,
      argb: 0x66000000 + 0x202020 * (i + 1),
      at: i / from.length,
      ground: 0xFF98C8F0,
    ),
];

/// The key alone in the middle of a page.
Widget _key(
  FakeEngineApi api,
  ColourModeDto mode, {
  FieldQuantityDto quantity = FieldQuantityDto.wind,
  PanelUnits units = const PanelUnits(),
  double text = 1,
}) => Scaffold(
  body: Center(
    child: Builder(
      builder: (context) => MediaQuery(
        data: MediaQuery.of(context)
            .copyWith(textScaler: TextScaler.linear(text)),
        child: FieldScale(
          api: api,
          layer: windLayer(look: FieldLookDto.shading, quantity: quantity),
          mode: mode,
          units: units,
        ),
      ),
    ),
  ),
);

/// Every number of the key starts at or after the end of the one before.
void _noOverlap(WidgetTester tester, List<String> numbers) {
  final found = [
    for (final n in numbers)
      if (find.text(n).evaluate().isNotEmpty) tester.getRect(find.text(n)),
  ];
  for (var i = 1; i < found.length; i++) {
    expect(found[i].left, greaterThanOrEqualTo(found[i - 1].right));
  }
}

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());

  Future<ChartTimeController> pump(
    WidgetTester tester,
    Variant v,
    List<FieldLayerDto> layers,
  ) async {
    api
      ..fieldLayerList = layers
      ..chartTimeMs = nowMs;
    final controller = ChartTimeController(api: api);
    addTearDown(controller.dispose);
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: FlutterMap(
          options: const MapOptions(
            initialCenter: LatLng(10, 70),
            initialZoom: 5,
          ),
          children: [
            FieldLayers(api: api, mode: v.mode, controller: controller),
          ],
        ),
      ),
    );
    await controller.refresh();
    await tester.pump(const Duration(milliseconds: 100));
    return controller;
  }

  eachVariant('shaded wind is a wash with its marks above, at the theme size', (
    tester,
    v,
  ) async {
    await pump(tester, v, [windLayer(look: FieldLookDto.shading)]);
    final layers = tester
        .widgetList<FieldLayer>(find.byType(FieldLayer))
        .toList();
    expect([for (final l in layers) l.wash], [true, false]);
    final sizes = api.fieldMarkSizes!;
    final compact = v.density == UiDensity.compact;
    expect(sizes.staff, compact ? 24 : 26);
    expect(sizes.barb, compact ? 9.5 : 10.5);
    expect(sizes.gap, compact ? 3.8 : 4.2);
    expect(sizes.pennant, compact ? 4.6 : 5);
    expect(sizes.calm, compact ? 3.5 : 4);
    expect(sizes.line, compact ? 1.5 : 1.7);
    expect(sizes.spacing, compact ? 56 : 54);
    // The sprites are of this mode, at the screen's density.
    expect(api.fieldGlyphsCalls, isNotEmpty);
    expect(api.fieldGlyphsCalls.every((c) => c.$1 == v.mode), isTrue);
  });

  eachVariant('barbs alone have no wash', (tester, v) async {
    await pump(tester, v, [windLayer()]);
    final layers = tester.widgetList<FieldLayer>(find.byType(FieldLayer));
    expect([for (final l in layers) l.wash], [false]);
  });

  testWidgets('every wash is under every mark', (tester) async {
    await pump(tester, variants.first, [
      windLayer(look: FieldLookDto.shading),
      windLayer(
        id: 'org.example.buoys/gfs/CurrentMps/surface',
        quantity: FieldQuantityDto.current,
        look: FieldLookDto.arrows,
      ),
    ]);
    final layers = tester.widgetList<FieldLayer>(find.byType(FieldLayer));
    expect([for (final l in layers) l.wash], [true, true, false, false]);
  });

  testWidgets('a symbol is the same size at zoom 8.0, 8.49 and 8.51', (
    tester,
  ) async {
    await tester.runAsync(() async {
      final atlas = await decodeAtlas(await _png(40, 80));
      addTearDown(atlas.dispose);
      const symbol = S52SymbolDto(
        id: 40005,
        x: 0,
        y: 0,
        w: 40,
        h: 80,
        pivotX: 20,
        pivotY: 40,
        widthMm: 5,
        heightMm: 10,
      );
      // 5 mm at 4 px/mm: 20 by 40 logical pixels.
      final style = VectorStyle(
        mode: ColourModeDto.day,
        rgba: Uint8List(72),
        symbols: const [symbol],
        atlas: atlas,
      );
      Future<Rect> drawn(double zoom) async {
        final z = zoom.round();
        final camera = MapCamera(
          crs: const Epsg3857(),
          center: const LatLng(0, 0),
          zoom: zoom,
          rotation: 0,
          nonRotatedSize: const Size(200, 200),
        );
        // The symbol at the middle of the world, the camera's centre.
        final list = DrawList([SymbolItem(40005, 0, 0, 0)]);
        final half = 1 << (z - 1);
        final recorder = ui.PictureRecorder();
        VectorPainter(
          camera: camera,
          tiles: [
            VectorTileView(z, half, half, PreparedTile(list, pxPerMm: 4)),
          ],
          style: style,
        ).paint(Canvas(recorder), const Size(200, 200));
        final image = await recorder.endRecording().toImage(200, 200);
        final data = (await image.toByteData())!;
        image.dispose();
        var (l, t, r, b) = (200, 200, 0, 0);
        for (var y = 0; y < 200; y++) {
          for (var x = 0; x < 200; x++) {
            if (data.getUint8((y * 200 + x) * 4 + 3) > 128) {
              if (x < l) l = x;
              if (y < t) t = y;
              if (x + 1 > r) r = x + 1;
              if (y + 1 > b) b = y + 1;
            }
          }
        }
        return Rect.fromLTRB(
          l.toDouble(),
          t.toDouble(),
          r.toDouble(),
          b.toDouble(),
        );
      }

      final first = await drawn(8);
      expect(first.width, closeTo(20, 1));
      expect(first.height, closeTo(40, 1));
      for (final zoom in [8.49, 8.51]) {
        final other = await drawn(zoom);
        expect(other.width, closeTo(first.width, 1), reason: '$zoom');
        expect(other.height, closeTo(first.height, 1), reason: '$zoom');
      }
    });
  });

  testWidgets('a field\'s text is drawn over its outline', (tester) async {
    await tester.runAsync(() async {
      Future<(Set<int>, int)> drawn(int? outline, {bool plates = false}) async {
        final rgba = Uint8List(72);
        // Id 0 is black, id 1 is pure red.
        rgba.setAll(0, [0, 0, 0, 255, 255, 0, 0, 255]);
        final camera = MapCamera(
          crs: const Epsg3857(),
          center: const LatLng(0, 0),
          zoom: 8,
          rotation: 0,
          nonRotatedSize: const Size(200, 200),
        );
        const text = TextItem('Gale', 0, 0, 0, 0, 24, 0, 1, 2, true);
        final recorder = ui.PictureRecorder();
        VectorPainter(
          camera: camera,
          tiles: [
            VectorTileView(
              8,
              128,
              128,
              PreparedTile(DrawList([text]), pxPerMm: 4),
            ),
          ],
          style: VectorStyle(
            mode: ColourModeDto.day,
            rgba: rgba,
            symbols: const [],
            textOutline: outline,
            textPlates: plates,
          ),
        ).paint(Canvas(recorder), const Size(200, 200));
        final image = await recorder.endRecording().toImage(200, 200);
        final data = (await image.toByteData())!;
        image.dispose();
        final solid = [
          for (var i = 0; i < 200 * 200; i++)
            if (data.getUint8(i * 4 + 3) == 255) data.getUint32(i * 4),
        ];
        return (solid.toSet(), solid.length);
      }

      final (bare, _) = await drawn(null);
      expect(bare, isNot(contains(0xFF0000FF)));
      final (outlined, thin) = await drawn(1);
      expect(outlined, containsAll([0xFF0000FF, 0x000000FF]));
      // On a label: solid all around the larger words.
      final (onPlate, solid) = await drawn(1, plates: true);
      expect(onPlate, containsAll([0xFF0000FF, 0x000000FF]));
      expect(solid, greaterThan(28 * 28 * 4));
      expect(solid, greaterThan(thin));
    });
  });

  eachVariant('the key of a wash is seven blocks with numbers at the edges', (
    tester,
    v,
  ) async {
    api.fieldLegendBands = _washBands();
    await pumpPage(tester, v, _key(api, v.mode));
    await tester.pump(const Duration(milliseconds: 100));
    final bar = tester.getRect(find.byKey(const Key('fieldScaleBar')));
    // 190 px; the test's square font can need a little more for "48".
    expect(bar.width, inInclusiveRange(189, 240));
    final numbers = ['5', '10', '15', '20', '25', '34', '48'];
    for (final (i, n) in numbers.indexed) {
      final block = find.byKey(Key('fieldScaleStep$i'));
      // Flat, all as wide, in the engine's colour.
      expect(
        tester.widget<ColoredBox>(block).color,
        Color(api.fieldLegendBands[i].argb),
      );
      expect(tester.getSize(block).width, closeTo(bar.width / 7, .01));
      expect(
        tester.getRect(find.text(n)).left,
        closeTo(bar.left + i * bar.width / 7, .01),
        reason: n,
      );
    }
    expect(find.text('kn'), findsOneWidget);
    final ground = tester.widget<Material>(find.byKey(const Key('fieldScale')));
    expect(ground.color, const Color(0xFF98C8F0));
    _noOverlap(tester, numbers);
    expect(tester.takeException(), isNull);
  });

  eachVariant('the key in large text keeps its numbers apart', (
    tester,
    v,
  ) async {
    api.fieldLegendBands = _washBands();
    await pumpPage(tester, v, _key(api, v.mode, text: 2));
    await tester.pump(const Duration(milliseconds: 100));
    // With no room for all, every other one is written.
    for (final n in ['5', '48', 'kn']) {
      expect(find.text(n), findsOneWidget, reason: n);
    }
    _noOverlap(tester, ['5', '10', '15', '20', '25', '34', '48']);
    expect(tester.takeException(), isNull);
  });

  eachVariant('the key of waves and current names their own edges', (
    tester,
    v,
  ) async {
    api.fieldLegendBands = _washBands([.25, .5, 1, 1.5, 2, 3, 4]);
    await pumpPage(
      tester,
      v,
      _key(api, v.mode, quantity: FieldQuantityDto.current),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('0.25'), findsOneWidget);
    _noOverlap(tester, ['0.25', '0.5', '1', '1.5', '2', '3', '4']);

    await tester.pumpWidget(const SizedBox());
    api.fieldLegendBands = _washBands([.5, 1, 1.5, 2, 3, 4, 6]);
    await pumpPage(
      tester,
      v,
      _key(
        api,
        v.mode,
        quantity: FieldQuantityDto.waveHeight,
        units: const PanelUnits(height: HeightUnit.feet),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    for (final n in ['1.6', '3.3', '4.9', '6.6', '9.8', '13', '20', 'ft']) {
      expect(find.text(n), findsOneWidget, reason: n);
    }
    _noOverlap(tester, ['1.6', '3.3', '4.9', '6.6', '9.8', '13', '20']);
    expect(tester.takeException(), isNull);
  });
}
