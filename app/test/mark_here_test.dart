// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/marks/mark_here.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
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

    Future<void> openApp(
      WidgetTester tester, {
      ValueListenable<GpsOff?>? gpsOff,
    }) async {
      tester.view.physicalSize = const Size(800, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(DhruvaApp(api: api, gpsOff: gpsOff));
      await tester.pump(const Duration(milliseconds: 100));
    }

    Future<void> fix(WidgetTester tester) async {
      api.emitFix(_fix());
      await tester.pumpAndSettle();
    }

    /// A finger held [off] from the middle of the chart, where the boat is.
    Future<void> hold(WidgetTester tester, [Offset off = Offset.zero]) async {
      final g = await tester.startGesture(
        tester.getCenter(find.byType(FlutterMap)) + off,
      );
      await tester.pump(const Duration(milliseconds: 700));
      await g.up();
      await tester.pumpAndSettle();
    }

    Future<void> addMark(WidgetTester tester) async {
      await tester.tap(find.byKey(const Key('placeAddMark')));
      await tester.pumpAndSettle();
    }

    const old = 'GPS is old: a mark goes where you held.';

    testWidgets('mark_here_saves_at_fix', (tester) async {
      await openApp(tester);
      await fix(tester);
      // The finger is off by some pixels: the mark is still at the fix.
      await hold(tester, const Offset(14, -12));
      expect(find.text('Your boat'), findsOneWidget);
      await addMark(tester);

      expect(api.savedWaypoints, hasLength(1));
      final w = api.savedWaypoints.single;
      expect(w.pos.lat, 18.92);
      expect(w.pos.lon, 72.83);
      expect(
        w.name,
        matches(RegExp(r'^Mark \d{1,2} [A-Z][a-z]{2} \d\d:\d\d$')),
      );
      expect(find.byKey(const Key('placeMenu')), findsNothing);
      expect(find.text('${w.name} dropped'), findsOneWidget);
      expect(find.text('Undo'), findsOneWidget);
    });

    testWidgets('mark_here_undo_deletes_it', (tester) async {
      await openApp(tester);
      await fix(tester);
      await hold(tester);
      await addMark(tester);
      final id = api.savedWaypoints.single.id;
      await tester.tap(find.byKey(const Key('messageAction')));
      await tester.pumpAndSettle();
      expect(api.deletedWaypoints, [id]);
    });

    testWidgets('no_boat_without_a_fix', (tester) async {
      await openApp(tester);
      await hold(tester);
      expect(find.text('Your boat'), findsNothing);
      expect(find.text(old), findsNothing);
      expect(api.savedWaypoints, isEmpty);
    });

    testWidgets('no_snap_when_gps_off', (tester) async {
      final off = ValueNotifier<GpsOff?>(GpsOff.locationOff);
      await openApp(tester, gpsOff: off);
      await fix(tester);
      await hold(tester, const Offset(14, -12));
      expect(find.text('Your boat'), findsNothing);
      expect(find.text(old), findsOneWidget);
      await addMark(tester);
      // Where the finger was, never the old place.
      final w = api.waypoints.single;
      expect(w.pos.lat, isNot(18.92));
      expect(w.pos.lon, isNot(72.83));
    });

    testWidgets('mark_here_works_while_simulating_with_gps_off', (
      tester,
    ) async {
      final off = ValueNotifier<GpsOff?>(GpsOff.locationOff);
      api.simulating.value = true;
      await openApp(tester, gpsOff: off);
      await fix(tester);
      await hold(tester);
      expect(find.text(old), findsNothing);
      await addMark(tester);
      expect(api.savedWaypoints.single.pos.lat, 18.92);
    });

    // The position is the one of the hold, which was current then.
    testWidgets('gps_drop_with_the_menu_open_keeps_the_held_place', (
      tester,
    ) async {
      final off = ValueNotifier<GpsOff?>(null);
      await openApp(tester, gpsOff: off);
      await fix(tester);
      await hold(tester);
      off.value = GpsOff.locationOff;
      await tester.pumpAndSettle();
      await addMark(tester);
      expect(api.savedWaypoints.single.pos.lat, 18.92);
      expect(api.savedWaypoints.single.pos.lon, 72.83);
    });
  });
}
