// SPDX-License-Identifier: GPL-3.0-or-later

// Mirrors the Rust decoder tests (crates/dhruva-s52/tests/drawlist.rs).

import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:dhruva/map/vector/draw_list.dart';
import 'package:flutter_test/flutter_test.dart';

Uint8List sample() =>
    File('test/fixtures/draw_list_sample.bin').readAsBytesSync();

/// A little-endian byte writer for hand-made lists.
class W {
  final b = BytesBuilder();
  void u8(int v) => b.addByte(v);
  void u16(int v) =>
      b.add((ByteData(2)..setUint16(0, v, Endian.little)).buffer.asUint8List());
  void u32(int v) =>
      b.add((ByteData(4)..setUint32(0, v, Endian.little)).buffer.asUint8List());
  void f32(double v) => b.add(
    (ByteData(4)..setFloat32(0, v, Endian.little)).buffer.asUint8List(),
  );
  void bytes(List<int> v) => b.add(v);
  Uint8List get out => b.toBytes();
}

W header(int count) => W()
  ..bytes(ascii.encode('DDL1'))
  ..u32(count);

List<List<double>> pts(Float32List f) => [
  for (var i = 0; i < f.length; i += 2) [f[i], f[i + 1]],
];

List<double> nums(List<dynamic> j) => [
  for (final v in j) (v as num).toDouble(),
];

void main() {
  test('logical_px_per_mm_is_flutters_96_dpi', () {
    // Flutter's logical pixel is about 96 per inch (sky_engine
    // ui/window.dart): 3.78 per millimetre, not 160 dpi's 6.30.
    expect(kLogicalPxPerMm, closeTo(96 / 25.4, 1e-9));
  });

  test('decodes_rust_fixture', () {
    final list = DrawList.decode(sample());
    final json = jsonDecode(
      File('test/fixtures/draw_list_sample.json').readAsStringSync(),
    ) as Map<String, dynamic>;
    final want = json['items'] as List<dynamic>;
    expect(list.items.length, want.length);
    for (var i = 0; i < want.length; i++) {
      final w = want[i] as Map<String, dynamic>;
      final got = list.items[i];
      switch (w['kind']) {
        case 'triangles':
          got as TrianglesItem;
          expect(got.colour, w['colour']);
          expect(got.alpha, w['alpha']);
          expect(pts(got.vertices), [
            for (final p in w['vertices'] as List) nums(p as List),
          ]);
        case 'line':
          got as LineItem;
          expect(got.colour, w['colour']);
          expect(got.widthPx, w['width_px']);
          expect(got.dash.name, w['dash']);
          expect(pts(got.points), [
            for (final p in w['points'] as List) nums(p as List),
          ]);
        case 'symbol':
          got as SymbolItem;
          expect(got.id, w['id']);
          expect([got.x, got.y], nums(w['at'] as List));
          expect(got.rotationDeg, w['rotation_deg']);
        case 'text':
          got as TextItem;
          expect(got.text, w['text']);
          expect([got.x, got.y], nums(w['at'] as List));
          expect([got.offsetX, got.offsetY], nums(w['offset_px'] as List));
          expect(got.sizePx, w['size_px']);
          expect(got.colour, w['colour']);
          expect(got.hjust, w['hjust']);
          expect(got.vjust, w['vjust']);
        case 'clip_out':
          got as ClipOutItem;
          expect(
            [for (final r in got.rings) pts(r)],
            [
              for (final r in w['rings'] as List)
                [for (final p in r as List) nums(p as List)],
            ],
          );
        case 'clip_reset':
          expect(got, isA<ClipResetItem>());
        default:
          fail('unknown kind ${w['kind']}');
      }
    }
  });

  test('decodes_empty_and_clip_reset', () {
    expect(DrawList.decode(header(0).out).items, isEmpty);
    final l = DrawList.decode((header(1)..u8(5)).out);
    expect(l.items.single, isA<ClipResetItem>());
  });

  test('decode_rejects_bad_magic', () {
    final b = Uint8List.fromList(sample());
    b[0] = 0x58;
    expect(() => DrawList.decode(b), throwsFormatException);
    expect(() => DrawList.decode(Uint8List(0)), throwsFormatException);
  });

  test('decode_rejects_truncated', () {
    final b = sample();
    for (var n = 0; n < b.length; n++) {
      expect(
        () => DrawList.decode(Uint8List.sublistView(b, 0, n)),
        throwsFormatException,
        reason: 'prefix $n accepted',
      );
    }
  });

  test('decode_rejects_trailing_bytes', () {
    final b = W()
      ..bytes(sample())
      ..u8(0);
    expect(() => DrawList.decode(b.out), throwsFormatException);
  });

  test('decode_rejects_unknown_kind_and_line_kind', () {
    for (final kind in [6, 9, 255]) {
      expect(
        () => DrawList.decode((header(1)..u8(kind)).out),
        throwsFormatException,
        reason: 'kind $kind',
      );
    }
    // ClipReset has no fields: a byte after it is trailing.
    expect(
      () => DrawList.decode((header(1)..bytes([5, 0])).out),
      throwsFormatException,
    );
    // Two items claimed, one given.
    expect(
      () => DrawList.decode((header(2)..u8(5)).out),
      throwsFormatException,
    );
    final bad = header(1)
      ..u8(1)
      ..u16(0)
      ..f32(1)
      ..u8(7) // bad dash
      ..u32(0);
    expect(() => DrawList.decode(bad.out), throwsFormatException);
  });

  test('decode_rejects_non_utf8_text', () {
    final b = header(1)
      ..u8(3)
      ..u32(2)
      ..bytes([0xff, 0xfe])
      ..bytes(List.filled(4 * 5 + 2 + 2, 0));
    expect(() => DrawList.decode(b.out), throwsFormatException);
  });

  test('huge_lengths_fail_fast_without_allocating', () {
    expect(
      () => DrawList.decode(header(0xFFFFFFFF).out),
      throwsFormatException,
    );
    // Vertex count.
    final v = header(1)
      ..u8(0)
      ..u16(0)
      ..u8(255)
      ..u32(0xFFFFFFFF)
      ..bytes(List.filled(16, 0));
    expect(() => DrawList.decode(v.out), throwsFormatException);
    // Ring count.
    final r = header(1)
      ..u8(4)
      ..u32(0xFFFFFFFF);
    expect(() => DrawList.decode(r.out), throwsFormatException);
    // Ring length inside a ring list.
    final rl = header(1)
      ..u8(4)
      ..u32(1)
      ..u32(0xFFFFFFFF);
    expect(() => DrawList.decode(rl.out), throwsFormatException);
    // String length.
    final s = header(1)
      ..u8(3)
      ..u32(0xFFFFFFFF);
    expect(() => DrawList.decode(s.out), throwsFormatException);
  });

  test('decode_rejects_partial_triangle', () {
    final b = header(1)
      ..u8(0)
      ..u16(1)
      ..u8(255)
      ..u32(2)
      ..f32(0)
      ..f32(0)
      ..f32(1)
      ..f32(0);
    expect(() => DrawList.decode(b.out), throwsFormatException);
  });

  test('decode_rejects_non_finite_floats', () {
    for (final bad in [double.nan, double.infinity, double.negativeInfinity]) {
      final b = header(1)
        ..u8(2)
        ..u16(1)
        ..f32(bad)
        ..f32(0)
        ..f32(0);
      expect(() => DrawList.decode(b.out), throwsFormatException);
    }
  });

  test('large_claimed_counts_are_bounded', () {
    const n = 1000000;
    final junk = header(n)..bytes(Uint8List(n * 5)..fillRange(0, n * 5, 9));
    expect(() => DrawList.decode(junk.out), throwsFormatException);
    final ok = header(n);
    final item = Uint8List(5 * n);
    for (var i = 0; i < n; i++) {
      item[i * 5] = 4;
    }
    ok.bytes(item);
    expect(DrawList.decode(ok.out).items.length, n);
  });
}
