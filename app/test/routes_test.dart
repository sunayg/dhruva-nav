// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:ui' show GestureSettings;

import 'package:dhruva/app.dart';
import 'package:dhruva/layout/wide.dart';
import 'package:dhruva/map/bounds.dart';
import 'package:dhruva/routes/routes_screen.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/map/overlays.dart';
import 'package:dhruva/routes/route_edit_mode.dart';
import 'package:dhruva/widgets/simulator_banner.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:latlong2/latlong.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/night_buttons.dart';
import 'fakes/test_view.dart';
import 'plugin_ui_support.dart' show installInto, manifestOf, offerOf;
import 'helpers/menu_pages.dart';

WaypointDto wp(String id, String name, double lat, double lon) => WaypointDto(
  id: id,
  name: name,
  pos: LatLonDto(lat: lat, lon: lon),
);

/// The panel over the chart, with a plugin's panel in it.
final _pluginPanel = find.ancestor(
  of: find.byType(PluginPanelView),
  matching: find.byKey(const Key('chartPanel')),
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

  Future<void> tapRoute(WidgetTester tester, String id) async {
    // The header: an open row's centre is in its buttons.
    await tester.tap(
      find
          .descendant(
            of: find.byKey(Key('routeRow_$id')),
            matching: find.byType(InkWell),
          )
          .first,
    );
    await tester.pumpAndSettle();
  }

  /// Open the row's ⋯ menu and choose [item] ('export' or 'delete').
  Future<void> routeMore(WidgetTester tester, String id, String item) async {
    await tester.tap(
      find.descendant(
        of: find.byKey(Key('routeRow_$id')),
        matching: find.byTooltip('More'),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(Key('${item}_$id')));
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
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('placeAddMark')));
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
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('placeAddMark')));
    await tester.pump(const Duration(milliseconds: 500));
    // While the mark number is being read, a route edit starts.
    await newRouteFromMenu(tester);
    expect(find.byKey(const Key('doneButton')), findsOneWidget);
    api.listMarksPageGate!.complete();
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.savedWaypoints, isEmpty);
  });

  testWidgets('tapping_chart_in_edit_mode_adds_points', (tester) async {
    await pumpApp(tester);
    await newRouteFromMenu(tester);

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
    expect(
      api.savedRoutes.single.name,
      matches(r'^Route \d{1,2} [A-Z][a-z]{2} \d\d:\d\d$'),
    );
  });

  testWidgets('sidebar_edit_list_stays_put_unless_a_point_is_added', (
    tester,
  ) async {
    final edit = RouteEdit();
    addTearDown(edit.dispose);
    for (var i = 0; i < 20; i++) {
      edit.add(LatLng(18.9 + i * 0.01, 72.8));
    }
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: SizedBox(
            height: 400,
            child: RouteEditBar(
              edit: edit,
              api: api,
              onDone: () {},
              onCancel: () {},
              inSidebar: true,
            ),
          ),
        ),
      ),
    );
    for (var i = 0; i < 4; i++) {
      await tester.pump();
    }
    final position = tester
        .state<ScrollableState>(find.byType(Scrollable))
        .position;
    expect(position.maxScrollExtent, greaterThan(0));
    // Rows differ in height, so the end moves a little as they are laid out.
    expect(position.pixels, closeTo(position.maxScrollExtent, 40));
    // A person scrolls up to look at an early point; a point is moved.
    position.jumpTo(0);
    edit.move(2, const LatLng(18.5, 72.5));
    await tester.pump();
    await tester.pump();
    expect(position.pixels, 0, reason: 'a change that adds no point');
    // A new point is the one to see.
    edit.add(const LatLng(19.5, 72.8));
    for (var i = 0; i < 4; i++) {
      await tester.pump();
    }
    expect(position.pixels, greaterThan(position.maxScrollExtent - 100));
  });

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      final where = '${ui.name}_${linux ? 'linux' : 'default'}';

      testWidgets('route_edit_bar_in_sidebar_on_wide_$where', (tester) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        tester.view.physicalSize = const Size(1280, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          DhruvaApp(initialChartView: testView, api: api, initialSize: ui),
        );
        await tester.pump(const Duration(milliseconds: 100));
        await newRouteFromMenu(tester);

        final side = find.byKey(const Key('sidebar'));
        Finder inSide(String key) =>
            find.descendant(of: side, matching: find.byKey(Key(key)));
        // The bar is in the sidebar, not under the chart.
        expect(inSide('doneButton'), findsOneWidget);
        expect(inSide('cancelEditButton'), findsOneWidget);
        expect(inSide('undoPointButton'), findsOneWidget);
        expect(inSide('editRouteName'), findsOneWidget);
        expect(find.byKey(const Key('doneButton')), findsOneWidget);
        expect(
          tester.getBottomLeft(find.byType(FlutterMap)).dy,
          tester.getBottomLeft(side).dy,
          reason: 'the chart keeps the full height',
        );
        // MOB and Centre stay at the top of the sidebar, above the bar.
        expect(
          find.byKey(const Key('mobButton')).hitTestable(),
          findsOneWidget,
        );
        expect(find.byKey(const Key('mobEdit')), findsNothing);
        expect(
          tester.getTopLeft(find.byKey(const Key('centreButton'))).dy,
          lessThan(tester.getTopLeft(inSide('doneButton')).dy),
        );
        // The three are one height with one text size; the title has the
        // page's usual left margin.
        final s = DhruvaSizes.of(tester.element(side));
        final heights = [
          for (final k in ['cancelEditButton', 'undoPointButton', 'doneButton'])
            tester.getSize(inSide(k)).height,
        ];
        expect(heights.toSet(), hasLength(1), reason: '$heights');
        expect(heights.first, greaterThanOrEqualTo(s.tapFloor));
        double font(String words) => tester
            .renderObject<RenderParagraph>(
              find.descendant(of: side, matching: find.text(words)),
            )
            .text
            .style!
            .fontSize!;
        expect(font('Done'), font('Cancel'));
        expect(font('Done'), font('Undo'));
        // Past the sidebar's left line.
        expect(
          tester.getTopLeft(inSide('editRouteName')).dx,
          closeTo(tester.getTopLeft(side).dx + s.pagePad, 1.5),
        );
        expect(tester.takeException(), isNull);

        // Points are listed with their legs; Undo point takes the last off.
        final c = tester.getCenter(find.byType(FlutterMap));
        await tapChart(tester, c + const Offset(-150, -100));
        await tapChart(tester, c + const Offset(100, 100));
        expect(inSide('editPointRow_0'), findsOneWidget);
        expect(inSide('editPointRow_1'), findsOneWidget);
        expect(inSide('legBearing'), findsOneWidget);
        await tester.tap(inSide('undoPointButton'));
        await tester.pump();
        expect(inSide('editPointRow_1'), findsNothing);
        expect(inSide('editPointRow_0'), findsOneWidget);

        // Cancel is how it ends: the menu is back, the chart untouched.
        await tester.tap(inSide('cancelEditButton'));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('confirmDeleteButton')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('doneButton')), findsNothing);
        expect(find.byKey(const Key('menuPlace_routes')), findsOneWidget);
        expect(api.savedRoutes, isEmpty);

        // Done saves it.
        await newRouteFromMenu(tester);
        await tapChart(tester, c);
        await tester.tap(inSide('doneButton'));
        await tester.pump(const Duration(milliseconds: 100));
        expect(api.savedRoutes, hasLength(1));
        await tester.pumpAndSettle();
        // Routes opens at the saved route, ‹ goes back to the menu.
        expect(find.byType(RoutesScreen), findsOneWidget);
        await tester.tap(find.byKey(const Key('backButton')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('menuPlace_routes')), findsOneWidget);
      });
    }
  }

  testWidgets('route_edit_sidebar_ignores_esc_and_has_no_fold', (tester) async {
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(DhruvaApp(initialChartView: testView, api: api));
    await tester.pump(const Duration(milliseconds: 100));
    await newRouteFromMenu(tester);
    expect(find.byKey(const Key('sidebarFold')), findsNothing);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('doneButton')), findsOneWidget);
    expect(find.byKey(const Key('sidebar')), findsOneWidget);
  });

  testWidgets('route_edit_survives_the_window_crossing_the_cut_off', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(DhruvaApp(initialChartView: testView, api: api));
    await tester.pump(const Duration(milliseconds: 100));
    await newRouteFromMenu(tester);
    await tapChart(tester, tester.getCenter(find.byType(FlutterMap)));
    // Narrow: today's bar under the chart, with MOB in its own place.
    tester.view.physicalSize = const Size(600, 900);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('sidebar')), findsNothing);
    expect(find.byKey(const Key('doneButton')), findsOneWidget);
    expect(find.byKey(const Key('mobEdit')), findsOneWidget);
    expect(find.byKey(const Key('mobButton')).hitTestable(), findsOneWidget);
    // And back: the bar is in the sidebar again, with its point.
    tester.view.physicalSize = const Size(1280, 800);
    await tester.pumpAndSettle();
    expect(
      find.descendant(
        of: find.byKey(const Key('sidebar')),
        matching: find.byKey(const Key('editPointRow_0')),
      ),
      findsOneWidget,
    );
    expect(find.byKey(const Key('mobButton')).hitTestable(), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('route_edit_in_a_short_wide_window_does_not_overflow', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1100, 480);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(DhruvaApp(initialChartView: testView, api: api));
    await tester.pump(const Duration(milliseconds: 100));
    await newRouteFromMenu(tester);
    final c = tester.getCenter(find.byType(FlutterMap));
    for (var i = 0; i < 5; i++) {
      await tapChart(tester, c + Offset(-100.0 + i * 40, 0));
    }
    expect(tester.takeException(), isNull);
    expect(find.byKey(const Key('doneButton')).hitTestable(), findsOneWidget);
    expect(find.byKey(const Key('mobButton')).hitTestable(), findsOneWidget);
  });

  testWidgets('narrow_edit_bar_stays_under_the_chart', (tester) async {
    await pumpApp(tester);
    await newRouteFromMenu(tester);
    expect(find.byKey(const Key('sidebar')), findsNothing);
    expect(find.byKey(const Key('mobEdit')), findsOneWidget);
    expect(find.byKey(const Key('doneButton')), findsOneWidget);
  });

  testWidgets('done_button_is_at_least_56dp_high', (tester) async {
    await pumpApp(tester);
    await newRouteFromMenu(tester);
    expect(
      tester.getSize(find.byKey(const Key('doneButton'))).height,
      greaterThanOrEqualTo(56),
    );
  });

  testWidgets('dragging_a_point_moves_it', (tester) async {
    await pumpApp(tester);
    await newRouteFromMenu(tester);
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

  testWidgets('a_slow_drag_on_a_phone_moves_the_point_not_the_chart', (
    tester,
  ) async {
    // A real phone has its own, shorter touch slop, which the chart uses.
    tester.view.gestureSettings = const GestureSettings(physicalTouchSlop: 8);
    addTearDown(tester.view.resetGestureSettings);
    await pumpApp(tester);
    await newRouteFromMenu(tester);
    final c = tester.getCenter(find.byType(FlutterMap));
    await tapChart(tester, c);
    final point = find.byKey(const Key('editPoint0'));
    final at = tester.getCenter(point);
    final g = await tester.startGesture(at);
    for (var i = 0; i < 40; i++) {
      await g.moveBy(const Offset(3, 0));
      await tester.pump(const Duration(milliseconds: 16));
    }
    await g.up();
    await tester.pump(const Duration(milliseconds: 500));
    await tester.tap(find.byKey(const Key('doneButton')));
    await tester.pump(const Duration(milliseconds: 100));
    final p = api.savedRoutes.single.points.single.pos;
    expect(p.lon, greaterThan(72.83 + 0.01));
  });

  // The edit model.

  test('undo_takes_back_add_a_whole_drag_and_delete', () {
    final edit = RouteEdit();
    addTearDown(edit.dispose);
    expect(edit.isNew, isTrue);
    expect(edit.canUndo, isFalse);
    edit.undo();
    expect(edit.points, isEmpty);

    edit.add(const LatLng(18.9, 72.8));
    edit.add(const LatLng(19.0, 72.9));
    edit.beginMove();
    edit.move(0, const LatLng(18.5, 72.5));
    edit.move(0, const LatLng(18.4, 72.4));
    edit.removeAt(0);
    expect(edit.points.map((p) => p.name), ['WP2']);

    edit.undo(); // the delete
    expect(edit.points.map((p) => p.name), ['WP1', 'WP2']);
    expect(edit.points.first.pos.lat, 18.4);
    edit.undo(); // the whole drag
    expect(edit.points.first.pos.lat, 18.9);
    edit.undo();
    expect(edit.points, hasLength(1));
    edit.undo();
    expect(edit.points, isEmpty);
    expect(edit.canUndo, isFalse);
  });

  test('a_drag_that_moves_nothing_is_no_change', () {
    final edit = RouteEdit(id: 'r', points: [wp('a', 'WP1', 18.9, 72.8)]);
    addTearDown(edit.dispose);
    edit.beginMove();
    expect(edit.canUndo, isFalse);
  });

  test('moves_after_an_undo_during_a_drag_are_recorded', () {
    final saved = [wp('a', 'WP1', 18.9, 72.8), wp('b', 'WP2', 19.0, 72.7)];
    final edit = RouteEdit(id: 'r', name: 'Harbour', points: saved);
    addTearDown(edit.dispose);
    edit.beginMove();
    edit.move(1, const LatLng(19.1, 72.6));
    edit.undo();
    // The finger is still down.
    edit.move(1, const LatLng(19.2, 72.5));
    expect(edit.canUndo, isTrue);
    edit.move(1, const LatLng(19.3, 72.4));
    edit.undo();
    expect(edit.points, saved);
    expect(edit.canUndo, isFalse);
  });

  test('edit_length_reads_only_the_legs_that_changed', () {
    final edit = RouteEdit(
      id: 'r',
      points: [
        for (var i = 0; i < 6; i++) wp('$i', 'WP$i', 18.0 + i / 10, 72.8),
      ],
    );
    addTearDown(edit.dispose);
    final length = edit.lengthNm(api);
    expect(api.rangeBearingCalls, hasLength(5));
    expect(edit.lengthNm(api), length);
    expect(api.rangeBearingCalls, hasLength(5));
    edit.beginMove();
    edit.move(2, const LatLng(18.25, 72.7));
    expect(edit.lengthNm(api), greaterThan(length));
    expect(api.rangeBearingCalls, hasLength(7));
    edit.removeAt(5);
    edit.lengthNm(api);
    expect(api.rangeBearingCalls, hasLength(7));
  });

  test('undo_on_a_saved_route_returns_to_it_and_stops', () {
    final saved = [wp('a', 'WP1', 18.9, 72.8), wp('b', 'WP2', 19.0, 72.7)];
    final edit = RouteEdit(id: 'r', name: 'Harbour', points: saved);
    addTearDown(edit.dispose);
    expect(edit.isNew, isFalse);
    expect(edit.canUndo, isFalse);
    edit.removeAt(1);
    edit.add(const LatLng(18.5, 72.5));
    while (edit.canUndo) {
      edit.undo();
    }
    expect(edit.points, saved);
    edit.undo();
    expect(edit.points, saved);
  });

  test('the_selection_follows_its_point_or_clears', () {
    final edit = RouteEdit();
    addTearDown(edit.dispose);
    for (var i = 0; i < 3; i++) {
      edit.add(LatLng(18.9 + i * 0.01, 72.8));
    }
    edit.select(3);
    expect(edit.selected, isNull);
    edit.select(2);
    edit.removeAt(0);
    expect(edit.selected, 1);
    edit.undo(); // the first is back
    expect(edit.selected, 2);
    edit.removeAt(2);
    expect(edit.selected, isNull);
    edit.undo();
    edit.select(2);
    edit.undo(); // takes back the third add
    edit.undo();
    expect(edit.points, hasLength(1));
    expect(edit.selected, isNull);
  });

  test('length_is_the_sum_of_the_legs', () {
    final edit = RouteEdit();
    addTearDown(edit.dispose);
    expect(edit.lengthNm(api), 0);
    edit.add(const LatLng(18.9, 72.8));
    expect(edit.lengthNm(api), 0);
    edit.add(const LatLng(19.0, 72.8));
    edit.add(const LatLng(19.0, 72.9));
    final p = edit.points;
    expect(
      edit.lengthNm(api),
      api.rangeBearing(p[0].pos, p[1].pos).distanceNm +
          api.rangeBearing(p[1].pos, p[2].pos).distanceNm,
    );
  });

  // Drawing on screen: the bar under the chart (narrow) and the sidebar.

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      for (final wide in [false, true]) {
        final where =
            '${ui.name}_${linux ? 'linux' : 'default'}_'
            '${wide ? 'wide' : 'narrow'}';

        Future<Offset> startDrawing(
          WidgetTester tester, {
          RouteDto? saved,
        }) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            addTearDown(() => debugDefaultTargetPlatformOverride = null);
          }
          if (saved != null) api.routes[saved.id] = saved;
          tester.view.physicalSize = wide
              ? const Size(1280, 800)
              : const Size(800, 1200);
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            DhruvaApp(initialChartView: testView, api: api, initialSize: ui),
          );
          await tester.pump(const Duration(milliseconds: 100));
          Future<void> tapOn(Finder f) async {
            await tester.ensureVisible(f);
            await tester.pumpAndSettle();
            await tester.tap(f);
            await tester.pumpAndSettle();
          }

          if (!wide) await tapOn(find.byKey(const Key('menuButton')));
          if (saved == null) {
            await newRouteFromMenu(tester);
          } else {
            await tapOn(find.text('Routes'));
            await tapRoute(tester, saved.id);
            await tapOn(find.text('Edit'));
          }
          return tester.getCenter(find.byType(FlutterMap));
        }

        final undo = find.byKey(const Key('undoPointButton'));
        final delete = find.byKey(const Key('editSelectedDelete'));
        final total = find.byKey(const Key('editTotal'));
        final point1 = find.byKey(const Key('editPoint0'));
        final point2 = find.byKey(const Key('editPoint1'));
        final point3 = find.byKey(const Key('editPoint2'));

        bool off(WidgetTester tester) =>
            tester
                .widget<ButtonStyleButton>(
                  find.descendant(
                    of: undo,
                    matching: find.bySubtype<ButtonStyleButton>(),
                    matchRoot: true,
                  ),
                )
                .onPressed ==
            null;

        String totalText(WidgetTester tester) =>
            tester.widget<Text>(total).data!;

        bool filled(WidgetTester tester, Finder point) => tester
            .widget<NumberedDot>(
              find.descendant(of: point, matching: find.byType(NumberedDot)),
            )
            .highlighted;

        Future<void> press(WidgetTester tester, Finder f) async {
          await tester.tap(f);
          await tester.pumpAndSettle();
        }

        testWidgets('undo_and_total_$where', (tester) async {
          final c = await startDrawing(tester);
          expect(
            find.descendant(of: undo, matching: find.text('Undo')),
            findsOneWidget,
          );
          expect(off(tester), isTrue);
          // A laptop is clicked; a phone is tapped, wide or not.
          final click = wide && defaultTargetPlatform == TargetPlatform.linux;
          expect(
            totalText(tester),
            '${click ? 'Click' : 'Tap'} the chart to add points',
          );

          await tapChart(tester, c + const Offset(-150, -100));
          expect(totalText(tester), contains('1 point'));
          if (!wide) {
            expect(find.text('Drag to move, tap to delete'), findsOneWidget);
          }
          await tapChart(tester, c + const Offset(100, 100));
          expect(totalText(tester), contains(' nm'));
          if (wide) {
            expect(totalText(tester), contains('2 points'));
            expect(find.text('Point 2'), findsOneWidget);
            expect(
              find.text(
                'Drag a point to move it. '
                '${click ? 'Click' : 'Tap'} it to delete.',
              ),
              findsOneWidget,
            );
          } else {
            expect(find.text('2 points'), findsOneWidget);
            expect(
              tester.widget<Text>(find.byKey(const Key('legBearing'))).data,
              startsWith('Last leg '),
            );
          }
          for (final b in [undo, find.byKey(const Key('doneButton'))]) {
            final s = DhruvaSizes.of(tester.element(b));
            expect(tester.getSize(b).height, greaterThanOrEqualTo(s.tapFloor));
          }

          await press(tester, undo);
          expect(point2, findsNothing);
          await press(tester, undo);
          expect(point1, findsNothing);
          expect(off(tester), isTrue);
          expect(tester.takeException(), isNull);
        });

        testWidgets('undo_takes_back_one_whole_drag_$where', (tester) async {
          final c = await startDrawing(tester);
          await tapChart(tester, c);
          final was = tester.getCenter(point1);
          await tester.drag(point1, const Offset(120, 0));
          await tester.pumpAndSettle();
          expect(tester.getCenter(point1).dx, greaterThan(was.dx + 50));
          await press(tester, undo);
          expect(tester.getCenter(point1).dx, closeTo(was.dx, 1));
          expect(off(tester), isFalse, reason: 'the add is left');
        });

        testWidgets('a_tapped_point_is_selected_and_deleted_$where', (
          tester,
        ) async {
          final c = await startDrawing(tester);
          await tapChart(tester, c + const Offset(-100, 0));
          await tapChart(tester, c + const Offset(0, 50));
          await tapChart(tester, c + const Offset(100, 0));
          expect(delete, findsNothing);

          await press(tester, point2);
          expect(find.byType(BottomSheet), findsNothing);
          expect(filled(tester, point2), isTrue);
          expect(filled(tester, point1), isFalse);
          final s = DhruvaSizes.of(tester.element(delete));
          expect(
            tester.getSize(delete).height,
            greaterThanOrEqualTo(s.tapFloor),
          );
          if (!wide) {
            expect(find.text('Point 2 of 3'), findsOneWidget);
            expect(find.byKey(const Key('doneButton')), findsNothing);
            await press(tester, find.byKey(const Key('editSelectedClose')));
            expect(delete, findsNothing);
            expect(filled(tester, point2), isFalse);
            await press(tester, point2);
          }

          // A tap on the chart only clears the selection.
          await tapChart(tester, c + const Offset(0, -150));
          expect(delete, findsNothing);
          expect(point3, findsOneWidget);
          expect(find.byKey(const Key('editPoint3')), findsNothing);

          await press(tester, point2);
          await press(tester, delete);
          expect(point3, findsNothing);
          expect(delete, findsNothing);
          await press(tester, undo);
          expect(point3, findsOneWidget);

          // Back clears the selection first, and only that.
          await press(tester, point1);
          expect(await tester.binding.handlePopRoute(), isTrue);
          await tester.pumpAndSettle();
          expect(delete, findsNothing);
          expect(find.byType(AlertDialog), findsNothing);
          expect(find.byKey(const Key('doneButton')), findsOneWidget);
          expect(tester.takeException(), isNull);
        });

        testWidgets('cancel_asks_only_with_something_to_lose_$where', (
          tester,
        ) async {
          final c = await startDrawing(tester);
          final cancel = find.byKey(const Key('cancelEditButton'));
          await tapChart(tester, c);
          await press(tester, undo);
          await press(tester, cancel);
          expect(find.byType(AlertDialog), findsNothing);
          expect(find.byKey(const Key('doneButton')), findsNothing);
        });

        testWidgets('cancel_of_a_new_route_asks_$where', (tester) async {
          final c = await startDrawing(tester);
          await tapChart(tester, c);
          final cancel = find.byKey(const Key('cancelEditButton'));
          await press(tester, cancel);
          expect(find.text('Discard this route?'), findsOneWidget);
          await press(tester, find.widgetWithText(TextButton, 'Keep'));
          expect(point1, findsOneWidget);
          await press(tester, cancel);
          await press(tester, find.widgetWithText(TextButton, 'Discard'));
          expect(find.byKey(const Key('doneButton')), findsNothing);
          expect(api.savedRoutes, isEmpty);
        });

        testWidgets('a_saved_route_edit_$where', (tester) async {
          final c = await startDrawing(
            tester,
            saved: RouteDto(
              id: 'r1',
              name: 'Harbour',
              points: [
                wp('a', 'WP1', testView.lat, testView.lon - 0.01),
                wp('b', 'WP2', testView.lat, testView.lon + 0.01),
              ],
            ),
          );
          expect(off(tester), isTrue);
          await tapChart(tester, c + const Offset(0, 150));
          await press(tester, find.byKey(const Key('cancelEditButton')));
          expect(find.text('Discard your changes?'), findsOneWidget);
          await press(tester, find.widgetWithText(TextButton, 'Keep'));
          await press(tester, undo);
          expect(off(tester), isTrue);
          expect(point2, findsOneWidget);
          expect(point3, findsNothing);
          await press(tester, find.byKey(const Key('cancelEditButton')));
          expect(find.byType(AlertDialog), findsNothing);
          expect(find.byKey(const Key('doneButton')), findsNothing);
        });
      }
    }
  }

  testWidgets('a_row_tap_in_the_sidebar_selects_the_point', (tester) async {
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final edit = RouteEdit();
    addTearDown(edit.dispose);
    for (var i = 0; i < 40; i++) {
      edit.add(LatLng(18.9 + i * 0.01, 72.8));
    }
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day),
        home: Scaffold(
          body: SizedBox(
            width: 300,
            height: 500,
            child: RouteEditBar(
              edit: edit,
              api: api,
              onDone: () {},
              onCancel: () {},
              inSidebar: true,
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    // A point picked on the chart, far up the list, comes into view.
    edit.select(3);
    await tester.pumpAndSettle();
    final delete = find.byKey(const Key('editSelectedDelete'));
    expect(delete.hitTestable(), findsOneWidget);
    await tester.tap(find.text('Point 5'));
    await tester.pumpAndSettle();
    expect(edit.selected, 4);
    await tester.tap(delete);
    await tester.pumpAndSettle();
    expect(edit.points, hasLength(39));
    expect(edit.selected, isNull);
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
    await tapRoute(tester, 'r1');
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

    await tapRoute(tester, 'r1');
    await routeMore(tester, 'r1', 'delete');
    expect(find.byType(AlertDialog), findsOneWidget);
    expect(api.deletedRoutes, isEmpty);

    await tester.tap(find.byKey(const Key('cancelButton')));
    await tester.pumpAndSettle();
    expect(api.deletedRoutes, isEmpty);
    expect(find.text('Harbour'), findsOneWidget);

    await routeMore(tester, 'r1', 'delete');
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await tester.pumpAndSettle();
    expect(api.deletedRoutes, ['r1']);
    expect(find.text('Harbour'), findsNothing);
  });

  testWidgets('stop_recording_calls_engine', (tester) async {
    api.recording = 'rec0';
    await pumpApp(tester);
    await toggleTrackFromMenu(tester);

    expect(api.stops, 1);
  });

  testWidgets('start_recording_calls_engine', (tester) async {
    await pumpApp(tester);
    api.emitFix(
      const PositionFixDto(
        pos: LatLonDto(lat: 18.92, lon: 72.83),
        timeMs: 0,
        source: FixSourceDto.device,
      ),
    );
    await tester.pumpAndSettle();
    await toggleTrackFromMenu(tester);

    expect(api.startedTracks, hasLength(1));
    expect(
      api.startedTracks.single,
      matches(r'^Track \d{1,2} [A-Z][a-z]{2} \d\d:\d\d$'),
    );
  });

  testWidgets('delete_track_asks_first', (tester) async {
    api.tracks['t1'] = const TrackDto(id: 't1', name: 'Morning', points: []);
    await pumpApp(tester);
    await openMenuItem(tester, 'Tracks');

    expect(find.text('Morning'), findsOneWidget);
    await tester.tap(find.byKey(const Key('trackRow_t1')));
    await tester.pumpAndSettle();
    await tester.tap(
      find.descendant(
        of: find.byKey(const Key('trackRow_t1')),
        matching: find.byTooltip('More'),
      ),
    );
    await tester.pumpAndSettle();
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
    await tester.tap(find.byKey(const Key('trackRow_t1')));
    await tester.pumpAndSettle();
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
    await newRouteFromMenu(tester);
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
    await tapRoute(tester, 'r1');
    await tester.tap(find.byKey(const Key('activate_r1')));
    await tester.pumpAndSettle();
    expect(api.followedCopy!.points, hasLength(2));

    await openMenuItem(tester, 'Routes');
    // The followed route is open already.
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
    await tapRoute(tester, 'r1');
    await tester.tap(find.byKey(const Key('activate_r1')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('routePoint0')), findsOneWidget);

    await openMenuItem(tester, 'Routes');
    await routeMore(tester, 'r1', 'delete');
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await tester.pumpAndSettle();
    // The list stays, as after any delete.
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
    await toggleTrackFromMenu(tester);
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
    await newRouteFromMenu(tester);
    final c = tester.getCenter(find.byType(FlutterMap));

    // Nothing changed: leaves edit mode without asking.
    expect(await tester.binding.handlePopRoute(), isTrue);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('doneButton')), findsNothing);
    expect(api.savedRoutes, isEmpty);

    // Something to lose: asks first.
    await newRouteFromMenu(tester);
    await tapChart(tester, c + const Offset(-100, 0));
    await tapChart(tester, c + const Offset(100, 0));
    expect(await tester.binding.handlePopRoute(), isTrue);
    await tester.pumpAndSettle();
    expect(find.text('Discard this route?'), findsOneWidget);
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
    await tapRoute(tester, 'r1');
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

  // Part 4: quiet rows.
  RouteDto other() => RouteDto(
    id: 'r2',
    name: 'Coast',
    points: [wp('c', 'C1', 18.8, 72.7), wp('d', 'C2', 18.9, 72.9)],
  );

  testWidgets('active_route_first_and_open', (tester) async {
    api.routes['r0'] = RouteDto(
      id: 'r0',
      name: 'Aaa first by order',
      points: [wp('e', 'E', 18.8, 72.7), wp('f', 'F', 18.9, 72.9)],
    );
    api.routes['r1'] = twoPoints();
    api.activeId = 'r1';
    await pumpApp(tester);
    await openMenuItem(tester, 'Routes');
    final y1 = tester.getTopLeft(find.byKey(const Key('routeRow_r1'))).dy;
    final y0 = tester.getTopLeft(find.byKey(const Key('routeRow_r0'))).dy;
    expect(y1, lessThan(y0), reason: 'the followed route sits first');
    expect(followingRow, findsOneWidget);
    expect(find.textContaining('ACTIVE'), findsNothing);
    expect(find.byKey(const Key('leg_r1_0')), findsOneWidget);
    expect(find.byKey(const Key('leg_r0_0')), findsNothing);
    expect(stopLabel(), findsOneWidget);
    expect(find.byKey(const Key('stopFollowingButton')), findsNothing);
  });

  testWidgets('follow_from_open_row', (tester) async {
    api.routes['r1'] = twoPoints();
    await pumpApp(tester);
    // Menu, Routes, row, Follow: four taps from the chart.
    await openMenuItem(tester, 'Routes');
    await tester.tap(find.byKey(const Key('routeRow_r1')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('activate_r1')));
    await tester.pumpAndSettle();
    expect(api.activated, ['r1']);
    expect(find.byType(FlutterMap), findsOneWidget);
    expect(find.byKey(const Key('newRouteButton')), findsNothing);
    expect(find.byKey(const Key('routePoint0')), findsOneWidget);
  });

  testWidgets('stop_following_from_row', (tester) async {
    api.routes['r1'] = twoPoints();
    api.activeId = 'r1';
    await pumpApp(tester);
    await openMenuItem(tester, 'Routes');
    await tester.tap(find.byKey(const Key('activate_r1')));
    await tester.pumpAndSettle();
    await confirmStop(tester);
    expect(api.activeId, isNull);
    expect(api.deactivations, 1);
    expect(find.byKey(const Key('newRouteButton')), findsNothing);
    expect(find.byKey(const Key('routePoint0')), findsNothing);
  });

  testWidgets('delete_active_asks_to_stop_first', (tester) async {
    api.routes['r1'] = twoPoints();
    api.activeId = 'r1';
    await pumpApp(tester);
    await openMenuItem(tester, 'Routes');
    await routeMore(tester, 'r1', 'delete');
    expect(find.text('Stop following and delete Harbour?'), findsOneWidget);
    // Cancel: still followed, nothing deleted.
    await tester.tap(find.byKey(const Key('cancelButton')));
    await tester.pumpAndSettle();
    expect(api.deletedRoutes, isEmpty);
    expect(api.deactivations, 0);
    expect(api.activeId, 'r1');
    expect(followingRow, findsOneWidget);
    // Yes: the engine stops following and deletes; Dart does not.
    await routeMore(tester, 'r1', 'delete');
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await tester.pumpAndSettle();
    expect(api.deletedRoutes, ['r1']);
    expect(api.activeId, isNull);
    expect(api.routes, isEmpty);
    // Only the delete is asked of the engine; it stops following itself.
    expect(api.deactivations, 0);
    expect(api.routeCalls, ['delete']);
    // The sailor asked to delete, not to leave: the list is still there.
    expect(find.byKey(const Key('newRouteButton')), findsOneWidget);
  });

  testWidgets('failed_delete_of_active_keeps_following', (tester) async {
    api.routes['r1'] = twoPoints();
    api.activeId = 'r1';
    api.failDeleteRoute = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'file busy',
    );
    await pumpApp(tester);
    await openMenuItem(tester, 'Routes');
    await routeMore(tester, 'r1', 'delete');
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await tester.pumpAndSettle();
    expect(api.deactivations, 0);
    expect(api.activeId, 'r1');
    expect(followingRow, findsOneWidget);
    expect(find.text('file busy'), findsOneWidget);
    expect(find.byKey(const Key('newRouteButton')), findsOneWidget);
    expect(find.byKey(const Key('routeRow_r1')), findsOneWidget);
  });

  testWidgets('changes_tick_follows_active_route', (tester) async {
    api.routes['r1'] = twoPoints();
    api.activeId = 'r1';
    String? now = 'r1';
    final tick = ValueNotifier<int>(0);
    addTearDown(tick.dispose);
    tester.view.physicalSize = const Size(800, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(
          ColourModeDto.day,
          density: UiDensity.comfortable,
        ),
        home: RoutesScreen(
          api: api,
          activeId: 'r1',
          changes: tick,
          readActiveId: () => now,
          onActivate: (_) {},
          onEdit: (_) {},
          onNew: () {},
          onStopFollowing: () {},
          onRouteDeleted: (_) {},
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(followingRow, findsOneWidget);
    // Stopped on the chart, or arrived: the list follows.
    now = null;
    tick.value++;
    await tester.pumpAndSettle();
    expect(followingRow, findsNothing);
    // Followed again from elsewhere.
    now = 'r1';
    tick.value++;
    await tester.pumpAndSettle();
    expect(followingRow, findsOneWidget);
  });

  testWidgets('stop_keeps_a_pinned_row_listed_until_reload', (tester) async {
    // More routes than one page, the followed one beyond it.
    for (var i = 0; i < routesPageSize + 5; i++) {
      api.routes['q$i'] = RouteDto(id: 'q$i', name: 'Q$i', points: const []);
    }
    api.routes['z'] = RouteDto(
      id: 'z',
      name: 'Zulu',
      points: [wp('a', 'WP1', 18.9, 72.8), wp('b', 'WP2', 19.0, 72.7)],
    );
    api.activeId = 'z';
    final map = MapController();
    addTearDown(map.dispose);
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(initialChartView: testView, api: api, mapController: map),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.ensureVisible(find.byKey(const Key('menuPlace_routes')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('menuPlace_routes')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('routeRow_z')), findsOneWidget);
    expect(followingRow, findsOneWidget);
    await tester.tap(find.byKey(const Key('activate_z')));
    await tester.pumpAndSettle();
    await confirmStop(tester);
    expect(api.activeId, isNull);
    expect(find.byKey(const Key('routeRow_z')), findsOneWidget);
    expect(followingRow, findsNothing);
    expect(find.text('Follow'), findsOneWidget);
  });

  testWidgets('narrow_stop_closes_to_the_chart', (tester) async {
    api.routes['r1'] = twoPoints();
    api.activeId = 'r1';
    await pumpApp(tester);
    await openMenuItem(tester, 'Routes');
    await tester.tap(find.byKey(const Key('activate_r1')));
    await tester.pumpAndSettle();
    await confirmStop(tester);
    expect(find.byKey(const Key('newRouteButton')), findsNothing);
  });

  testWidgets('wide_preview_across_the_date_line_takes_the_short_way', (
    tester,
  ) async {
    api.routes['r1'] = RouteDto(
      id: 'r1',
      name: 'Fiji',
      points: [wp('a', 'A', -17.0, 179.0), wp('b', 'B', -17.0, -179.0)],
    );
    final map = MapController();
    addTearDown(map.dispose);
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(initialChartView: testView, api: api, mapController: map),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.ensureVisible(find.byKey(const Key('menuPlace_routes')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('menuPlace_routes')));
    await tester.pumpAndSettle();
    await tapRoute(tester, 'r1');
    final lon = map.camera.center.longitude;
    expect(lon.abs(), greaterThan(178), reason: 'around 180, not around 0');
    expect(map.camera.zoom, greaterThan(5));
  });

  test('bounds_of_points_takes_the_shorter_longitude_span', () {
    LatLonDto p(double lat, double lon) => LatLonDto(lat: lat, lon: lon);
    final one = boundsOfPoints([p(10, 20)]);
    expect([one.south, one.west, one.north, one.east], [10, 20, 10, 20]);
    final plain = boundsOfPoints([p(1, 10), p(5, 30), p(3, 20)]);
    expect([plain.south, plain.west, plain.north, plain.east], [1, 10, 5, 30]);
    final across = boundsOfPoints([p(-17, 179), p(-16, -179), p(-18, 180)]);
    expect([across.south, across.north], [-18, -16]);
    expect(across.west, 179);
    expect(across.east, -179);
  });

  testWidgets('a_plain_route_asks_as_before', (tester) async {
    api.routes['r1'] = twoPoints();
    await pumpApp(tester);
    await openMenuItem(tester, 'Routes');
    await tapRoute(tester, 'r1');
    await routeMore(tester, 'r1', 'delete');
    expect(
      find.text('"Harbour" will be deleted. This cannot be undone.'),
      findsOneWidget,
    );
  });

  testWidgets('wide_tap_previews', (tester) async {
    api.routes['r1'] = twoPoints();
    api.routes['r2'] = RouteDto(
      id: 'r2',
      name: 'Single',
      points: [wp('s', 'S', 17.0, 71.0)],
    );
    final map = MapController();
    addTearDown(map.dispose);
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(initialChartView: testView, api: api, mapController: map),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.ensureVisible(find.byKey(const Key('menuPlace_routes')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('menuPlace_routes')));
    await tester.pumpAndSettle();
    await tapRoute(tester, 'r1');
    expect(map.camera.center.latitude, closeTo(18.95, 0.2));
    expect(map.camera.center.longitude, closeTo(72.75, 0.2));
    // The list stays; a one-point route is a point box.
    await tapRoute(tester, 'r2');
    expect(map.camera.center.latitude, closeTo(17.0, 1e-6));
    expect(map.camera.center.longitude, closeTo(71.0, 1e-6));
    expect(find.byKey(const Key('newRouteButton')), findsOneWidget);
    // Follow keeps the list open and the row updates.
    await tester.tap(find.byKey(const Key('activate_r2')));
    await tester.pumpAndSettle();
    expect(api.activated, ['r2']);
    expect(find.byKey(const Key('newRouteButton')), findsOneWidget);
    expect(followingRow, findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const Key('activate_r2')),
        matching: find.text('Stop'),
      ),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('activate_r2')));
    await tester.pumpAndSettle();
    await confirmStop(tester);
    expect(api.activeId, isNull);
    expect(followingRow, findsNothing);
    expect(find.text('Follow'), findsOneWidget);
    expect(find.byKey(const Key('newRouteButton')), findsOneWidget);
  });

  testWidgets('wide_window_but_page_not_in_sidebar_acts_narrow', (
    tester,
  ) async {
    api.routes['r1'] = twoPoints();
    final calls = <String>[];
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(
          ColourModeDto.day,
          density: UiDensity.comfortable,
        ),
        home: WideScope(
          child: RoutesScreen(
            api: api,
            activeId: null,
            onShow: (_) => calls.add('show'),
            onActivate: (_) => calls.add('activate'),
            onEdit: (_) {},
            onNew: () {},
            onStopFollowing: () => calls.add('stop'),
            onRouteDeleted: (_) {},
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tapRoute(tester, 'r1');
    expect(calls, isEmpty, reason: 'a row tap moves no hidden chart');
  });

  for (final size in [UiSize.comfortable, UiSize.compact]) {
    testWidgets('an opened route shows its whole name, $size', (tester) async {
      const long = 'To the far fuel dock behind the breakwater, Fri 06:00 UTC';
      final two = twoPoints();
      api.routes['r1'] = RouteDto(id: two.id, name: long, points: two.points);
      tester.view.physicalSize = const Size(412, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        MaterialApp(
          theme: DhruvaTheme.of(
            ColourModeDto.day,
            density: size == UiSize.compact
                ? UiDensity.compact
                : UiDensity.comfortable,
          ),
          home: RoutesScreen(
            api: api,
            activeId: null,
            onShow: (_) {},
            onActivate: (_) {},
            onEdit: (_) {},
            onNew: () {},
            onStopFollowing: () {},
            onRouteDeleted: (_) {},
          ),
        ),
      );
      await tester.pumpAndSettle();
      Text name() => tester.widget<Text>(find.text(long));
      expect((name().maxLines, name().overflow), (1, TextOverflow.ellipsis));
      await tapRoute(tester, 'r1');
      expect(name().maxLines, isNull);
      await tapRoute(tester, 'r1');
      expect(name().maxLines, 1);
    });
  }

  for (final run in ['comfortable', 'compact', 'linux']) {
    for (final mode in [ColourModeDto.day, ColourModeDto.night]) {
      testWidgets('open_row_sizes_and_no_white_${run}_${mode.name}', (
        tester,
      ) async {
        if (run == 'linux') {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        final min = run == 'comfortable' ? 48.0 : 40.0;
        api.routes['r1'] = twoPoints();
        api.routes['r2'] = other();
        api.activeId = 'r1';
        tester.view.physicalSize = const Size(800, 1200);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          DhruvaApp(
            initialChartView: testView,
            api: api,
            initialMode: mode,
            initialSize: switch (run) {
              'comfortable' => UiSize.comfortable,
              'compact' => UiSize.compact,
              _ => UiSize.auto,
            },
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        await openMenuItem(tester, 'Routes');
        expectOnlyMobFilledAtNight(
          tester,
          find.byType(RoutesScreen),
          night: mode == ColourModeDto.night,
        );
        for (final k in ['activate_r1', 'edit_r1', 'pageMenu']) {
          final size = tester.getSize(find.byKey(Key(k)));
          expect(size.height, greaterThanOrEqualTo(min), reason: k);
        }
        final more = find.descendant(
          of: find.byKey(const Key('routeRow_r1')),
          matching: find.byTooltip('More'),
        );
        expect(tester.getSize(more).height, greaterThanOrEqualTo(min));
        await tester.tap(more);
        await tester.pumpAndSettle();
        for (final k in ['export_r1', 'delete_r1']) {
          expect(
            tester.getSize(find.byKey(Key(k))).height,
            greaterThanOrEqualTo(min),
            reason: k,
          );
        }
        if (mode == ColourModeDto.night) {
          final white = <String>[];
          void walk(Element e) {
            final w = e.widget;
            void check(Color? c, String what) {
              if (c != null && c.a > 0 && c.r > 0.5 && c.g > 0.5 && c.b > 0.5) {
                white.add('$what $c');
              }
            }

            if (w is Material) check(w.color, 'Material');
            if (w is DecoratedBox && w.decoration is BoxDecoration) {
              check((w.decoration as BoxDecoration).color, 'Box');
            }
            if (w is RichText) check(w.text.style?.color, 'Text');
            if (w is Icon) check(w.color ?? IconTheme.of(e).color, 'Icon');
            e.visitChildren(walk);
          }

          walk(tester.element(find.byType(RoutesScreen)));
          walk(
            tester.element(
              find
                  .ancestor(
                    of: find.byKey(const Key('delete_r1')),
                    matching: find.byType(Material),
                  )
                  .first,
            ),
          );
          expect(white, isEmpty);
        }
        expect(tester.takeException(), isNull);
      });
    }
  }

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
        await newRouteFromMenu(tester);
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
        expect(shown.data, contains('${(t - 10).round()}°M'));
        expect(shown.data, contains('${t.round()}°T'));
      });

      testWidgets('leg_bearing_is_dash_in_blackout_$where', (tester) async {
        api.magZone = MagZoneDto.blackout;
        await pumpLegs(tester, BearingMode.magnetic);
        await newRouteFromMenu(tester);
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
        // Leg 1 starts where the variation is 10 E (magnetic = true - 10),
        // leg 2 where it is 20 W (magnetic = true + 20).
        final m1 = RegExp(r'(\d{3})°T / (\d{3})°M').firstMatch(one)!;
        expect((int.parse(m1.group(2)!) - int.parse(m1.group(1)!)) % 360, 350);
        final m2 = RegExp(r'(\d{3})°T / (\d{3})°M').firstMatch(two)!;
        expect((int.parse(m2.group(2)!) - int.parse(m2.group(1)!)) % 360, 20);
        expect(two, startsWith('Leg 2: 000°T'));
        // Folds again.
        await tapRoute(tester, 'r1');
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

      // #138: after a stop the chart shows what the engine follows.
      Future<void> followR1(WidgetTester tester) async {
        api.routes['r1'] = twoPoints();
        await pumpLegs(tester, BearingMode.trueOnly);
        await openMenuItem(tester, 'Routes');
        await tapRoute(tester, 'r1');
        await tester.tap(find.byKey(const Key('activate_r1')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('routePoint0')), findsOneWidget);
      }

      /// Open Routes (the followed route is open already) and press its
      /// Stop following; narrow goes back to the chart.
      Future<void> pressStop(WidgetTester tester) async {
        await openMenuItem(tester, 'Routes');
        expect(stopLabel(), findsOneWidget);
        await tester.tap(find.byKey(const Key('activate_r1')));
        await tester.pumpAndSettle();
        await confirmStop(tester);
      }

      testWidgets('stop_following_clears_the_route_$where', (tester) async {
        await followR1(tester);
        await pressStop(tester);

        expect(api.activeId, isNull);
        expect(find.byKey(const Key('routePoint0')), findsNothing);
        await openMenuItem(tester, 'Routes');
        await tapRoute(tester, 'r1');
        expect(stopLabel(), findsNothing);
      });

      testWidgets('refused_stop_keeps_the_followed_route_$where', (
        tester,
      ) async {
        await followR1(tester);
        api.failDeactivate = _storeError;
        await pressStop(tester);

        expect(find.text('database locked'), findsOneWidget);
        expect(api.activeId, 'r1');
        expect(find.byKey(const Key('routePoint0')), findsOneWidget);
        await openMenuItem(tester, 'Routes');
        expect(stopLabel(), findsOneWidget);
      });

      testWidgets(
        'refused_reactivation_after_edit_keeps_the_old_route_$where',
        (tester) async {
          await followR1(tester);
          await openMenuItem(tester, 'Routes');
          await tester.tap(find.byKey(const Key('edit_r1')));
          await tester.pumpAndSettle();
          final c = tester.getCenter(find.byType(FlutterMap));
          await tapChart(tester, c + const Offset(0, 200));
          api.failActivate = _storeError;
          await tester.tap(find.byKey(const Key('doneButton')));
          await tester.pumpAndSettle();

          // The engine still follows its copy of the old two points.
          expect(api.activeId, 'r1');
          expect(api.followedCopy!.points, hasLength(2));
          expect(find.byKey(const Key('routePoint0')), findsOneWidget);
          expect(find.byKey(const Key('routePoint2')), findsNothing);
          await openMenuItem(tester, 'Routes');
          expect(stopLabel(), findsOneWidget);
        },
      );

      // Wide: the list stays open after Stop and must show the engine's
      // answer too.
      testWidgets('refused_stop_in_the_sidebar_keeps_stop_following_$where', (
        tester,
      ) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        tester.view.physicalSize = const Size(1280, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        api.routes['r1'] = twoPoints();
        api.activeId = 'r1';
        await tester.pumpWidget(
          DhruvaApp(initialChartView: testView, api: api, initialSize: size),
        );
        await tester.pump(const Duration(milliseconds: 100));
        final routes = find.byKey(const Key('menuPlace_routes'));
        await tester.ensureVisible(routes);
        await tester.pumpAndSettle();
        await tester.tap(routes);
        await tester.pumpAndSettle();
        expect(stopLabel(), findsOneWidget);

        api.failDeactivate = _storeError;
        await tester.tap(find.byKey(const Key('activate_r1')));
        await tester.pumpAndSettle();
        await confirmStop(tester);
        expect(api.activeId, 'r1');
        expect(stopLabel(), findsOneWidget);
        expect(find.byKey(const Key('routePoint0')), findsOneWidget);
      });

      // #141: after a MOB the chart shows the route the engine follows
      // again, with the engine's points.
      Future<void> mobThenResume(
        WidgetTester tester, {
        RouteDto? editTo,
      }) async {
        await followR1(tester);
        api.markMob();
        await tester.pumpAndSettle();
        // Suspended: nothing is followed or drawn.
        expect(api.activeId, isNull);
        expect(find.byKey(const Key('routePoint0')), findsNothing);
        if (editTo != null) await api.saveRoute(editTo);
        await api.clearMob(0);
        await tester.pumpAndSettle();
        api.resumeSuspendedRoute();
        await tester.pumpAndSettle();
      }

      testWidgets('route_resumed_after_mob_is_drawn_again_$where', (
        tester,
      ) async {
        await mobThenResume(tester);
        expect(api.activeId, 'r1');
        expect(find.byKey(const Key('routePoint0')), findsOneWidget);
        expect(find.byKey(const Key('routePoint1')), findsOneWidget);
        // The followed route's row is open, with its Stop following.
        await openMenuItem(tester, 'Routes');
        expect(stopLabel(), findsOneWidget);
      });

      testWidgets(
        'route_edited_during_mob_resumes_with_its_new_points_$where',
        (tester) async {
          final edited = RouteDto(
            id: 'r1',
            name: 'Harbour',
            points: [...twoPoints().points, wp('c', 'WP3', 18.95, 72.75)],
          );
          await mobThenResume(tester, editTo: edited);
          expect(api.followedCopy!.points, hasLength(3));
          for (final i in [0, 1, 2]) {
            expect(find.byKey(Key('routePoint$i')), findsOneWidget);
          }
        },
      );

      testWidgets('route_followed_from_the_engine_copy_is_drawn_$where', (
        tester,
      ) async {
        // The data file lost the route during the MOB: the engine resumes
        // its own copy, and the chart draws that, not nothing.
        await followR1(tester);
        api.markMob();
        await tester.pumpAndSettle();
        api.routes.remove('r1');
        await api.clearMob(0);
        await tester.pumpAndSettle();
        api.resumeSuspendedRoute();
        await tester.pumpAndSettle();
        expect(api.activeId, 'r1');
        expect(find.byKey(const Key('routePoint1')), findsOneWidget);
      });

      testWidgets('refused_resume_draws_nothing_$where', (tester) async {
        await followR1(tester);
        api.markMob();
        await tester.pumpAndSettle();
        await api.clearMob(0);
        await tester.pumpAndSettle();
        api.failResume = _storeError;
        expect(api.resumeSuspendedRoute, throwsA(isA<BridgeError>()));
        await tester.pumpAndSettle();
        expect(api.activeId, isNull);
        expect(find.byKey(const Key('routePoint0')), findsNothing);
      });

      testWidgets('unreadable_engine_route_keeps_the_line_$where', (
        tester,
      ) async {
        // Resumed, but the engine's copy cannot be read: the line drawn
        // stays rather than hide a followed route.
        await followR1(tester);
        api.failActiveRoute = _storeError;
        api.activeId = 'r1';
        api.emit(const EngineEventDto(kind: EngineEventKind.follow));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('routePoint0')), findsOneWidget);
      });

      // #142: the arrival at the last point ends following on the chart.
      testWidgets('finished_route_is_cleared_$where', (tester) async {
        await followR1(tester);
        api.activeId = null; // the engine drops a finished route
        api.followedCopy = null;
        api.emit(
          const EngineEventDto(
            kind: EngineEventKind.follow,
            follow: FollowStatusDto(
              nextIndex: 1,
              nextName: 'WP2',
              dtwNm: 0,
              btwDeg: 0,
              xteNm: 0,
              finished: true,
            ),
          ),
        );
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('routePoint0')), findsNothing);
        await openMenuItem(tester, 'Routes');
        await tapRoute(tester, 'r1');
        expect(find.byKey(const Key('activate_r1')), findsOneWidget);
        expect(stopLabel(), findsNothing);
      });
    }
  }

  group('shown route', () {
    RouteDto harbour() => RouteDto(
      id: 'r1',
      name: 'Harbour',
      points: [wp('a', 'WP1', 18.9, 72.8), wp('b', 'WP2', 19.0, 72.7)],
    );
    RouteDto south() => RouteDto(
      id: 'r2',
      name: 'South',
      points: [wp('c', 'WP1', 17.0, 71.0), wp('d', 'WP2', 17.2, 71.2)],
    );

    final shown = find.byType(ShownRouteLayer);
    final bar = find.byKey(const Key('shownRouteBar'));
    final close = find.byKey(const Key('shownRouteClose'));
    final follow = find.byKey(const Key('shownRouteFollow'));
    String? shownId(WidgetTester tester) => shown.evaluate().isEmpty
        ? null
        : tester.widget<ShownRouteLayer>(shown).route.id;

    for (final run in ['comfortable', 'compact', 'linux']) {
      Future<MapController> start(
        WidgetTester tester,
        Size size, {
        ColourModeDto mode = ColourModeDto.day,
        ValueNotifier<GpsOff?>? gpsOff,
      }) async {
        if (run == 'linux') {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        tester.view.physicalSize = size;
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final map = MapController();
        addTearDown(map.dispose);
        await tester.pumpWidget(
          DhruvaApp(
            initialChartView: testView,
            api: api,
            mapController: map,
            initialMode: mode,
            gpsOff: gpsOff,
            initialSize: switch (run) {
              'comfortable' => UiSize.comfortable,
              'compact' => UiSize.compact,
              _ => UiSize.auto,
            },
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        return map;
      }

      const narrowSize = Size(400, 800);
      const wideSize = Size(1280, 800);
      double floor() => run == 'comfortable' ? 48 : 40;

      Future<void> wideRoutes(WidgetTester tester) async {
        final item = find.byKey(const Key('menuPlace_routes'));
        await tester.ensureVisible(item);
        await tester.pumpAndSettle();
        await tester.tap(item);
        await tester.pumpAndSettle();
      }

      Future<void> press(WidgetTester tester, Finder f) async {
        await tester.ensureVisible(f);
        await tester.pumpAndSettle();
        await tester.tap(f);
        await tester.pumpAndSettle();
      }

      Future<void> narrowShow(WidgetTester tester, String id) async {
        await openMenuItem(tester, 'Routes');
        await tapRoute(tester, id);
        await press(tester, find.byKey(Key('show_$id')));
      }

      /// Draw two points on a new route and press Done.
      Future<void> drawTwo(WidgetTester tester) async {
        final c = tester.getCenter(find.byType(FlutterMap));
        await tapChart(tester, c + const Offset(-60, -40));
        await tapChart(tester, c + const Offset(60, 40));
        await tester.tap(find.byKey(const Key('doneButton')));
        await tester.pumpAndSettle();
      }

      testWidgets('wide_open_row_draws_the_route_$run', (tester) async {
        api.routes['r1'] = harbour();
        api.routes['r2'] = south();
        final map = await start(tester, wideSize);
        await wideRoutes(tester);
        expect(shown, findsNothing);
        await tapRoute(tester, 'r1');
        expect(shownId(tester), 'r1');
        expect(find.byKey(const Key('shownPoint1')), findsOneWidget);
        expect(map.camera.center.latitude, closeTo(18.95, 0.2));
        expect(bar, findsNothing);
        expect(find.byKey(const Key('show_r1')), findsNothing);
        // Another row replaces it.
        await tapRoute(tester, 'r2');
        expect(shownId(tester), 'r2');
        expect(map.camera.center.latitude, closeTo(17.1, 0.2));
        // Closing the row removes it.
        await tapRoute(tester, 'r2');
        expect(shown, findsNothing);
        // Leaving the page removes it.
        await tapRoute(tester, 'r1');
        await press(tester, find.byKey(const Key('backButton')));
        expect(shown, findsNothing);
        // New route removes it.
        await wideRoutes(tester);
        await tapRoute(tester, 'r1');
        await press(tester, find.byKey(const Key('newRouteButton')));
        expect(find.byKey(const Key('doneButton')), findsOneWidget);
        expect(shown, findsNothing);
      });

      testWidgets('narrow_show_draws_fits_and_close_removes_$run', (
        tester,
      ) async {
        api.routes['r1'] = harbour();
        final map = await start(tester, narrowSize);
        await openMenuItem(tester, 'Routes');
        await tapRoute(tester, 'r1');
        await press(tester, find.byKey(const Key('show_r1')));
        expect(find.byType(RoutesScreen), findsNothing);
        expect(shownId(tester), 'r1');
        expect(map.camera.center.latitude, closeTo(18.95, 0.2));
        expect(map.camera.center.longitude, closeTo(72.75, 0.2));
        expect(
          find.descendant(of: bar, matching: find.text('Harbour')),
          findsOneWidget,
        );
        expect(
          find.descendant(of: bar, matching: find.textContaining('2 points')),
          findsOneWidget,
        );
        expect(
          find.descendant(of: bar, matching: find.textContaining(' nm')),
          findsOneWidget,
        );
        for (final f in [close, follow]) {
          expect(f.hitTestable(), findsOneWidget);
          expect(tester.getSize(f).height, greaterThanOrEqualTo(floor()));
          expect(tester.getSize(f).width, greaterThanOrEqualTo(floor()));
        }
        expect(
          find.byKey(const Key('mobButton')).hitTestable(),
          findsOneWidget,
        );
        expect(
          tester.getRect(find.byKey(const Key('mobButton'))).bottom,
          lessThanOrEqualTo(tester.getRect(bar).top),
        );
        await press(tester, close);
        expect(bar, findsNothing);
        expect(shown, findsNothing);
      });

      testWidgets('narrow_back_closes_the_bar_$run', (tester) async {
        api.routes['r1'] = harbour();
        await start(tester, narrowSize);
        await narrowShow(tester, 'r1');
        await tester.binding.handlePopRoute();
        await tester.pumpAndSettle();
        expect(bar, findsNothing);
        expect(shown, findsNothing);
      });

      testWidgets('narrow_follow_starts_following_and_removes_the_bar_$run', (
        tester,
      ) async {
        api.routes['r1'] = harbour();
        await start(tester, narrowSize);
        await narrowShow(tester, 'r1');
        await press(tester, follow);
        expect(api.activated, ['r1']);
        expect(bar, findsNothing);
        expect(shown, findsNothing);
        expect(find.byKey(const Key('routePoint0')), findsOneWidget);
      });

      testWidgets('a_refused_follow_keeps_the_bar_$run', (tester) async {
        api.routes['r1'] = harbour();
        await start(tester, narrowSize);
        await narrowShow(tester, 'r1');
        api.routes.remove('r1');
        await press(tester, follow);
        expect(api.activated, isEmpty);
        expect(bar, findsOneWidget);
        expect(tester.takeException(), isNull);
      });

      testWidgets('following_from_the_list_removes_the_bar_$run', (
        tester,
      ) async {
        api.routes['r1'] = harbour();
        api.routes['r2'] = south();
        await start(tester, narrowSize);
        await narrowShow(tester, 'r1');
        await openMenuItem(tester, 'Routes');
        await tapRoute(tester, 'r2');
        await press(tester, find.byKey(const Key('activate_r2')));
        expect(bar, findsNothing);
        expect(shown, findsNothing);
      });

      testWidgets('deleting_the_shown_route_removes_it_narrow_$run', (
        tester,
      ) async {
        api.routes['r1'] = harbour();
        await start(tester, narrowSize);
        await narrowShow(tester, 'r1');
        await openMenuItem(tester, 'Routes');
        await tapRoute(tester, 'r1');
        await routeMore(tester, 'r1', 'delete');
        await press(tester, find.byKey(const Key('confirmDeleteButton')));
        await press(tester, find.byKey(const Key('backButton')));
        expect(bar, findsNothing);
        expect(shown, findsNothing);
      });

      testWidgets('deleting_the_shown_route_removes_it_wide_$run', (
        tester,
      ) async {
        api.routes['r1'] = harbour();
        await start(tester, wideSize);
        await wideRoutes(tester);
        await tapRoute(tester, 'r1');
        await routeMore(tester, 'r1', 'delete');
        await press(tester, find.byKey(const Key('confirmDeleteButton')));
        expect(shown, findsNothing);
      });

      testWidgets('the_followed_route_is_drawn_once_$run', (tester) async {
        api.routes['r1'] = harbour();
        await start(tester, wideSize);
        await wideRoutes(tester);
        await tapRoute(tester, 'r1');
        await press(tester, find.byKey(const Key('activate_r1')));
        expect(shown, findsNothing);
        expect(find.byKey(const Key('routePoint0')), findsOneWidget);
        await tapRoute(tester, 'r1');
        await tapRoute(tester, 'r1');
        expect(shown, findsNothing);
        expect(find.byKey(const Key('routePoint0')), findsOneWidget);
      });

      testWidgets('the_shown_route_is_measured_once_$run', (tester) async {
        api.routes['r1'] = harbour();
        await start(tester, narrowSize);
        await narrowShow(tester, 'r1');
        final leg = (harbour().points[0].pos, harbour().points[1].pos);
        int reads() => api.rangeBearingCalls.where((c) => c == leg).length;
        final before = reads();
        for (var i = 0; i < 3; i++) {
          tester.view.physicalSize = Size(400, 800.0 - 10 * (i + 1));
          await tester.pumpAndSettle();
        }
        expect(bar, findsOneWidget);
        expect(reads(), before);
      });

      testWidgets('stop_on_the_page_beside_draws_the_open_route_$run', (
        tester,
      ) async {
        api.routes['r1'] = harbour();
        api.activeId = 'r1';
        final map = await start(tester, wideSize);
        final at = map.camera.center;
        await wideRoutes(tester);
        expect(find.byKey(const Key('leg_r1_0')), findsOneWidget);
        expect(shown, findsNothing);
        expect(map.camera.center, at);
        await press(tester, find.byKey(const Key('activate_r1')));
        await press(tester, find.byKey(const Key('confirmDeleteButton')));
        expect(api.activeId, isNull);
        expect(shownId(tester), 'r1');
        expect(map.camera.center, at);
      });

      testWidgets('opening_the_followed_row_leaves_the_chart_$run', (
        tester,
      ) async {
        api.routes['r1'] = harbour();
        api.activeId = 'r1';
        final map = await start(tester, wideSize);
        final at = map.camera.center;
        await wideRoutes(tester);
        await tapRoute(tester, 'r1');
        await tapRoute(tester, 'r1');
        expect(map.camera.center, at);
      });

      for (final wide in [false, true]) {
        final layout = wide ? 'wide' : 'narrow';
        testWidgets('done_during_a_mob_stays_put_${layout}_$run', (
          tester,
        ) async {
          final map = await start(tester, wide ? wideSize : narrowSize);
          if (wide) {
            await newRouteFromMenu(tester);
          } else {
            await newRouteFromMenu(tester);
          }
          final c = tester.getCenter(find.byType(FlutterMap));
          await tapChart(tester, c + const Offset(-60, -40));
          await tapChart(tester, c + const Offset(60, 40));
          api.emitMob(
            const MobStateDto(
              active: true,
              marks: [],
              causes: [
                MobCauseDto(kind: MobCauseKind.press, acknowledged: true),
              ],
              sounding: false,
              elapsedS: 5,
              tickSeq: 1,
              restored: false,
              simulatorNote: false,
            ),
          );
          await tester.pumpAndSettle();
          await press(tester, find.byKey(const Key('mobChartButton')));
          // Somewhere else: by the man in the water.
          map.move(const LatLng(10, 60), 9);
          await tester.pumpAndSettle();
          await press(tester, find.byKey(const Key('doneButton')));
          final saved = api.savedRoutes.single;
          expect(find.text('${saved.name} saved'), findsOneWidget);
          expect(map.camera.center.latitude, closeTo(10, 0.5));
          expect(map.camera.center.longitude, closeTo(60, 0.5));
          expect(bar, findsNothing);
          expect(shown, findsNothing);
        });
      }

      testWidgets('done_shows_the_saved_route_narrow_$run', (tester) async {
        await start(tester, narrowSize);
        await newRouteFromMenu(tester);
        await drawTwo(tester);
        final saved = api.savedRoutes.single;
        expect(shownId(tester), saved.id);
        expect(
          find.descendant(of: bar, matching: find.text(saved.name)),
          findsOneWidget,
        );
        // The message is above the bar: Follow can be pressed at once.
        final said = find.descendant(
          of: find.byType(SnackBar),
          matching: find.text('${saved.name} saved'),
        );
        expect(said, findsOneWidget);
        expect(
          tester.getRect(said).bottom,
          lessThanOrEqualTo(tester.getRect(bar).top),
        );
        for (final f in [close, follow]) {
          expect(f.hitTestable(), findsOneWidget);
        }
      });

      testWidgets('done_shows_the_saved_route_wide_$run', (tester) async {
        // Enough routes that a new one is far down the list.
        for (var i = 0; i < 30; i++) {
          api.routes['old$i'] = RouteDto(
            id: 'old$i',
            name: 'Old $i',
            points: harbour().points,
          );
        }
        await start(tester, wideSize);
        await newRouteFromMenu(tester);
        await drawTwo(tester);
        final saved = api.savedRoutes.single;
        expect(find.byType(RoutesScreen), findsOneWidget);
        expect(
          find.byKey(Key('activate_${saved.id}')).hitTestable(),
          findsOneWidget,
        );
        expect(shownId(tester), saved.id);
        expect(bar, findsNothing);
        await press(tester, find.byKey(const Key('backButton')));
        expect(shown, findsNothing);
      });

      for (final wide in [false, true]) {
        final layout = wide ? 'wide' : 'narrow';
        testWidgets('done_on_the_followed_route_shows_nothing_${layout}_$run', (
          tester,
        ) async {
          api.routes['r1'] = harbour();
          await start(tester, wide ? wideSize : narrowSize);
          if (wide) {
            await wideRoutes(tester);
          } else {
            await openMenuItem(tester, 'Routes');
          }
          await tapRoute(tester, 'r1');
          await press(tester, find.byKey(const Key('activate_r1')));
          if (!wide) await openMenuItem(tester, 'Routes');
          await press(tester, find.byKey(const Key('edit_r1')));
          final c = tester.getCenter(find.byType(FlutterMap));
          await tapChart(tester, c + const Offset(0, 100));
          await tester.tap(find.byKey(const Key('doneButton')));
          await tester.pumpAndSettle();
          expect(api.savedRoutes, hasLength(1));
          expect(shown, findsNothing);
          expect(bar, findsNothing);
          expect(find.byType(RoutesScreen), findsNothing);
        });
      }

      testWidgets('window_crossing_the_cut_off_throws_nothing_$run', (
        tester,
      ) async {
        api.routes['r1'] = harbour();
        await start(tester, wideSize);
        await wideRoutes(tester);
        await tapRoute(tester, 'r1');
        tester.view.physicalSize = narrowSize;
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        expect(shown, findsNothing);
        tester.view.physicalSize = wideSize;
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        // Shown on a phone, then widened: the bar stays and still closes.
        tester.view.physicalSize = narrowSize;
        await tester.pumpAndSettle();
        await press(tester, find.byKey(const Key('backButton')));
        await narrowShow(tester, 'r1');
        tester.view.physicalSize = wideSize;
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        expect(shownId(tester), 'r1');
        await press(tester, close);
        expect(shown, findsNothing);
      });

      testWidgets('two_quick_taps_draw_the_later_route_$run', (tester) async {
        final gated = GatedRouteApi();
        api = gated;
        api.routes['r1'] = harbour();
        api.routes['r2'] = south();
        await start(tester, wideSize);
        await wideRoutes(tester);
        final first = gated.gates['r1'] = Completer<void>();
        await tapRoute(tester, 'r1');
        await tapRoute(tester, 'r2');
        first.complete();
        await tester.pumpAndSettle();
        expect(shownId(tester), 'r2');
        expect(find.byKey(const Key('activate_r2')), findsOneWidget);
        expect(find.byKey(const Key('activate_r1')), findsNothing);
      });

      testWidgets('the_bar_steps_aside_for_picks_and_plugin_sheets_$run', (
        tester,
      ) async {
        const id = 'org.example.harbours';
        api.routes['r1'] = harbour();
        await installInto(
          api,
          offerOf(
            manifest: manifestOf(id: id, name: 'Harbours'),
          ),
        );
        api.pluginPanelList = [
          const PluginPanelInfoDto(
            menu: false,
            plugin: id,
            panel: 'list',
            title: '',
          ),
        ];
        UiNodeDto item(
          String id,
          UiKindDto kind, [
          List<UiNodeDto> children = const [],
        ]) => UiNodeDto(
          id: id,
          kind: kind,
          children: children,
          label: id,
          facts: const [],
          columns: const [],
          rows: const [],
          options: const [],
          cells: const [],
          hints: const [],
          pickRows: const [],
        );
        api.panels[(id, 'list')] = item('root', UiKindDto.column, [
          item('pos', UiKindDto.position),
          item('a', UiKindDto.area),
        ]);
        api.chartButtonList = [
          const ChartButtonDto(
            plugin: id,
            id: 'list',
            label: [
              UiCellDto(kind: UiCellKind.text, text: 'List', fieldIds: []),
            ],
            level: PluginLevelDto.info,
            opens: 'list',
            outsideOnly: false,
          ),
        ];
        await start(tester, narrowSize);
        await narrowShow(tester, 'r1');
        await press(tester, find.byKey(const Key('chartButton_${id}_list')));
        expect(_pluginPanel, findsOneWidget);
        expect(bar, findsNothing);
        await press(tester, find.text('Pick'));
        expect(find.byKey(const Key('placePickBar')), findsOneWidget);
        expect(bar, findsNothing);
        await press(tester, find.byKey(const Key('placePickCancel')));
        await press(tester, find.byKey(const Key('areaDraw_a')));
        expect(find.byKey(const Key('areaDoneButton')), findsOneWidget);
        expect(bar, findsNothing);
        await press(tester, find.byKey(const Key('areaCancelButton')));
        await press(tester, find.byKey(const Key('pluginPanelClose')));
        expect(bar, findsOneWidget);
        expect(shownId(tester), 'r1');
      });

      for (final mode in [ColourModeDto.day, ColourModeDto.night]) {
        testWidgets('bar_has_no_filled_button_at_night_${mode.name}_$run', (
          tester,
        ) async {
          api.routes['r1'] = harbour();
          await start(tester, narrowSize, mode: mode);
          await narrowShow(tester, 'r1');
          expectOnlyMobFilledAtNight(
            tester,
            bar,
            night: mode == ColourModeDto.night,
          );
        });
      }

      for (final size in const [Size(360, 640), Size(640, 360)]) {
        testWidgets('bar_under_safety_strips_'
            '${size.width.toInt()}x${size.height.toInt()}_$run', (
          tester,
        ) async {
          api.routes['r1'] = harbour();
          final gps = ValueNotifier<GpsOff?>(null);
          addTearDown(gps.dispose);
          await start(tester, const Size(400, 800), gpsOff: gps);
          await narrowShow(tester, 'r1');
          gps.value = GpsOff.locationOff;
          api.simulating.value = true;
          api.s52RestoreErrorText = 'Saved depths could not be read.';
          api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
          tester.view.physicalSize = size;
          await tester.pumpAndSettle();
          expect(tester.takeException(), isNull);
          expect(find.byType(SimulatorBanner), findsOneWidget);
        });
      }

      for (final (name, size, scale) in const [
        ('phone_upright', Size(360, 640), 1.0),
        ('phone_sideways', Size(640, 360), 1.0),
        ('narrow_x2', Size(600, 900), 2.0),
        ('narrow_sideways_x2', Size(850, 600), 2.0),
      ]) {
        testWidgets('bar_fits_${name}_$run', (tester) async {
          api.routes['r1'] = harbour();
          await start(tester, const Size(400, 800));
          await narrowShow(tester, 'r1');
          tester.platformDispatcher.textScaleFactorTestValue = scale;
          addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
          tester.view.physicalSize = size;
          await tester.pumpAndSettle();
          expect(tester.takeException(), isNull);
          expect(close.hitTestable(), findsOneWidget);
          expect(follow.hitTestable(), findsOneWidget);
          expect(
            find.byKey(const Key('mobButton')).hitTestable(),
            findsOneWidget,
          );
        });
      }
    }
  });

  group('following', () {
    RouteDto five() => RouteDto(
      id: 'r1',
      name: 'Harbour',
      points: [
        for (var i = 0; i < 5; i++)
          wp('p$i', 'WP${i + 1}', 18.9 + i * 0.02, 72.8 - i * 0.02),
      ],
    );
    const status = FollowStatusDto(
      nextIndex: 1,
      nextName: 'WP2',
      dtwNm: 1.5,
      btwDeg: 90,
      xteNm: 0.1,
      finished: false,
    );
    final line = find.byKey(const Key('followLine'));
    final lineStop = find.byKey(const Key('followStop'));
    final keep = find.byKey(const Key('cancelButton'));
    final question = find.text('Stop following?');
    final undo = find.byKey(const Key('messageAction'));
    final skip = find.byKey(const Key('skip_r1'));

    for (final run in ['comfortable', 'compact', 'linux']) {
      for (final wide in [false, true]) {
        final where = '${wide ? 'wide' : 'narrow'}_$run';

        Future<void> start(
          WidgetTester tester, {
          bool following = true,
          bool folded = false,
        }) async {
          if (run == 'linux') {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            addTearDown(() => debugDefaultTargetPlatformOverride = null);
          }
          tester.view.physicalSize = wide
              ? const Size(1280, 800)
              : const Size(400, 800);
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          api.routes['r1'] = five();
          if (following) {
            api.activeId = 'r1';
            api.activeNext = 1;
          }
          await tester.pumpWidget(
            DhruvaApp(
              initialChartView: testView,
              api: api,
              initialInstrumentsFolded: folded,
              initialSize: switch (run) {
                'comfortable' => UiSize.comfortable,
                'compact' => UiSize.compact,
                _ => UiSize.auto,
              },
            ),
          );
          await tester.pumpAndSettle();
        }

        Future<void> press(WidgetTester tester, Finder f) async {
          await tester.ensureVisible(f);
          await tester.pumpAndSettle();
          await tester.tap(f);
          await tester.pumpAndSettle();
        }

        Future<void> routesPage(WidgetTester tester) async {
          if (wide) {
            await press(tester, find.byKey(const Key('menuPlace_routes')));
          } else {
            await openMenuItem(tester, 'Routes');
          }
        }

        void expectLine(WidgetTester tester, int point) {
          expect(line, findsOneWidget);
          for (final t in ['Harbour', 'To point $point of 5', 'Stop']) {
            expect(
              find.descendant(of: line, matching: find.text(t)),
              findsOneWidget,
              reason: t,
            );
          }
        }

        testWidgets('the_line_after_a_restart_with_no_gps_and_a_fix_$where', (
          tester,
        ) async {
          await start(tester);
          expectLine(tester, 2);
          api.emitFix(
            const PositionFixDto(
              pos: LatLonDto(lat: 18.9, lon: 72.8),
              sogKn: 5,
              cogDeg: 45,
              accuracyM: 5,
              timeMs: 1766000000000,
              source: FixSourceDto.device,
            ),
          );
          api.follow = status;
          api.emit(
            const EngineEventDto(kind: EngineEventKind.follow, follow: status),
          );
          await tester.pumpAndSettle();
          expectLine(tester, 2);
          api.emitPositionOld();
          await tester.pumpAndSettle();
          expectLine(tester, 2);
          // The engine's next point, not the status numbers'.
          api.activeNext = 3;
          api.emit(
            const EngineEventDto(kind: EngineEventKind.follow, follow: status),
          );
          await tester.pumpAndSettle();
          expectLine(tester, 4);
        });

        testWidgets('the_line_stays_with_the_numbers_folded_$where', (
          tester,
        ) async {
          await start(tester, folded: true);
          expectLine(tester, 2);
          expect(tester.takeException(), isNull);
        });

        testWidgets('follow_brings_the_line_and_stop_asks_$where', (
          tester,
        ) async {
          await start(tester, following: false);
          expect(line, findsNothing);
          await routesPage(tester);
          await tapRoute(tester, 'r1');
          await press(tester, find.byKey(const Key('activate_r1')));
          expectLine(tester, 1);
          await press(tester, lineStop);
          expect(question, findsOneWidget);
          expect(find.text('Harbour stays in your routes.'), findsOneWidget);
          await press(tester, keep);
          expect(api.deactivations, 0);
          expectLine(tester, 1);
          await press(tester, lineStop);
          await confirmStop(tester);
          expect(api.activeId, isNull);
          expect(line, findsNothing);
          expect(find.text('Stopped following'), findsOneWidget);
        });

        testWidgets('a_refused_stop_keeps_the_line_$where', (tester) async {
          await start(tester);
          api.failDeactivate = _storeError;
          await press(tester, lineStop);
          await confirmStop(tester);
          expectLine(tester, 2);
          expect(find.text('database locked'), findsOneWidget);
          expect(find.text('Stopped following'), findsNothing);
        });

        testWidgets('stop_on_the_page_asks_too_$where', (tester) async {
          await start(tester);
          await routesPage(tester);
          await press(tester, find.byKey(const Key('activate_r1')));
          expect(question, findsOneWidget);
          await press(tester, keep);
          expect(api.deactivations, 0);
          expect(stopLabel(), findsOneWidget);
        });

        testWidgets('the_line_goes_on_arrival_and_delete_$where', (
          tester,
        ) async {
          await start(tester);
          api.activeId = null;
          api.emit(
            const EngineEventDto(
              kind: EngineEventKind.follow,
              follow: FollowStatusDto(
                nextIndex: 4,
                nextName: 'WP5',
                dtwNm: 0,
                btwDeg: 0,
                xteNm: 0,
                finished: true,
              ),
            ),
          );
          await tester.pumpAndSettle();
          expect(line, findsNothing);
          await api.activateRoute('r1');
          await tester.pumpAndSettle();
          expectLine(tester, 1);
          await api.deleteRoute('r1');
          await tester.pumpAndSettle();
          expect(line, findsNothing);
          expect(tester.takeException(), isNull);
        });

        testWidgets('the_line_goes_for_a_mob_and_comes_back_$where', (
          tester,
        ) async {
          await start(tester);
          api.markMob();
          await tester.pumpAndSettle();
          expect(
            find.byKey(const Key('followLine'), skipOffstage: false),
            findsNothing,
          );
          await api.clearMob(0);
          await tester.pumpAndSettle();
          api.resumeSuspendedRoute();
          await tester.pumpAndSettle();
          expect(line, findsOneWidget);
        });

        testWidgets('an_open_question_goes_with_the_route_$where', (
          tester,
        ) async {
          await start(tester);
          await press(tester, lineStop);
          api.activeId = null;
          api.emit(const EngineEventDto(kind: EngineEventKind.follow));
          await tester.pumpAndSettle();
          expect(question, findsNothing);
          expect(line, findsNothing);
          expect(api.deactivations, 0);
          expect(tester.takeException(), isNull);
        });

        testWidgets('a_question_from_the_page_goes_with_the_route_$where', (
          tester,
        ) async {
          await start(tester);
          await routesPage(tester);
          await press(tester, find.byKey(const Key('activate_r1')));
          api.activeId = null;
          api.emit(const EngineEventDto(kind: EngineEventKind.follow));
          await tester.pumpAndSettle();
          expect(question, findsNothing);
          expect(find.byType(RoutesScreen), findsOneWidget);
          expect(api.deactivations, 0);
          expect(tester.takeException(), isNull);
        });

        testWidgets('the_name_opens_routes_at_the_route_$where', (
          tester,
        ) async {
          await start(tester);
          await press(tester, find.byKey(const Key('followLineOpen')));
          expect(find.byType(RoutesScreen), findsOneWidget);
          expect(find.byKey(const Key('leg_r1_0')), findsOneWidget);
          for (final k in ['activate_r1', 'skip_r1', 'edit_r1']) {
            expect(find.byKey(Key(k)), findsOneWidget, reason: k);
          }
          expect(stopLabel(), findsOneWidget);
          expect(followingRow, findsOneWidget);
          if (wide) {
            // Again: still one page, not two.
            await press(tester, find.byKey(const Key('followLineOpen')));
            expect(find.byType(RoutesScreen), findsOneWidget);
          }
        });

        testWidgets('skip_goes_on_and_undo_goes_back_$where', (tester) async {
          await start(tester);
          await routesPage(tester);
          await press(tester, skip);
          expect(api.goToCalls, [('r1', 1, 2)]);
          expect(find.text('Now to point 3'), findsOneWidget);
          await press(tester, undo);
          expect(api.goToCalls.last, ('r1', 2, 1));
          expect(api.activeNext, 1);
          expect(tester.takeException(), isNull);
        });

        testWidgets('skip_names_where_it_landed_and_undo_works_$where', (
          tester,
        ) async {
          await start(tester);
          await routesPage(tester);
          // The boat had already reached the point skipped to.
          api.goToLands = 3;
          await press(tester, skip);
          expect(find.text('Now to point 4'), findsOneWidget);
          await press(tester, undo);
          expect(api.goToCalls.last, ('r1', 3, 1));
          expect(api.activeNext, 1);
          expect(find.text('The next point has changed'), findsNothing);
        });

        testWidgets('a_refused_skip_or_undo_says_why_$where', (tester) async {
          await start(tester);
          await routesPage(tester);
          const why = BridgeError(
            kind: BridgeErrorKind.invalidInput,
            message: 'The next point has changed',
          );
          api.failGoTo = why;
          await press(tester, skip);
          expect(find.text(why.message), findsOneWidget);
          expect(find.textContaining('Now to point'), findsNothing);
          expect(api.activeNext, 1);
          api.failGoTo = null;
          await press(tester, skip);
          api.failGoTo = why;
          await press(tester, undo);
          expect(find.text(why.message), findsOneWidget);
          expect(api.activeNext, 2);
        });

        testWidgets('skip_is_off_at_the_last_point_$where', (tester) async {
          await start(tester);
          await routesPage(tester);
          api.activeNext = 4;
          api.emit(const EngineEventDto(kind: EngineEventKind.follow));
          await tester.pumpAndSettle();
          expect(tester.widget<OutlinedButton>(skip).enabled, isFalse);
        });

        testWidgets('legs_done_are_grey_and_the_current_bold_$where', (
          tester,
        ) async {
          await start(tester);
          api.activeNext = 2;
          await routesPage(tester);
          TextStyle style(int i) =>
              tester.widget<Text>(find.byKey(Key('leg_r1_$i'))).style!;
          final grey = Theme.of(
            tester.element(find.byKey(const Key('leg_r1_0'))),
          ).extension<DhruvaColors>()!.stale;
          expect(style(0).color, grey);
          expect(style(1).fontWeight, FontWeight.w700);
          expect(style(2).fontWeight, isNot(FontWeight.w700));
          expect(style(2).color, isNot(grey));
        });

        testWidgets('no_leg_is_bold_on_the_way_to_the_first_point_$where', (
          tester,
        ) async {
          await start(tester);
          api.activeNext = 0;
          await routesPage(tester);
          final grey = Theme.of(
            tester.element(find.byKey(const Key('leg_r1_0'))),
          ).extension<DhruvaColors>()!.stale;
          for (var i = 0; i < 3; i++) {
            final style = tester
                .widget<Text>(find.byKey(Key('leg_r1_$i')))
                .style!;
            expect(style.fontWeight, isNot(FontWeight.w700), reason: 'leg $i');
            expect(style.color, isNot(grey), reason: 'leg $i');
          }
          // On the way to the second point, the first leg is being sailed.
          api.activeNext = 1;
          api.emit(const EngineEventDto(kind: EngineEventKind.follow));
          await tester.pumpAndSettle();
          expect(
            tester
                .widget<Text>(find.byKey(const Key('leg_r1_0')))
                .style!
                .fontWeight,
            FontWeight.w700,
          );
        });
      }
    }
  });
}

/// Say yes to "Stop following?".
Future<void> confirmStop(WidgetTester tester) async {
  await tester.tap(find.byKey(const Key('confirmDeleteButton')));
  await tester.pumpAndSettle();
}

/// [getRoute] waits for [gates], to answer two taps out of order.
class GatedRouteApi extends FakeEngineApi {
  final gates = <String, Completer<void>>{};

  @override
  Future<RouteDto> getRoute(String id) async {
    await gates[id]?.future;
    return super.getRoute(id);
  }
}

/// The followed route's Stop button, on its open row.
Finder stopLabel() => find.descendant(
  of: find.byKey(const Key('activate_r1')),
  matching: find.text('Stop'),
);

/// The followed route's row, by the first word of its grey line.
final followingRow = find.textContaining('Following · ');

const _storeError = BridgeError(
  kind: BridgeErrorKind.store,
  message: 'database locked',
);
