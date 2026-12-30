// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/main_menu.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  Future<void> pumpMenu(
    WidgetTester tester, {
    ColourModeDto mode = ColourModeDto.day,
    ValueChanged<ColourModeDto>? onSetMode,
    bool recording = false,
    VoidCallback? onMarkHere,
    bool noPosition = false,
    AnchorButton anchor = AnchorButton.ready,
    VoidCallback? onAnchor,
    bool showCharts = false,
    ValueChanged<MenuPlace>? onPlace,
    VoidCallback? onToggleTrack,
    VoidCallback? onNewRoute,
    UiDensity density = UiDensity.comfortable,
    ColourModeDto theme = ColourModeDto.day,
    Size size = const Size(400, 1000),
    List<MenuExtra> extras = const [],
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(theme, density: density),
        home: Scaffold(
          body: SingleChildScrollView(
            child: MainMenu(
              mode: mode,
              onSetMode: onSetMode ?? (_) {},
              recording: recording,
              onMarkHere: onMarkHere,
              noPosition: noPosition,
              onToggleTrack: onToggleTrack ?? () {},
              onNewRoute: onNewRoute ?? () {},
              anchor: anchor,
              onAnchor: onAnchor ?? () {},
              showCharts: showCharts,
              onPlace: onPlace ?? (_) {},
              extras: extras,
            ),
          ),
        ),
      ),
    );
  }

  test('anchor_button_for_table', () {
    AnchorButton f(bool allowed, bool? gps, bool armed) =>
        anchorButtonFor(allowedHere: allowed, boatGps: gps, armed: armed);
    expect(f(false, true, false), AnchorButton.hidden);
    expect(f(false, true, true), AnchorButton.hidden);
    expect(f(true, true, true), AnchorButton.armed);
    expect(f(true, null, true), AnchorButton.armed);
    expect(f(true, null, false), AnchorButton.needsBoatGps);
    expect(f(true, false, false), AnchorButton.needsBoatGps);
    expect(f(true, true, false), AnchorButton.ready);
  });

  testWidgets('colour_choice_sets_mode_in_one_tap', (tester) async {
    final set = <ColourModeDto>[];
    await pumpMenu(tester, onSetMode: set.add);
    await tester.tap(find.byKey(const Key('colourChoice_night')));
    await tester.pump();
    expect(set, [ColourModeDto.night]);
  });

  testWidgets('track_button_shows_recording', (tester) async {
    await pumpMenu(tester);
    expect(find.text('Start track'), findsOneWidget);
    expect(find.text('Stop track'), findsNothing);
    await pumpMenu(tester, recording: true);
    expect(find.text('Stop track'), findsOneWidget);
    expect(find.text('Start track'), findsNothing);
    expect(
      find.descendant(
        of: find.byKey(const Key('menuTrack')),
        matching: find.byType(FilledButton),
      ),
      findsNothing,
    );
  });

  testWidgets('track_new_route_call_back', (tester) async {
    var track = 0, route = 0;
    await pumpMenu(
      tester,
      onToggleTrack: () => track++,
      onNewRoute: () => route++,
    );
    await tester.tap(find.byKey(const Key('menuTrack')));
    await tester.tap(find.byKey(const Key('menuNewRoute')));
    expect((track, route), (1, 1));
    expect(find.text('New route'), findsOneWidget);
  });

  testWidgets('mark_here_null_hides_the_button', (tester) async {
    await pumpMenu(tester);
    expect(find.byKey(const Key('menuMarkHere')), findsNothing);
  });

  testWidgets('mark_here_shows_and_calls_back', (tester) async {
    var n = 0;
    await pumpMenu(tester, onMarkHere: () => n++);
    expect(find.text('Mark here'), findsOneWidget);
    await tester.tap(find.byKey(const Key('menuMarkHere')));
    expect(n, 1);
  });

  testWidgets('mark_here_blocked_is_disabled_with_reason', (tester) async {
    var n = 0;
    await pumpMenu(
      tester,
      onMarkHere: () => n++,
      noPosition: true,
      onToggleTrack: () => n++,
    );
    expect(find.text('Mark here and Start track need GPS.'), findsOneWidget);
    await tester.tap(find.byKey(const Key('menuMarkHere')));
    await tester.tap(find.byKey(const Key('menuTrack')));
    expect(n, 0);
  });

  testWidgets('anchor_hidden_when_not_allowed', (tester) async {
    await pumpMenu(tester, anchor: AnchorButton.hidden);
    expect(find.byKey(const Key('menuAnchor')), findsNothing);
    expect(find.text('Drop anchor'), findsNothing);
  });

  testWidgets('anchor_needs_boat_gps_is_disabled_with_reason', (tester) async {
    var n = 0;
    await pumpMenu(
      tester,
      anchor: AnchorButton.needsBoatGps,
      onAnchor: () => n++,
    );
    expect(find.text('Drop anchor'), findsOneWidget);
    expect(find.text('Needs a boat GPS (Settings › GPS)'), findsOneWidget);
    await tester.tap(find.byKey(const Key('menuAnchor')));
    expect(n, 0);
  });

  testWidgets('anchor_ready_and_armed', (tester) async {
    var n = 0;
    await pumpMenu(tester, anchor: AnchorButton.ready, onAnchor: () => n++);
    await tester.tap(find.byKey(const Key('menuAnchor')));
    expect(n, 1);
    await pumpMenu(tester, anchor: AnchorButton.armed, onAnchor: () => n++);
    expect(find.text('Anchor watch on'), findsOneWidget);
    await tester.tap(find.byKey(const Key('menuAnchor')));
    expect(n, 2);
  });

  testWidgets('charts_row_only_when_asked', (tester) async {
    final places = <MenuPlace>[];
    await pumpMenu(tester, onPlace: places.add);
    expect(find.byKey(const Key('menuPlace_charts')), findsNothing);
    for (final name in ['marks', 'routes', 'tracks', 'settings']) {
      await tester.tap(find.byKey(Key('menuPlace_$name')));
    }
    expect(places, [
      MenuPlace.marks,
      MenuPlace.routes,
      MenuPlace.tracks,
      MenuPlace.settings,
    ]);
    await pumpMenu(tester, showCharts: true, onPlace: places.add);
    await tester.tap(find.byKey(const Key('menuPlace_charts')));
    expect(places.last, MenuPlace.charts);
    for (final t in ['Charts', 'Marks', 'Routes', 'Tracks', 'Settings']) {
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
    testWidgets('recording_dots_use_theme_red_${mode.name}', (tester) async {
      await pumpMenu(tester, recording: true, theme: mode);
      final red = DhruvaTheme.of(mode).extension<DhruvaColors>()!.mob;
      for (final k in ['trackDot', 'tracksDot']) {
        final box = tester.widget<Container>(find.byKey(Key(k)));
        expect((box.decoration! as BoxDecoration).color, red, reason: k);
      }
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
        await pumpMenu(
          tester,
          density: density,
          onMarkHere: () {},
          anchor: AnchorButton.ready,
          showCharts: true,
        );
        final floor = DhruvaSizes.forDensity(density).tapFloor;
        final keys = [
          'menuMarkHere',
          'menuTrack',
          'menuNewRoute',
          'menuAnchor',
          'colourChoice_day',
          'colourChoice_dusk',
          'colourChoice_night',
          'menuPlace_charts',
          'menuPlace_marks',
          'menuPlace_routes',
          'menuPlace_tracks',
          'menuPlace_settings',
        ];
        for (final k in keys) {
          final size = tester.getSize(find.byKey(Key(k)));
          expect(size.height, greaterThanOrEqualTo(floor), reason: k);
          expect(size.width, greaterThanOrEqualTo(floor), reason: k);
        }
      });
    }
  }

  for (final density in UiDensity.values) {
    testWidgets('actions_use_one_row_when_wide_and_two_columns_when_narrow_'
        '${density.name}', (tester) async {
      Future<List<Rect>> actionRects(Size size) async {
        await pumpMenu(
          tester,
          density: density,
          size: size,
          onMarkHere: () {},
          anchor: AnchorButton.ready,
        );
        return [
          for (final k in const [
            'menuMarkHere',
            'menuTrack',
            'menuNewRoute',
            'menuAnchor',
          ])
            tester.getRect(find.byKey(Key(k))),
        ];
      }

      final wide = await actionRects(const Size(900, 1000));
      expect(wide.map((r) => r.top).toSet().length, 1, reason: 'one row');
      final narrow = await actionRects(const Size(360, 1000));
      expect(narrow[0].top, narrow[1].top);
      expect(narrow[2].top, narrow[3].top);
      expect(narrow[2].top, greaterThan(narrow[0].top), reason: 'two rows');
      expect(narrow[0].left, lessThan(narrow[1].left));
      final floor = DhruvaSizes.forDensity(density).tapFloor;
      for (final r in [...wide, ...narrow]) {
        expect(r.width, greaterThanOrEqualTo(floor));
        expect(r.height, greaterThanOrEqualTo(floor));
      }
    });

    testWidgets('every_place_row_is_reachable_at_640x360_${density.name}', (
      tester,
    ) async {
      // The sheet is a scroll view in the app; here the same.
      await pumpMenu(
        tester,
        density: density,
        size: const Size(640, 360),
        onMarkHere: () {},
        anchor: AnchorButton.ready,
        showCharts: true,
      );
      // Open on a phone held sideways: the first place row is in view.
      expect(
        find.byKey(const Key('menuPlace_marks')).hitTestable(),
        findsOneWidget,
      );
      // The place rows come before the actions on a short screen.
      expect(
        tester.getTopLeft(find.byKey(const Key('menuPlace_marks'))).dy,
        lessThan(tester.getTopLeft(find.byKey(const Key('menuTrack'))).dy),
      );
      for (final p in MenuPlace.values) {
        final row = find.byKey(Key('menuPlace_${p.name}'));
        await tester.ensureVisible(row);
        await tester.pump();
        expect(row.hitTestable(), findsOneWidget, reason: p.name);
      }
    });
  }

  testWidgets('menu_night_has_no_white', (tester) async {
    await pumpMenu(
      tester,
      mode: ColourModeDto.night,
      theme: ColourModeDto.night,
      recording: true,
      onMarkHere: () {},
      anchor: AnchorButton.needsBoatGps,
      showCharts: true,
    );
    const white = Color(0xFFFFFFFF);
    for (final t in tester.widgetList<Text>(find.byType(Text))) {
      final c = t.style?.color;
      expect(c, isNot(white), reason: t.data);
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
    (id: 'a/one', label: 'Weather routing', onTap: () {}),
    (id: 'b/two', label: 'Anchorage notes and reviews: Nearby', onTap: () {}),
  ];
  const rowLabels = [
    'Charts',
    'Marks',
    'Routes',
    'Tracks',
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
          tester.platformDispatcher.textScaleFactorTestValue = scale;
          addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
          await pumpMenu(
            tester,
            density: density,
            size: size,
            recording: true,
            onMarkHere: () {},
            showCharts: true,
            extras: extras,
          );
          expect(tester.takeException(), isNull);
          final floor = DhruvaSizes.forDensity(density).tapFloor;
          for (final k in [
            for (final p in MenuPlace.values) 'menuPlace_${p.name}',
            for (final x in extras) 'menuExtra_${x.id}',
            'menuMarkHere',
            'menuTrack',
            'menuNewRoute',
            'menuAnchor',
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
        for (final label in ['Marks', 'Routes', 'Tracks', 'Settings']) {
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
      expect(chevrons, findsNWidgets(4));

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
}
