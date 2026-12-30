// SPDX-License-Identifier: GPL-3.0-or-later

// A row of choices never breaks a word: each choice gets the width its word
// needs, and they stand one under another when they do not fit in a row.
// Also the Display page, which uses it, in the sidebar.

import 'dart:io';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/segments.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';
import 'helpers/segment_chosen.dart';

/// The real font: the test one is a square per letter, twice as wide.
Future<void> loadRoboto() async {
  final root = Platform.environment['FLUTTER_ROOT'];
  if (root == null) return;
  final loader = FontLoader('Roboto');
  for (final name in ['Regular', 'Medium', 'Bold']) {
    final file = File(
      '$root/bin/cache/artifacts/material_fonts/Roboto-$name.ttf',
    );
    loader.addFont(file.readAsBytes().then((b) => ByteData.view(b.buffer)));
  }
  await loader.load();
}

const _keys = ['size_auto', 'size_comfortable', 'size_compact'];

RenderParagraph _label(WidgetTester tester, String key) =>
    tester.renderObject<RenderParagraph>(
      find.descendant(
        of: find.byKey(Key(key)),
        matching: find.byType(RichText),
      ),
    );

/// One line, whole, inside its choice.
void _oneLine(WidgetTester tester, String key) {
  final p = _label(tester, key);
  final boxes = p.getBoxesForSelection(
    TextSelection(baseOffset: 0, extentOffset: p.text.toPlainText().length),
  );
  expect({for (final b in boxes) b.top.round()}, hasLength(1), reason: key);
  expect(p.didExceedMaxLines, isFalse, reason: key);
  expect(
    p.size.width,
    greaterThanOrEqualTo(p.getMaxIntrinsicWidth(double.infinity) - 0.5),
    reason: key,
  );
  final choice = tester.getRect(find.byKey(Key(key)));
  final text = p.localToGlobal(Offset.zero) & p.size;
  expect(choice.expandToInclude(text), choice, reason: key);
}

void main() {
  setUpAll(loadRoboto);
  for (final density in UiDensity.values) {
    for (final linux in [false, true]) {
      final at = '${density.name}${linux ? '_linux' : ''}';

      Future<List<UiSize>> pump(
        WidgetTester tester,
        double width, {
        double textScale = 1,
        TextDirection direction = TextDirection.ltr,
        Widget Function(Widget)? around,
      }) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        final tapped = <UiSize>[];
        final segments = Segments<UiSize>(
          value: UiSize.comfortable,
          choices: const [
            (UiSize.auto, 'size_auto', 'Auto'),
            (UiSize.comfortable, 'size_comfortable', 'Comfortable'),
            (UiSize.compact, 'size_compact', 'Compact'),
          ],
          onChanged: tapped.add,
        );
        await tester.pumpWidget(
          MaterialApp(
            theme: DhruvaTheme.of(ColourModeDto.day, density: density),
            home: MediaQuery(
              data: MediaQueryData(textScaler: TextScaler.linear(textScale)),
              child: Directionality(
                textDirection: direction,
                child: Scaffold(
                  body: Align(
                    alignment: Alignment.topLeft,
                    child: SizedBox(
                      width: width,
                      child: around?.call(segments) ?? segments,
                    ),
                  ),
                ),
              ),
            ),
          ),
        );
        return tapped;
      }

      double button(WidgetTester tester) =>
          DhruvaSizes.of(tester.element(find.byType(Segments<UiSize>))).button;

      List<Rect> rects(WidgetTester tester) => [
        for (final k in _keys) tester.getRect(find.byKey(Key(k))),
      ];

      /// What each choice needs to hold its label in one line.
      List<double> needs(WidgetTester tester) {
        final gap = DhruvaSizes.of(
          tester.element(find.byType(Segments<UiSize>)),
        ).gapSmall;
        return [
          for (final k in _keys)
            _label(tester, k).getMaxIntrinsicWidth(double.infinity) + 2 * gap,
        ];
      }

      double border(WidgetTester tester) =>
          2 *
          DhruvaSizes.of(tester.element(find.byType(Segments<UiSize>)))
              .noteBorder;

      for (final scale in [1.0, 2.0]) {
        final name = '${at}_x${scale.toInt()}';

        testWidgets('equal_shares_where_every_label_fits_$name', (
          tester,
        ) async {
          await pump(tester, 780, textScale: scale);
          final r = rects(tester);
          expect(r[0].width, closeTo(r[1].width, 0.01));
          expect(r[1].width, closeTo(r[2].width, 0.01));
          expect(r[0].top, r[2].top);
          for (final k in _keys) {
            _oneLine(tester, k);
          }
          expect(r[0].height, greaterThanOrEqualTo(button(tester)));
        });

        testWidgets('wider_words_get_more_room_$name', (tester) async {
          await pump(tester, 780, textScale: scale);
          final need = needs(tester);
          final width =
              need.fold(0.0, (a, b) => a + b.clamp(button(tester), 1e9)) +
              border(tester) +
              6;
          await pump(tester, width, textScale: scale);
          final r = rects(tester);
          expect(r[0].top, r[2].top, reason: 'one row');
          expect(r[1].width, greaterThan(width / 3), reason: 'no equal share');
          expect(r[1].width, greaterThan(r[2].width));
          for (var i = 0; i < 3; i++) {
            expect(r[i].width, greaterThanOrEqualTo(need[i] - 0.01));
            expect(r[i].width, greaterThanOrEqualTo(button(tester)));
            _oneLine(tester, _keys[i]);
          }
          expect(tester.takeException(), isNull);
        });

        testWidgets('one_under_another_where_they_do_not_fit_$name', (
          tester,
        ) async {
          await pump(tester, 780, textScale: scale);
          final width = needs(tester)[1] + border(tester) + 6;
          final tapped = await pump(tester, width, textScale: scale);
          final r = rects(tester);
          for (var i = 0; i < 3; i++) {
            expect(r[i].width, closeTo(width - border(tester), 0.01));
            expect(r[i].height, greaterThanOrEqualTo(button(tester)));
            if (i > 0) {
              expect(r[i].top, greaterThanOrEqualTo(r[i - 1].bottom - 0.01));
            }
            _oneLine(tester, _keys[i]);
          }
          await tester.tap(find.byKey(const Key('size_compact')));
          expect(tapped, [UiSize.compact]);
          expect(tester.takeException(), isNull);
        });
      }

      testWidgets('the_padding_gives_way_before_a_word_does_$at', (
        tester,
      ) async {
        await pump(tester, 780);
        final text = _label(
          tester,
          'size_comfortable',
        ).getMaxIntrinsicWidth(double.infinity);
        await pump(tester, text + border(tester) + 1);
        _oneLine(tester, 'size_comfortable');
        expect(tester.takeException(), isNull);
      });

      testWidgets('parents_may_ask_for_its_own_size_$at', (tester) async {
        await pump(tester, 780, around: (s) => IntrinsicHeight(child: s));
        expect(tester.takeException(), isNull);
        expect(rects(tester)[0].height, greaterThanOrEqualTo(button(tester)));
        await pump(
          tester,
          780,
          around: (s) => Row(children: [IntrinsicWidth(child: s)]),
        );
        expect(tester.takeException(), isNull);
        for (final k in _keys) {
          _oneLine(tester, k);
        }
      });

      testWidgets('right_to_left_starts_at_the_right_$at', (tester) async {
        await pump(tester, 600, direction: TextDirection.rtl);
        final r = rects(tester);
        expect(r[0].left, greaterThan(r[2].left));
      });

      testWidgets('the_chosen_one_is_announced_$at', (tester) async {
        final semantics = tester.ensureSemantics();
        await pump(tester, 600);
        expect(segmentChosen(tester, 'size_comfortable'), isTrue);
        for (final (label, selected) in [
          ('Comfortable', true),
          ('Auto', false),
        ]) {
          expect(
            tester.getSemantics(find.text(label)),
            isSemantics(
              label: label,
              isButton: true,
              hasSelectedState: true,
              isSelected: selected,
              hasTapAction: true,
            ),
          );
        }
        semantics.dispose();
      });

      // The Display page at the sidebar's width.
      testWidgets('display_page_in_the_sidebar_breaks_no_label_$at', (
        tester,
      ) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        tester.view.physicalSize = const Size(1366, 768);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        tester.platformDispatcher.textScaleFactorTestValue = 2;
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        final api = FakeEngineApi();
        addTearDown(api.close);
        await tester.pumpWidget(
          DhruvaApp(
            api: api,
            initialChartView: testView,
            initialSize: density == UiDensity.compact
                ? UiSize.compact
                : UiSize.comfortable,
            initialBearings: BearingMode.both,
          ),
        );
        await tester.pumpAndSettle();
        final settings = find.byKey(const Key('menuPlace_settings'));
        await tester.ensureVisible(settings);
        await tester.pumpAndSettle();
        await tester.tap(settings);
        await tester.pumpAndSettle();
        final row = find.byKey(const Key('settingsRow_display'));
        // At this text size the row is below what the list has built.
        await tester.scrollUntilVisible(
          row,
          100,
          scrollable: find
              .descendant(
                of: find.byKey(const Key('sidebar')),
                matching: find.byType(Scrollable),
              )
              .first,
        );
        await tester.ensureVisible(row);
        await tester.pumpAndSettle();
        await tester.tap(row);
        await tester.pumpAndSettle();
        final page = find.byKey(const Key('displaySettingsPage'));
        expect(
          find.descendant(of: find.byKey(const Key('sidebar')), matching: page),
          findsOneWidget,
        );
        final list = find
            .descendant(of: page, matching: find.byType(Scrollable))
            .first;
        for (final k in [
          ..._keys,
          'bearings_trueOnly',
          'bearings_magnetic',
          'bearings_both',
          'variation_auto',
          'variation_manual',
        ]) {
          await tester.scrollUntilVisible(
            find.byKey(Key(k)),
            100,
            scrollable: list,
          );
          await tester.pumpAndSettle();
          _oneLine(tester, k);
        }
        expect(tester.takeException(), isNull);
      });
    }
  }
}
