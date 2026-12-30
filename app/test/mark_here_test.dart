// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/marks/mark_here.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

PositionFixDto _fix() => PositionFixDto(
  pos: LatLonDto(lat: 18.92, lon: 72.83),
  sogKn: 1,
  cogDeg: 45,
  accuracyM: 5,
  timeMs: 1766000000000,
  source: FixSourceDto.device,
);

void main() {
  test('mark_here_name_formats', () {
    expect(markHereName(DateTime(2026, 12, 25, 14, 32)), 'Mark 25 Dec 14:32');
    expect(markHereName(DateTime(2027, 1, 5, 9, 7)), 'Mark 5 Jan 09:07');
  });

  test('blocked_reason_table', () {
    expect(markHereBlockedReason(fix: null, gpsOff: null), 'No GPS position');
    expect(
      markHereBlockedReason(fix: null, gpsOff: GpsOff.locationOff),
      'No GPS position',
    );
    expect(
      markHereBlockedReason(fix: _fix(), gpsOff: GpsOff.locationOff),
      'GPS position is out of date',
    );
    expect(markHereBlockedReason(fix: _fix(), gpsOff: null), isNull);
    // The simulator's fixes are used exactly like a device fix: a device
    // GPS that is off does not block them.
    expect(
      markHereBlockedReason(
        fix: _fix(),
        gpsOff: GpsOff.locationOff,
        simulating: true,
      ),
      isNull,
    );
    expect(
      markHereBlockedReason(fix: null, gpsOff: null, simulating: true),
      'No GPS position',
    );
  });

  group('on the chart', () {
    late FakeEngineApi api;
    setUp(() => api = FakeEngineApi());
    tearDown(() => api.close());

    Future<void> openMenu(
      WidgetTester tester, {
      ValueListenable<GpsOff?>? gpsOff,
    }) async {
      tester.view.physicalSize = const Size(800, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(DhruvaApp(api: api, gpsOff: gpsOff));
      await tester.pump(const Duration(milliseconds: 100));
    }

    Future<void> tapMenu(WidgetTester tester) async {
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
    }

    testWidgets('mark_here_saves_at_fix', (tester) async {
      await openMenu(tester);
      api.emitFix(_fix());
      await tester.pump(const Duration(milliseconds: 100));
      await tapMenu(tester);
      await tester.tap(find.byKey(const Key('menuMarkHere')));
      await tester.pumpAndSettle();

      expect(api.savedWaypoints, hasLength(1));
      final w = api.savedWaypoints.single;
      expect(w.pos.lat, 18.92);
      expect(w.pos.lon, 72.83);
      expect(
        w.name,
        matches(RegExp(r'^Mark \d{1,2} [A-Z][a-z]{2} \d\d:\d\d$')),
      );
      expect(find.byKey(const Key('menuMarkHere')), findsNothing);
      expect(find.text('${w.name} dropped'), findsOneWidget);
      expect(find.text('Undo'), findsOneWidget);
    });

    testWidgets('mark_here_undo_deletes_it', (tester) async {
      await openMenu(tester);
      api.emitFix(_fix());
      await tester.pump(const Duration(milliseconds: 100));
      await tapMenu(tester);
      await tester.tap(find.byKey(const Key('menuMarkHere')));
      await tester.pumpAndSettle();
      final id = api.savedWaypoints.single.id;
      await tester.tap(find.byKey(const Key('messageAction')));
      await tester.pumpAndSettle();
      expect(api.deletedWaypoints, [id]);
    });

    testWidgets('mark_here_disabled_without_fix', (tester) async {
      await openMenu(tester);
      await tapMenu(tester);
      expect(find.text('Mark here and Start track need GPS.'), findsOneWidget);
      await tester.tap(find.byKey(const Key('menuMarkHere')));
      await tester.pumpAndSettle();
      expect(api.savedWaypoints, isEmpty);
      expect(find.byKey(const Key('menuMarkHere')), findsOneWidget);
    });

    testWidgets('mark_here_disabled_when_gps_off', (tester) async {
      final off = ValueNotifier<GpsOff?>(GpsOff.locationOff);
      await openMenu(tester, gpsOff: off);
      api.emitFix(_fix());
      await tester.pump(const Duration(milliseconds: 100));
      await tapMenu(tester);
      expect(find.text('Mark here and Start track need GPS.'), findsOneWidget);
      await tester.tap(find.byKey(const Key('menuMarkHere')));
      await tester.pumpAndSettle();
      expect(api.savedWaypoints, isEmpty);
    });

    testWidgets('mark_here_works_while_simulating_with_gps_off', (
      tester,
    ) async {
      final off = ValueNotifier<GpsOff?>(GpsOff.locationOff);
      api.simulating.value = true;
      await openMenu(tester, gpsOff: off);
      api.emitFix(_fix());
      await tester.pump(const Duration(milliseconds: 100));
      await tapMenu(tester);
      expect(find.byKey(const Key('menuNeedsGps')), findsNothing);
      await tester.tap(find.byKey(const Key('menuMarkHere')));
      await tester.pumpAndSettle();
      expect(api.savedWaypoints, hasLength(1));
    });

    testWidgets('mark_here_rechecks_when_gps_drops_with_menu_open', (
      tester,
    ) async {
      final off = ValueNotifier<GpsOff?>(null);
      await openMenu(tester, gpsOff: off);
      api.emitFix(_fix());
      await tester.pump(const Duration(milliseconds: 100));
      await tapMenu(tester);
      off.value = GpsOff.locationOff;
      await tester.tap(find.byKey(const Key('menuMarkHere')));
      await tester.pumpAndSettle();
      expect(api.savedWaypoints, isEmpty);
      expect(find.text('GPS position is out of date'), findsOneWidget);
    });
  });
}
