// SPDX-License-Identifier: GPL-3.0-or-later

/// Picking a plugin's place from the list of saved marks.
library;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/chart_panel.dart';
import 'package:dhruva/layout/chart_panel_size.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../plugin_ui_support.dart';

const _panel = 'main';
const _wide = Size(1400, 800);
const _narrow = Size(500, 900);
const _row = Key('menuExtra_$ringsId/$_panel');
const _bar = Key('placePickBar');
const _pick = Key('panelPosition_to');
const _marks = Key('placePickMarks');
const _search = Key('markPickSearch');

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  facts: const [],
  columns: const [],
  rows: const [],
  options: const [],
  cells: const [],
  hints: const [],
  pickRows: const [],
);

UiNodeDto _root({bool field = true}) => _node(
  'root',
  UiKindDto.column,
  children: [
    if (field) _node('to', UiKindDto.position, label: 'To'),
    _node('go', UiKindDto.button, label: 'Go'),
  ],
);

void main() {
  late FakeEngineApi api;

  setUp(() async {
    api = FakeEngineApi();
    await installInto(api, offerOf());
    api.pluginPanelList = const [
      PluginPanelInfoDto(
        menu: true,
        plugin: ringsId,
        panel: _panel,
        title: 'Rings panel',
      ),
    ];
    api.panels[(ringsId, _panel)] = _root();
    api.waypoints.add(
      const WaypointDto(
        id: 'm1',
        name: 'Fuel dock',
        pos: LatLonDto(lat: 40, lon: -30),
      ),
    );
  });
  tearDown(() => api.close());

  Future<void> tapInMenu(WidgetTester tester, Key key) async {
    final folded = find.byKey(const Key('sidebarOpen')).hitTestable();
    if (folded.evaluate().isNotEmpty) {
      await tester.tap(folded);
      await tester.pumpAndSettle();
    }
    final menu = find.byKey(const Key('menuButton')).hitTestable();
    if (menu.evaluate().isNotEmpty) {
      await tester.tap(menu);
      await tester.pumpAndSettle();
    }
    await tester.ensureVisible(find.byKey(key));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(key));
    await tester.pumpAndSettle();
  }

  Future<void> startPick(
    WidgetTester tester,
    Size size, {
    UiSize ui = UiSize.compact,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(DhruvaApp(api: api, initialSize: ui));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
    await tapInMenu(tester, _row);
    await tester.tap(find.byKey(_pick));
    await tester.pumpAndSettle();
    expect(find.byKey(_bar), findsOneWidget);
  }

  Future<void> openList(
    WidgetTester tester,
    Size size, {
    UiSize ui = UiSize.compact,
  }) async {
    await startPick(tester, size, ui: ui);
    await tester.tap(find.byKey(_marks));
    await tester.pumpAndSettle();
    expect(find.byKey(_search), findsOneWidget);
    expect(find.text('To: marks'), findsOneWidget);
  }

  MapController map(WidgetTester tester) =>
      tester.widget<FlutterMap>(find.byType(FlutterMap)).mapController!;

  PanelHeight height(WidgetTester tester) =>
      tester.widget<ChartPanel>(find.byType(ChartPanel)).controller.height;

  Future<void> back(WidgetTester tester) async {
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
  }

  void event(PluginEventKind kind) => api.emitPluginEvent(
    PluginEventDto(
      kind: kind,
      plugin: ringsId,
      panel: _panel,
      extensions: const [],
      names: const [],
    ),
  );

  for (final size in [_wide, _narrow]) {
    final where = size == _wide ? 'beside the chart' : 'on a phone';
    for (final ui in [UiSize.compact, UiSize.comfortable]) {
      testWidgets('a mark answers as a tap on it does, $where, ${ui.name}', (
        tester,
      ) async {
        await openList(tester, size, ui: ui);
        // Far from what is picked: the chart has to move to show it.
        map(tester).move(const LatLng(0, 0), 10);
        await tester.pumpAndSettle();
        await tester.tap(find.text('Fuel dock'));
        await tester.pumpAndSettle();
        final sent = api.uiActions.single;
        expect(sent.node, 'to');
        expect(sent.action.kind, UiActionKind.setPosition);
        expect(sent.action.at, const LatLonDto(lat: 40, lon: -30));
        expect(sent.action.name, 'Fuel dock');
        expect(find.byKey(_bar), findsNothing);
        expect(find.byKey(_search), findsNothing);
        expect(find.byKey(_pick), findsOneWidget, reason: 'the panel is back');
        // The chart brought it into view.
        final camera = map(tester).camera;
        final on = camera.latLngToScreenOffset(const LatLng(40, -30));
        expect((Offset.zero & camera.nonRotatedSize).contains(on), isTrue);
        expect(camera.zoom, 10, reason: 'at the zoom it had');
        if (size == _narrow) {
          expect(
            on.dy + tester.getTopLeft(find.byType(FlutterMap)).dy,
            lessThan(tester.getTopLeft(find.byKey(const Key('chartPanel'))).dy),
            reason: 'clear of the panel',
          );
        }
        if (size == _narrow) expect(height(tester), PanelHeight.half);
      });
    }

    testWidgets('no marks, no button, $where', (tester) async {
      api.waypoints.clear();
      await startPick(tester, size);
      expect(find.byKey(_marks), findsNothing);
    });

    testWidgets('marks that cannot be read, no button, $where', (tester) async {
      api.failListWaypoints = const BridgeError(
        kind: BridgeErrorKind.store,
        message: 'broken',
      );
      await startPick(tester, size);
      expect(find.byKey(_marks), findsNothing);
    });

    testWidgets('Back goes to the chart, then cancels, $where', (tester) async {
      await openList(tester, size);
      await back(tester);
      expect(find.byKey(_search), findsNothing);
      expect(find.byKey(_bar), findsOneWidget);
      if (size == _narrow) expect(height(tester), PanelHeight.low);
      await back(tester);
      expect(find.byKey(_bar), findsNothing);
      expect(api.uiActions, isEmpty);
      expect(find.byKey(_pick), findsOneWidget);
    });

    testWidgets('the arrow goes back to picking, $where', (tester) async {
      await openList(tester, size);
      await tester.tap(
        find.byKey(Key(size == _wide ? 'markPickBack' : 'chartPanelBack')),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(_search), findsNothing);
      expect(find.byKey(_bar), findsOneWidget);
      expect(find.byKey(_marks), findsOneWidget);
    });

    testWidgets('Escape goes back to picking, $where', (tester) async {
      await openList(tester, size);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(find.byKey(_search), findsNothing);
      expect(find.byKey(_bar), findsOneWidget);
    });

    testWidgets('closing ends the pick, $where', (tester) async {
      await openList(tester, size);
      await tester.tap(
        find.byKey(Key(size == _wide ? 'markPickClose' : 'chartPanelClose')),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(_search), findsNothing);
      expect(find.byKey(_bar), findsNothing);
      expect(api.uiActions, isEmpty);
    });

    testWidgets('a tap on the chart still answers, $where', (tester) async {
      await openList(tester, size);
      final chart = tester.getRect(find.byType(FlutterMap));
      await tester.tapAt(Offset(chart.center.dx, chart.top + chart.height / 5));
      await tester.pump(const Duration(milliseconds: 400));
      await tester.pumpAndSettle();
      expect(api.uiActions.single.action.kind, UiActionKind.setPosition);
      expect(find.byKey(_search), findsNothing);
      expect(find.byKey(_bar), findsNothing);
    });

    for (final e in <String, void Function()>{
      'the plugin stopping': () {
        api.pluginPanelList = const [];
        event(PluginEventKind.stateChanged);
      },
      'the field going': () {
        api.panels[(ringsId, _panel)] = _root(field: false);
        event(PluginEventKind.panelChanged);
      },
    }.entries) {
      testWidgets('${e.key} ends the pick with the list open, $where', (
        tester,
      ) async {
        await openList(tester, size);
        e.value();
        await tester.pumpAndSettle();
        expect(find.byKey(_bar), findsNothing);
        expect(find.byKey(_search), findsNothing);
        expect(api.uiActions, isEmpty);
      });
    }

    testWidgets('an anchor alarm closes the list, $where', (tester) async {
      await openList(tester, size);
      api.emitAnchor(
        const AnchorStateDto(
          kind: AnchorStateKind.dragging,
          isAlarm: true,
          distanceM: 60,
          bearingDeg: 0,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 500));
      expect(find.byKey(_bar), findsNothing);
      expect(find.byKey(_search), findsNothing);
      expect(api.uiActions, isEmpty);
    });

    testWidgets('MOB stays over the list and ends the pick, $where', (
      tester,
    ) async {
      await openList(tester, size);
      final mob = find.byKey(const Key('mobButton')).hitTestable();
      expect(mob, findsOneWidget);
      final hold = await tester.startGesture(tester.getCenter(mob));
      await tester.pump(const Duration(seconds: 3));
      await hold.up();
      expect(api.mobCalls, contains('markMob'));
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 500));
      expect(find.byKey(_bar), findsNothing);
      expect(find.byKey(_search), findsNothing);
      expect(api.uiActions, isEmpty);
    });
  }

  const boatFix = PositionFixDto(
    pos: LatLonDto(lat: 40, lon: -31),
    timeMs: 0,
    sogKn: 0,
    source: FixSourceDto.device,
  );

  testWidgets('the boat is taken once, when the list opens', (tester) async {
    api.fix = boatFix;
    await openList(tester, _narrow);
    expect(find.textContaining('from the boat'), findsOneWidget);
    final before = (tester.widget<Text>(find.textContaining('from the boat')))
        .data;
    final asked = api.listMarksPageOrders.last;
    expect(asked.$1, boatFix.pos);
    api.emitFix(
      const PositionFixDto(
        pos: LatLonDto(lat: 10, lon: -31),
        timeMs: 1000,
        sogKn: 5,
        source: FixSourceDto.device,
      ),
    );
    await tester.pumpAndSettle();
    await tester.enterText(find.byKey(_search), 'fuel');
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pumpAndSettle();
    expect(api.listMarksPageOrders.last.$1, boatFix.pos);
    expect(find.text(before!), findsOneWidget);
  });

  testWidgets('an old position is never measured from', (tester) async {
    api.fix = boatFix;
    api.positionOld = true;
    await openList(tester, _narrow);
    expect(api.listMarksPageOrders.last, (null, true));
    expect(find.textContaining('from the boat'), findsNothing);
  });

  testWidgets('the list can be opened again', (tester) async {
    await openList(tester, _narrow);
    await back(tester);
    await tester.tap(find.byKey(_marks));
    await tester.pumpAndSettle();
    expect(find.byKey(_search), findsOneWidget);
    await tester.tap(find.text('Fuel dock'));
    await tester.pumpAndSettle();
    expect(api.uiActions.single.action.name, 'Fuel dock');
  });

  testWidgets('the button follows the marks and the data file', (tester) async {
    await startPick(tester, _narrow);
    expect(find.byKey(_marks), findsOneWidget);
    api.setDataStoreError(
      const DataStoreErrorDto(
        message: 'in use',
        canStartNew: false,
        cause: DataStoreCauseDto.inUse,
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(_marks), findsNothing);
    api.setDataStoreError(null);
    await tester.pumpAndSettle();
    expect(find.byKey(_marks), findsOneWidget);
  });

  testWidgets('the window turning wide ends the pick and the list', (
    tester,
  ) async {
    await openList(tester, _narrow);
    tester.view.physicalSize = _wide;
    await tester.pumpAndSettle();
    expect(find.byKey(_search), findsNothing);
    expect(find.byKey(_bar), findsNothing);
    expect(find.byKey(_pick), findsOneWidget);
    expect(api.uiActions, isEmpty);
    expect(tester.takeException(), isNull);
  });

  for (final size in [const Size(412, 892), const Size(360, 640)]) {
    testWidgets('the keyboard over the list, $size', (tester) async {
      await openList(tester, size, ui: UiSize.comfortable);
      await tester.tap(find.byKey(_search));
      tester.view.viewInsets = const FakeViewPadding(bottom: 300);
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(find.byKey(_search).hitTestable(), findsOneWidget);
      expect(find.text('Fuel dock').hitTestable(), findsOneWidget);
      await tester.tap(find.text('Fuel dock'));
      tester.view.resetViewInsets();
      await tester.pumpAndSettle();
      expect(api.uiActions.single.action.name, 'Fuel dock');
      expect(height(tester), PanelHeight.half);
    });
  }

  testWidgets('on a phone the panel is half, and full for the keyboard', (
    tester,
  ) async {
    await openList(tester, _narrow);
    expect(height(tester), PanelHeight.half);
    await tester.tap(find.byKey(_search));
    await tester.pumpAndSettle();
    expect(height(tester), PanelHeight.full);
  });

  testWidgets('beside the chart the list takes the panel, the bar stays', (
    tester,
  ) async {
    await openList(tester, _wide);
    expect(find.byKey(_bar), findsOneWidget);
    expect(find.byType(PluginPanelView).hitTestable(), findsNothing);
    expect(
      tester.getSize(find.byKey(const Key('markPickSide'))).width,
      tester.getSize(find.byKey(const Key('pluginSidePanel'))).width,
    );
  });

  for (final size in [const Size(412, 892), const Size(360, 640)]) {
    testWidgets('200 % text on $size', (tester) async {
      tester.platformDispatcher.textScaleFactorTestValue = 2;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      await openList(tester, size, ui: UiSize.comfortable);
      expect(tester.takeException(), isNull);
      await back(tester);
      expect(find.byKey(_marks), findsOneWidget);
      expect(tester.takeException(), isNull);
    });
  }
}
