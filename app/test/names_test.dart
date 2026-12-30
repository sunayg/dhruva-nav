// SPDX-License-Identifier: GPL-3.0-or-later

// The names of new routes and tracks.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/marks/mark_here.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';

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
    await fromMenu(tester, 'menuNewRoute');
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
      await fromMenu(tester, 'menuTrack');
      expect(api.startedTracks.single, matches(_stamped));
      expect(api.startedTracks.single, startsWith('Track '));
    });
  });
}
