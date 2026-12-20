// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/map_buttons.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_engine_api.dart';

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
    expect(find.text('045°'), findsOneWidget);
  });

  testWidgets('night_mode_uses_red_on_black', (tester) async {
    await pumpApp(tester);
    final mode = find.byKey(const Key('colourModeButton'));
    await tester.tap(mode); // Day -> Dusk
    await settle(tester);
    await tester.tap(mode); // Dusk -> Night
    await settle(tester);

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

    await tester.tap(find.byKey(const Key('colourModeButton')));
    await settle(tester);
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
    final mode = find.byKey(const Key('colourModeButton'));
    await tester.tap(mode);
    await settle(tester);
    await tester.tap(mode);
    await settle(tester);
    expect(find.text('SIMULATOR — not real GPS'), findsOneWidget);

    api.setSimulator(null);
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('SIMULATOR — not real GPS'), findsNothing);
  });

  testWidgets('menu_opens_settings_and_mode_change_themes_the_app', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await pumpApp(tester);
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
    expect(find.text('Chart folders'), findsOneWidget);

    await tester.tap(find.byKey(const Key('mode_night')));
    await settle(tester);
    final scaffold = tester.widget<Scaffold>(find.byType(Scaffold).first);
    expect(scaffold.backgroundColor, const Color(0xFF000000));
    // The page stays open and shows the new mode as chosen.
    expect(find.byType(FilledButton), findsWidgets);
  });

  // Final review: no device GPS is shown, not silent.
  testWidgets('gps_off_is_shown_on_the_chart', (tester) async {
    final off = ValueNotifier<String?>(null);
    await tester.pumpWidget(DhruvaApp(api: api, gpsOff: off));
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.byKey(const Key('gpsOffBanner')), findsNothing);

    off.value = 'Location is turned off on this device';
    await tester.pump();
    expect(find.byKey(const Key('gpsOffBanner')), findsOneWidget);
    expect(
      find.textContaining('Location is turned off on this device'),
      findsOneWidget,
    );
  });

  testWidgets('compact_toolbar_buttons_are_40', (tester) async {
    await tester.pumpWidget(DhruvaApp(api: api, initialSize: UiSize.compact));
    await tester.pump(const Duration(milliseconds: 100));
    for (final k in ['menuButton', 'colourModeButton', 'centreButton']) {
      expect(tester.getSize(find.byKey(Key(k))), const Size(40, 40), reason: k);
    }
    final group = tester.getSize(find.byKey(const Key('groupButton')));
    expect(group.height, 40);
    expect(group.width, greaterThanOrEqualTo(40));
    await tester.tap(find.byKey(const Key('colourModeButton')));
    await settle(tester);
    final scaffold = tester.widget<Scaffold>(find.byType(Scaffold).first);
    expect(scaffold.backgroundColor, const Color(0xFF1A2226), reason: 'dusk');
  });

  testWidgets('comfortable_buttons_unchanged', (tester) async {
    await pumpApp(tester);
    final menu = find.byKey(const Key('menuButton'));
    expect(tester.widget(menu), isA<FloatingActionButton>());
    expect(tester.getSize(menu), const Size(64, 64));
  });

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
    // Menu, Colour, Centre and the chart group button.
    expect(icons, findsNWidgets(4));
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
}
