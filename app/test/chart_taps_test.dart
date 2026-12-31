// SPDX-License-Identifier: GPL-3.0-or-later

// A tap opens only what is drawn. A hold (finger or pen) or a right click
// opens the menu for the place; a hold with the mouse does nothing.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_objects_sheet.dart';
import 'package:dhruva/mob/mob_scope.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/test_view.dart';
import 'ui_size_theme_test.dart' show FakeUiPrefsStore;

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
const _placeKey = Key('placeButton_org.example.a_go');
const _outsideKey = Key('outsideButton_org.example.a_get');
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

/// Tells [onHint] when the hint is kept; keeps nothing else.
class _Store extends FakeUiPrefsStore {
  _Store(this.onHint);
  final VoidCallback onHint;

  @override
  Future<void> saveHoldHintSeen() async => onHint();
}

/// The instrument strip overflows a 360 px phone with text at 200 %, menu or
/// not: that one is let pass here, and no other. Call the answer to restore.
VoidCallback ignoreInstrumentOverflow() {
  final report = FlutterError.onError!;
  FlutterError.onError = (d) {
    if (!d.toString().contains('instrument_strip.dart')) report(d);
  };
  return () => FlutterError.onError = report;
}

void main() {
  late FakeEngineApi api;
  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> start(
    WidgetTester tester, {
    Size size = const Size(800, 1000),
    UiSize uiSize = UiSize.comfortable,
    ColourModeDto mode = ColourModeDto.day,
    bool hintSeen = false,
    VoidCallback? onHint,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        initialSize: uiSize,
        initialMode: mode,
        uiPrefsStore: onHint == null ? null : _Store(onHint),
        initialHoldHintSeen: hintSeen,
      ),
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
      await tester.tap(find.byKey(const Key('menuPlace_routes')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('newRouteButton')));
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
      await tester.tap(find.byKey(const Key('menuPlace_routes')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('newRouteButton')));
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

  group('the menu', () {
    MapController map(WidgetTester tester) =>
        tester.widget<FlutterMap>(find.byType(FlutterMap)).mapController!;

    void fix() => api.emitFix(
      const PositionFixDto(
        pos: LatLonDto(lat: 18.92, lon: 72.83),
        timeMs: 0,
        source: FixSourceDto.device,
      ),
    );

    Future<void> press(WidgetTester tester, String key) async {
      await tester.ensureVisible(find.byKey(Key(key)));
      await tester.tap(find.byKey(Key(key)));
      await tester.pumpAndSettle();
    }

    /// The pointer menu on a wide or narrow window, or the sheet.
    Future<void> open(WidgetTester tester, {required bool sheetLook}) async {
      final at = middle(tester) + const Offset(-40, -100);
      if (sheetLook) {
        await holdAt(tester, at, PointerDeviceKind.touch);
      } else {
        await rightClick(tester, at);
      }
      expect(menu, findsOneWidget);
    }

    for (final sheetLook in [false, true]) {
      final look = sheetLook ? 'sheet' : 'pointer';

      testWidgets('Go to follows a route to the object ($look)', (
        tester,
      ) async {
        api.objectsAtResult = _onBuoy;
        await start(tester, size: const Size(412, 860));
        fix();
        await tester.pumpAndSettle();
        await open(tester, sheetLook: sheetLook);
        await press(tester, 'placeGoTo');
        expect(menu, findsNothing);
        expect(api.activeRouteId(), isNotNull);
        expect(api.routes.values.single.name, 'Go to Gong 4');
        expect(api.routes.values.single.points.single.name, 'Gong 4');
      });

      testWidgets('Go to open water names it a chart point ($look)', (
        tester,
      ) async {
        api.objectsAtResult = _water;
        await start(tester, size: const Size(412, 860));
        fix();
        await tester.pumpAndSettle();
        await open(tester, sheetLook: sheetLook);
        await press(tester, 'placeGoTo');
        expect(api.routes.values.single.name, 'Go to chart point');
      });

      testWidgets('New route starts with this place ($look)', (tester) async {
        await start(tester, size: const Size(412, 860));
        fix();
        await tester.pumpAndSettle();
        await open(tester, sheetLook: sheetLook);
        await press(tester, 'placeNewRoute');
        expect(menu, findsNothing);
        expect(marker, findsNothing);
        expect(find.byKey(const Key('cancelEditButton')), findsOneWidget);
        expect(find.textContaining('1 point'), findsOneWidget);
        // The chart does not follow the boat away while drawing.
        expect(find.byTooltip('Centred on boat'), findsNothing);
      });

      testWidgets('Info is the tap\'s sheet without plugin buttons ($look)', (
        tester,
      ) async {
        api.objectsAtResult = _water;
        api.placeButtonList = [_place];
        api.chartButtonList = [_outsideButton];
        await start(tester, size: const Size(412, 860));
        await open(tester, sheetLook: sheetLook);
        await press(tester, 'placeInfo');
        expect(menu, findsNothing);
        expect(sheet, findsOneWidget);
        expect(find.text('Depth here'), findsOneWidget);
        expect(marker, findsOneWidget);
        expect(find.byKey(_placeKey), findsNothing);
        expect(find.byKey(_outsideKey), findsNothing);
        // The chart is live: a tap there leaves it. × closes it.
        await tester.tapAt(const Offset(10, 200));
        // The map says a tap after its double tap time.
        await tester.pump(const Duration(milliseconds: 500));
        await tester.pumpAndSettle();
        expect(sheet, findsOneWidget);
        await tester.tap(find.byKey(const Key('chartPanelClose')));
        await tester.pumpAndSettle();
        expect(sheet, findsNothing);
        expect(menu, findsNothing);
        expect(marker, findsNothing);
      });

      testWidgets('Info where there is nothing says where ($look)', (
        tester,
      ) async {
        await start(tester, size: const Size(412, 860));
        await open(tester, sheetLook: sheetLook);
        await press(tester, 'placeInfo');
        expect(menu, findsNothing);
        expect(find.textContaining('°'), findsWidgets);
        expect(find.byKey(const Key('markAway')), findsOneWidget);
        expect(marker, findsOneWidget);
      });

      testWidgets('plugin buttons are in it and go to them ($look)', (
        tester,
      ) async {
        api.placeButtonList = [_place];
        api.chartButtonList = [_outsideButton];
        await start(tester, size: const Size(412, 860));
        await open(tester, sheetLook: sheetLook);
        expect(find.byKey(_outsideKey), findsOneWidget);
        expect(find.textContaining('Get it here'), findsWidgets);
        await press(tester, 'placeButton_org.example.a_go');
        expect(menu, findsNothing);
        final (plugin, command, _, name) = api.pressedPlaces.single;
        expect((plugin, command, name), ('org.example.a', 'go', null));
        await open(tester, sheetLook: sheetLook);
        await press(tester, 'outsideButton_org.example.a_get');
        expect(menu, findsNothing);
        expect(api.pressedChartButtons, hasLength(1));
      });

      testWidgets('is whole without plugins ($look)', (tester) async {
        await start(tester, size: const Size(412, 860));
        await open(tester, sheetLook: sheetLook);
        for (final key in ['AddMark', 'GoTo', 'NewRoute', 'Info']) {
          expect(find.byKey(Key('place$key')), findsOneWidget);
        }
        expect(find.byKey(_placeKey), findsNothing);
      });

      testWidgets('following pauses and goes on ($look)', (tester) async {
        await start(tester, size: const Size(412, 860));
        fix();
        await tester.pumpAndSettle();
        await open(tester, sheetLook: sheetLook);
        final before = map(tester).camera.center;
        api.emitFix(
          const PositionFixDto(
            pos: LatLonDto(lat: 18.93, lon: 72.84),
            timeMs: 1000,
            source: FixSourceDto.device,
          ),
        );
        await tester.pumpAndSettle();
        expect(menu, findsOneWidget, reason: 'the boat moving keeps it');
        expect(map(tester).camera.center, before);
        await tester.binding.handlePopRoute();
        await tester.pumpAndSettle();
        expect(menu, findsNothing);
        expect(marker, findsNothing);
        expect(find.byTooltip('Centred on boat'), findsOneWidget);
      });

      testWidgets('an alarm closes it ($look)', (tester) async {
        await start(tester, size: const Size(412, 860));
        await open(tester, sheetLook: sheetLook);
        api.emitMob(_mobUp);
        await tester.pumpAndSettle();
        expect(menu, findsNothing);
        expect(marker, findsNothing);
      });

      testWidgets('it opens during a MOB that is up ($look)', (tester) async {
        await start(tester, size: const Size(412, 860));
        api.emitMob(_mobUp);
        await tester.pumpAndSettle();
        final toChart = find.byKey(const Key('mobChartButton'));
        if (toChart.evaluate().isNotEmpty) {
          await tester.tap(toChart);
          await tester.pumpAndSettle();
        }
        await open(tester, sheetLook: sheetLook);
        api.emitMob(_mobUp);
        await tester.pumpAndSettle();
        expect(menu, findsOneWidget);
      });
    }

    testWidgets('the sheet buzzes and keeps the place in view', (tester) async {
      final buzzes = <MethodCall>[];
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          if (call.method == 'HapticFeedback.vibrate') buzzes.add(call);
          return null;
        },
      );
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          null,
        ),
      );
      await start(tester, size: const Size(412, 860));
      final chart = tester.getRect(find.byType(FlutterMap));
      await holdAt(
        tester,
        Offset(chart.center.dx - 60, chart.bottom - 100),
        PointerDeviceKind.touch,
      );
      expect(buzzes, hasLength(1));
      final top = tester.getTopLeft(find.byKey(const Key('chartPanel'))).dy;
      expect(tester.getRect(marker).bottom, lessThanOrEqualTo(top));
    });

    testWidgets('a touch on a wide window opens it at the finger', (
      tester,
    ) async {
      await start(tester, size: const Size(1280, 800));
      final at = middle(tester);
      await holdAt(tester, at, PointerDeviceKind.touch);
      expect(find.byType(BottomSheet), findsNothing);
      expect(tester.getRect(menu).left, closeTo(at.dx + 2, 1));
    });

    testWidgets('a press elsewhere only closes the menu', (tester) async {
      api.objectsAtResult = _onBuoy;
      await start(tester);
      final at = middle(tester) + const Offset(-150, -200);
      await rightClick(tester, at);
      final asked = api.objectsAtRequests.length;
      await tapAt(tester, middle(tester) + const Offset(100, 200));
      expect(menu, findsNothing);
      expect(marker, findsNothing);
      expect(sheet, findsNothing);
      expect(api.objectsAtRequests, hasLength(asked));
    });

    testWidgets('a right click elsewhere moves it', (tester) async {
      await start(tester);
      await rightClick(tester, middle(tester) + const Offset(-150, -200));
      final at = middle(tester) + const Offset(-200, 300);
      await rightClick(tester, at);
      expect(menu, findsOneWidget);
      expect(marker, findsOneWidget);
      expect(tester.getCenter(marker).dx, closeTo(at.dx, 1));
    });

    testWidgets('a drag closes it', (tester) async {
      await start(tester);
      await rightClick(tester, middle(tester) + const Offset(-150, -200));
      await tester.dragFrom(
        middle(tester) + const Offset(-100, 300),
        const Offset(-80, -40),
      );
      await tester.pumpAndSettle();
      expect(menu, findsNothing);
      expect(marker, findsNothing);
    });

    testWidgets('the wheel closes it', (tester) async {
      await start(tester);
      await rightClick(tester, middle(tester) + const Offset(-150, -200));
      final mouse = TestPointer(9, PointerDeviceKind.mouse);
      mouse.hover(middle(tester) + const Offset(-100, 300));
      await tester.sendEventToBinding(mouse.scroll(const Offset(0, -100)));
      await tester.pumpAndSettle();
      expect(menu, findsNothing);
    });

    testWidgets('a two-finger trackpad slide zooms and closes it', (
      tester,
    ) async {
      await start(tester);
      await rightClick(tester, middle(tester) + const Offset(-150, -200));
      final zoom = map(tester).camera.zoom;
      final at = middle(tester) + const Offset(-100, 300);
      final g = await tester.createGesture(kind: PointerDeviceKind.trackpad);
      await g.panZoomStart(at);
      await g.panZoomUpdate(at, pan: const Offset(0, 140));
      await g.panZoomEnd();
      await tester.pumpAndSettle();
      expect(map(tester).camera.zoom, closeTo(zoom + 1, 1e-6));
      expect(menu, findsNothing);
      expect(marker, findsNothing);
    });

    testWidgets('a mode that takes the chart closes it', (tester) async {
      await start(tester);
      await rightClick(tester, middle(tester) + const Offset(-150, -200));
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
      expect(menu, findsNothing);
    });

    testWidgets('man overboard works at the first press', (tester) async {
      await start(tester);
      await rightClick(tester, middle(tester));
      final g = await tester.startGesture(
        tester.getCenter(find.byKey(const Key('mobButton'))),
      );
      await tester.pump(const Duration(milliseconds: 1200));
      await g.up();
      await tester.pumpAndSettle();
      expect(api.mobCalls, contains('markMob'));
      expect(menu, findsNothing);
    });

    for (final size in [const Size(800, 1000), const Size(1280, 800)]) {
      testWidgets('centre pressed with it open keeps following ($size)', (
        tester,
      ) async {
        await start(tester, size: size);
        fix();
        await tester.pumpAndSettle();
        await rightClick(tester, middle(tester));
        await tester.tap(find.byKey(const Key('centreButton')));
        await tester.pumpAndSettle();
        expect(menu, findsNothing);
        expect(
          size.width > 1000
              ? find.text('Centred on boat')
              : find.byTooltip('Centred on boat'),
          findsOneWidget,
        );
      });
    }

    for (final (name, size, scale) in [
      ('phone', const Size(412, 860), 1.0),
      ('small phone, large text', const Size(360, 640), 2.0),
      ('laptop', const Size(1280, 800), 1.0),
    ]) {
      testWidgets('near each edge stays inside the chart ($name)', (
        tester,
      ) async {
        tester.platformDispatcher.textScaleFactorTestValue = scale;
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        api.placeButtonList = [_place];
        final restore = ignoreInstrumentOverflow();
        await start(tester, size: size);
        final chart = tester.getRect(find.byType(FlutterMap));
        for (final at in [
          Offset(chart.left + 3, chart.center.dy),
          Offset(chart.right - 3, chart.center.dy - 80),
          Offset(chart.center.dx, chart.top + 3),
          Offset(chart.center.dx - 60, chart.bottom - 40),
        ]) {
          await rightClick(tester, at);
          expect(menu, findsOneWidget, reason: '$at');
          final r = tester.getRect(menu);
          expect(chart.contains(r.topLeft), isTrue, reason: '$at $r');
          expect(r.right, lessThanOrEqualTo(chart.right), reason: '$at');
          expect(r.bottom, lessThanOrEqualTo(chart.bottom), reason: '$at');
          final mob = find.byKey(const Key('mobButton'));
          expect(r.overlaps(tester.getRect(mob)), isFalse, reason: '$at $r');
          await tester.sendKeyEvent(LogicalKeyboardKey.escape);
          await tester.pumpAndSettle();
        }
        restore();
        expect(tester.takeException(), isNull);
      });
    }

    testWidgets('the sheet fits a small phone with large text', (tester) async {
      tester.platformDispatcher.textScaleFactorTestValue = 2;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      api.placeButtonList = [_place];
      api.chartButtonList = [_outsideButton];
      final restore = ignoreInstrumentOverflow();
      await start(tester, size: const Size(360, 640));
      await open(tester, sheetLook: true);
      expect(tester.takeException(), isNull);
      await press(tester, 'outsideButton_org.example.a_get');
      expect(api.pressedChartButtons, hasLength(1));
      restore();
    });

    for (final linux in [false, true]) {
      for (final density in UiDensity.values) {
        for (final sheetLook in [false, true]) {
          testWidgets('targets are big enough (${density.name}, linux $linux, '
              'sheet $sheetLook)', (tester) async {
            if (linux) {
              debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            }
            try {
              api.placeButtonList = [_place];
              api.chartButtonList = [_outsideButton];
              await start(
                tester,
                size: const Size(412, 860),
                uiSize: density == UiDensity.compact
                    ? UiSize.compact
                    : UiSize.comfortable,
              );
              await open(tester, sheetLook: sheetLook);
              final floor = density == UiDensity.compact ? 40.0 : 48.0;
              for (final key in [
                const Key('placeAddMark'),
                const Key('placeGoTo'),
                const Key('placeNewRoute'),
                const Key('placeInfo'),
                _placeKey,
                _outsideKey,
              ]) {
                final size = tester.getSize(find.byKey(key));
                expect(size.height, greaterThanOrEqualTo(floor));
                expect(size.width, greaterThanOrEqualTo(floor));
              }
            } finally {
              debugDefaultTargetPlatformOverride = null;
            }
          });
        }
      }
    }

    for (final mode in ColourModeDto.values) {
      for (final sheetLook in [false, true]) {
        testWidgets('has no white at Night (${mode.name}, $sheetLook)', (
          tester,
        ) async {
          api.placeButtonList = [_place];
          await start(tester, size: const Size(412, 860), mode: mode);
          await open(tester, sheetLook: sheetLook);
          if (mode != ColourModeDto.night) return;
          final white = <String>[];
          void look(Color? c, String what) {
            if (c != null && c.a > 0 && c.r > .9 && c.g > .9 && c.b > .9) {
              white.add(what);
            }
          }

          for (final t in tester.widgetList<RichText>(
            find.descendant(of: menu, matching: find.byType(RichText)),
          )) {
            look(t.text.style?.color, t.text.toPlainText());
          }
          for (final m in tester.widgetList<Material>(
            find.ancestor(of: menu, matching: find.byType(Material)),
          )) {
            look(m.color, 'behind');
          }
          expect(white, isEmpty);
        });
      }
    }
  });

  group('the menu warns', () {
    const oldCell = CellSummaryDto(
      name: 'US5NY1BE',
      edition: 3,
      update: 2,
      issueDate: '20260101',
      warning: 'This chart is cancelled.',
    );
    const wreck = ChartObjectDto(
      classAcronym: 'WRECKS',
      className: 'Wreck',
      prim: 'point',
      attributes: [],
      notice: true,
      soundingM: 3,
    );
    const area = ChartObjectDto(
      classAcronym: 'RESARE',
      className: 'Restricted area',
      prim: 'area',
      attributes: [],
      notice: true,
    );
    final warning = find.byKey(const Key('placeWarning'));
    final alsoHere = find.byKey(const Key('placeAlsoHere'));

    Future<void> open(
      WidgetTester tester,
      ObjectsAtDto found, {
      required bool sheetLook,
      UiSize uiSize = UiSize.comfortable,
    }) async {
      api.objectsAtResult = found;
      await start(tester, size: const Size(412, 860), uiSize: uiSize);
      final at = middle(tester) + const Offset(-40, -100);
      if (sheetLook) {
        await holdAt(tester, at, PointerDeviceKind.touch);
      } else {
        await rightClick(tester, at);
      }
      expect(menu, findsOneWidget);
    }

    /// Below the distance, above the actions.
    void between(WidgetTester tester, Finder line) {
      expect(find.descendant(of: menu, matching: line), findsOneWidget);
      expect(
        tester.getRect(line).top,
        greaterThanOrEqualTo(
          tester.getRect(find.byKey(const Key('markAway'))).bottom,
        ),
      );
      expect(
        tester.getRect(line).bottom,
        lessThanOrEqualTo(
          tester.getRect(find.byKey(const Key('placeAddMark'))).top,
        ),
      );
    }

    for (final sheetLook in [false, true]) {
      for (final uiSize in [UiSize.comfortable, UiSize.compact]) {
        final look = '${sheetLook ? 'sheet' : 'pointer'}, ${uiSize.name}';

        testWidgets('of the chart itself ($look)', (tester) async {
          await open(
            tester,
            const ObjectsAtDto(cell: oldCell, objects: []),
            sheetLook: sheetLook,
            uiSize: uiSize,
          );
          between(tester, warning);
          final text = tester.widget<Text>(warning);
          expect(text.data, 'This chart is cancelled.');
          expect(
            text.style?.color,
            Theme.of(tester.element(warning)).colorScheme.error,
          );
          expect(alsoHere, findsNothing);
        });

        testWidgets('of what else is here ($look)', (tester) async {
          await open(
            tester,
            const ObjectsAtDto(cell: _cell, objects: [wreck, area]),
            sheetLook: sheetLook,
            uiSize: uiSize,
          );
          between(tester, alsoHere);
          final text = tester.widget<Text>(alsoHere);
          expect(text.data, 'Also here: Wreck, 3 m; Restricted area');
          expect(text.maxLines, 3);
          expect(text.overflow, TextOverflow.ellipsis);
          expect(warning, findsNothing);
        });

        testWidgets('of nothing where there is nothing ($look)', (
          tester,
        ) async {
          await open(tester, _water, sheetLook: sheetLook, uiSize: uiSize);
          expect(warning, findsNothing);
          expect(alsoHere, findsNothing);
        });
      }

      final look = sheetLook ? 'sheet' : 'pointer';

      testWidgets('not of the object in the title ($look)', (tester) async {
        await open(
          tester,
          const ObjectsAtDto(
            cell: oldCell,
            objects: [wreck, area],
            main: 0,
            onObject: true,
          ),
          sheetLook: sheetLook,
        );
        between(tester, warning);
        expect(
          tester.widget<Text>(alsoHere).data,
          'Also here: Restricted area',
        );
      });

      testWidgets('of a main object the title does not name ($look)', (
        tester,
      ) async {
        await open(
          tester,
          const ObjectsAtDto(
            cell: _cell,
            objects: [area],
            main: 0,
            depthMinM: 5,
          ),
          sheetLook: sheetLook,
        );
        expect(
          tester.widget<Text>(alsoHere).data,
          'Also here: Restricted area',
        );
      });

      testWidgets('and man overboard still works, small phone, large text '
          '($look)', (tester) async {
        tester.platformDispatcher.textScaleFactorTestValue = 2;
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        api.objectsAtResult = const ObjectsAtDto(
          cell: oldCell,
          objects: [wreck, area],
        );
        final restore = ignoreInstrumentOverflow();
        await start(tester, size: const Size(360, 640));
        final at = middle(tester) + const Offset(-40, -60);
        if (sheetLook) {
          await holdAt(tester, at, PointerDeviceKind.touch);
        } else {
          await rightClick(tester, at);
        }
        expect(warning, findsOneWidget);
        expect(alsoHere, findsOneWidget);
        // The menu itself fits.
        expect(tester.takeException(), isNull);
        final mob = sheetLook
            ? find.byType(MobHeaderButton)
            : find.byKey(const Key('mobButton'));
        // The full MOB screen that follows overflows at this size with text
        // at 200 %, menu or not: that one is let pass too.
        final report = FlutterError.onError!;
        FlutterError.onError = (d) {
          if (!d.toString().contains('mob_screen.dart')) report(d);
        };
        final g = await tester.startGesture(tester.getCenter(mob));
        await tester.pump(const Duration(milliseconds: 1200));
        await g.up();
        await tester.pumpAndSettle();
        FlutterError.onError = report;
        restore();
        expect(api.mobCalls, contains('markMob'));
        expect(menu, findsNothing);
        expect(tester.takeException(), isNull);
      });
    }
  });

  group('the first time', () {
    final touch = find.text('Hold for more');
    final mouse = find.text('Right click for more');

    Future<void> tapWith(
      WidgetTester tester,
      PointerDeviceKind kind, [
      Offset by = Offset.zero,
    ]) async {
      await tester.tapAt(middle(tester) + by, kind: kind);
      await tester.pump(const Duration(milliseconds: 500));
      await tester.pumpAndSettle();
    }

    for (final (kind, message) in [
      (PointerDeviceKind.touch, 'Hold for more'),
      (PointerDeviceKind.stylus, 'Hold for more'),
      (PointerDeviceKind.mouse, 'Right click for more'),
    ]) {
      testWidgets('a ${kind.name} tap on open water says how', (tester) async {
        var shown = 0;
        await start(tester, onHint: () => shown++);
        await tapWith(tester, kind);
        expect(find.text(message), findsOneWidget);
        expect(shown, 1);
        await tester.pump(const Duration(seconds: 10));
        await tester.pumpAndSettle();
        await tapWith(tester, kind);
        expect(find.text(message), findsNothing);
        expect(shown, 1);
      });
    }

    testWidgets('is not said again on a device that has been told', (
      tester,
    ) async {
      await start(tester, hintSeen: true);
      await tapWith(tester, PointerDeviceKind.touch);
      expect(touch, findsNothing);
    });

    testWidgets('is not said by a tap on something drawn', (tester) async {
      api.objectsAtResult = _onBuoy;
      await start(tester);
      await tapWith(tester, PointerDeviceKind.touch);
      expect(touch, findsNothing);
      expect(mouse, findsNothing);
    });

    testWidgets('is not said during a MOB, and waits for after', (
      tester,
    ) async {
      var shown = 0;
      await start(tester, onHint: () => shown++);
      api.emitMob(_mobUp);
      await tester.pumpAndSettle();
      final toChart = find.byKey(const Key('mobChartButton'));
      if (toChart.evaluate().isNotEmpty) {
        await tester.tap(toChart);
        await tester.pumpAndSettle();
      }
      await tapWith(tester, PointerDeviceKind.touch, const Offset(0, -100));
      expect(touch, findsNothing);
      expect(shown, 0);
    });
  });

  group('hold on the boat', () {
    const at = LatLonDto(lat: 18.92, lon: 72.83);
    const old = 'GPS is old: a mark goes where you held.';
    const markKey = Key('placeAddMark');

    PositionFixDto boat([LatLonDto pos = at]) =>
        PositionFixDto(pos: pos, timeMs: 0, source: FixSourceDto.device);

    Future<void> begin(
      WidgetTester tester, {
      Size size = const Size(800, 1000),
      UiSize uiSize = UiSize.comfortable,
      ColourModeDto mode = ColourModeDto.day,
      LatLonDto pos = at,
    }) async {
      await start(tester, size: size, uiSize: uiSize, mode: mode);
      api.emitFix(boat(pos));
      await tester.pumpAndSettle();
    }

    Future<void> press(WidgetTester tester, Key key) async {
      await tester.ensureVisible(find.byKey(key));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(key));
      await tester.pumpAndSettle();
    }

    Finder inMenu(Finder f) => find.descendant(of: menu, matching: f);

    for (final size in [const Size(412, 860), const Size(800, 1000)]) {
      testWidgets('is titled Your boat, with its position ($size)', (
        tester,
      ) async {
        api.placeButtonList = [_place];
        await begin(tester, size: size);
        await holdAt(
          tester,
          middle(tester) + const Offset(16, 10),
          PointerDeviceKind.touch,
        );
        expect(find.text('Your boat'), findsOneWidget);
        expect(inMenu(find.text(placePositionText(at))), findsOneWidget);
        expect(find.byKey(const Key('markAway')), findsNothing);
        expect(find.byKey(markKey), findsOneWidget);
        expect(find.byKey(const Key('placeNewRoute')), findsOneWidget);
        expect(find.byKey(const Key('placeInfo')), findsOneWidget);
        expect(find.byKey(const Key('placeGoTo')), findsNothing);
        expect(find.byKey(_placeKey), findsOneWidget);
        expect(marker, findsOneWidget);
        expect(find.text(old), findsNothing);
      });

      testWidgets('Add mark keeps the place held as the boat moves ($size)', (
        tester,
      ) async {
        await begin(tester, size: size);
        await holdAt(tester, middle(tester), PointerDeviceKind.touch);
        api.emitFix(boat(const LatLonDto(lat: 18.93, lon: 72.84)));
        await tester.pumpAndSettle();
        await press(tester, markKey);
        expect(menu, findsNothing);
        expect(api.waypoints.single.pos, at);
        expect(api.waypoints.single.name, startsWith('Mark '));
        expect(
          find.text('${api.waypoints.single.name} dropped'),
          findsOneWidget,
        );
      });
    }

    testWidgets('New route starts at the boat', (tester) async {
      await begin(tester);
      await holdAt(
        tester,
        middle(tester) + const Offset(18, -10),
        PointerDeviceKind.touch,
      );
      api.emitFix(boat(const LatLonDto(lat: 18.93, lon: 72.84)));
      await tester.pumpAndSettle();
      await press(tester, const Key('placeNewRoute'));
      await press(tester, const Key('doneButton'));
      expect(api.savedRoutes.single.points.single.pos, at);
    });

    testWidgets('Info says where the boat was', (tester) async {
      await begin(tester, size: const Size(412, 860));
      await holdAt(tester, middle(tester), PointerDeviceKind.touch);
      await press(tester, const Key('placeInfo'));
      expect(menu, findsNothing);
      expect(find.text('Your boat'), findsOneWidget);
      expect(find.text(placePositionText(at)), findsWidgets);
      expect(api.objectsAtRequests, isNotEmpty);
    });

    testWidgets('the chart\'s cautions still show', (tester) async {
      api.objectsAtResult = const ObjectsAtDto(
        cell: CellSummaryDto(
          name: 'US5NY1BE',
          edition: 3,
          update: 2,
          issueDate: '20260101',
          scale: 22000,
          warning: 'Cancelled cell',
        ),
        objects: [],
      );
      await begin(tester);
      await holdAt(tester, middle(tester), PointerDeviceKind.touch);
      expect(find.byKey(const Key('placeWarning')), findsOneWidget);
    });

    testWidgets('a right click on Linux does the same', (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      try {
        await begin(tester, uiSize: UiSize.compact);
        await rightClick(tester, middle(tester) + const Offset(-15, 8));
        expect(find.text('Your boat'), findsOneWidget);
        await press(tester, markKey);
        expect(api.waypoints.single.pos, at);
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });

    testWidgets('a mouse hold on the boat does nothing', (tester) async {
      await begin(tester);
      await holdAt(tester, middle(tester), PointerDeviceKind.mouse);
      expect(menu, findsNothing);
      expect(api.waypoints, isEmpty);
    });

    testWidgets('further off is an ordinary hold', (tester) async {
      await begin(tester);
      await holdAt(
        tester,
        middle(tester) + const Offset(40, 0),
        PointerDeviceKind.touch,
      );
      expect(menu, findsOneWidget);
      expect(find.text('Your boat'), findsNothing);
      expect(find.byKey(const Key('placeGoTo')), findsOneWidget);
    });

    testWidgets('an old position does not snap, and says so', (tester) async {
      await begin(tester);
      api.emitPositionOld();
      await tester.pumpAndSettle();
      await holdAt(
        tester,
        middle(tester) + const Offset(16, 10),
        PointerDeviceKind.touch,
      );
      expect(find.text('Your boat'), findsNothing);
      expect(inMenu(find.text(old)), findsOneWidget);
      expect(find.byKey(const Key('placeGoTo')), findsOneWidget);
      await press(tester, markKey);
      expect(api.waypoints.single.pos, isNot(at));
    });

    testWidgets('an old position, held further off, has no line', (
      tester,
    ) async {
      await begin(tester);
      api.emitPositionOld();
      await tester.pumpAndSettle();
      await holdAt(
        tester,
        middle(tester) + const Offset(60, 0),
        PointerDeviceKind.touch,
      );
      expect(menu, findsOneWidget);
      expect(find.text(old), findsNothing);
    });

    testWidgets('the boat wins over a mark under it; a tap opens the mark', (
      tester,
    ) async {
      api.waypoints.add(const WaypointDto(id: 'm', name: 'Old Quay', pos: at));
      await begin(tester);
      await holdAt(tester, middle(tester), PointerDeviceKind.touch);
      expect(find.byKey(const Key('markGoTo')), findsNothing);
      expect(find.text('Your boat'), findsOneWidget);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      await rightClick(tester, middle(tester));
      expect(find.byKey(const Key('markGoTo')), findsNothing);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      await tapAt(tester, middle(tester) - const Offset(0, 4));
      expect(find.byKey(const Key('markGoTo')), findsOneWidget);
    });

    testWidgets('across the 180th meridian', (tester) async {
      const east = LatLonDto(lat: 18.92, lon: 179.99999);
      await begin(tester, pos: east);
      // Past the meridian, where longitudes are -180 and up.
      await holdAt(
        tester,
        middle(tester) + const Offset(16, 0),
        PointerDeviceKind.touch,
      );
      expect(find.text('Your boat'), findsOneWidget);
      await press(tester, markKey);
      expect(api.waypoints.single.pos, east);
    });

    testWidgets('an alarm starting while the engine answers opens nothing', (
      tester,
    ) async {
      await begin(tester);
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

    for (final uiSize in [UiSize.compact, UiSize.comfortable]) {
      for (final size in [
        const Size(360, 640),
        const Size(640, 360),
        const Size(1280, 800),
      ]) {
        testWidgets('fits with large text (${uiSize.name}, $size)', (
          tester,
        ) async {
          final restore = ignoreInstrumentOverflow();
          addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
          try {
            await begin(tester, size: size, uiSize: uiSize);
            await holdAt(tester, middle(tester), PointerDeviceKind.touch);
            // Larger once it is open: at 200 % the instrument strip leaves a
            // small screen almost no chart to hold.
            tester.platformDispatcher.textScaleFactorTestValue = 2;
            await tester.pumpAndSettle();
            expect(menu, findsOneWidget);
            expect(tester.takeException(), isNull);
            await press(tester, markKey);
            expect(api.waypoints.single.pos, at);
          } finally {
            restore();
          }
        });
      }
    }

    testWidgets('has no white at night', (tester) async {
      await begin(
        tester,
        size: const Size(412, 860),
        mode: ColourModeDto.night,
      );
      await holdAt(tester, middle(tester), PointerDeviceKind.touch);
      const white = Color(0xFFFFFFFF);
      for (final t in tester.widgetList<RichText>(
        inMenu(find.byType(RichText)),
      )) {
        expect(t.text.style?.color, isNot(white), reason: t.text.toPlainText());
      }
    });
  });
}
