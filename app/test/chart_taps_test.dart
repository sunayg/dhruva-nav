// SPDX-License-Identifier: GPL-3.0-or-later

// A tap opens only what is drawn. A hold (finger or pen) or a right click
// opens the menu for the place; a hold with the mouse does nothing.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_objects_sheet.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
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
}
