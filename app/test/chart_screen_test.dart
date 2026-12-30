// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/map_buttons.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'helpers/set_colour_mode.dart';

PositionFixDto fixAt(
  double lat,
  double lon, {
  double sog = 6.2,
  double cog = 45,
  FixSourceDto source = FixSourceDto.device,
}) => PositionFixDto(
  pos: LatLonDto(lat: lat, lon: lon),
  sogKn: sog,
  cogDeg: cog,
  accuracyM: 5,
  timeMs: 1766000000000,
  source: source,
);

/// Let the theme change animate to its end.
Future<void> settle(WidgetTester tester) async {
  await tester.pump();
  await tester.pump(const Duration(seconds: 1));
}

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> pumpApp(WidgetTester tester, {MapController? controller}) async {
    await tester.pumpWidget(DhruvaApp(api: api, mapController: controller));
    await tester.pump(const Duration(milliseconds: 100));
  }

  testWidgets('shows_sog_and_cog_from_fix_event', (tester) async {
    await pumpApp(tester);
    api.emitFix(fixAt(18.92, 72.83, sog: 6.2, cog: 45));
    await tester.pump(const Duration(milliseconds: 100));

    expect(find.text('6.2'), findsOneWidget);
    expect(find.text('045'), findsOneWidget);
    expect(find.text('COG °T'), findsOneWidget);
  });

  testWidgets('boat_keeps_last_course_when_course_blank', (tester) async {
    await pumpApp(tester);
    api.emitFix(
      fixAt(18.92, 72.83, sog: 0.3, cog: 200),
      shown: const MotionDto(sogKn: 0.3, lastCogDeg: 45),
    );
    await tester.pump(const Duration(milliseconds: 100));

    final boat = tester.widget<Transform>(find.byKey(const Key('boat')));
    final angle = math.atan2(
      boat.transform.entry(1, 0),
      boat.transform.entry(0, 0),
    );
    expect(angle, closeTo(45 * math.pi / 180, 1e-6));
    expect(find.text('---'), findsOneWidget);
  });

  testWidgets('strip_shows_smoothed_values_from_fix_event', (tester) async {
    await pumpApp(tester);
    api.emitFix(
      fixAt(18.92, 72.83, sog: 7.0, cog: 100),
      shown: const MotionDto(sogKn: 6.2, cogDeg: 95, lastCogDeg: 95),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('6.2'), findsOneWidget);
    expect(find.text('095'), findsOneWidget);
  });

  testWidgets('night_mode_uses_red_on_black', (tester) async {
    await pumpApp(tester);
    await setColourMode(tester, ColourModeDto.night);

    final scaffold = tester.widget<Scaffold>(find.byType(Scaffold).first);
    expect(scaffold.backgroundColor, const Color(0xFF000000));
    final sog = tester.widget<Text>(find.byKey(const Key('sogValue')));
    expect(
      DefaultTextStyle.of(tester.element(find.byKey(const Key('sogValue'))))
          .style
          .merge(sog.style)
          .color,
      const Color(0xFFB00000),
    );
  });

  testWidgets('colour_mode_change_requests_tiles_in_new_mode', (tester) async {
    await pumpApp(tester);
    expect(api.tileRequests, isNotEmpty);
    expect(api.tileRequests.every((r) => r.$4 == ColourModeDto.day), isTrue);

    await setColourMode(tester, ColourModeDto.dusk);
    expect(api.tileRequests.any((r) => r.$4 == ColourModeDto.dusk), isTrue);
  });

  testWidgets('charts_changed_requests_fresh_tiles', (tester) async {
    await pumpApp(tester);
    final before = api.tileRequests.length;
    expect(before, greaterThan(0));
    final visible = api.tileRequests.toSet();

    api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));

    final after = api.tileRequests.sublist(before).toSet();
    expect(after, containsAll(visible));
  });

  testWidgets('subscribes_to_events_before_reading_state', (tester) async {
    await pumpApp(tester);
    final first = api.calls.indexOf('events');
    expect(first, isNonNegative);
    expect(api.calls.indexOf('anchorState'), greaterThan(first));
    expect(api.calls.indexOf('lastFix'), greaterThan(first));
  });

  testWidgets('centre_button_recentres_map_on_fix', (tester) async {
    final controller = MapController();
    await pumpApp(tester, controller: controller);
    api.emitFix(fixAt(18.92, 72.83));
    await tester.pump(const Duration(milliseconds: 100));

    // The user pans away by hand: follow mode ends.
    await tester.drag(find.byType(FlutterMap), const Offset(300, 200));
    await tester.pump(const Duration(milliseconds: 500));
    expect(controller.camera.center.latitude, isNot(closeTo(18.92, 0.01)));

    await tester.tap(find.byKey(const Key('centreButton')));
    await tester.pump(const Duration(milliseconds: 500));
    expect(controller.camera.center.latitude, closeTo(18.92, 1e-6));
    expect(controller.camera.center.longitude, closeTo(72.83, 1e-6));

    // Follow mode is back on: the next fix moves the map with the boat.
    api.emitFix(fixAt(18.95, 72.80));
    await tester.pump(const Duration(milliseconds: 500));
    expect(controller.camera.center, const LatLng(18.95, 72.80));
  });

  testWidgets('simulator_banner_shows_while_simulating', (tester) async {
    await pumpApp(tester);
    expect(find.text('SIMULATOR — not real GPS'), findsNothing);

    api.setSimulator(
      const SimConfigDto(
        start: LatLonDto(lat: 18.92, lon: 72.83),
        sogKn: 6,
        cogDeg: 250,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('SIMULATOR — not real GPS'), findsOneWidget);

    // Still shown in Night mode.
    await setColourMode(tester, ColourModeDto.night);
    expect(find.text('SIMULATOR — not real GPS'), findsOneWidget);

    api.setSimulator(null);
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('SIMULATOR — not real GPS'), findsNothing);
  });

  testWidgets('menu_opens_settings', (tester) async {
    tester.view.physicalSize = const Size(800, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await pumpApp(tester);
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('menuPlace_settings')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('settingsPage')), findsOneWidget);
  });

  testWidgets('menu_colour_choice_themes_the_app', (tester) async {
    tester.view.physicalSize = const Size(800, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await pumpApp(tester);
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('colourChoice_night')));
    await settle(tester);
    final scaffold = tester.widget<Scaffold>(find.byType(Scaffold).first);
    expect(scaffold.backgroundColor, const Color(0xFF000000));
    // The menu closed: the chart shows.
    expect(find.byKey(const Key('colourChoice_night')), findsNothing);
  });

  // Final review: no device GPS is shown, not silent.
  testWidgets('gps_off_is_shown_on_the_chart', (tester) async {
    final off = ValueNotifier<GpsOff?>(null);
    await tester.pumpWidget(DhruvaApp(api: api, gpsOff: off));
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.byKey(const Key('gpsOffBanner')), findsNothing);

    off.value = GpsOff.locationOff;
    await tester.pump();
    expect(find.byKey(const Key('gpsOffBanner')), findsOneWidget);
    expect(find.text('GPS is off'), findsOneWidget);
  });

  testWidgets('compact_toolbar_buttons_are_40', (tester) async {
    await tester.pumpWidget(DhruvaApp(api: api, initialSize: UiSize.compact));
    await tester.pump(const Duration(milliseconds: 100));
    for (final k in ['menuButton', 'centreButton']) {
      expect(tester.getSize(find.byKey(Key(k))), const Size(40, 40), reason: k);
    }
    final group = tester.getSize(find.byKey(const Key('groupButton')));
    expect(group.height, 40);
    expect(group.width, greaterThanOrEqualTo(40));
    await setColourMode(tester, ColourModeDto.dusk);
    final scaffold = tester.widget<Scaffold>(find.byType(Scaffold).first);
    expect(scaffold.backgroundColor, const Color(0xFF1A2226), reason: 'dusk');
  });

  testWidgets('comfortable_buttons_unchanged', (tester) async {
    await pumpApp(tester);
    final menu = find.byKey(const Key('menuButton'));
    expect(tester.widget(menu), isA<FloatingActionButton>());
    expect(tester.getSize(menu), const Size(64, 64));
  });

  for (final linux in [false, true]) {
    for (final size in [UiSize.compact, UiSize.comfortable]) {
      final where = '${size.name}_${linux ? 'linux' : 'default'}';

      Future<void> pumpSized(WidgetTester tester) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        await tester.pumpWidget(DhruvaApp(api: api, initialSize: size));
        await tester.pump(const Duration(milliseconds: 100));
      }

      testWidgets('map_has_no_colour_button_$where', (tester) async {
        await pumpSized(tester);
        expect(find.byKey(const Key('colourModeButton')), findsNothing);
        expect(find.byKey(const Key('menuButton')), findsOneWidget);
        expect(find.byKey(const Key('centreButton')), findsOneWidget);
      });

      testWidgets('group_button_is_icon_only_$where', (tester) async {
        await pumpSized(tester);
        final group = find.byKey(const Key('groupButton'));
        expect(group, findsOneWidget);
        expect(
          find.descendant(of: group, matching: find.text('All charts')),
          findsNothing,
        );
        expect(
          find.descendant(of: group, matching: find.byIcon(Icons.layers)),
          findsOneWidget,
        );
        expect(find.byTooltip('Charts'), findsOneWidget);
      });
    }
  }

  for (final linux in [false, true]) {
    for (final size in [UiSize.compact, UiSize.comfortable]) {
      testWidgets(
        'group_button_mark_${size.name}_${linux ? 'linux' : 'default'}',
        (tester) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            addTearDown(() => debugDefaultTargetPlatformOverride = null);
          }
          final badge = find.descendant(
            of: find.byKey(const Key('groupButton')),
            matching: find.byType(Badge),
          );
          await tester.pumpWidget(DhruvaApp(api: api, initialSize: size));
          await tester.pump(const Duration(milliseconds: 100));
          expect(badge, findsNothing);
          await tester.pumpWidget(const SizedBox());
          api.anySwitched = true;
          await tester.pumpWidget(DhruvaApp(api: api, initialSize: size));
          await tester.pump(const Duration(milliseconds: 100));
          expect(badge, findsOneWidget);
          expect(
            find.byTooltip('Charts. Some charts switched off'),
            findsOneWidget,
          );
        },
      );
    }
  }

  for (final linux in [false, true]) {
    testWidgets('compact_strip_holds_menu_and_centre_only_$linux', (
      tester,
    ) async {
      if (linux) {
        debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        addTearDown(() => debugDefaultTargetPlatformOverride = null);
      }
      await tester.pumpWidget(DhruvaApp(api: api, initialSize: UiSize.compact));
      await tester.pump(const Duration(milliseconds: 100));
      final strip = find.ancestor(
        of: find.byKey(const Key('menuButton')),
        matching: find.byType(Material),
      );
      final buttons = find.descendant(
        of: strip.first,
        matching: find.byType(IconButton),
      );
      expect(buttons, findsNWidgets(2));
      expect(
        find.descendant(
          of: strip.first,
          matching: find.byKey(const Key('centreButton')),
        ),
        findsOneWidget,
      );
    });
  }

  testWidgets('compact_toolbar_night_has_no_white', (tester) async {
    const white = Color(0xFFFFFFFF);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        initialSize: UiSize.compact,
        initialMode: ColourModeDto.night,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    final buttons = find.byType(MapButtons);
    expect(buttons, findsOneWidget);
    final icons = find.descendant(of: buttons, matching: find.byType(Icon));
    // Menu, Centre and the chart group button.
    expect(icons, findsNWidgets(3));
    for (final e in icons.evaluate()) {
      final icon = e.widget as Icon;
      final colour = icon.color ?? IconTheme.of(e).color;
      expect(colour, isNot(white));
    }
    for (final e
        in find
            .descendant(of: buttons, matching: find.byType(Material))
            .evaluate()) {
      expect((e.widget as Material).color, isNot(white));
    }
  });

  // Magnetic values on the chart screen, in both sizes, also as Linux.
  for (final linux in [false, true]) {
    for (final size in [UiSize.compact, UiSize.comfortable]) {
      final where = '${size.name}_${linux ? 'linux' : 'default'}';

      Future<void> pumpMag(
        WidgetTester tester, {
        BearingMode bearings = BearingMode.trueOnly,
        MapController? map,
      }) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        tester.view.physicalSize = const Size(1000, 1400);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          DhruvaApp(
            api: api,
            initialSize: size,
            initialBearings: bearings,
            mapController: map,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
      }

      testWidgets('position_cell_opens_panel_with_var_and_model_$where', (
        tester,
      ) async {
        await pumpMag(tester);
        api.emitFix(fixAt(18.92, 72.83));
        await tester.pump(const Duration(milliseconds: 100));
        await tester.tap(find.byKey(const Key('positionCell')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('positionPanel')), findsOneWidget);
        expect(find.text('Var 1°12′ W'), findsOneWidget);
        expect(find.text('WMM-2025'), findsOneWidget);
      });

      testWidgets('strip_uses_engine_magnetic_course_$where', (tester) async {
        await pumpMag(tester, bearings: BearingMode.magnetic);
        api.emitFix(fixAt(18.92, 72.83, cog: 45), cogMagDeg: 44);
        await tester.pump(const Duration(milliseconds: 100));
        expect(find.text('COG °M'), findsOneWidget);
        expect(find.text('044'), findsOneWidget);
      });

      testWidgets('mark_sheet_shows_distance_not_var_$where', (tester) async {
        api.fix = fixAt(18.92, 72.83);
        api.waypoints.add(
          WaypointDto(
            id: 'm1',
            name: 'Mark 1',
            pos: const LatLonDto(lat: 18.92, lon: 72.83),
          ),
        );
        api.magVar = 2.5;
        // Marks are drawn only where the chart is looking.
        final map = MapController();
        addTearDown(map.dispose);
        await pumpMag(tester, map: map);
        map.move(const LatLng(18.92, 72.83), 14);
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 300));
        await tester.pump(const Duration(milliseconds: 50));
        await tester.tap(find.byKey(const Key('mark_m1')));
        await tester.pumpAndSettle();
        expect(find.textContaining('from the boat'), findsOneWidget);
        expect(find.textContaining('Var '), findsNothing);
      });
    }
  }

  // The hover readout: range and bearing from the engine, magnetic and Var
  // both at the boat. Both sizes, each also as Linux.
  for (final linux in [false, true]) {
    for (final size in [UiSize.compact, UiSize.comfortable]) {
      final where = '${size.name}_${linux ? 'linux' : 'default'}';

      Future<String> hover(
        WidgetTester tester, {
        BearingMode bearings = BearingMode.trueOnly,
        Offset by = const Offset(100, -100),
        VoidCallback? beforeHover,
      }) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        tester.view.physicalSize = const Size(1000, 1400);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        api.fix = fixAt(18.92, 72.83);
        await tester.pumpWidget(
          DhruvaApp(api: api, initialSize: size, initialBearings: bearings),
        );
        await tester.pump(const Duration(milliseconds: 100));
        expect(find.byKey(const Key('pointerReadout')), findsNothing);
        beforeHover?.call();
        final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
        await mouse.addPointer(location: Offset.zero);
        addTearDown(mouse.removePointer);
        await mouse.moveTo(tester.getCenter(find.byType(FlutterMap)) + by);
        await tester.pump();
        final text = tester.widget<Text>(
          find.descendant(
            of: find.byKey(const Key('pointerReadout')),
            matching: find.byType(Text),
          ),
        );
        return text.data!;
      }

      testWidgets('pointer_readout_true_$where', (tester) async {
        final t = await hover(tester);
        expect(t, matches(r'^From boat \d+\.\d+ nm · 0\d\d°T$'));
        expect(api.rangeBearingCalls, isNotEmpty);
      });

      testWidgets('pointer_readout_true_asks_no_variation_$where', (
        tester,
      ) async {
        var asked = 0;
        api.magVarAt = (lat, lon) {
          asked++;
          return -1.2;
        };
        var before = 0;
        await hover(tester, beforeHover: () => before = asked);
        expect(asked, before);
      });

      testWidgets('pointer_readout_magnetic_$where', (tester) async {
        api.magVar = 5;
        final t = await hover(tester, bearings: BearingMode.magnetic);
        expect(t, matches(r'^From boat \d+\.\d+ nm · \d{3}°M · Var 5°00′ E$'));
        expect(t, isNot(contains('°T')));
        final call = api.magneticBearingCalls.last;
        // From the boat, not the pointer.
        expect(call.$1, closeTo(18.92, 1e-9));
        expect(call.$2, closeTo(72.83, 1e-9));
      });

      testWidgets('pointer_readout_blackout_is_dash_$where', (tester) async {
        api.magZone = MagZoneDto.blackout;
        final t = await hover(tester, bearings: BearingMode.magnetic);
        expect(t, contains('—°M'));
      });

      testWidgets('pointer_readout_var_is_the_boats_$where', (tester) async {
        // West of the boat the variation is 10 E; at the boat it is 20 W.
        api.magVarAt = (lat, lon) => lon < 72.83 ? 10 : -20;
        final t = await hover(
          tester,
          bearings: BearingMode.both,
          by: const Offset(-100, -100),
        );
        expect(t, startsWith('From boat '));
        expect(t, contains('Var 20°00′ W'));
        expect(t, isNot(contains('Var 10°00′ E')));
        // And the magnetic bearing agrees with that Var.
        final m = RegExp(r'(\d{3})°T / (\d{3})°M').firstMatch(t)!;
        final diff = (int.parse(m.group(2)!) - int.parse(m.group(1)!)) % 360;
        expect(diff, 20, reason: '20 W: magnetic is true + 20');
      });
    }
  }
}
