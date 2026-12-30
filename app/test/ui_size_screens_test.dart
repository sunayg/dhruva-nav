// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/routes/routes_screen.dart';
import 'package:dhruva/settings/about_page.dart';
import 'package:dhruva/settings/chart_settings_page.dart';
import 'package:dhruva/settings/display_settings_page.dart';
import 'package:dhruva/settings/gps_settings_page.dart';
import 'package:dhruva/settings/settings_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/settings/vector_settings_section.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/dhruva_page.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'fakes/settings_deps.dart';
import 'helpers/open_settings_row.dart';

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> pumpIn(
    WidgetTester tester,
    UiDensity density,
    Widget home,
  ) async {
    tester.view.physicalSize = const Size(800, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day, density: density),
        home: home,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  Widget page() => DhruvaPage(api: api, title: 'Page', child: const Text('x'));

  testWidgets('compact_page_back_button_is_40', (tester) async {
    await pumpIn(tester, UiDensity.compact, page());
    expect(
      tester.getSize(find.byKey(const Key('backButton'))),
      const Size(40, 40),
    );
    await pumpIn(tester, UiDensity.comfortable, page());
    expect(
      tester.getSize(find.byKey(const Key('backButton'))),
      const Size(56, 56),
    );
  });

  testWidgets('compact_dialog_buttons_are_40_high', (tester) async {
    await pumpIn(
      tester,
      UiDensity.compact,
      Builder(
        builder: (context) => TextButton(
          key: const Key('ask'),
          onPressed: () => confirmDelete(context, title: 'T', body: 'B'),
          child: const Text('ask'),
        ),
      ),
    );
    await tester.tap(find.byKey(const Key('ask')));
    await tester.pumpAndSettle();
    for (final k in ['cancelButton', 'confirmDeleteButton']) {
      expect(tester.getSize(find.byKey(Key(k))).height, 40, reason: k);
    }
  });

  void expectTargetsAtLeast40(WidgetTester tester) {
    final targets = [
      ...find.byType(ButtonStyleButton).evaluate(),
      ...find.byType(IconButton).evaluate(),
    ];
    expect(targets, isNotEmpty);
    for (final e in targets) {
      final size = tester.getSize(find.byElementPredicate((x) => x == e));
      expect(size.width, greaterThanOrEqualTo(40), reason: '${e.widget}');
      expect(size.height, greaterThanOrEqualTo(40), reason: '${e.widget}');
    }
  }

  testWidgets('compact_targets_are_at_least_40', (tester) async {
    final watch = AnchorWatch(
      api: api,
      hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
    )..start();
    addTearDown(watch.dispose);
    await pumpIn(
      tester,
      UiDensity.compact,
      SettingsScreen(
        api: api,
        watch: watch,
        mode: ValueNotifier(ColourModeDto.day),
        size: ValueNotifier(UiSize.compact),
        onSizeChanged: (_) {},
        mapCentre: () => const LatLng(10, 70),
        platform: FakeSettingsPlatform(),
      ),
    );
    expectTargetsAtLeast40(tester);

    final deps = settingsDeps(
      api: api,
      watch: watch,
      size: ValueNotifier(UiSize.compact),
    );
    for (final page in [
      ChartSettingsPage(deps: deps),
      GpsSettingsPage(deps: deps),
      DisplaySettingsPage(deps: deps),
      AboutPage(deps: deps),
    ]) {
      await pumpIn(tester, UiDensity.compact, page);
      expectTargetsAtLeast40(tester);
    }

    api.routes['r1'] = const RouteDto(
      id: 'r1',
      name: 'Harbour',
      points: [
        WaypointDto(id: 'a', name: 'WP1', pos: LatLonDto(lat: 18.9, lon: 72.8)),
        WaypointDto(id: 'b', name: 'WP2', pos: LatLonDto(lat: 19, lon: 72.7)),
      ],
    );
    await pumpIn(
      tester,
      UiDensity.compact,
      RoutesScreen(
        api: api,
        activeId: null,
        onActivate: (_) {},
        onEdit: (_) {},
        onNew: () {},
        onStopFollowing: () {},
        onRouteDeleted: (_) {},
      ),
    );
    expect(find.text('Harbour'), findsOneWidget);
    expectTargetsAtLeast40(tester);
  });

  testWidgets('warning_strips_shown_in_compact', (tester) async {
    api.boat = true;
    api.anchor = const AnchorStateDto(
      kind: AnchorStateKind.watching,
      isAlarm: false,
      distanceM: 12,
      bearingDeg: 90,
    );
    api.config = const AnchorConfigDto(
      anchor: LatLonDto(lat: 15, lon: 73.8),
      radiusM: 40,
    );
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        initialSize: UiSize.compact,
        gpsOff: ValueNotifier('Location is off'),
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.byKey(const Key('gpsOffBanner')), findsOneWidget);
    expect(find.byKey(const Key('anchorStrip')), findsOneWidget);
    final text = tester.widget<Text>(
      find.descendant(
        of: find.byKey(const Key('gpsOffBanner')),
        matching: find.byType(Text),
      ),
    );
    expect(text.style?.fontWeight, FontWeight.w800);
    expect(
      DhruvaSizes.of(tester.element(find.byKey(const Key('anchorStrip')))),
      DhruvaSizes.compact,
    );
  });

  for (final linux in [false, true]) {
    for (final size in [UiSize.compact, UiSize.comfortable]) {
      testWidgets(
        'depth_settings_strip_${size.name}_${linux ? 'linux' : 'android'}',
        (tester) async {
          debugDefaultTargetPlatformOverride = linux
              ? TargetPlatform.linux
              : TargetPlatform.android;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
          api.s52RestoreErrorText = 'stored S-52 settings are unreadable';
          await tester.pumpWidget(
            DhruvaApp(
              api: api,
              initialSize: size,
              alarmService: FakeAlarmService(),
              alarmPlayer: FakeAlarmPlayer(),
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          final strip = find.byKey(const Key('s52RestoreStrip'));
          expect(strip, findsOneWidget);
          expect(find.text(s52StripText(api.s52.safetyM)), findsOneWidget);
          final sizes = DhruvaSizes.of(tester.element(strip));
          expect(
            sizes,
            size == UiSize.compact
                ? DhruvaSizes.compact
                : DhruvaSizes.comfortable,
          );
          expect(
            tester.getSize(strip).height,
            greaterThanOrEqualTo(sizes.bannerMin),
          );
          // A tap opens Charts > Vector charts, where the depths are fixed.
          await tester.tap(strip);
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('vectorChartsPage')), findsOneWidget);
          // Saving the depths clears it; back on the chart the strip is gone.
          api.saveS52Depths(api.s52);
          await tester.pump(const Duration(milliseconds: 100));
          Navigator.of(
            tester.element(find.byKey(const Key('vectorChartsPage'))),
          ).pop();
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('s52RestoreStrip')), findsNothing);
        },
      );
    }
  }

  for (final size in [UiSize.compact, UiSize.comfortable]) {
    testWidgets('depth_settings_strip_night_has_no_white_${size.name}', (
      tester,
    ) async {
      const white = Color(0xFFFFFFFF);
      api.s52RestoreErrorText = 'stored S-52 settings are unreadable';
      await tester.pumpWidget(
        DhruvaApp(
          api: api,
          initialSize: size,
          initialMode: ColourModeDto.night,
          alarmService: FakeAlarmService(),
          alarmPlayer: FakeAlarmPlayer(),
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      final strip = find.byKey(const Key('s52RestoreStrip'));
      expect(strip, findsOneWidget);
      expect(tester.widget<Material>(strip).color, isNot(white));
      for (final t in tester.widgetList<RichText>(
        find.descendant(of: strip, matching: find.byType(RichText)),
      )) {
        expect(t.text.style?.color, isNot(white), reason: '${t.text}');
      }
      for (final e
          in find
              .descendant(of: strip, matching: find.byType(Icon))
              .evaluate()) {
        final icon = e.widget as Icon;
        expect(icon.color ?? IconTheme.of(e).color, isNot(white));
      }
      for (final c in tester.widgetList<Container>(
        find.descendant(of: strip, matching: find.byType(Container)),
      )) {
        final d = c.decoration;
        if (d is BoxDecoration) {
          expect(d.color, isNot(white));
          expect(d.border?.bottom.color, isNot(white));
        }
      }
    });
  }

  // Issue #86: on a phone or tablet the menu has no Drop anchor button, in
  // both sizes and every colour mode.
  for (final mode in ColourModeDto.values) {
    for (final size in [UiSize.compact, UiSize.comfortable]) {
      testWidgets('anchor_hidden_in_menu_${size.name}_${mode.name}', (
        tester,
      ) async {
        tester.view.physicalSize = const Size(800, 1600);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        api.anchorAllowedHere = false;
        await tester.pumpWidget(
          DhruvaApp(
            api: api,
            initialSize: size,
            initialMode: mode,
            alarmService: FakeAlarmService(),
            alarmPlayer: FakeAlarmPlayer(),
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        api.boat = true;
        await tester.tap(find.byKey(const Key('menuButton')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('menuAnchor')), findsNothing);
        expect(find.byKey(const Key('menuNewRoute')), findsOneWidget);
        expect(tester.takeException(), isNull);
      });
    }
  }

  // The MOB screen and strip, in both sizes and as Linux.
  for (final linux in [false, true]) {
    for (final size in [UiSize.compact, UiSize.comfortable]) {
      testWidgets(
        'mob_screen_and_strip_${size.name}_${linux ? 'linux' : 'android'}',
        (tester) async {
          debugDefaultTargetPlatformOverride = linux
              ? TargetPlatform.linux
              : TargetPlatform.android;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
          tester.view.physicalSize = const Size(800, 1200);
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            DhruvaApp(
              api: api,
              initialSize: size,
              alarmService: FakeAlarmService(),
              alarmPlayer: FakeAlarmPlayer(),
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          const pos = LatLonDto(lat: 18.92, lon: 72.83);
          api.emitMob(
            const MobStateDto(
              active: true,
              marks: [
                MobMarkDto(
                  id: 'a',
                  number: 1,
                  pressedAtMs: 1,
                  pos: pos,
                  placedByHand: false,
                  movedByHand: false,
                  simulated: false,
                ),
                MobMarkDto(
                  id: 'b',
                  number: 2,
                  pressedAtMs: 2,
                  pos: pos,
                  placedByHand: false,
                  movedByHand: false,
                  simulated: false,
                ),
              ],
              targetId: 'b',
              guidance: MobGuidanceDto(
                distanceNm: 0.3,
                bearingDeg: 200,
                bearingMagDeg: 204,
                boat: LatLonDto(lat: 18.9, lon: 72.8),
              ),
              causes: [
                MobCauseDto(kind: MobCauseKind.press, acknowledged: false),
              ],
              sounding: true,
              elapsedS: 65,
              tickSeq: 1,
              restored: false,
              simulatorNote: false,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          final sizes = size == UiSize.compact
              ? DhruvaSizes.compact
              : DhruvaSizes.comfortable;
          final screen = find.byKey(const Key('mobScreen'));
          expect(screen, findsOneWidget);
          expect(DhruvaSizes.of(tester.element(screen)), sizes);
          // Silence is 56 high in both sizes; every button meets the floor.
          expect(
            tester.getSize(find.byKey(const Key('mobSilenceButton'))).height,
            56,
          );
          final floor = size == UiSize.compact ? 40.0 : 48.0;
          for (final e
              in find
                  .descendant(
                    of: screen,
                    matching: find.byType(ButtonStyleButton),
                  )
                  .evaluate()) {
            final r = tester.getSize(find.byElementPredicate((x) => x == e));
            expect(
              r.height,
              greaterThanOrEqualTo(floor),
              reason: '${e.widget}',
            );
            expect(r.width, greaterThanOrEqualTo(floor), reason: '${e.widget}');
          }
          // While it sounds there is no Clear and no elapsed row: Silence is
          // the one thing to tap. Bearing and distance are 40 or more.
          expect(find.byKey(const Key('mobClearButton')), findsNothing);
          expect(find.byKey(const Key('mobChartButton')), findsNothing);
          for (final t in ['200°T', '0.30 nm']) {
            expect(
              tester.widget<Text>(find.text(t)).style!.fontSize,
              greaterThanOrEqualTo(40),
              reason: t,
            );
          }
          // After Silence: the guidance screen, with Clear and the elapsed
          // time, and Chart pinned.
          await tester.tap(find.byKey(const Key('mobSilenceButton')));
          await tester.pump(const Duration(milliseconds: 100));
          expect(find.byKey(const Key('mobSilenceButton')), findsNothing);
          expect(
            tester.getSize(find.byKey(const Key('mobChartButton'))).height,
            56,
          );
          await tester.scrollUntilVisible(
            find.byKey(const Key('mobClearButton')),
            200,
            scrollable: find
                .descendant(of: screen, matching: find.byType(Scrollable))
                .first,
          );
          final clear = tester.getSize(find.byKey(const Key('mobClearButton')));
          expect(clear.height, greaterThanOrEqualTo(floor));
          expect(
            tester.widget<Text>(find.text('01:05')).style!.fontSize,
            greaterThanOrEqualTo(40),
          );
          // The strip, after Chart.
          await tester.tap(find.byKey(const Key('mobChartButton')));
          await tester.pump(const Duration(milliseconds: 100));
          final strip = find.byKey(const Key('mobStrip'));
          expect(strip, findsOneWidget);
          expect(
            tester.getSize(strip).height,
            greaterThanOrEqualTo(sizes.stripMin),
          );
          expect(
            tester
                .widget<Text>(
                  find.descendant(of: strip, matching: find.text('01:05')),
                )
                .style!
                .fontSize,
            greaterThanOrEqualTo(40),
          );
        },
      );
    }
  }

  // Final review: desktop platforms default to VisualDensity.compact,
  // which took another 8 px off every Compact button on Linux.
  testWidgets('compact_targets_are_at_least_40_on_linux', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    await pumpIn(
      tester,
      UiDensity.compact,
      Builder(
        builder: (context) => TextButton(
          key: const Key('ask'),
          onPressed: () => confirmDelete(context, title: 'T', body: 'B'),
          child: const Text('ask'),
        ),
      ),
    );
    await tester.tap(find.byKey(const Key('ask')));
    await tester.pumpAndSettle();
    for (final k in ['cancelButton', 'confirmDeleteButton']) {
      expect(tester.getSize(find.byKey(Key(k))).height, 40, reason: k);
    }
    await pumpIn(tester, UiDensity.compact, page());
    expect(
      tester.getSize(find.byKey(const Key('backButton'))),
      const Size(40, 40),
    );
    await tester.pumpWidget(DhruvaApp(api: api, initialSize: UiSize.compact));
    await tester.pump(const Duration(milliseconds: 100));
    for (final k in ['menuButton', 'centreButton', 'instrumentsFoldButton']) {
      expect(tester.getSize(find.byKey(Key(k))), const Size(40, 40), reason: k);
    }
    debugDefaultTargetPlatformOverride = null;
  });

  // Comfortable is touch-first on every platform: no desktop density, and
  // tap targets padded out to 48 (see tap_size_linux_test.dart).
  testWidgets('comfortable_on_linux_uses_standard_density', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    await pumpIn(tester, UiDensity.comfortable, page());
    final theme = Theme.of(tester.element(find.byKey(const Key('backButton'))));
    expect(theme.visualDensity, VisualDensity.standard);
    expect(theme.materialTapTargetSize, MaterialTapTargetSize.padded);
    debugDefaultTargetPlatformOverride = null;
  });

  // Final review: on a narrow phone the Size labels must fit their buttons.
  testWidgets('size_labels_fit_on_a_phone', (tester) async {
    tester.view.physicalSize = const Size(360, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final watch = AnchorWatch(
      api: api,
      hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
    )..start();
    addTearDown(watch.dispose);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day),
        home: SettingsScreen(
          api: api,
          watch: watch,
          mode: ValueNotifier(ColourModeDto.day),
          size: ValueNotifier(UiSize.auto),
          onSizeChanged: (_) {},
          mapCentre: () => const LatLng(10, 70),
          platform: FakeSettingsPlatform(),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await openSettingsRow(tester, 'display');
    for (final (key, label) in [
      ('size_auto', 'Auto'),
      ('size_comfortable', 'Comfortable'),
      ('size_compact', 'Compact'),
    ]) {
      final button = find.byKey(Key(key));
      // The Size section may be below the list's built area, now that
      // Settings has the chart group sections too.
      await tester.scrollUntilVisible(
        button,
        200,
        scrollable: find.byType(Scrollable).first,
      );
      final outer = tester.getRect(button);
      final text = tester.getRect(
        find.descendant(of: button, matching: find.text(label)),
      );
      expect(
        outer.inflate(0.5).contains(text.topLeft) &&
            outer.inflate(0.5).contains(text.bottomRight),
        isTrue,
        reason: '$label $text in $outer',
      );
    }
  });
}
