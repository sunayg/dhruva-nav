// SPDX-License-Identifier: GPL-3.0-or-later

/// Picking a place on the chart for a plugin's position field.
library;

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/place_pick.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../plugin_ui_support.dart';
import '../helpers/menu_pages.dart';

const _panel = 'main';
const _wide = Size(1400, 800);
const _narrow = Size(500, 900);
const _row = Key('menuExtra_$ringsId/$_panel');
const _bar = Key('placePickBar');
const _pick = Key('panelPosition_to');

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
  String? off,
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  off: off,
  facts: const [],
  columns: const [],
  rows: const [],
  options: const [],
  cells: const [],
  hints: const [],
  pickRows: const [],
);

UiNodeDto _root({String? off, bool field = true, bool area = false}) => _node(
  'root',
  UiKindDto.column,
  children: [
    if (field) _node('to', UiKindDto.position, label: 'To', off: off),
    if (area) _node('a', UiKindDto.area, label: 'Area'),
    _node('go', UiKindDto.button, label: 'Go'),
  ],
);

/// The panel over the chart, with a plugin's panel in it.
final _pluginPanel = find.ancestor(
  of: find.byType(PluginPanelView),
  matching: find.byKey(const Key('chartPanel')),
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
  });
  tearDown(() => api.close());

  Future<void> tapInMenu(WidgetTester tester, Key key) async {
    // A plugin's panel beside the chart folds the sidebar.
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

  Future<void> pumpChart(WidgetTester tester, Size size) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(DhruvaApp(api: api, initialSize: UiSize.compact));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> startPick(WidgetTester tester, {Size size = _wide}) async {
    await pumpChart(tester, size);
    await tapInMenu(tester, _row);
    await tester.tap(find.byKey(_pick));
    await tester.pumpAndSettle();
    expect(find.byKey(_bar), findsOneWidget);
  }

  MapController map(WidgetTester tester) =>
      tester.widget<FlutterMap>(find.byType(FlutterMap)).mapController!;

  Offset screenOf(WidgetTester tester, LatLng at) =>
      tester.getTopLeft(find.byType(FlutterMap)) +
      map(tester).camera.latLngToScreenOffset(at);

  LatLng placeAt(WidgetTester tester, Offset global) => map(tester).camera
      .screenOffsetToLatLng(
        global - tester.getTopLeft(find.byType(FlutterMap)),
      );

  /// A tap the chart takes as one tap (it waits for a second one first).
  Future<void> tapChart(WidgetTester tester, Offset at) async {
    await tester.tapAt(at);
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pumpAndSettle();
  }

  Offset middle(WidgetTester tester) =>
      tester.getCenter(find.byType(FlutterMap));

  WaypointDto mark(String id, String name, LatLng at) => WaypointDto(
    id: id,
    name: name,
    pos: LatLonDto(lat: at.latitude, lon: at.longitude),
  );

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
    testWidgets(
      'open water gives the tapped point, ${size == _wide ? 'beside the chart' : 'from a sheet'}',
      (tester) async {
        await startPick(tester, size: size);
        if (size == _narrow) {
          // Low: its title, none of its fields.
          expect(_pluginPanel, findsOneWidget);
          expect(find.byKey(_pick), findsNothing);
        }
        expect(
          find.text(
            size == _wide
                ? 'To: click the chart or a mark'
                : 'To: tap the chart or a mark',
          ),
          findsOneWidget,
        );
        final at = middle(tester) + const Offset(40, -60);
        final want = placeAt(tester, at);
        await tapChart(tester, at);
        expect(find.byKey(_bar), findsNothing);
        final sent = api.uiActions.single;
        expect(sent.node, 'to');
        expect(sent.action.kind, UiActionKind.setPosition);
        expect(sent.action.at!.lat, closeTo(want.latitude, 1e-6));
        expect(sent.action.at!.lon, closeTo(want.longitude, 1e-6));
        expect(sent.action.name, isNull);
        expect(
          size == _wide
              ? find.byKey(const Key('pluginSidePanel'))
              : _pluginPanel,
          findsOneWidget,
          reason: 'the panel is back',
        );
      },
    );
  }

  testWidgets('beside the chart the bar lies over it, and the row is marked', (
    tester,
  ) async {
    await pumpChart(tester, _wide);
    await tapInMenu(tester, _row);
    final chart = tester.getRect(find.byType(FlutterMap));
    await tester.tap(find.byKey(_pick));
    await tester.pumpAndSettle();
    expect(tester.getRect(find.byType(FlutterMap)), chart);
    expect(tester.getRect(find.byKey(_bar)).bottom, closeTo(chart.bottom, 1));
    bool marked() => tester
        .widgetList<Semantics>(
          find.ancestor(
            of: find.byKey(_pick),
            matching: find.byType(Semantics),
          ),
        )
        .any((s) => s.properties.selected == true);
    expect(marked(), isTrue);
    await tester.tap(find.byKey(const Key('placePickCancel')));
    await tester.pumpAndSettle();
    expect(marked(), isFalse);
  });

  testWidgets('a tap near two marks takes the nearer, with its own position', (
    tester,
  ) async {
    await pumpChart(tester, _wide);
    await tapInMenu(tester, _row);
    await tester.tap(find.byKey(_pick));
    await tester.pumpAndSettle();
    final at = middle(tester);
    final near = placeAt(tester, at + const Offset(8, 0));
    final far = placeAt(tester, at + const Offset(-15, 0));
    api.waypoints.addAll([
      mark('f', 'Far', far),
      mark('n', 'Harbour Bay', near),
    ]);
    await tapChart(tester, at);
    final a = api.uiActions.single.action;
    expect(a.name, 'Harbour Bay');
    expect(a.at, LatLonDto(lat: near.latitude, lon: near.longitude));
  });

  testWidgets('a tap on a mark itself picks it and opens no mark sheet', (
    tester,
  ) async {
    final long = 'x' * 260;
    api.waypoints.add(mark('m', long, const LatLng(10, 20)));
    await pumpChart(tester, _wide);
    map(tester).move(const LatLng(10, 20), 9);
    await tester.pumpAndSettle();
    await tapInMenu(tester, _row);
    await tester.tap(find.byKey(_pick));
    await tester.pumpAndSettle();
    await tapChart(tester, screenOf(tester, const LatLng(10, 20)));
    final a = api.uiActions.single.action;
    expect(a.at, const LatLonDto(lat: 10, lon: 20));
    expect(a.name, 'x' * 200, reason: 'cut to what the engine takes');
    expect(find.byType(BottomSheet), findsNothing);
  });

  testWidgets('a mark outside the pick radius is not taken', (tester) async {
    await pumpChart(tester, _wide);
    await tapInMenu(tester, _row);
    await tester.tap(find.byKey(_pick));
    await tester.pumpAndSettle();
    final at = middle(tester);
    api.waypoints.add(
      mark('m', 'Away', placeAt(tester, at + const Offset(30, 0))),
    );
    await tapChart(tester, at);
    expect(api.uiActions.single.action.name, isNull);
  });

  testWidgets('past 180° the longitude is wrapped, and marks are found', (
    tester,
  ) async {
    await pumpChart(tester, _wide);
    map(tester).move(const LatLng(0, 179.99), 9);
    await tester.pumpAndSettle();
    await tapInMenu(tester, _row);
    await tester.tap(find.byKey(_pick));
    await tester.pumpAndSettle();
    await tapChart(tester, screenOf(tester, const LatLng(0, 180.2)));
    expect(api.uiActions.single.action.at!.lon, closeTo(-179.8, 1e-3));

    api.waypoints.add(mark('m', 'East side', const LatLng(0, -179.8)));
    await tester.tap(find.byKey(_pick));
    await tester.pumpAndSettle();
    await tapChart(tester, screenOf(tester, const LatLng(0, 180.2)));
    expect(api.uiActions.last.action.name, 'East side');
  });

  testWidgets('marks that cannot be read: the point is still picked', (
    tester,
  ) async {
    await startPick(tester);
    api.failListWaypoints = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'broken',
    );
    await tapChart(tester, middle(tester));
    expect(api.uiActions.single.action.at, isNotNull);
  });

  testWidgets('dragging, zooming and a long press pick nothing', (
    tester,
  ) async {
    await startPick(tester);
    final before = map(tester).camera.center;
    await tester.dragFrom(middle(tester), const Offset(120, 40));
    await tester.pumpAndSettle();
    expect(map(tester).camera.center, isNot(before));
    await tester.longPressAt(middle(tester));
    await tester.pumpAndSettle();
    expect(api.uiActions, isEmpty);
    expect(api.savedWaypoints, isEmpty);
    expect(find.byKey(_bar), findsOneWidget);
  });

  for (final size in [_wide, _narrow]) {
    for (final way in ['Cancel', 'Back', 'Escape']) {
      testWidgets('$way sends nothing and the panel is back, ${size.width}', (
        tester,
      ) async {
        await startPick(tester, size: size);
        switch (way) {
          case 'Back':
            await tester.binding.handlePopRoute();
          case 'Escape':
            await tester.sendKeyEvent(LogicalKeyboardKey.escape);
          default:
            await tester.tap(find.byKey(const Key('placePickCancel')));
        }
        await tester.pumpAndSettle();
        expect(find.byKey(_bar), findsNothing);
        expect(api.uiActions, isEmpty);
        expect(find.byKey(_pick), findsOneWidget);
        expect(find.text('Not set'), findsOneWidget);
      });
    }
  }

  testWidgets('refused while a route is edited', (tester) async {
    await pumpChart(tester, _wide);
    await tapInMenu(tester, _row);
    await newRouteFromMenu(tester);
    expect(find.byKey(const Key('doneButton')), findsOneWidget);
    await tester.tap(find.byKey(_pick));
    await tester.pumpAndSettle();
    expect(find.byKey(_bar), findsNothing);
    expect(find.byKey(const Key('doneButton')), findsOneWidget);
    expect(api.uiActions, isEmpty);
  });

  testWidgets('an area and a pick refuse each other', (tester) async {
    api.panels[(ringsId, _panel)] = _root(area: true);
    await pumpChart(tester, _wide);
    await tapInMenu(tester, _row);
    await tester.tap(find.byKey(const Key('areaDraw_a')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(_pick));
    await tester.pumpAndSettle();
    expect(find.byKey(_bar), findsNothing);
    await tester.tap(find.byKey(const Key('areaCancelButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(_pick));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('areaDraw_a')));
    await tester.pumpAndSettle();
    expect(find.byKey(_bar), findsOneWidget);
    expect(find.byKey(const Key('areaCorner0')), findsNothing);
    await newRouteFromMenu(tester);
    expect(find.byKey(const Key('doneButton')), findsNothing);
  });

  final ends = <String, void Function()>{
    'the plugin stopped': () {
      api.panels.remove((ringsId, _panel));
      event(PluginEventKind.stateChanged);
    },
    // After a crash the engine keeps the panel's tree, but no longer lists
    // the panel.
    'the plugin crashed': () {
      api.pluginPanelList = const [];
      event(PluginEventKind.stateChanged);
    },
    'the field is gone': () {
      api.panels[(ringsId, _panel)] = _root(field: false);
      event(PluginEventKind.panelChanged);
    },
    'the field is greyed out': () {
      api.panels[(ringsId, _panel)] = _root(off: 'Working');
      event(PluginEventKind.panelChanged);
    },
  };
  for (final e in ends.entries) {
    for (final size in [_wide, _narrow]) {
      testWidgets('${e.key}: the pick ends, nothing sent, ${size.width}', (
        tester,
      ) async {
        await startPick(tester, size: size);
        e.value();
        await tester.pumpAndSettle();
        expect(find.byKey(_bar), findsNothing);
        expect(api.uiActions, isEmpty);
      });
    }
  }

  testWidgets('a panel update that keeps the field keeps the pick', (
    tester,
  ) async {
    await startPick(tester);
    api.panels[(ringsId, _panel)] = _root(area: true);
    event(PluginEventKind.panelChanged);
    await tester.pumpAndSettle();
    expect(find.byKey(_bar), findsOneWidget);
  });

  testWidgets('closing the panel ends the pick', (tester) async {
    await startPick(tester);
    await tester.tap(find.byKey(const Key('pluginPanelClose')));
    await tester.pumpAndSettle();
    expect(find.byKey(_bar), findsNothing);
    expect(api.uiActions, isEmpty);
  });

  testWidgets('MOB stays while picking, and pressing it ends the pick', (
    tester,
  ) async {
    await startPick(tester, size: _narrow);
    final mob = find.byKey(const Key('mobButton'));
    expect(mob.hitTestable(), findsOneWidget);
    // Held, as a real press is.
    final hold = await tester.startGesture(tester.getCenter(mob));
    await tester.pump(const Duration(seconds: 3));
    await hold.up();
    expect(api.mobCalls, contains('markMob'));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.byKey(_bar), findsNothing);
    expect(api.uiActions, isEmpty);
    expect(_pluginPanel, findsNothing);
  });

  testWidgets('an anchor alarm ends the pick, and no panel comes back', (
    tester,
  ) async {
    await startPick(tester, size: _narrow);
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
    expect(api.uiActions, isEmpty);
    expect(_pluginPanel, findsNothing);
  });

  testWidgets('a slow mark lookup after Cancel sends nothing', (tester) async {
    await startPick(tester);
    final gate = Completer<void>();
    api.marksInViewGates.add(gate);
    await tapChart(tester, middle(tester));
    await tester.tap(find.byKey(const Key('placePickCancel')));
    await tester.pumpAndSettle();
    gate.complete();
    await tester.pumpAndSettle();
    expect(api.uiActions, isEmpty);
  });

  eachVariant('the bar has big buttons', (tester, v) async {
    var cancelled = 0;
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: Align(
          alignment: Alignment.bottomCenter,
          child: PlacePickBar(onCancel: () => cancelled++),
        ),
      ),
    );
    await tester.tap(find.byKey(const Key('placePickCancel')));
    expect(cancelled, 1);
    expectFloor(tester, v.floor, 'pick bar ${v.name}');
    await expectNoWhite(tester, v);
  });
}
