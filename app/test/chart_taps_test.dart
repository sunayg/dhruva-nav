// SPDX-License-Identifier: GPL-3.0-or-later

// A tap opens only what is drawn. A hold (finger or pen) or a right click
// opens the menu for the place; a hold with the mouse does nothing.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_objects_sheet.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/test_view.dart';

const _cell = CellSummaryDto(
  name: 'US5NY1BE',
  edition: 3,
  update: 2,
  issueDate: '20260101',
  scale: 22000,
);
const _buoy = ChartObjectDto(
  classAcronym: 'BOYLAT',
  className: 'Lateral buoy',
  name: 'Gong 4',
  kind: 'Red buoy',
  prim: 'point',
  attributes: [],
);

/// Open water over a depth area: a cell, nothing drawn.
const _water = ObjectsAtDto(
  cell: _cell,
  objects: [],
  depthMinM: 5,
  depthMaxM: 10,
);
const _onBuoy = ObjectsAtDto(
  cell: _cell,
  objects: [_buoy],
  main: 0,
  onObject: true,
  depthMinM: 5,
  depthMaxM: 10,
);
const _place = PlaceButtonDto(
  plugin: 'org.example.a',
  command: 'go',
  title: 'Go there',
);
const _outsideButton = ChartButtonDto(
  plugin: 'org.example.a',
  id: 'get',
  label: [UiCellDto(kind: UiCellKind.text, text: 'Get it here', fieldIds: [])],
  level: PluginLevelDto.info,
  outsideOnly: true,
);

const _mobUp = MobStateDto(
  active: true,
  marks: [
    MobMarkDto(
      id: 'm1',
      number: 1,
      pressedAtMs: 1766000000000,
      pos: null,
      placedByHand: false,
      movedByHand: false,
      simulated: false,
      lastKnown: LatLonDto(lat: 18.9, lon: 72.8),
      lastKnownAgeS: 60,
    ),
  ],
  targetId: 'm1',
  causes: [],
  sounding: false,
  elapsedS: 700,
  tickSeq: 1,
  restored: false,
  simulatorNote: false,
);

void main() {
  late FakeEngineApi api;
  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> start(
    WidgetTester tester, {
    Size size = const Size(800, 1000),
    UiSize uiSize = UiSize.comfortable,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(initialChartView: testView, api: api, initialSize: uiSize),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
  }

  Offset middle(WidgetTester tester) =>
      tester.getCenter(find.byType(FlutterMap));

  Future<void> tapAt(WidgetTester tester, Offset at) async {
    await tester.tapAt(at);
    await tester.pump(const Duration(milliseconds: 500));
    await tester.pumpAndSettle();
  }

  Future<void> holdAt(
    WidgetTester tester,
    Offset at,
    PointerDeviceKind kind,
  ) async {
    final g = await tester.startGesture(at, kind: kind);
    await tester.pump(const Duration(milliseconds: 700));
    await g.up();
    await tester.pumpAndSettle();
  }

  Future<void> rightClick(WidgetTester tester, Offset at) async {
    await tester.tapAt(
      at,
      buttons: kSecondaryButton,
      kind: PointerDeviceKind.mouse,
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pumpAndSettle();
  }

  final menu = find.byKey(const Key('placeMenu'));
  final marker = find.byKey(const Key('tapMarker'));
  final sheet = find.byType(ChartObjectsSheet);

  group('tap', () {
    Future<void> nothing(WidgetTester tester) async {
      await start(tester);
      await tapAt(tester, middle(tester));
      expect(api.objectsAtRequests, isNotEmpty);
      expect(sheet, findsNothing);
      expect(marker, findsNothing);
    }

    testWidgets('on open water with a cell does nothing', (tester) async {
      api.objectsAtResult = _water;
      await nothing(tester);
    });

    testWidgets('on open water with fields does nothing', (tester) async {
      api.objectsAtResult = _water;
      api.pointValues = [
        const PointValueDto(
          plugin: 'org.example.a',
          quantity: FieldQuantityDto.pressure,
          vector: false,
          a: 100000,
          b: 0,
          source: 'M',
          runMs: 0,
          validMs: 0,
          stepOffsetH: 0,
        ),
      ];
      await nothing(tester);
    });

    testWidgets('on open water with place buttons does nothing', (
      tester,
    ) async {
      api.objectsAtResult = _water;
      api.placeButtonList = [_place];
      await nothing(tester);
    });

    testWidgets('on open water with outside buttons does nothing', (
      tester,
    ) async {
      api.chartButtonList = [_outsideButton];
      await nothing(tester);
    });

    testWidgets('on a buoy opens its sheet and marks it', (tester) async {
      api.objectsAtResult = _onBuoy;
      api.placeButtonList = [_place];
      await start(tester);
      await tapAt(tester, middle(tester));
      expect(sheet, findsOneWidget);
      expect(marker, findsOneWidget);
      expect(find.widgetWithText(FilledButton, 'Go there'), findsOneWidget);
    });

    testWidgets('during an alarm is the same', (tester) async {
      api.objectsAtResult = _water;
      api.placeButtonList = [_place];
      await start(tester);
      api.emitMob(_mobUp);
      await tester.pumpAndSettle();
      final toChart = find.byKey(const Key('mobChartButton'));
      if (toChart.evaluate().isNotEmpty) await tester.tap(toChart);
      await tester.pump(const Duration(milliseconds: 500));
      expect(find.byKey(const Key('mobStrip')), findsOneWidget);
      await tapAt(tester, middle(tester) + const Offset(0, -100));
      expect(sheet, findsNothing);
      expect(marker, findsNothing);
      api.objectsAtResult = _onBuoy;
      await tapAt(tester, middle(tester) + const Offset(0, -100));
      expect(sheet, findsOneWidget);
    });
  });

  group('hold and right click', () {
    testWidgets('a mouse hold saves nothing and opens nothing', (tester) async {
      await start(tester);
      await holdAt(tester, middle(tester), PointerDeviceKind.mouse);
      expect(menu, findsNothing);
      expect(api.waypoints, isEmpty);
    });

    for (final kind in [PointerDeviceKind.touch, PointerDeviceKind.stylus]) {
      testWidgets('a ${kind.name} hold saves nothing and opens the menu', (
        tester,
      ) async {
        await start(tester);
        await holdAt(tester, middle(tester), kind);
        expect(menu, findsOneWidget);
        expect(marker, findsOneWidget);
        expect(api.waypoints, isEmpty);
      });
    }

    testWidgets('a right click opens the menu', (tester) async {
      await start(tester);
      await rightClick(tester, middle(tester));
      expect(menu, findsOneWidget);
      expect(api.waypoints, isEmpty);
    });

    testWidgets('is titled by the object, else the depth, else the position', (
      tester,
    ) async {
      await start(tester);
      for (final (found, title) in [
        (_onBuoy, find.text('Gong 4')),
        (_water, find.text('5 to 10 m')),
        (const ObjectsAtDto(objects: []), find.textContaining('°')),
      ]) {
        api.objectsAtResult = found;
        await rightClick(tester, middle(tester));
        expect(find.descendant(of: menu, matching: title), findsOneWidget);
        expect(find.byKey(const Key('markAway')), findsOneWidget);
        await tester.sendKeyEvent(LogicalKeyboardKey.escape);
        await tester.pumpAndSettle();
        expect(menu, findsNothing);
      }
    });

    testWidgets('on a saved mark opens its sheet', (tester) async {
      await start(tester);
      final camera = tester
          .widget<FlutterMap>(find.byType(FlutterMap))
          .mapController!
          .camera;
      // Beside the mark's own marker, still within reach.
      final at = middle(tester);
      final ll = camera.screenOffsetToLatLng(
        at - tester.getTopLeft(find.byType(FlutterMap)) + const Offset(0, 23),
      );
      api.waypoints.add(
        WaypointDto(
          id: 'm',
          name: 'Old Quay',
          pos: LatLonDto(lat: ll.latitude, lon: ll.longitude),
        ),
      );
      await rightClick(tester, at);
      expect(menu, findsNothing);
      expect(find.byKey(const Key('markGoTo')), findsOneWidget);
    });

    testWidgets('no menu while a route is drawn', (tester) async {
      await start(tester);
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.byKey(const Key('menuNewRoute')));
      await tester.tap(find.byKey(const Key('menuNewRoute')));
      await tester.pumpAndSettle();
      await holdAt(tester, middle(tester), PointerDeviceKind.touch);
      await rightClick(tester, middle(tester));
      expect(menu, findsNothing);
      expect(api.waypoints, isEmpty);
    });

    testWidgets('an alarm starting while the engine answers opens nothing', (
      tester,
    ) async {
      await start(tester);
      final answer = Completer<ObjectsAtDto>();
      api.onObjectsAt = (_, _) => answer.future;
      await rightClick(tester, middle(tester));
      api.emitMob(_mobUp);
      await tester.pumpAndSettle();
      answer.complete(_water);
      await tester.pumpAndSettle();
      expect(menu, findsNothing);
      expect(marker, findsNothing);
    });

    testWidgets('a mode starting while the engine answers opens nothing', (
      tester,
    ) async {
      await start(tester);
      final answer = Completer<ObjectsAtDto>();
      api.onObjectsAt = (_, _) => answer.future;
      await rightClick(tester, middle(tester));
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.byKey(const Key('menuNewRoute')));
      await tester.tap(find.byKey(const Key('menuNewRoute')));
      await tester.pumpAndSettle();
      answer.complete(_water);
      await tester.pumpAndSettle();
      expect(menu, findsNothing);
    });

    testWidgets('a failed read still opens the menu', (tester) async {
      await start(tester);
      api.onObjectsAt = (_, _) => Future.error(StateError('no'));
      await rightClick(tester, middle(tester));
      expect(menu, findsOneWidget);
    });

    testWidgets('Add mark saves the mark, with Undo', (tester) async {
      await start(tester);
      await holdAt(tester, middle(tester), PointerDeviceKind.touch);
      await tester.tap(find.byKey(const Key('placeAddMark')));
      await tester.pumpAndSettle();
      expect(menu, findsNothing);
      expect(marker, findsNothing);
      expect(api.waypoints.single.name, 'Mark 1');
      expect(find.text('Mark 1 dropped'), findsOneWidget);
      await tester.tap(find.text('Undo'));
      await tester.pumpAndSettle();
      expect(api.waypoints, isEmpty);
    });

    testWidgets('a mouse hold on a narrow window does nothing', (tester) async {
      await start(tester, size: const Size(412, 860));
      await holdAt(tester, middle(tester), PointerDeviceKind.mouse);
      expect(menu, findsNothing);
    });
  });
}
