// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/main_menu.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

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
}
