// SPDX-License-Identifier: GPL-3.0-or-later

/// A tap on a plugin's line picks its row in the plugin's list, and opens the
/// panel if it is closed. Not during a route edit, a pick, an alarm or MOB.
library;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_objects_sheet.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_notice_sound.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../fakes/test_view.dart';
import '../plugin_ui_support.dart';
import '../helpers/menu_pages.dart';

const _panel = 'main';
const _title = 'Rings panel';
const _hit = PanelPickDto(
  plugin: ringsId,
  panel: _panel,
  node: 'list',
  row: 'b',
);
const _pickField = Key('panelPosition_to');

/// Narrow: the panel is a sheet. Wide: it is beside the chart.
const _narrow = Size(500, 900);
const _wide = Size(1400, 800);

/// The chart screen's two sizes; each also with its own platform's density.
const _sizes = [
  Variant(UiDensity.compact, true, ColourModeDto.day),
  Variant(UiDensity.comfortable, false, ColourModeDto.day),
];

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
        title: _title,
      ),
    ];
    api.panels[(ringsId, _panel)] = _node(
      'root',
      UiKindDto.column,
      children: [_node('to', UiKindDto.position, label: 'To')],
    );
  });
  tearDown(() => api.close());

  Future<void> settle(WidgetTester tester) async {
    // Not pumpAndSettle: the alarm and MOB screens keep moving.
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Future<void> start(
    WidgetTester tester,
    Variant v, {
    Size size = _narrow,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
        noticeSound: FakeNoticeSound(),
        initialSize: v.density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
      ),
    );
    await settle(tester);
  }

  FlutterMap map(WidgetTester tester) =>
      tester.widget<FlutterMap>(find.byType(FlutterMap));

  Future<void> tapChart(WidgetTester tester) async {
    await tester.tapAt(tester.getCenter(find.byType(FlutterMap)));
    await settle(tester);
  }

  /// The chart's own tap, for when something covers it.
  Future<void> tapUnder(WidgetTester tester) async {
    map(tester).options.onTap!(
      const TapPosition(Offset.zero, Offset.zero),
      const LatLng(18.92, 72.83),
    );
    await settle(tester);
  }

  Future<void> menu(WidgetTester tester, Key row) async {
    final button = find.byKey(const Key('menuButton')).hitTestable();
    if (button.evaluate().isNotEmpty) {
      await tester.tap(button);
      await tester.pumpAndSettle();
    }
    await tester.ensureVisible(find.byKey(row));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(row));
    await tester.pumpAndSettle();
  }

  void expectPicked() {
    final a = api.uiActions.single;
    expect((a.plugin, a.panel, a.node), (ringsId, _panel, 'list'));
    expect((a.action.kind, a.action.text), (UiActionKind.pickRow, 'b'));
  }

  for (final v in _sizes) {
    group(v.density.name, () {
      void both(String name, Future<void> Function(WidgetTester) body) {
        testWidgets(name, (tester) async {
          if (v.linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          try {
            await body(tester);
          } finally {
            debugDefaultTargetPlatformOverride = null;
          }
        });
      }

      for (final size in [_narrow, _wide]) {
        both('a hit picks the row and opens the panel, not the objects sheet '
            '(${size.width.round()} wide)', (tester) async {
          api.panelPick = _hit;
          await start(tester, v, size: size);
          await tapChart(tester);
          expectPicked();
          expect(find.text(_title), findsOneWidget);
          expect(find.byType(ChartObjectsSheet), findsNothing);
        });
      }

      both('the tap is asked about with its place, zoom and reach', (
        tester,
      ) async {
        await start(tester, v);
        await tapChart(tester);
        final (at, zoom, radius) = api.panelPickTaps.single;
        final camera = map(tester).mapController!.camera;
        expect(at.lat, closeTo(camera.center.latitude, 1e-6));
        expect(at.lon, closeTo(camera.center.longitude, 1e-6));
        expect(zoom, camera.zoom);
        expect(
          radius,
          DhruvaSizes.of(tester.element(find.byType(FlutterMap))).pickRadius,
        );
      });

      both('a miss leaves the tap to the chart', (tester) async {
        // Something drawn there: the chart's tap opens its sheet.
        api.objectsAtResult = const ObjectsAtDto(objects: [], onObject: true);
        api.placeButtonList = const [
          PlaceButtonDto(plugin: ringsId, command: 'go', title: 'Go there'),
        ];
        await start(tester, v);
        await tapChart(tester);
        expect(find.byType(ChartObjectsSheet), findsOneWidget);
        expect(api.uiActions, isEmpty);
      });

      both('with the panel beside the chart, it stays', (tester) async {
        api.panelPick = _hit;
        await start(tester, v, size: _wide);
        await menu(tester, const Key('menuExtra_$ringsId/$_panel'));
        await tapChart(tester);
        expectPicked();
        expect(find.byKey(const Key('pluginSidePanel')), findsOneWidget);
        expect(find.text(_title), findsOneWidget);
      });

      both('a refused pick says so and opens nothing', (tester) async {
        api.panelPick = _hit;
        await start(tester, v);
        api.setPluginState(ringsId, PluginStateDto.stopped);
        await tapChart(tester);
        expect(
          find.widgetWithText(SnackBar, 'plugin is not running'),
          findsOneWidget,
        );
        expect(find.text(_title), findsNothing);
        expect(tester.takeException(), isNull);
      });

      both('a pick refused with no words still says so', (tester) async {
        api.panelPick = _hit;
        await start(tester, v);
        api.pluginPressError = const BridgeError(
          kind: BridgeErrorKind.store,
          message: '',
        );
        await tapChart(tester);
        expect(
          find.widgetWithText(SnackBar, 'Something went wrong. Try again.'),
          findsOneWidget,
        );
      });

      group('nothing new', () {
        void nothing() {
          expect(api.panelPickTaps, isEmpty);
          expect(api.uiActions, isEmpty);
        }

        both('during a route edit', (tester) async {
          api.panelPick = _hit;
          await start(tester, v);
          await newRouteFromMenu(tester);
          await tapChart(tester);
          nothing();
        });

        both('while a place is picked', (tester) async {
          api.panelPick = _hit;
          await start(tester, v);
          await menu(tester, const Key('menuExtra_$ringsId/$_panel'));
          await tester.tap(find.byKey(_pickField));
          await tester.pumpAndSettle();
          await tapChart(tester);
          expect(api.panelPickTaps, isEmpty);
          // The place is what the pick sends.
          expect(api.uiActions.single.action.kind, UiActionKind.setPosition);
        });

        both('during an alarm', (tester) async {
          api.panelPick = _hit;
          api.boat = true;
          const boat = LatLonDto(lat: 15.4, lon: 73.8);
          api.config = const AnchorConfigDto(anchor: boat, radiusM: 40);
          await start(tester, v);
          api.emitAnchor(
            const AnchorStateDto(
              kind: AnchorStateKind.dragging,
              isAlarm: true,
              distanceM: 87,
            ),
          );
          await settle(tester);
          await tapUnder(tester);
          nothing();
        });

        both('during man overboard', (tester) async {
          api.panelPick = _hit;
          await start(tester, v);
          api.markMob();
          await settle(tester);
          await tapUnder(tester);
          nothing();
          expect(find.text(_title), findsNothing);
        });
      });
    });
  }
}
