// SPDX-License-Identifier: GPL-3.0-or-later

// Cached tile images (ruling R36): a tile's areas and lines are drawn once
// into an image and the image is drawn after that. These tests hold the
// cache to its byte bound and the image to the live drawing, pixel for
// pixel, in every colour mode.

import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/vector/draw_list.dart';
import 'package:dhruva/map/vector/symbol_atlas.dart';
import 'package:dhruva/map/vector/tile_images.dart';
import 'package:dhruva/map/vector/vector_painter.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart' hide Path;

const size = Size(400, 300);
const center = LatLng(18.9213, 72.8317);

ui.Image blank(int w, int h) {
  final r = ui.PictureRecorder();
  Canvas(r).drawRect(Rect.fromLTWH(0, 0, w * 1.0, h * 1.0), Paint());
  return r.endRecording().toImageSync(w, h);
}

VectorTileImage tileImage(int w, int h) => VectorTileImage(
  image: blank(w, h),
  left: 0,
  top: 0,
  contentX: 0,
  contentY: 0,
  scale: 1,
  devicePixelRatio: 1,
  colours: const [],
);

var _x = 0;

/// A view of an empty tile, at a new place each time.
VectorTileView emptyTile([PreparedTile? tile]) =>
    VectorTileView(9, _x++, 0, tile ?? PreparedTile(const DrawList([])));

Float32List f(List<double> v) => Float32List.fromList(v);

/// Areas, a dashed line past the tile's edges, a ClipOut with more area
/// under it, a reset and a text: every kind the geometry pass draws, and
/// a label so the label pass runs too.
DrawList busyList() => DrawList([
  TrianglesItem(1, 255, f([0, 0, 4096, 0, 0, 4096])),
  TrianglesItem(2, 128, f([4096, 4096, 4096, 0, 0, 4096])),
  LineItem(3, 2.5, LineDash.dash, f([-200, 300, 2000, 2500, 4400, 900])),
  LineItem(1, 1, LineDash.solid, f([100, 4000, 3900, 3700])),
  ClipOutItem([
    f([500, 500, 2500, 600, 1800, 2900]),
  ]),
  TrianglesItem(3, 255, f([0, 0, 4096, 4096, 0, 4096])),
  const ClipResetItem(),
  const TextItem('Pier 7', 2048, 2048, 0, 0, 13.3, 3, 1, 2, false),
]);

VectorStyle styleFor(ColourModeDto mode) {
  // Distinct colours per mode; Night is red on black.
  final rgba = switch (mode) {
    ColourModeDto.day => [
      255,
      255,
      255,
      255,
      120,
      180,
      230,
      255,
      30,
      40,
      50,
      255,
      200,
      60,
      20,
      255,
    ],
    ColourModeDto.dusk => [
      60,
      60,
      70,
      255,
      40,
      60,
      90,
      255,
      200,
      200,
      190,
      255,
      180,
      80,
      40,
      255,
    ],
    ColourModeDto.night => [
      0,
      0,
      0,
      255,
      40,
      0,
      0,
      255,
      150,
      0,
      0,
      255,
      90,
      0,
      0,
      255,
    ],
  };
  return VectorStyle(
    mode: mode,
    rgba: Uint8List.fromList(rgba),
    symbols: const [],
  );
}

MapCamera camera({double zoom = 9.3, double rotation = 0, LatLng c = center}) =>
    MapCamera(
      crs: const Epsg3857(),
      center: c,
      zoom: zoom,
      rotation: rotation,
      nonRotatedSize: size,
    );

List<VectorTileView> viewsAt(MapCamera cam, PreparedTile tile) {
  final p = cam.projectAtZoom(cam.center, 9);
  final x = (p.dx / 256).floor(), y = (p.dy / 256).floor();
  return [
    for (var dx = -1; dx <= 1; dx++)
      for (var dy = -1; dy <= 1; dy++) VectorTileView(9, x + dx, y + dy, tile),
  ];
}

/// Paints [painter] at [dpr] into an image of the view's physical size.
Future<Uint8List> pixels(VectorPainter painter, double dpr) async {
  final r = ui.PictureRecorder();
  final c = Canvas(r)..scale(dpr);
  painter.paint(c, size);
  final w = (size.width * dpr).round(), h = (size.height * dpr).round();
  final img = await r.endRecording().toImage(w, h);
  final data = await img.toByteData();
  img.dispose();
  return data!.buffer.asUint8List();
}

/// Expects [got] to be the live drawing [live] of a view [width] device
/// pixels wide. Drawing through an image moves every point by a whole
/// number of pixels, which changes float round-off: a few anti-aliased
/// edge pixels, and a non-anti-aliased triangle edge through a pixel
/// centre, may come out differently. Nothing else may: at most 0.1 % of
/// pixels differ, and at most 5 % of any row or column. A seam between
/// tiles, or a tile off by a pixel, differs along a whole tile edge.
void expectSameDrawing(Uint8List live, Uint8List got, int width) {
  expect(got.length, live.length);
  final pixels = live.length ~/ 4;
  final rows = <int, int>{}, cols = <int, int>{};
  var n = 0;
  for (var p = 0; p < pixels; p++) {
    final i = p * 4;
    if (live[i] == got[i] &&
        live[i + 1] == got[i + 1] &&
        live[i + 2] == got[i + 2] &&
        live[i + 3] == got[i + 3]) {
      continue;
    }
    n++;
    rows.update(p ~/ width, (v) => v + 1, ifAbsent: () => 1);
    cols.update(p % width, (v) => v + 1, ifAbsent: () => 1);
  }
  expect(n, lessThanOrEqualTo(pixels * 0.001), reason: '$n pixels differ');
  final height = pixels ~/ width;
  for (final (m, length) in [(rows, width), (cols, height)]) {
    for (final MapEntry(:key, :value) in m.entries) {
      expect(value, lessThanOrEqualTo(length ~/ 20), reason: 'line $key');
    }
  }
}

/// No pixel has green or blue: Night is red on black.
void expectRedOnly(Uint8List px) {
  for (var i = 0; i < px.length; i += 4) {
    if (px[i + 1] != 0 || px[i + 2] != 0) {
      fail('pixel ${i ~/ 4} is not red: ${px.sublist(i, i + 4)}');
    }
  }
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  group('cache', () {
    test('bounded_in_bytes_oldest_out_first', () {
      final cache = VectorTileImages(maxBytes: 3 * 100 * 100 * 4);
      final tiles = [for (var i = 0; i < 5; i++) emptyTile()];
      for (final t in tiles) {
        cache.beginFrame();
        cache.put(t, tileImage(100, 100));
      }
      expect(cache.bytes, 3 * 100 * 100 * 4);
      expect(cache.length, 3);
      // The two oldest went out and their images were freed.
      cache.beginFrame();
      expect(cache.lookup(tiles[0]), isNull);
      expect(cache.lookup(tiles[1]), isNull);
      expect(cache.lookup(tiles[4]), isNotNull);
    });

    test('a_lookup_makes_a_tile_recent', () {
      final cache = VectorTileImages(maxBytes: 2 * 64 * 64 * 4);
      final a = emptyTile(), b = emptyTile(), c = emptyTile();
      cache
        ..beginFrame()
        ..put(a, tileImage(64, 64))
        ..beginFrame()
        ..put(b, tileImage(64, 64))
        ..beginFrame();
      expect(cache.lookup(a), isNotNull);
      cache
        ..beginFrame()
        ..put(c, tileImage(64, 64));
      expect(cache.lookup(a), isNotNull);
      expect(cache.lookup(b), isNull);
    });

    test('images_drawn_this_frame_are_kept_over_the_bound', () {
      // A screen that needs more than the bound still gets every tile:
      // the cache is then bounded by the screen, not by maxBytes.
      final cache = VectorTileImages(maxBytes: 64 * 64 * 4);
      final a = emptyTile(), b = emptyTile();
      cache
        ..beginFrame()
        ..put(a, tileImage(64, 64))
        ..put(b, tileImage(64, 64));
      expect(cache.length, 2);
      cache
        ..beginFrame()
        ..lookup(b)
        ..put(emptyTile(), tileImage(8, 8));
      expect(cache.lookup(a), isNull);
      expect(cache.lookup(b), isNotNull);
    });

    test('replacing_and_removing_free_the_image', () {
      final cache = VectorTileImages(rendersPerFrame: 100);
      final t = emptyTile();
      final first = tileImage(10, 10);
      cache
        ..beginFrame()
        ..put(t, first)
        ..put(t, tileImage(20, 20));
      expect(first.image.debugDisposed, isTrue);
      expect(cache.bytes, 20 * 20 * 4);
      final second = cache.lookup(t)!;
      cache.remove(t);
      expect(second.image.debugDisposed, isTrue);
      expect(cache.bytes, 0);
      cache.put(emptyTile(), tileImage(4, 4));
      final last = cache.lookup(cache.debugViews.single)!;
      cache.clear();
      expect(last.image.debugDisposed, isTrue);
      expect(cache.length, 0);
    });

    test('a_disposed_tile_loses_its_image', () {
      final cache = VectorTileImages(rendersPerFrame: 100);
      final t = emptyTile();
      final img = tileImage(10, 10);
      cache
        ..beginFrame()
        ..put(t, img);
      t.tile.dispose();
      cache.beginFrame();
      expect(cache.length, 0);
      expect(img.image.debugDisposed, isTrue);
    });

    test('one_tile_at_two_places_keeps_two_images', () {
      // The world repeats when zoomed far out: the same tile, two places.
      final cache = VectorTileImages(rendersPerFrame: 100);
      final tile = PreparedTile(const DrawList([]));
      final a = VectorTileView(1, 0, 0, tile),
          b = VectorTileView(1, 2, 0, tile);
      cache
        ..beginFrame()
        ..put(a, tileImage(4, 4))
        ..put(b, tileImage(4, 4));
      expect(cache.length, 2);
      cache.removeTile(tile);
      expect(cache.length, 0);
    });

    test('renders_per_frame_are_limited', () {
      final cache = VectorTileImages(rendersPerFrame: 2);
      cache.beginFrame();
      expect(cache.reserveRender(), isTrue);
      expect(cache.reserveRender(), isTrue);
      expect(cache.wantsMore, isFalse);
      expect(cache.reserveRender(), isFalse);
      expect(cache.wantsMore, isTrue);
      cache.beginFrame();
      expect(cache.wantsMore, isFalse);
      expect(cache.reserveRender(), isTrue);
    });
  });

  group('painter', () {
    // A chart too rough for the zoom lies under CM93 cells: the engine then
    // starts the clips again between two cells.
    test('a_reset_between_areas_ends_the_clips_before_it', () async {
      final whole = f([-9000, -9000, 13000, -9000, 2000, 13000]);
      final square = f([0, 0, 4096, 0, 4096, 4096, 0, 4096]);
      final cam = camera();
      Future<Uint8List> draw(List<DrawItem> items) => pixels(
        VectorPainter(
          camera: cam,
          tiles: viewsAt(cam, PreparedTile(DrawList(items))),
          style: styleFor(ColourModeDto.day),
        ),
        1,
      );
      final area = TrianglesItem(2, 255, whole);
      final plain = await draw([area]);
      final clipped = await draw([
        ClipOutItem([square]),
        area,
      ]);
      final reset = await draw([
        ClipOutItem([square]),
        const ClipResetItem(),
        area,
      ]);
      expect(clipped, isNot(plain));
      expect(reset, plain);
    });

    for (final mode in ColourModeDto.values) {
      for (final dpr in [1.0, 4 / 3, 1.5, 2.0, 2.625]) {
        test('cached_tiles_match_live_drawing_${mode.name}_at_$dpr', () async {
          final tile = PreparedTile(busyList());
          final cam = camera();
          final style = styleFor(mode);
          final live = await pixels(
            VectorPainter(camera: cam, tiles: viewsAt(cam, tile), style: style),
            dpr,
          );
          final cache = VectorTileImages(rendersPerFrame: 100);
          VectorPainter cached() => VectorPainter(
            camera: cam,
            tiles: viewsAt(cam, tile),
            style: style,
            images: cache,
            devicePixelRatio: dpr,
          );
          // First frame renders the images, the second only draws them.
          final first = await pixels(cached(), dpr);
          expect(cache.length, 9);
          final renders = cache.debugRenders;
          final second = await pixels(cached(), dpr);
          expect(cache.debugRenders, renders);
          final width = (size.width * dpr).round();
          for (final got in [first, second]) {
            expectSameDrawing(live, got, width);
            if (mode == ColourModeDto.night) expectRedOnly(got);
          }
          cache.clear();
          tile.dispose();
        });
      }
    }

    test('settled_pan_redraws_at_the_new_sub_pixel_place', () async {
      final tile = PreparedTile(busyList());
      final style = styleFor(ColourModeDto.day);
      final cache = VectorTileImages(rendersPerFrame: 100);
      final a = camera();
      // A third of a pixel east at zoom 9.3.
      final p = a.projectAtZoom(a.center);
      final b = camera(c: a.unprojectAtZoom(p + const Offset(1 / 3, 0)));
      VectorPainter at(MapCamera cam, {required bool settled}) => VectorPainter(
        camera: cam,
        tiles: viewsAt(cam, tile),
        style: style,
        images: cache,
        devicePixelRatio: 1,
        settled: settled,
      );
      await pixels(at(a, settled: true), 1);
      final n = cache.debugRenders;
      // While moving: the images are reused, placed to the nearest pixel.
      await pixels(at(b, settled: false), 1);
      expect(cache.debugRenders, n);
      // At rest: drawn again, so the chart is exactly the live drawing.
      final got = await pixels(at(b, settled: true), 1);
      expect(cache.debugRenders, greaterThan(n));
      final live = await pixels(
        VectorPainter(camera: b, tiles: viewsAt(b, tile), style: style),
        1,
      );
      expectSameDrawing(live, got, 400);
      cache.clear();
      tile.dispose();
    });

    test('zoom_gesture_scales_old_images_then_redraws_at_rest', () async {
      final tile = PreparedTile(busyList());
      final style = styleFor(ColourModeDto.day);
      final cache = VectorTileImages(rendersPerFrame: 100);
      VectorPainter at(double zoom, {required bool settled}) {
        final cam = camera(zoom: zoom);
        return VectorPainter(
          camera: cam,
          tiles: viewsAt(cam, tile),
          style: style,
          images: cache,
          devicePixelRatio: 1,
          settled: settled,
        );
      }

      await pixels(at(9.2, settled: true), 1);
      final n = cache.debugRenders;
      await pixels(at(9.35, settled: false), 1);
      expect(cache.debugRenders, n, reason: 'no redraw mid-gesture');
      final got = await pixels(at(9.35, settled: true), 1);
      expect(cache.debugRenders, greaterThan(n));
      final cam = camera(zoom: 9.35);
      final live = await pixels(
        VectorPainter(camera: cam, tiles: viewsAt(cam, tile), style: style),
        1,
      );
      expectSameDrawing(live, got, 400);
      cache.clear();
      tile.dispose();
    });

    test('colour_mode_change_redraws_the_images', () async {
      final tile = PreparedTile(busyList());
      final cache = VectorTileImages(rendersPerFrame: 100);
      final cam = camera();
      VectorPainter painter(ColourModeDto m, {bool settled = false}) =>
          VectorPainter(
            camera: cam,
            tiles: viewsAt(cam, tile),
            style: styleFor(m),
            images: cache,
            devicePixelRatio: 1,
            settled: settled,
          );
      await pixels(painter(ColourModeDto.day), 1);
      // Even mid-gesture, a Day image is never shown at Night.
      final got = await pixels(painter(ColourModeDto.night), 1);
      final live = await pixels(
        VectorPainter(
          camera: cam,
          tiles: viewsAt(cam, tile),
          style: styleFor(ColourModeDto.night),
        ),
        1,
      );
      expectSameDrawing(live, got, 400);
      cache.clear();
      tile.dispose();
    });

    test('over_the_render_limit_tiles_draw_live_and_ask_for_more', () async {
      final tile = PreparedTile(busyList());
      final style = styleFor(ColourModeDto.dusk);
      final cache = VectorTileImages(rendersPerFrame: 4);
      final cam = camera();
      VectorPainter painter() => VectorPainter(
        camera: cam,
        tiles: viewsAt(cam, tile),
        style: style,
        images: cache,
        devicePixelRatio: 1,
      );
      final live = await pixels(
        VectorPainter(camera: cam, tiles: viewsAt(cam, tile), style: style),
        1,
      );
      final first = await pixels(painter(), 1);
      expect(cache.length, 4);
      expect(cache.wantsMore, isTrue);
      // No tile is left blank.
      expectSameDrawing(live, first, 400);
      await pixels(painter(), 1);
      await pixels(painter(), 1);
      expect(cache.length, 9);
      expect(cache.wantsMore, isFalse);
      cache.clear();
      tile.dispose();
    });

    test('rotated_map_draws_live', () async {
      final tile = PreparedTile(busyList());
      final cache = VectorTileImages(rendersPerFrame: 100);
      final cam = camera(rotation: 30);
      await pixels(
        VectorPainter(
          camera: cam,
          tiles: viewsAt(cam, tile),
          style: styleFor(ColourModeDto.day),
          images: cache,
          devicePixelRatio: 1,
        ),
        1,
      );
      expect(cache.length, 0);
      tile.dispose();
    });

    test('should_repaint_when_settled_or_tick_changes', () {
      final cam = camera();
      final style = styleFor(ColourModeDto.day);
      final cache = VectorTileImages(rendersPerFrame: 100);
      VectorPainter p({bool settled = true, int tick = 0}) => VectorPainter(
        camera: cam,
        tiles: const [],
        style: style,
        images: cache,
        devicePixelRatio: 1,
        settled: settled,
        tick: tick,
      );
      expect(p().shouldRepaint(p()), isFalse);
      expect(p(settled: false).shouldRepaint(p()), isTrue);
      expect(p(tick: 1).shouldRepaint(p()), isTrue);
    });
  });
}
