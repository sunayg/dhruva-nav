// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_engine_api.dart';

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
    await tester.pumpWidget(DhruvaApp(api: api));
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

  testWidgets('long_press_drops_mark', (tester) async {
    await pumpApp(tester);
    await tester.longPressAt(tester.getCenter(find.byType(FlutterMap)));
    await tester.pump(const Duration(milliseconds: 500));

    expect(api.savedWaypoints, hasLength(1));
    expect(api.savedWaypoints.single.name, isNotEmpty);
    expect(api.savedWaypoints.single.pos.lat, closeTo(18.92, 0.5));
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
    await openMenuItem(tester, 'Stop recording');

    expect(api.stops, 1);
  });

  testWidgets('start_recording_calls_engine', (tester) async {
    await pumpApp(tester);
    await openMenuItem(tester, 'Start recording');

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
}
