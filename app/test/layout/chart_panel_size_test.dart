// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:dhruva/layout/chart_panel_size.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  for (final density in UiDensity.values) {
    final sizes = DhruvaSizes.forDensity(density);
    final gap = density == UiDensity.compact ? 32.0 : 44.0;
    final minWidth = density == UiDensity.compact ? 300.0 : 320.0;

    ChartPanelSize of(
      Size page, {
      EdgeInsets safe = EdgeInsets.zero,
      double bars = 84,
      double chrome = 140,
      double? content,
    }) => ChartPanelSize.of(
      page: page,
      safe: safe,
      bars: bars,
      chrome: chrome,
      content: content,
      sizes: sizes,
    );

    group(density.name, () {
      test('upright_half_is_half_the_page', () {
        final s = of(const Size(411, 731));
        expect(s.side, isFalse);
        expect(s.width, 411);
        expect(s.low, 224);
        expect(s.half, 365.5);
        expect(s.full, 731 - gap);
        expect(s.free(PanelHeight.half), const Rect.fromLTRB(0, 0, 411, 365.5));
        expect(s.free(PanelHeight.low), const Rect.fromLTRB(0, 0, 411, 507));
      });

      test('short_content_stops_short', () {
        const safe = EdgeInsets.only(bottom: 24);
        final s = of(const Size(411, 731), safe: safe, bars: 30, content: 60);
        expect(s.half, 224);
        expect(s.full, 224);
        // Never under low: here the bars make low the taller.
        final t = of(const Size(411, 731), safe: safe, content: 60);
        expect(t.low, 248);
        expect(t.half, t.low);
        expect(t.full, t.low);
      });

      test('the_time_bar_is_clear_of_the_status_bar', () {
        ChartPanelSize size(double top) => ChartPanelSize.of(
          page: const Size(411, 731),
          safe: EdgeInsets.only(top: top),
          bars: 84,
          chrome: 140,
          sizes: sizes,
          rider: 100,
        );
        expect(size(40).full, 731 - 100 - 40);
        expect(size(0).full, 731 - 100);
      });

      test('side_width', () {
        expect(of(const Size(731, 411)).side, isTrue);
        expect(of(const Size(731, 411)).width, closeTo(336.26, 0.001));
        expect(of(const Size(592, 320)).width, minWidth);
        // The share's cap gives way to the header's own width.
        expect(
          of(const Size(480, 300)).width,
          math.max(288, sizes.chartPanelHeaderWidth),
        );
      });

      test('side_width_always_fits_the_header', () {
        // Back, the title, close and MOB, beside the grip.
        final header =
            sizes.tapFloor +
            2 * sizes.gapSmall +
            2 * sizes.button +
            sizes.gap +
            sizes.mobButton;
        for (final w in [568.0, 480.0, 420.0]) {
          final width = of(Size(w, 320)).width;
          expect(width, greaterThanOrEqualTo(header), reason: '$w');
          expect(width, lessThanOrEqualTo(w), reason: '$w');
        }
        // Never past the page.
        expect(of(const Size(200, 160)).width, 200);
      });

      test('side_width_asked_for', () {
        ChartPanelSize asked(Size page) => ChartPanelSize.of(
          page: page,
          safe: const EdgeInsets.only(left: 48),
          bars: 84,
          chrome: 140,
          sizes: sizes,
          sideWidth: 480,
        );
        expect(asked(const Size(914, 411)).width, 480);
        // Never past the page's own room.
        expect(asked(const Size(500, 300)).width, 452);
        // Under the chart the panel has the whole width anyway.
        expect(asked(const Size(411, 731)).width, 363);
      });

      test('side_heights', () {
        final s = of(const Size(731, 411), content: 60);
        expect(s.low, 224);
        expect(s.half, 411);
        expect(s.full, 411);
        final free = Rect.fromLTRB(0, 0, 731 - s.width, 411);
        for (final h in PanelHeight.values) {
          expect(s.free(h), free);
        }
      });

      test('three_buttons', () {
        final s = of(
          const Size(731, 411),
          safe: const EdgeInsets.only(right: 48),
        );
        // Comfortable is at its least width here, Compact at its share.
        expect(s.width, closeTo(math.max(0.46 * 683, minWidth), 0.001));
        expect(s.free(PanelHeight.half).right, 731 - 48 - s.width);
        final up = of(
          const Size(411, 731),
          safe: const EdgeInsets.only(bottom: 48),
        );
        expect(up.low, of(const Size(411, 731)).low + 48);
      });

      test('heights_never_cross', () {
        for (var w = 300.0; w <= 1400; w += 60) {
          for (var h = 280.0; h <= 1400; h += 60) {
            for (var chrome = 120.0; chrome <= 400; chrome += 40) {
              for (final content in [null, 0.0, 200.0, 5000.0]) {
                final s = of(
                  Size(w, h),
                  safe: const EdgeInsets.all(48),
                  chrome: chrome,
                  content: content,
                );
                final at = '$w×$h chrome $chrome content $content';
                expect(s.low, lessThanOrEqualTo(s.half), reason: at);
                expect(s.half, lessThanOrEqualTo(s.full), reason: at);
                expect(s.full, lessThanOrEqualTo(h), reason: at);
                for (final p in PanelHeight.values) {
                  final free = s.free(p);
                  expect(free.width, greaterThanOrEqualTo(0), reason: at);
                  expect(free.height, greaterThanOrEqualTo(0), reason: at);
                }
              }
            }
          }
        }
      });

      test('snap', () {
        final s = of(const Size(411, 731));
        final part = s.low + 0.4 * (s.half - s.low);
        expect(s.snap(part, 0), PanelHeight.low);
        expect(s.snap(part, 400), PanelHeight.half);
        expect(s.snap(part, -400), PanelHeight.low);
        expect(s.snap(s.half + 20, 400), PanelHeight.full);
        expect(s.snap(s.half + 20, -400), PanelHeight.half);
        expect(s.snap(s.full, 400), PanelHeight.full);
        expect(s.snap(s.low, -400), PanelHeight.low);
      });

      test('equal_sizes_are_equal', () {
        expect(of(const Size(411, 731)), of(const Size(411, 731)));
        expect(of(const Size(411, 731)), isNot(of(const Size(411, 732))));
      });
    });
  }
}
