// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/overlays.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_engine_api.dart';
import 'fakes/test_view.dart';

WaypointDto wp(String id, String name, double lat, double lon) => WaypointDto(
  id: id,
  name: name,
  pos: LatLonDto(lat: lat, lon: lon),
);

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> pumpApp(WidgetTester tester) async {
    tester.view.physicalSize = const Size(800, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(DhruvaApp(initialChartView: testView, api: api));
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> openMenuItem(WidgetTester tester, String label) async {
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.text(label));
    await tester.pumpAndSettle();
  }

  Future<void> tapChart(WidgetTester tester, Offset at) async {
    await tester.tapAt(at);
    await tester.pump(const Duration(milliseconds: 500));
  }

  testWidgets('rename_mark_keeps_symbol_note_and_created', (tester) async {
    api.waypoints.add(
      const WaypointDto(
        id: 'm1',
        name: 'MOB 12:00',
        pos: LatLonDto(lat: 18.92, lon: 72.83),
        sym: 'mob',
        note: 'Port side',
        createdMs: 1766000000000,
      ),
    );
    await pumpApp(tester);
    await tester.tap(find.byKey(const Key('mark_m1')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('markRename')));
    await tester.pumpAndSettle();
    await tester.enterText(find.byKey(const Key('nameField')), 'Lost fender');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();

    final saved = api.savedWaypoints.single;
    expect(saved.name, 'Lost fender');
    expect(saved.sym, 'mob');
    expect(saved.note, 'Port side');
    expect(saved.createdMs, 1766000000000);
  });

  testWidgets('long_press_drops_mark', (tester) async {
    await pumpApp(tester);
    await tester.longPressAt(tester.getCenter(find.byType(FlutterMap)));
    await tester.pump(const Duration(milliseconds: 500));

    expect(api.savedWaypoints, hasLength(1));
    expect(api.savedWaypoints.single.name, isNotEmpty);
    expect(api.savedWaypoints.single.pos.lat, closeTo(18.92, 0.5));
  });

  testWidgets('a_long_press_drop_is_dropped_if_a_route_edit_starts_first', (
    tester,
  ) async {
    await pumpApp(tester);
    api.listMarksPageGate = Completer<void>();
    await tester.longPressAt(tester.getCenter(find.byType(FlutterMap)));
    await tester.pump(const Duration(milliseconds: 500));
    // While the mark number is being read, a route edit starts.
    await openMenuItem(tester, 'New route');
    expect(find.byKey(const Key('doneButton')), findsOneWidget);
    api.listMarksPageGate!.complete();
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.savedWaypoints, isEmpty);
  });

  testWidgets('tapping_chart_in_edit_mode_adds_points', (tester) async {
    await pumpApp(tester);
    await openMenuItem(tester, 'New route');

    final c = tester.getCenter(find.byType(FlutterMap));
    await tapChart(tester, c + const Offset(-150, -100));
    await tapChart(tester, c + const Offset(0, -100));
    await tapChart(tester, c + const Offset(150, 100));
    expect(api.savedRoutes, isEmpty);

    await tester.tap(find.byKey(const Key('doneButton')));
    await tester.pump(const Duration(milliseconds: 100));

    expect(api.savedRoutes, hasLength(1));
    final pts = api.savedRoutes.single.points;
    expect(pts, hasLength(3));
    // West to east, in the order tapped.
    expect(pts[0].pos.lon, lessThan(pts[1].pos.lon));
    expect(pts[1].pos.lon, lessThan(pts[2].pos.lon));
    expect(api.savedRoutes.single.name, startsWith('Route 20'));
  });

  testWidgets('done_button_is_at_least_56dp_high', (tester) async {
    await pumpApp(tester);
    await openMenuItem(tester, 'New route');
    expect(
      tester.getSize(find.byKey(const Key('doneButton'))).height,
      greaterThanOrEqualTo(56),
    );
  });

  testWidgets('dragging_a_point_moves_it', (tester) async {
    await pumpApp(tester);
    await openMenuItem(tester, 'New route');
    final c = tester.getCenter(find.byType(FlutterMap));
    await tapChart(tester, c);
    await tester.drag(
      find.byKey(const Key('editPoint0')),
      const Offset(120, 0),
    );
    await tester.pump(const Duration(milliseconds: 500));
    await tester.tap(find.byKey(const Key('doneButton')));
    await tester.pump(const Duration(milliseconds: 100));

    final p = api.savedRoutes.single.points.single.pos;
    expect(p.lon, greaterThan(72.83 + 0.01));
  });

  testWidgets('tapping_a_point_in_edit_mode_offers_delete', (tester) async {
    await pumpApp(tester);
    await openMenuItem(tester, 'New route');
    final c = tester.getCenter(find.byType(FlutterMap));
    await tapChart(tester, c + const Offset(-100, 0));
    await tapChart(tester, c + const Offset(100, 0));
    await tapChart(tester, c + const Offset(-100, 0)); // on the first point
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete point'));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('doneButton')));
    await tester.pump(const Duration(milliseconds: 100));

    expect(api.savedRoutes.single.points, hasLength(1));
  });

  testWidgets('activate_route_calls_engine', (tester) async {
    api.routes['r1'] = RouteDto(
      id: 'r1',
      name: 'Harbour',
      points: [wp('a', 'WP1', 18.9, 72.8), wp('b', 'WP2', 19.0, 72.7)],
    );
    await pumpApp(tester);
    await openMenuItem(tester, 'Routes');

    expect(find.text('Harbour'), findsOneWidget);
    expect(find.textContaining('2 points'), findsOneWidget);
    await tester.tap(find.byKey(const Key('activate_r1')));
    await tester.pumpAndSettle();

    expect(api.activated, ['r1']);
    // Back on the chart.
    expect(find.byType(FlutterMap), findsOneWidget);
  });

  testWidgets('delete_route_asks_first', (tester) async {
    api.routes['r1'] = RouteDto(
      id: 'r1',
      name: 'Harbour',
      points: [wp('a', 'WP1', 18.9, 72.8)],
    );
    await pumpApp(tester);
    await openMenuItem(tester, 'Routes');

    await tester.tap(find.byKey(const Key('delete_r1')));
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsOneWidget);
    expect(api.deletedRoutes, isEmpty);

    await tester.tap(find.byKey(const Key('cancelButton')));
    await tester.pumpAndSettle();
    expect(api.deletedRoutes, isEmpty);
    expect(find.text('Harbour'), findsOneWidget);

    await tester.tap(find.byKey(const Key('delete_r1')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await tester.pumpAndSettle();
    expect(api.deletedRoutes, ['r1']);
    expect(find.text('Harbour'), findsNothing);
  });

  testWidgets('stop_recording_calls_engine', (tester) async {
    api.recording = 'rec0';
    await pumpApp(tester);
    await openMenuItem(tester, 'Stop track · recording');

    expect(api.stops, 1);
  });

  testWidgets('start_recording_calls_engine', (tester) async {
    await pumpApp(tester);
    await openMenuItem(tester, 'Start track');

    expect(api.startedTracks, hasLength(1));
    expect(api.startedTracks.single, startsWith('Track 20'));
  });

  testWidgets('delete_track_asks_first', (tester) async {
    api.tracks['t1'] = const TrackDto(id: 't1', name: 'Morning', points: []);
    await pumpApp(tester);
    await openMenuItem(tester, 'Tracks');

    expect(find.text('Morning'), findsOneWidget);
    await tester.tap(find.byKey(const Key('delete_t1')));
    await tester.pumpAndSettle();
    expect(api.deletedTracks, isEmpty);
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await tester.pumpAndSettle();
    expect(api.deletedTracks, ['t1']);
  });

  testWidgets('track_with_null_times_shows_on_chart', (tester) async {
    // Imported GPX points may have no time.
    api.tracks['t1'] = const TrackDto(
      id: 't1',
      name: 'Imported',
      points: [
        TrackPointDto(pos: LatLonDto(lat: 18.9, lon: 72.8)),
        TrackPointDto(pos: LatLonDto(lat: 18.95, lon: 72.85), timeMs: 1000),
        TrackPointDto(pos: LatLonDto(lat: 19.0, lon: 72.9)),
      ],
    );
    await pumpApp(tester);
    await openMenuItem(tester, 'Tracks');
    await tester.tap(find.byKey(const Key('show_t1')));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(find.byType(TrackLayer), findsOneWidget);
  });

  testWidgets('simulator_banner_shows_on_routes_screen', (tester) async {
    api.setSimulator(
      const SimConfigDto(
        start: LatLonDto(lat: 18.92, lon: 72.83),
        sogKn: 6,
        cogDeg: 250,
      ),
    );
    await pumpApp(tester);
    await openMenuItem(tester, 'Routes');
    expect(find.text('SIMULATOR — not real GPS'), findsOneWidget);
  });

  testWidgets('diagonal_drag_moves_point_on_both_axes', (tester) async {
    await pumpApp(tester);
    await openMenuItem(tester, 'New route');
    final c = tester.getCenter(find.byType(FlutterMap));
    await tapChart(tester, c);
    await tester.drag(
      find.byKey(const Key('editPoint0')),
      const Offset(100, 100),
    );
    await tester.pump(const Duration(milliseconds: 500));
    await tester.tap(find.byKey(const Key('doneButton')));
    await tester.pump(const Duration(milliseconds: 100));

    final p = api.savedRoutes.single.points.single.pos;
    expect(p.lon, greaterThan(72.83 + 0.01));
    expect(p.lat, lessThan(18.92 - 0.01));
  });

  RouteDto twoPoints() => RouteDto(
    id: 'r1',
    name: 'Harbour',
    points: [wp('a', 'WP1', 18.9, 72.8), wp('b', 'WP2', 19.0, 72.7)],
  );

  testWidgets('editing_the_active_route_reactivates_it', (tester) async {
    api.routes['r1'] = twoPoints();
    await pumpApp(tester);
    await openMenuItem(tester, 'Routes');
    await tester.tap(find.byKey(const Key('activate_r1')));
    await tester.pumpAndSettle();
    expect(api.followedCopy!.points, hasLength(2));

    await openMenuItem(tester, 'Routes');
    await tester.tap(find.byKey(const Key('edit_r1')));
    await tester.pumpAndSettle();
    final c = tester.getCenter(find.byType(FlutterMap));
    await tapChart(tester, c + const Offset(0, 200));
    await tester.tap(find.byKey(const Key('doneButton')));
    await tester.pump(const Duration(milliseconds: 100));

    expect(api.activated, ['r1', 'r1']);
    expect(api.followedCopy!.points, hasLength(3));
  });

  testWidgets('deleting_the_active_route_stops_following', (tester) async {
    api.routes['r1'] = twoPoints();
    await pumpApp(tester);
    await openMenuItem(tester, 'Routes');
    await tester.tap(find.byKey(const Key('activate_r1')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('routePoint0')), findsOneWidget);

    await openMenuItem(tester, 'Routes');
    await tester.tap(find.byKey(const Key('delete_r1')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('backButton')));
    await tester.pumpAndSettle();

    // The engine stops following a deleted route itself; its follow event
    // reaches the chart while the delete is awaited, so the chart needs no
    // second deactivate.
    expect(api.deactivations, lessThanOrEqualTo(1));
    expect(api.activeId, isNull);
    expect(find.byKey(const Key('routePoint0')), findsNothing);
  });

  testWidgets('active_route_is_drawn_after_restart', (tester) async {
    api.routes['r1'] = twoPoints();
    api.activeId = 'r1';
    await pumpApp(tester);
    expect(find.byKey(const Key('routePoint0')), findsOneWidget);
  });

  testWidgets('failed_stop_recording_is_not_reported_as_success', (
    tester,
  ) async {
    api.recording = 'rec0';
    api.failStopTrack = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'disk full',
    );
    await pumpApp(tester);
    await openMenuItem(tester, 'Stop track · recording');
    await tester.pump();

    expect(find.text('disk full'), findsOneWidget);
    expect(find.text('Recording stopped'), findsNothing);
  });

  testWidgets('go_to_removes_its_route_if_activation_fails', (tester) async {
    api.fix = PositionFixDto(
      pos: const LatLonDto(lat: 18.92, lon: 72.83),
      sogKn: 1,
      cogDeg: 0,
      accuracyM: 5,
      timeMs: 1766000000000,
      source: FixSourceDto.device,
    );
    api.waypoints.add(wp('m1', 'Mark 1', 18.92, 72.83));
    api.failActivate = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'nope',
    );
    await pumpApp(tester);
    await tester.tap(find.byKey(const Key('mark_m1')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('markGoTo')));
    await tester.pumpAndSettle();

    expect(api.savedRoutes, hasLength(1));
    expect(api.deletedRoutes, [api.savedRoutes.single.id]);
    expect(api.routes, isEmpty);
  });

  testWidgets('back_in_edit_mode_cancels_edit_not_app', (tester) async {
    await pumpApp(tester);
    await openMenuItem(tester, 'New route');
    final c = tester.getCenter(find.byType(FlutterMap));
    await tapChart(tester, c);

    // One point: leaves edit mode without asking.
    expect(await tester.binding.handlePopRoute(), isTrue);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('doneButton')), findsNothing);
    expect(api.savedRoutes, isEmpty);

    // Two points: asks first.
    await openMenuItem(tester, 'New route');
    await tapChart(tester, c + const Offset(-100, 0));
    await tapChart(tester, c + const Offset(100, 0));
    expect(await tester.binding.handlePopRoute(), isTrue);
    await tester.pumpAndSettle();
    expect(find.text('Discard route?'), findsOneWidget);
    await tester.tap(find.byKey(const Key('cancelButton')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('doneButton')), findsOneWidget);

    expect(await tester.binding.handlePopRoute(), isTrue);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('doneButton')), findsNothing);
    expect(api.savedRoutes, isEmpty);
  });

  // Final review: the engine stops following a deleted route (Follow
  // with no status, no active route): the chart drops its line.
  testWidgets('route_no_longer_followed_is_no_longer_drawn', (tester) async {
    api.routes['r1'] = twoPoints();
    await pumpApp(tester);
    await openMenuItem(tester, 'Routes');
    await tester.tap(find.byKey(const Key('activate_r1')));
    await tester.pumpAndSettle();
    expect(
      find.byKey(const Key('routePoint0')),
      findsOneWidget,
      reason: 'the Follow event of the activation keeps the line',
    );

    api.deleteRoute('r1'); // not through the chart's Routes callbacks
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.byKey(const Key('routePoint0')), findsNothing);
  });

  // Final review: a list that cannot be read is told, not a red screen.
  for (final (item, fail) in [
    ('Routes', (FakeEngineApi a) => a.failListRoutes = _storeError),
    ('Tracks', (FakeEngineApi a) => a.failListTracks = _storeError),
  ]) {
    testWidgets('${item.toLowerCase()}_list_error_is_shown', (tester) async {
      await pumpApp(tester);
      fail(api);
      await openMenuItem(tester, item);
      expect(tester.takeException(), isNull);
      expect(find.textContaining('database locked'), findsOneWidget);
      expect(find.byKey(const Key('backButton')), findsOneWidget);
    });
  }

  for (final linux in [false, true]) {
    for (final size in [UiSize.compact, UiSize.comfortable]) {
      final where = '${size.name}_${linux ? 'linux' : 'default'}';

      Future<void> pumpLegs(WidgetTester tester, BearingMode bearings) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        tester.view.physicalSize = const Size(800, 1200);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          DhruvaApp(
            initialChartView: testView,
            api: api,
            initialSize: size,
            initialBearings: bearings,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
      }

      testWidgets('leg_bearing_uses_the_variation_at_the_leg_start_$where', (
        tester,
      ) async {
        // A different variation at each place: the leg's start must be asked.
        api.magVarAt = (lat, lon) => lon < 72.83 ? 10 : -20;
        await pumpLegs(tester, BearingMode.both);
        await openMenuItem(tester, 'New route');
        final c = tester.getCenter(find.byType(FlutterMap));
        await tapChart(tester, c + const Offset(-150, 0)); // west of 72.83
        await tapChart(tester, c + const Offset(150, 0));
        final rb = api.rangeBearingCalls.last;
        final start = rb.$1;
        expect(start.lon, lessThan(72.83)); // the first point, not the last
        final call = api.magneticBearingCalls.last;
        expect(call.$2, start.lon);
        final t = api.rangeBearing(rb.$1, rb.$2).bearingDeg;
        expect(t, closeTo(90, 5));
        final shown = tester.widget<Text>(find.byKey(const Key('legBearing')));
        expect(shown.data, contains('${(t + 10).round()}°M'));
        expect(shown.data, contains('${t.round()}°T'));
      });

      testWidgets('leg_bearing_is_dash_in_blackout_$where', (tester) async {
        api.magZone = MagZoneDto.blackout;
        await pumpLegs(tester, BearingMode.magnetic);
        await openMenuItem(tester, 'New route');
        final c = tester.getCenter(find.byType(FlutterMap));
        await tapChart(tester, c + const Offset(-150, 0));
        await tapChart(tester, c + const Offset(150, 0));
        expect(
          tester.widget<Text>(find.byKey(const Key('legBearing'))).data,
          contains('—°M'),
        );
      });

      testWidgets('routes_list_shows_each_leg_$where', (tester) async {
        // Variation differs by start point: leg 1 starts west, leg 2 east.
        api.magVarAt = (lat, lon) => lon < 72.83 ? 10 : -20;
        api.routes['r1'] = RouteDto(
          id: 'r1',
          name: 'Test route',
          points: [
            wp('a', 'A', 18.92, 72.80),
            wp('b', 'B', 18.92, 72.90),
            wp('c', 'C', 18.99, 72.90),
          ],
        );
        await pumpLegs(tester, BearingMode.both);
        await openMenuItem(tester, 'Routes');
        expect(find.byKey(const Key('leg_r1_0')), findsNothing);
        await tester.tap(find.byKey(const Key('routeRow_r1')));
        await tester.pump();
        final one = tester
            .widget<Text>(find.byKey(const Key('leg_r1_0')))
            .data!;
        final two = tester
            .widget<Text>(find.byKey(const Key('leg_r1_1')))
            .data!;
        expect(one, matches(r'^Leg 1: \d{3}°T / \d{3}°M · \d+\.\d+ nm$'));
        // Leg 1 starts west (+10), leg 2 starts east (-20).
        final m1 = RegExp(r'(\d{3})°T / (\d{3})°M').firstMatch(one)!;
        expect((int.parse(m1.group(2)!) - int.parse(m1.group(1)!)) % 360, 10);
        final m2 = RegExp(r'(\d{3})°T / (\d{3})°M').firstMatch(two)!;
        expect((int.parse(m2.group(2)!) - int.parse(m2.group(1)!)) % 360, 340);
        expect(two, startsWith('Leg 2: 000°T'));
        // Folds again.
        await tester.tap(find.byKey(const Key('routeRow_r1')));
        await tester.pump();
        expect(find.byKey(const Key('leg_r1_0')), findsNothing);
      });

      testWidgets('routes_list_leg_blackout_is_dash_$where', (tester) async {
        api.magZone = MagZoneDto.blackout;
        api.routes['r1'] = RouteDto(
          id: 'r1',
          name: 'Test route',
          points: [wp('a', 'A', 18.92, 72.80), wp('b', 'B', 18.92, 72.90)],
        );
        await pumpLegs(tester, BearingMode.magnetic);
        await openMenuItem(tester, 'Routes');
        await tester.tap(find.byKey(const Key('routeRow_r1')));
        await tester.pump();
        expect(
          tester.widget<Text>(find.byKey(const Key('leg_r1_0'))).data,
          contains('—°M'),
        );
      });
    }
  }
}

const _storeError = BridgeError(
  kind: BridgeErrorKind.store,
  message: 'database locked',
);
