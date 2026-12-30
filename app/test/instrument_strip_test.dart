// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/wide.dart';
import 'package:dhruva/routes/follow_line.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/instrument_strip.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

const following = FollowStatusDto(
  nextIndex: 1,
  nextName: 'WP2',
  dtwNm: 1.5,
  btwDeg: 90,
  xteNm: 0.1,
  finished: false,
);

void main() {
  final folds = <bool>[];
  setUp(folds.clear);

  Future<void> pumpStrip(
    WidgetTester tester, {
    UiDensity density = UiDensity.compact,
    ColourModeDto mode = ColourModeDto.day,
    bool folded = false,
    FollowStatusDto? follow,
    PositionFixDto? fix,
    MotionDto? shown,
    BearingMode bearings = BearingMode.trueOnly,
    double? cogMagDeg,
    VariationDto? variation,
    VoidCallback? onPositionTap,
  }) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: Scaffold(
          body: Align(
            alignment: Alignment.bottomCenter,
            child: InstrumentStrip(
              fix: fix,
              shown: shown,
              follow: follow,
              bearings: bearings,
              cogMagDeg: cogMagDeg,
              variation: variation,
              onPositionTap: onPositionTap,
              folded: folded,
              onFoldChanged: folds.add,
            ),
          ),
        ),
      ),
    );
    // Let a theme change finish animating.
    await tester.pumpAndSettle();
  }

  double numeral(WidgetTester tester) =>
      tester.widget<Text>(find.byKey(const Key('sogValue'))).style!.fontSize!;

  testWidgets('compact_numerals_are_40', (tester) async {
    await pumpStrip(tester);
    expect(numeral(tester), 40);
    await pumpStrip(tester, density: UiDensity.comfortable);
    expect(numeral(tester), 44);
  });

  testWidgets('fold_and_unfold', (tester) async {
    await pumpStrip(tester);
    await tester.tap(find.byKey(const Key('instrumentsFoldButton')));
    expect(folds, [true]);

    await pumpStrip(tester, folded: true);
    expect(find.byKey(const Key('sogValue')), findsNothing);
    final bar = find.byKey(const Key('instrumentsFolded'));
    expect(bar, findsOneWidget);
    expect(tester.getSize(bar).height, greaterThanOrEqualTo(40));
    await tester.tap(bar);
    expect(folds, [true, false]);
  });

  testWidgets('folded_strip_shows_following_hint', (tester) async {
    await pumpStrip(tester, folded: true, follow: following);
    expect(find.text('Following route'), findsOneWidget);
    await pumpStrip(tester, folded: true);
    expect(find.text('Following route'), findsNothing);
  });

  testWidgets('comfortable_ignores_fold', (tester) async {
    await pumpStrip(tester, density: UiDensity.comfortable, folded: true);
    expect(find.byKey(const Key('sogValue')), findsOneWidget);
    expect(find.byKey(const Key('instrumentsFoldButton')), findsNothing);
  });

  testWidgets('folded_bar_night_has_no_white', (tester) async {
    const white = Color(0xFFFFFFFF);
    await pumpStrip(
      tester,
      mode: ColourModeDto.night,
      folded: true,
      follow: following,
    );
    final bar = find.byKey(const Key('instrumentsFolded'));
    for (final e
        in find.descendant(of: bar, matching: find.byType(Icon)).evaluate()) {
      expect((e.widget as Icon).color ?? IconTheme.of(e).color, isNot(white));
    }
    for (final e
        in find
            .descendant(of: bar, matching: find.byType(RichText))
            .evaluate()) {
      final style = (e.widget as RichText).text.style;
      expect(style?.color, isNot(white));
    }
  });

  // Magnetic values: every label says T or M; Comfortable stacks two
  // numbers, Compact keeps one big number and puts the other in the label.
  const fix = PositionFixDto(
    pos: LatLonDto(lat: 18.92, lon: 72.83),
    sogKn: 5,
    cogDeg: 247,
    timeMs: 0,
    source: FixSourceDto.device,
  );
  VariationDto var_({
    MagZoneDto zone = MagZoneDto.normal,
    bool expired = false,
    bool manual = false,
  }) => VariationDto(
    varDeg: 4,
    annualChangeDeg: 0.1,
    zone: zone,
    uncertaintyDeg: 0.5,
    manual: manual,
    expired: expired,
    dateSuspect: false,
    modelName: 'WMM-2025',
  );
  double size(WidgetTester tester, String key) =>
      tester.widget<Text>(find.byKey(Key(key))).style!.fontSize!;

  void platform(bool linux) {
    if (!linux) return;
    debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
  }

  for (final linux in [false, true]) {
    final where = linux ? 'linux' : 'default';
    testWidgets('comfortable_both_stacks_T_and_M_$where', (tester) async {
      platform(linux);
      await pumpStrip(
        tester,
        density: UiDensity.comfortable,
        fix: fix,
        bearings: BearingMode.both,
        cogMagDeg: 251,
        variation: var_(),
      );
      expect(find.text('247°T'), findsOneWidget);
      expect(find.text('251°M'), findsOneWidget);
      expect(size(tester, 'cogValue'), greaterThanOrEqualTo(40));
      expect(size(tester, 'cogValueMag'), greaterThanOrEqualTo(40));
      // True on top, magnetic under it.
      expect(
        tester.getTopLeft(find.text('247°T')).dy,
        lessThan(tester.getTopLeft(find.text('251°M')).dy),
      );
      expect(tester.takeException(), isNull);
    });

    for (final d in UiDensity.values) {
      testWidgets('shows_smoothed_values_not_raw_${d.name}_$where', (
        tester,
      ) async {
        platform(linux);
        await pumpStrip(
          tester,
          density: d,
          fix: const PositionFixDto(
            pos: LatLonDto(lat: 10, lon: 70),
            sogKn: 7.0,
            cogDeg: 100,
            accuracyM: 5,
            timeMs: 0,
            source: FixSourceDto.device,
          ),
          shown: const MotionDto(sogKn: 6.2, cogDeg: 95, lastCogDeg: 95),
        );
        expect(find.text('6.2'), findsOneWidget);
        expect(find.text('095'), findsOneWidget);
        expect(find.text('7.0'), findsNothing);
        expect(find.text('100'), findsNothing);
      });

      testWidgets('blank_course_shows_dashes_${d.name}_$where', (tester) async {
        platform(linux);
        await pumpStrip(
          tester,
          density: d,
          fix: const PositionFixDto(
            pos: LatLonDto(lat: 10, lon: 70),
            sogKn: 0.3,
            cogDeg: 100,
            accuracyM: 5,
            timeMs: 0,
            source: FixSourceDto.device,
          ),
          shown: const MotionDto(sogKn: 0.3, lastCogDeg: 95),
        );
        expect(find.text('---'), findsOneWidget);
        expect(find.text('0.3'), findsOneWidget);
      });
    }

    testWidgets('compact_both_puts_M_in_the_label_$where', (tester) async {
      platform(linux);
      await pumpStrip(
        tester,
        fix: fix,
        bearings: BearingMode.both,
        cogMagDeg: 251,
        variation: var_(),
      );
      expect(find.text('247'), findsOneWidget);
      expect(find.text('COG °T · 251°M'), findsOneWidget);
      expect(size(tester, 'cogValue'), greaterThanOrEqualTo(40));
    });

    for (final d in UiDensity.values) {
      testWidgets('true_and_magnetic_labels_${d.name}_$where', (tester) async {
        platform(linux);
        await pumpStrip(tester, density: d, fix: fix, variation: var_());
        expect(find.text('COG °T'), findsOneWidget);
        expect(find.byKey(const Key('magneticNote')), findsNothing);
        await pumpStrip(
          tester,
          density: d,
          fix: fix,
          bearings: BearingMode.magnetic,
          cogMagDeg: 251,
          variation: var_(),
        );
        expect(find.text('COG °M'), findsOneWidget);
        expect(find.text('251'), findsOneWidget);
      });

      testWidgets('blackout_shows_dash_and_note_${d.name}_$where', (
        tester,
      ) async {
        platform(linux);
        final blackout = var_(zone: MagZoneDto.blackout);
        await pumpStrip(
          tester,
          density: d,
          fix: fix,
          bearings: BearingMode.magnetic,
          variation: blackout,
          follow: following,
        );
        expect(
          tester.widget<Text>(find.byKey(const Key('cogValue'))).data,
          '—',
        );
        expect(
          tester.widget<Text>(find.byKey(const Key('btwValue'))).data,
          '—',
        );
        expect(
          find.text('Compass unreliable near the magnetic pole'),
          findsOneWidget,
        );
      });

      testWidgets('btw_follows_the_bearings_choice_${d.name}_$where', (
        tester,
      ) async {
        platform(linux);
        const f = FollowStatusDto(
          nextIndex: 1,
          nextName: 'WP2',
          dtwNm: 1.5,
          btwDeg: 90,
          btwMagDeg: 94,
          xteNm: 0.1,
          finished: false,
        );
        await pumpStrip(
          tester,
          density: d,
          fix: fix,
          follow: f,
          bearings: BearingMode.magnetic,
          variation: var_(),
        );
        expect(find.text('BTW °M'), findsOneWidget);
        expect(find.text('094'), findsOneWidget);
      });

      testWidgets('expired_model_note_is_warning_coloured_${d.name}_$where', (
        tester,
      ) async {
        platform(linux);
        await pumpStrip(
          tester,
          density: d,
          fix: fix,
          bearings: BearingMode.magnetic,
          cogMagDeg: 251,
          variation: var_(expired: true),
        );
        final note = tester.widget<Text>(find.byKey(const Key('magneticNote')));
        expect(note.data, contains('out of date'));
        final warning = Theme.of(
          tester.element(find.byKey(const Key('magneticNote'))),
        ).extension<DhruvaColors>()!.warning;
        expect(note.style!.color, warning);
      });

      testWidgets('night_has_no_white_${d.name}_$where', (tester) async {
        platform(linux);
        await pumpStrip(
          tester,
          density: d,
          mode: ColourModeDto.night,
          fix: fix,
          bearings: BearingMode.both,
          cogMagDeg: 251,
          variation: var_(expired: true),
        );
        const white = Color(0xFFFFFFFF);
        for (final e in find.byType(RichText).evaluate()) {
          expect((e.widget as RichText).text.style?.color, isNot(white));
        }
        for (final k in ['cogValue', 'magneticNote']) {
          expect(
            tester.widget<Text>(find.byKey(Key(k))).style!.color,
            isNot(white),
          );
        }
      });
    }

    testWidgets('bearings_have_three_digits_$where', (tester) async {
      platform(linux);
      await pumpStrip(
        tester,
        fix: const PositionFixDto(
          pos: LatLonDto(lat: 18.92, lon: 72.83),
          sogKn: 5,
          cogDeg: 45,
          timeMs: 0,
          source: FixSourceDto.device,
        ),
        bearings: BearingMode.both,
        cogMagDeg: 5,
        variation: var_(),
      );
      expect(find.text('045'), findsOneWidget);
      expect(find.text('COG °T · 005°M'), findsOneWidget);
    });

    testWidgets('position_cell_is_a_tap_target_$where', (tester) async {
      platform(linux);
      var taps = 0;
      await pumpStrip(tester, fix: fix, onPositionTap: () => taps++);
      final cell = find.byKey(const Key('positionCell'));
      expect(tester.getSize(cell).height, greaterThanOrEqualTo(40));
      await tester.tap(cell);
      expect(taps, 1);
    });
  }

  // The follow line: the route's name and Stop, with the numbers.
  var opened = 0;
  var stopped = 0;

  Future<void> pumpLine(
    WidgetTester tester, {
    required Size size,
    required UiDensity density,
    ColourModeDto mode = ColourModeDto.day,
    bool folded = false,
  }) async {
    opened = 0;
    stopped = 0;
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = size;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: WideScope(
          child: Scaffold(
            body: Align(
              alignment: Alignment.bottomCenter,
              child: InstrumentStrip(
                fix: fix,
                follow: following,
                folded: folded,
                onFoldChanged: folds.add,
                followLine: FollowLine(
                  name: 'A long evening sail round the outer lighthouse',
                  next: 1,
                  count: 5,
                  onOpen: () => opened++,
                  onStop: () => stopped++,
                ),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
  }

  for (final linux in [false, true]) {
    for (final d in UiDensity.values) {
      final run = '${d.name}${linux ? '_linux' : ''}';
      final floor = d == UiDensity.comfortable ? 48.0 : 40.0;
      final line = find.byKey(const Key('followLine'));
      final sog = find.byKey(const Key('sogValue'));

      testWidgets('follow_line_is_above_the_numbers_on_a_phone_$run', (
        tester,
      ) async {
        platform(linux);
        await pumpLine(tester, size: const Size(360, 640), density: d);
        expect(find.text('To point 2 of 5'), findsOneWidget);
        expect(
          tester.getRect(line).bottom,
          lessThanOrEqualTo(tester.getRect(sog).top),
        );
        for (final k in ['followStop', 'followLineOpen']) {
          final s = tester.getSize(find.byKey(Key(k)));
          expect(s.height, greaterThanOrEqualTo(floor), reason: k);
          expect(s.width, greaterThanOrEqualTo(floor), reason: k);
        }
        await tester.tap(find.byKey(const Key('followLineOpen')));
        await tester.tap(find.byKey(const Key('followStop')));
        expect((opened, stopped), (1, 1));
        expect(tester.takeException(), isNull);
      });

      testWidgets('follow_line_is_left_of_the_numbers_on_a_laptop_$run', (
        tester,
      ) async {
        platform(linux);
        await pumpLine(tester, size: const Size(1280, 800), density: d);
        expect(
          tester.getRect(line).right,
          lessThanOrEqualTo(tester.getRect(sog).left),
        );
        expect(tester.takeException(), isNull);
      });

      testWidgets('follow_line_is_after_the_numbers_on_a_short_screen_$run', (
        tester,
      ) async {
        platform(linux);
        await pumpLine(tester, size: const Size(640, 360), density: d);
        expect(
          tester.getRect(line).top,
          greaterThanOrEqualTo(tester.getRect(sog).bottom),
        );
        expect(tester.takeException(), isNull);
      });

      testWidgets('follow_line_night_has_no_white_$run', (tester) async {
        platform(linux);
        await pumpLine(
          tester,
          size: const Size(360, 640),
          density: d,
          mode: ColourModeDto.night,
        );
        bool white(Color? c) =>
            c != null && c.a > 0 && c.r > 0.5 && c.g > 0.5 && c.b > 0.5;
        for (final e
            in find
                .descendant(of: line, matching: find.byType(RichText))
                .evaluate()) {
          expect(white((e.widget as RichText).text.style?.color), isFalse);
        }
        for (final e
            in find
                .descendant(of: line, matching: find.byType(Material))
                .evaluate()) {
          expect(white((e.widget as Material).color), isFalse);
        }
      });
    }
  }

  testWidgets('follow_line_stays_when_the_numbers_are_folded', (tester) async {
    for (final size in const [Size(360, 640), Size(1280, 800)]) {
      await pumpLine(
        tester,
        size: size,
        density: UiDensity.compact,
        folded: true,
      );
      expect(find.byKey(const Key('followLine')), findsOneWidget);
      expect(find.byKey(const Key('instrumentsFolded')), findsOneWidget);
      expect(find.byKey(const Key('sogValue')), findsNothing);
      // The line says what is followed.
      expect(find.text('Following route'), findsNothing);
      await tester.tap(find.byKey(const Key('followStop')));
      expect(stopped, 1);
      expect(tester.takeException(), isNull);
    }
  });
}
