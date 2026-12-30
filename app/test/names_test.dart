// SPDX-License-Identifier: GPL-3.0-or-later

// The names of new routes and tracks, and Rename.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/overlays.dart';
import 'package:dhruva/marks/mark_here.dart';
import 'package:dhruva/routes/follow_line.dart';
import 'package:dhruva/routes/shown_route_bar.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';
import 'helpers/menu_pages.dart';

class _Api extends FakeEngineApi {
  /// When set, [suggestRouteName] waits for it.
  Completer<void>? suggestGate;
  bool failSuggest = false;

  @override
  Future<String> suggestRouteName(
    LatLonDto from,
    LatLonDto to,
    String fallback,
  ) async {
    final name = await super.suggestRouteName(from, to, fallback);
    if (suggestGate != null) await suggestGate!.future;
    if (failSuggest) {
      throw const BridgeError(kind: BridgeErrorKind.store, message: 'busy');
    }
    return name;
  }
}

/// "Route 30 Dec 14:32", whatever the day is.
final _stamped = RegExp(r'^(Route|Track) \d{1,2} [A-Z][a-z]{2} \d\d:\d\d$');

RouteDto _route(String id, String name) => RouteDto(
  id: id,
  name: name,
  points: const [
    WaypointDto(id: 'a', name: 'WP1', pos: LatLonDto(lat: 18.9, lon: 72.8)),
    WaypointDto(id: 'b', name: 'WP2', pos: LatLonDto(lat: 18.95, lon: 72.85)),
  ],
);

const _track = TrackDto(
  id: 't1',
  name: 'Morning',
  points: [
    TrackPointDto(pos: LatLonDto(lat: 18.9, lon: 72.8)),
    TrackPointDto(pos: LatLonDto(lat: 18.95, lon: 72.85)),
  ],
);

void main() {
  late _Api api;

  setUp(() => api = _Api());
  tearDown(() => api.close());

  test('the time text of new names', () {
    final at = DateTime(2026, 12, 30, 14, 32);
    expect(stampText(at), '30 Dec 14:32');
    expect(stampText(DateTime(2026, 1, 3, 4, 5)), '3 Jan 04:05');
    expect(markHereName(at), 'Mark 30 Dec 14:32');
  });

  Future<void> settle(WidgetTester tester) async {
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pump(const Duration(milliseconds: 400));
  }

  Future<void> pumpApp(
    WidgetTester tester, {
    Size size = const Size(412, 915),
    UiSize ui = UiSize.comfortable,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(initialChartView: testView, api: api, initialSize: ui),
    );
    await settle(tester);
  }

  Future<void> fromMenu(WidgetTester tester, String key) async {
    final menu = find.byKey(const Key('menuButton'));
    if (menu.evaluate().isNotEmpty) {
      await tester.tap(menu);
      await tester.pumpAndSettle();
    }
    final item = find.byKey(Key(key));
    await tester.ensureVisible(item);
    await tester.pumpAndSettle();
    await tester.tap(item);
    await tester.pumpAndSettle();
  }

  Future<void> tapChart(WidgetTester tester, Offset by) async {
    await tester.tapAt(tester.getCenter(find.byType(FlutterMap)) + by);
    await tester.pump(const Duration(milliseconds: 500));
  }

  Future<void> drawRoute(WidgetTester tester) async {
    await newRouteFromMenu(tester);
    await tapChart(tester, const Offset(-100, -150));
    await tapChart(tester, const Offset(0, -100));
    await tapChart(tester, const Offset(100, -50));
  }

  final done = find.byKey(const Key('doneButton'));

  group('new names', () {
    testWidgets('a route takes the suggested name', (tester) async {
      api.suggestedRouteName = 'Mark 1 to Fuel dock';
      await pumpApp(tester);
      await drawRoute(tester);
      await tester.tap(done);
      await tester.pumpAndSettle();
      final saved = api.savedRoutes.single;
      expect(saved.name, 'Mark 1 to Fuel dock');
      final (from, to, fallback) = api.suggestRouteNameCalls.single;
      expect(from, saved.points.first.pos);
      expect(to, saved.points.last.pos);
      expect(fallback, matches(_stamped));
      expect(fallback, startsWith('Route '));
      expect(find.byKey(const Key('cancelEditButton')), findsNothing);
    });

    testWidgets('a failed suggestion saves with the fallback', (tester) async {
      api.failSuggest = true;
      await pumpApp(tester);
      await drawRoute(tester);
      await tester.tap(done);
      await tester.pumpAndSettle();
      expect(api.savedRoutes.single.name, matches(_stamped));
      expect(find.byKey(const Key('cancelEditButton')), findsNothing);
    });

    testWidgets('Done twice while waiting saves once', (tester) async {
      final gate = api.suggestGate = Completer<void>();
      await pumpApp(tester);
      await drawRoute(tester);
      await tester.tap(done);
      await tester.pump();
      await tester.tap(done);
      await tester.pump();
      gate.complete();
      await tester.pumpAndSettle();
      expect(api.savedRoutes, hasLength(1));
      expect(api.suggestRouteNameCalls, hasLength(1));
      expect(tester.takeException(), isNull);
    });

    testWidgets('cancelled while waiting: nothing is saved', (tester) async {
      final gate = api.suggestGate = Completer<void>();
      await pumpApp(tester);
      await drawRoute(tester);
      await tester.tap(done);
      await tester.pump();
      await tester.tap(find.byKey(const Key('cancelEditButton')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('confirmDeleteButton')));
      await tester.pumpAndSettle();
      gate.complete();
      await tester.pumpAndSettle();
      expect(api.savedRoutes, isEmpty);
      expect(tester.takeException(), isNull);
    });

    testWidgets('the screen gone while waiting: nothing', (tester) async {
      final gate = api.suggestGate = Completer<void>();
      await pumpApp(tester);
      await drawRoute(tester);
      await tester.tap(done);
      await tester.pump();
      await tester.pumpWidget(const SizedBox());
      gate.complete();
      await tester.pumpAndSettle();
      expect(api.savedRoutes, isEmpty);
      expect(tester.takeException(), isNull);
    });

    testWidgets('a saved route keeps its name when edited', (tester) async {
      api.routes['r1'] = _route('r1', 'Harbour');
      await pumpApp(tester);
      await fromMenu(tester, 'menuPlace_routes');
      await tester.tap(find.text('Harbour'));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('edit_r1')));
      await tester.pumpAndSettle();
      await tester.tap(done);
      await tester.pumpAndSettle();
      expect(api.savedRoutes.single.name, 'Harbour');
      expect(api.suggestRouteNameCalls, isEmpty);
    });

    testWidgets('a track is named with the time', (tester) async {
      await pumpApp(tester);
      api.emitFix(
        const PositionFixDto(
          pos: LatLonDto(lat: 18.9, lon: 72.83),
          timeMs: 1766000000000,
          source: FixSourceDto.device,
        ),
      );
      await settle(tester);
      await toggleTrackFromMenu(tester);
      expect(api.startedTracks.single, matches(_stamped));
      expect(api.startedTracks.single, startsWith('Track '));
    });
  });

  Finder rowTap(String row) => find
      .descendant(of: find.byKey(Key(row)), matching: find.byType(InkWell))
      .first;

  Finder more(String row) => find.descendant(
    of: find.byKey(Key(row)),
    matching: find.byTooltip('More'),
  );

  Finder inRow(String row, String text) =>
      find.descendant(of: find.byKey(Key(row)), matching: find.text(text));

  /// Open Rename from the row's ⋯ menu.
  Future<void> openRename(WidgetTester tester, String row, String id) async {
    if (more(row).evaluate().isEmpty) {
      await tester.tap(rowTap(row));
      await tester.pumpAndSettle();
    }
    await tester.tap(more(row));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(Key('rename_$id')));
    await tester.pumpAndSettle();
  }

  Future<void> save(WidgetTester tester, String name) async {
    await tester.enterText(find.byKey(const Key('nameField')), name);
    await tester.tap(find.byKey(const Key('okButton')));
    await tester.pumpAndSettle();
  }

  group('rename', () {
    for (final (ui, size) in [
      (UiSize.comfortable, const Size(412, 915)),
      (UiSize.comfortable, const Size(1366, 768)),
      (UiSize.compact, const Size(1366, 768)),
      (UiSize.compact, const Size(412, 915)),
    ]) {
      final name = '${ui.name} ${size.width.toInt()}';

      testWidgets('a route: $name', (tester) async {
        if (ui == UiSize.compact) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        }
        try {
          api.routes['r1'] = _route('r1', 'Harbour');
          await pumpApp(tester, size: size, ui: ui);
          await fromMenu(tester, 'menuPlace_routes');
          await tester.tap(rowTap('routeRow_r1'));
          await tester.pumpAndSettle();
          await tester.tap(more('routeRow_r1'));
          await tester.pumpAndSettle();
          // Rename is the first item.
          final rename = tester.getRect(find.byKey(const Key('rename_r1')));
          final export = tester.getRect(find.byKey(const Key('export_r1')));
          expect(rename.top, lessThan(export.top));
          expect(
            rename.height,
            greaterThanOrEqualTo(ui == UiSize.comfortable ? 48 : 40),
          );
          await tester.tap(find.byKey(const Key('rename_r1')));
          await tester.pumpAndSettle();
          expect(find.text('Rename route'), findsOneWidget);
          expect(find.text('Save'), findsOneWidget);
          await save(tester, '  Fuel run ');
          expect(api.routeRenames, [('r1', 'Fuel run')]);
          expect(inRow('routeRow_r1', 'Fuel run'), findsOneWidget);
          // Still open.
          expect(find.byKey(const Key('edit_r1')), findsOneWidget);
          expect(tester.takeException(), isNull);
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      });

      testWidgets('a track: $name', (tester) async {
        if (ui == UiSize.compact) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        }
        try {
          api.tracks['t1'] = _track;
          await pumpApp(tester, size: size, ui: ui);
          await fromMenu(tester, 'menuPlace_tracks');
          await openRename(tester, 'trackRow_t1', 't1');
          expect(find.text('Rename track'), findsOneWidget);
          await save(tester, 'Evening');
          expect(api.trackRenames, [('t1', 'Evening')]);
          expect(inRow('trackRow_t1', 'Evening'), findsOneWidget);
          expect(find.byKey(const Key('export_t1')), findsOneWidget);
          expect(tester.takeException(), isNull);
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      });
    }

    testWidgets('blank, unchanged and Cancel do nothing', (tester) async {
      api.routes['r1'] = _route('r1', 'Harbour');
      await pumpApp(tester);
      await fromMenu(tester, 'menuPlace_routes');
      for (final name in ['   ', 'Harbour', ' Harbour ']) {
        await openRename(tester, 'routeRow_r1', 'r1');
        await save(tester, name);
      }
      await openRename(tester, 'routeRow_r1', 'r1');
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(api.routeRenames, isEmpty);
      expect(inRow('routeRow_r1', 'Harbour'), findsOneWidget);
    });

    testWidgets('a failed route rename is told, the name stays', (
      tester,
    ) async {
      api.routes['r1'] = _route('r1', 'Harbour');
      api.failRename = const BridgeError(
        kind: BridgeErrorKind.store,
        message: 'Disk full',
      );
      await pumpApp(tester);
      await fromMenu(tester, 'menuPlace_routes');
      await openRename(tester, 'routeRow_r1', 'r1');
      await save(tester, 'Fuel run');
      expect(find.text('Disk full'), findsOneWidget);
      expect(inRow('routeRow_r1', 'Harbour'), findsOneWidget);
      expect(find.text('Fuel run'), findsNothing);
    });

    testWidgets('a failed track rename is told, the name stays', (
      tester,
    ) async {
      api.tracks['t1'] = _track;
      api.failRename = const BridgeError(
        kind: BridgeErrorKind.store,
        message: 'Disk full',
      );
      await pumpApp(tester);
      await fromMenu(tester, 'menuPlace_tracks');
      await openRename(tester, 'trackRow_t1', 't1');
      await save(tester, 'Evening');
      expect(find.text('Disk full'), findsOneWidget);
      expect(inRow('trackRow_t1', 'Morning'), findsOneWidget);
    });

    testWidgets('the followed route: the line, and still followed', (
      tester,
    ) async {
      api.routes['r1'] = _route('r1', 'Harbour');
      await api.activateRoute('r1');
      api.activeNext = 1;
      await pumpApp(tester);
      await fromMenu(tester, 'menuPlace_routes');
      await openRename(tester, 'routeRow_r1', 'r1');
      await save(tester, 'Fuel run');
      expect(inRow('routeRow_r1', 'Fuel run'), findsOneWidget);
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      expect(
        tester.widget<FollowLine>(find.byType(FollowLine)).name,
        'Fuel run',
      );
      expect(
        tester
            .widget<ActiveRouteLayer>(find.byType(ActiveRouteLayer))
            .route
            .name,
        'Fuel run',
      );
      expect(api.activeId, 'r1');
      expect(api.activeNext, 1);
      expect(api.activated, ['r1']);
      expect(api.deactivations, 0);
    });

    testWidgets('a followed route not on the first page', (tester) async {
      for (var i = 0; i < 120; i++) {
        api.routes['x$i'] = _route('x$i', 'Other $i');
      }
      api.routes['r1'] = _route('r1', 'Harbour');
      await api.activateRoute('r1');
      await pumpApp(tester);
      await fromMenu(tester, 'menuPlace_routes');
      await openRename(tester, 'routeRow_r1', 'r1');
      await save(tester, 'Fuel run');
      expect(inRow('routeRow_r1', 'Fuel run'), findsOneWidget);
    });

    testWidgets('the shown route: its bar', (tester) async {
      api.routes['r1'] = _route('r1', 'Harbour');
      await pumpApp(tester);
      await fromMenu(tester, 'menuPlace_routes');
      await tester.tap(rowTap('routeRow_r1'));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('show_r1')));
      await tester.pumpAndSettle();
      expect(find.byType(ShownRouteBar), findsOneWidget);
      await fromMenu(tester, 'menuPlace_routes');
      await openRename(tester, 'routeRow_r1', 'r1');
      await save(tester, 'Fuel run');
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      expect(
        tester.widget<ShownRouteBar>(find.byType(ShownRouteBar)).route.name,
        'Fuel run',
      );
    });

    testWidgets('beside the chart: the shown route and track', (tester) async {
      api.routes['r1'] = _route('r1', 'Harbour');
      api.tracks['t1'] = _track;
      await pumpApp(tester, size: const Size(1366, 768));
      await fromMenu(tester, 'menuPlace_tracks');
      await tester.tap(rowTap('trackRow_t1'));
      await tester.pumpAndSettle();
      await openRename(tester, 'trackRow_t1', 't1');
      await save(tester, 'Evening');
      expect(
        tester.widget<TrackLayer>(find.byType(TrackLayer)).track.name,
        'Evening',
      );
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      await fromMenu(tester, 'menuPlace_routes');
      await openRename(tester, 'routeRow_r1', 'r1');
      await save(tester, 'Fuel run');
      expect(
        tester.widget<ShownRouteLayer>(find.byType(ShownRouteLayer)).route.name,
        'Fuel run',
      );
    });

    testWidgets('the track being recorded goes on', (tester) async {
      api.tracks['t1'] = _track;
      api.recording = 't1';
      await pumpApp(tester);
      await fromMenu(tester, 'menuPlace_tracks');
      await openRename(tester, 'trackRow_t1', 't1');
      await save(tester, 'Evening');
      expect(inRow('trackRow_t1', 'Evening'), findsOneWidget);
      expect(api.recording, 't1');
      expect(api.stops, 0);
    });
  });
}
