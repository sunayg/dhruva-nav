// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/main_menu.dart';
import 'package:dhruva/settings/colours.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'helpers/colour_answer.dart';

class ModeStoreState implements ColoursStore {
  ModeStoreState(this.state);

  @override
  ColoursState state;

  @override
  Future<void> save(ColoursState s) async => state = s;
}

void main() {
  Future<void> pumpMenu(
    WidgetTester tester, {
    ColourModeDto mode = ColourModeDto.day,
    ValueChanged<ColourModeDto>? onSetMode,
    bool recording = false,
    bool showAnchor = true,
    bool anchorArmed = false,
    bool showCharts = false,
    ValueChanged<MenuPlace>? onPlace,
    List<MenuExtra> extras = const [],
    UiDensity density = UiDensity.comfortable,
    ColourModeDto theme = ColourModeDto.day,
    Size size = const Size(400, 1000),
    double textScale = 1,
    bool auto = false,
    ColourModeDto? hand,
    VoidCallback? onFollowSun,
    String? line,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    tester.platformDispatcher.textScaleFactorTestValue = textScale;
    addTearDown(tester.view.reset);
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(theme, density: density),
        home: Scaffold(
          body: SingleChildScrollView(
            child: MainMenu(
              mode: mode,
              onSetMode: onSetMode ?? (_) {},
              recording: recording,
              showAnchor: showAnchor,
              anchorArmed: anchorArmed,
              showCharts: showCharts,
              onPlace: onPlace ?? (_) {},
              extras: extras,
              auto: auto,
              hand: hand,
              onFollowSun: onFollowSun,
              colourLine: line,
            ),
          ),
        ),
      ),
    );
  }

  double top(WidgetTester tester, String key) =>
      tester.getTopLeft(find.byKey(Key(key))).dy;

  testWidgets('colour_choice_sets_mode_in_one_tap', (tester) async {
    final set = <ColourModeDto>[];
    await pumpMenu(tester, onSetMode: set.add);
    await tester.tap(find.byKey(const Key('colourChoice_night')));
    await tester.pump();
    expect(set, [ColourModeDto.night]);
  });

  for (final wide in [false, true]) {
    testWidgets('rows_in_order_colours_last_${wide ? 'wide' : 'phone'}', (
      tester,
    ) async {
      await pumpMenu(
        tester,
        showCharts: wide,
        extras: [(id: 'a/b', label: 'Weather', icon: Icons.air, onTap: () {})],
      );
      final keys = [
        if (wide) 'menuPlace_charts',
        'menuPlace_routes',
        'menuPlace_tracks',
        'menuPlace_marks',
        'menuPlace_anchor',
        'menuExtra_a/b',
        'menuPlace_settings',
        'colourChoice_day',
      ];
      for (var i = 1; i < keys.length; i++) {
        expect(
          top(tester, keys[i]),
          greaterThan(top(tester, keys[i - 1])),
          reason: keys[i],
        );
      }
      if (!wide) {
        expect(find.byKey(const Key('menuPlace_charts')), findsNothing);
      }
    });
  }

  testWidgets('no_action_buttons', (tester) async {
    await pumpMenu(tester, showCharts: true);
    for (final k in ['menuMarkHere', 'menuTrack', 'menuNewRoute']) {
      expect(find.byKey(Key(k)), findsNothing);
    }
    expect(find.byKey(const Key('menuAnchor')), findsNothing);
    expect(find.byKey(const Key('menuNeedsGps')), findsNothing);
    for (final t in [
      'Mark here',
      'Start track',
      'Stop track',
      'New route',
      'Drop anchor',
    ]) {
      expect(find.text(t), findsNothing);
    }
  });

  testWidgets('anchor_row_hidden_shown_and_watch_on', (tester) async {
    await pumpMenu(tester, showAnchor: false, anchorArmed: true);
    expect(find.byKey(const Key('menuPlace_anchor')), findsNothing);
    expect(find.text('Watch on'), findsNothing);

    final places = <MenuPlace>[];
    await pumpMenu(tester, onPlace: places.add);
    expect(find.widgetWithText(ListTile, 'Anchor'), findsOneWidget);
    expect(find.text('Watch on'), findsNothing);
    await tester.tap(find.byKey(const Key('menuPlace_anchor')));

    await pumpMenu(tester, anchorArmed: true, onPlace: places.add);
    expect(find.text('Watch on'), findsOneWidget);
    await tester.tap(find.byKey(const Key('menuPlace_anchor')));
    expect(places, [MenuPlace.anchor, MenuPlace.anchor]);
  });

  testWidgets('place_rows_call_back', (tester) async {
    final places = <MenuPlace>[];
    await pumpMenu(tester, showCharts: true, onPlace: places.add);
    const all = [
      MenuPlace.charts,
      MenuPlace.routes,
      MenuPlace.tracks,
      MenuPlace.marks,
      MenuPlace.anchor,
      MenuPlace.settings,
    ];
    for (final p in all) {
      await tester.tap(find.byKey(Key('menuPlace_${p.name}')));
    }
    expect(places, all);
    for (final t in ['Charts', 'Routes', 'Tracks', 'Marks', 'Settings']) {
      expect(find.widgetWithText(ListTile, t), findsOneWidget);
    }
  });

  testWidgets('tracks_row_red_dot_while_recording', (tester) async {
    await pumpMenu(tester);
    expect(find.byKey(const Key('tracksDot')), findsNothing);
    await pumpMenu(tester, recording: true);
    expect(find.byKey(const Key('tracksDot')), findsOneWidget);
  });

  for (final mode in [ColourModeDto.day, ColourModeDto.night]) {
    testWidgets('recording_dot_uses_theme_red_${mode.name}', (tester) async {
      await pumpMenu(tester, recording: true, theme: mode);
      final red = DhruvaTheme.of(mode).extension<DhruvaColors>()!.mob;
      final box = tester.widget<Container>(find.byKey(const Key('tracksDot')));
      expect((box.decoration! as BoxDecoration).color, red);
      if (mode == ColourModeDto.night) {
        expect(red.r, greaterThan(red.g));
        expect(red.g, 0);
        expect(red.b, 0);
      }
    });
  }

  for (final density in UiDensity.values) {
    for (final linux in [false, true]) {
      testWidgets('menu_targets_meet_floor_${density.name}_$linux', (
        tester,
      ) async {
        if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        addTearDown(() => debugDefaultTargetPlatformOverride = null);
        await pumpMenu(tester, density: density, showCharts: true);
        final floor = DhruvaSizes.forDensity(density).tapFloor;
        final keys = [
          'colourChoice_day',
          'colourChoice_dusk',
          'colourChoice_night',
          for (final p in MenuPlace.values) 'menuPlace_${p.name}',
        ];
        for (final k in keys) {
          final size = tester.getSize(find.byKey(Key(k)));
          expect(size.height, greaterThanOrEqualTo(floor), reason: k);
          expect(size.width, greaterThanOrEqualTo(floor), reason: k);
        }
        debugDefaultTargetPlatformOverride = null;
      });
    }
  }

  for (final density in UiDensity.values) {
    for (final size in [const Size(360, 640), const Size(640, 360)]) {
      for (final scale in [1.0, 2.0]) {
        testWidgets('every_row_is_reachable_${density.name}_'
            '${size.width.toInt()}x${size.height.toInt()}_$scale', (
          tester,
        ) async {
          await pumpMenu(
            tester,
            density: density,
            size: size,
            textScale: scale,
            showCharts: true,
            anchorArmed: true,
            recording: true,
          );
          expect(tester.takeException(), isNull);
          // The first row is in view when it opens.
          expect(
            find.byKey(const Key('menuPlace_charts')).hitTestable(),
            findsOneWidget,
          );
          for (final k in [
            for (final p in MenuPlace.values) 'menuPlace_${p.name}',
            'colourChoice_night',
          ]) {
            final row = find.byKey(Key(k));
            await tester.ensureVisible(row);
            await tester.pump();
            expect(row.hitTestable(), findsOneWidget, reason: k);
          }
          expect(tester.takeException(), isNull);
        });
      }
    }
  }

  testWidgets('menu_night_has_no_white', (tester) async {
    await pumpMenu(
      tester,
      mode: ColourModeDto.night,
      theme: ColourModeDto.night,
      recording: true,
      anchorArmed: true,
      showCharts: true,
    );
    const white = Color(0xFFFFFFFF);
    for (final t in tester.widgetList<RichText>(find.byType(RichText))) {
      expect(t.text.style?.color, isNot(white), reason: t.text.toPlainText());
    }
    for (final i in tester.widgetList<Icon>(find.byType(Icon))) {
      expect(i.color, isNot(white));
    }
    for (final m in tester.widgetList<Material>(find.byType(Material))) {
      expect(m.color, isNot(white));
    }
    for (final b in tester.widgetList<DecoratedBox>(
      find.byType(DecoratedBox),
    )) {
      final d = b.decoration;
      if (d is BoxDecoration) expect(d.color, isNot(white));
    }
  });

  final extras = <MenuExtra>[
    (id: 'a/one', label: 'Weather routing', icon: Icons.air, onTap: () {}),
    (
      id: 'b/two',
      label: 'Anchorage notes and reviews: Nearby',
      icon: Icons.extension,
      onTap: () {},
    ),
  ];
  const rowLabels = [
    'Charts',
    'Marks',
    'Routes',
    'Tracks',
    'Anchor',
    'Settings',
    'Weather routing',
  ];

  for (final density in UiDensity.values) {
    for (final linux in [false, true]) {
      for (final mode in ColourModeDto.values) {
        testWidgets(
          'menu_row_text_size_${density.name}_${linux}_${mode.name}',
          (tester) async {
            if (linux) {
              debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            }
            addTearDown(() => debugDefaultTargetPlatformOverride = null);
            await pumpMenu(
              tester,
              density: density,
              mode: mode,
              theme: mode,
              showCharts: true,
              extras: extras,
            );
            final size = density == UiDensity.comfortable ? 22.0 : 16.0;
            for (final label in rowLabels) {
              final p = tester.renderObject<RenderParagraph>(find.text(label));
              expect(p.text.style!.fontSize, size, reason: label);
            }
            debugDefaultTargetPlatformOverride = null;
          },
        );
      }

      // A narrow phone, one held sideways, and large system text on both.
      for (final (size, scale) in const [
        (Size(360, 740), 1.0),
        (Size(360, 740), 2.0),
        (Size(800, 360), 1.0),
        (Size(800, 360), 2.0),
      ]) {
        testWidgets('menu_fits_${size.width.toInt()}x${size.height.toInt()}_'
            'x${scale.toInt()}_${density.name}_$linux', (tester) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
          await pumpMenu(
            tester,
            density: density,
            size: size,
            textScale: scale,
            auto: true,
            anchorArmed: true,
            line: 'Night until first light, 06:40, by last position',
            recording: true,
            showCharts: true,
            extras: extras,
          );
          expect(tester.takeException(), isNull);
          final floor = DhruvaSizes.forDensity(density).tapFloor;
          for (final k in [
            for (final p in MenuPlace.values) 'menuPlace_${p.name}',
            for (final x in extras) 'menuExtra_${x.id}',
            'colourChoice_night',
          ]) {
            final row = find.byKey(Key(k));
            await tester.ensureVisible(row);
            await tester.pump();
            expect(row.hitTestable(), findsOneWidget, reason: k);
            final r = tester.getRect(row);
            expect(r.height, greaterThanOrEqualTo(floor), reason: k);
            expect(r.left, greaterThanOrEqualTo(0), reason: k);
            expect(r.right, lessThanOrEqualTo(size.width), reason: k);
          }
          expect(tester.takeException(), isNull);
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }
  }

  // Beside the safety strips on a short phone the menu is very narrow. The
  // pictures give way before a label breaks mid-word.
  for (final density in UiDensity.values) {
    testWidgets('narrow_menu_drops_pictures_not_words_${density.name}', (
      tester,
    ) async {
      void whole() {
        for (final label in [
          'Marks',
          'Routes',
          'Tracks',
          'Anchor',
          'Settings',
        ]) {
          final p = tester.renderObject<RenderParagraph>(find.text(label));
          expect(
            p.size.width,
            greaterThanOrEqualTo(p.getMinIntrinsicWidth(double.infinity)),
            reason: label,
          );
        }
      }

      final chevrons = find.byIcon(Icons.chevron_right);
      await pumpMenu(tester, density: density);
      whole();
      expect(chevrons, findsNWidgets(5));

      await pumpMenu(
        tester,
        density: density,
        recording: true,
        // Room for the longest word only without the arrows.
        size: Size(density == UiDensity.compact ? 192 : 208, 1000),
      );
      whole();
      expect(chevrons, findsNothing);
      expect(find.byKey(const Key('tracksDot')), findsOneWidget);
      expect(tester.takeException(), isNull);
    });
  }

  group('auto colours', () {
    const all = [
      'colourChoice_auto',
      'colourChoice_day',
      'colourChoice_dusk',
      'colourChoice_night',
    ];

    Color fill(WidgetTester tester, String key) =>
        tester.widget<Material>(find.byKey(Key(key))).color!;

    testWidgets('four_choices_with_auto_on_three_off', (tester) async {
      var auto = 0;
      final set = <ColourModeDto>[];
      await pumpMenu(
        tester,
        auto: true,
        onFollowSun: () => auto++,
        onSetMode: set.add,
        line: 'Day until sunset, 18:05',
      );
      final xs = [
        for (final k in all) tester.getTopLeft(find.byKey(Key(k))).dx,
      ];
      expect(xs, [...xs]..sort());
      final scheme = DhruvaTheme.of(ColourModeDto.day).colorScheme;
      expect(fill(tester, 'colourChoice_auto'), scheme.primary);
      expect(fill(tester, 'colourChoice_day'), scheme.surface);
      expect(
        top(tester, 'menuColourLine'),
        greaterThan(top(tester, 'colourChoice_auto')),
      );
      await tester.tap(find.byKey(const Key('colourChoice_auto')));
      await tester.tap(find.byKey(const Key('colourChoice_dusk')));
      expect(auto, 1);
      expect(set, [ColourModeDto.dusk]);

      await pumpMenu(tester, auto: true, hand: ColourModeDto.night);
      expect(fill(tester, 'colourChoice_night'), scheme.primary);
      expect(fill(tester, 'colourChoice_auto'), scheme.surface);
      expect(find.byKey(const Key('menuColourLine')), findsNothing);

      await pumpMenu(tester, line: 'never shown');
      expect(find.byKey(const Key('colourChoice_auto')), findsNothing);
      expect(find.byKey(const Key('menuColourLine')), findsNothing);
    });

    for (final density in UiDensity.values) {
      for (final (width, scale) in [(320.0, 1.0), (320.0, 2.0), (360.0, 2.0)]) {
        for (final linux in [false, true]) {
          testWidgets('words_whole_${density.name}_${width.toInt()}_'
              '${scale}_$linux', (tester) async {
            if (linux) {
              debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            }
            addTearDown(() => debugDefaultTargetPlatformOverride = null);
            await pumpMenu(
              tester,
              auto: true,
              density: density,
              size: Size(width, 640),
              textScale: scale,
              line: 'Night until first light, 06:40, by last position',
            );
            expect(tester.takeException(), isNull);
            final floor = DhruvaSizes.forDensity(density).tapFloor;
            for (final k in all) {
              final box = tester.getSize(find.byKey(Key(k)));
              expect(box.width, greaterThanOrEqualTo(floor), reason: k);
              expect(box.height, greaterThanOrEqualTo(floor), reason: k);
              final text = tester.renderObject<RenderParagraph>(
                find.descendant(
                  of: find.byKey(Key(k)),
                  matching: find.byType(RichText),
                ),
              );
              // The whole word on one line, inside its choice.
              expect(
                text.size.width,
                greaterThanOrEqualTo(
                  text.getMaxIntrinsicWidth(double.infinity) - 0.5,
                ),
                reason: k,
              );
              expect(text.size.width, lessThanOrEqualTo(box.width), reason: k);
            }
            debugDefaultTargetPlatformOverride = null;
          });
        }
      }
    }

    testWidgets('night_has_no_white', (tester) async {
      await pumpMenu(
        tester,
        auto: true,
        mode: ColourModeDto.night,
        theme: ColourModeDto.night,
        line: 'Night until sunrise, 06:40',
      );
      const white = Color(0xFFFFFFFF);
      for (final t in tester.widgetList<RichText>(find.byType(RichText))) {
        expect(t.text.style?.color, isNot(white), reason: t.text.toPlainText());
      }
      for (final m in tester.widgetList<Material>(find.byType(Material))) {
        expect(m.color, isNot(white));
      }
    });
  });

  group('the line', () {
    late FakeEngineApi api;
    setUp(() => api = FakeEngineApi());
    tearDown(() => api.close());

    final at = DateTime(2026, 3, 1, 6, 4).millisecondsSinceEpoch;

    String? line(
      ColourModeDto mode, {
      ColoursState state = const ColoursState(),
      ColourPlaceDto place = ColourPlaceDto.current,
      SunEventDto? next,
      int? nextMs,
      bool waiting = false,
    }) {
      api.coloursAnswer = answering(
        mode,
        place: place,
        next: next,
        nextMs: nextMs,
        waiting: waiting,
      );
      final c = ColoursController(
        api: api,
        store: ModeStoreState(state),
        alarmUp: () => false,
      );
      addTearDown(c.dispose);
      return c.line;
    }

    test('names_each_event', () {
      for (final (event, words) in [
        (SunEventDto.firstLight, 'first light'),
        (SunEventDto.sunrise, 'sunrise'),
        (SunEventDto.sunset, 'sunset'),
        (SunEventDto.dark, 'dark'),
      ]) {
        expect(
          line(ColourModeDto.night, next: event, nextMs: at),
          'Night until $words, 06:04',
        );
      }
    });

    test('says_the_last_position', () {
      expect(
        line(
          ColourModeDto.dusk,
          next: SunEventDto.dark,
          nextMs: at,
          place: ColourPlaceDto.last,
        ),
        'Dusk until dark, 06:04, by last position',
      );
    });

    test('a_hand_choice_and_no_place', () {
      const picked = ColoursState(hand: HandColourDto(mode: ColourModeDto.day));
      expect(line(ColourModeDto.day, nextMs: at), 'Day until 06:04');
      expect(
        line(ColourModeDto.day, state: picked, place: ColourPlaceDto.none),
        'Day until you change it',
      );
      expect(
        line(ColourModeDto.day, place: ColourPlaceDto.none),
        'Auto needs GPS',
      );
    });

    test('a_waiting_change_and_auto_off', () {
      expect(
        line(
          ColourModeDto.night,
          next: SunEventDto.sunset,
          nextMs: at,
          waiting: true,
        ),
        'Night until the alarm is over',
      );
      expect(
        line(ColourModeDto.day, state: const ColoursState(auto: false)),
        isNull,
      );
    });
  });
}
