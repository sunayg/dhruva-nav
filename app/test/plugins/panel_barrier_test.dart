// SPDX-License-Identifier: GPL-3.0-or-later

/// The chart stays bright and live behind a plugin's panel: a tap on a
/// plugin's line picks its row, and no tap on the chart closes the panel.
library;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_objects_sheet.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_notice_sound.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import '../fakes/test_view.dart';
import '../plugin_ui_support.dart';

const _panel = 'main';
const _title = 'Rings panel';
const _hit = PanelPickDto(
  plugin: ringsId,
  panel: _panel,
  node: 'list',
  row: 'b',
);

/// Narrow: the panel is over the chart.
const _narrow = Size(500, 900);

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

  Future<void> start(WidgetTester tester, Variant v) async {
    tester.view.physicalSize = _narrow;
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

  final sheet = _pluginPanel;

  Future<void> openPanel(WidgetTester tester) async {
    await menu(tester, const Key('menuExtra_$ringsId/$_panel'));
    expect(sheet, findsOneWidget);
  }

  Color? barrierOf(WidgetTester tester, Finder inSheet) =>
      ModalRoute.of(tester.element(inSheet))!.barrierColor;

  Future<void> closePanel(WidgetTester tester) async {
    await tester.tap(find.byKey(const Key('pluginPanelClose')));
    await settle(tester);
  }

  /// A spot of bare chart above the sheet, off the middle.
  Offset behind(WidgetTester tester) {
    final chart = tester.getRect(find.byType(FlutterMap));
    final top = tester.getRect(sheet).top;
    expect(top, greaterThan(chart.top + 40));
    return Offset(chart.center.dx + 30, (chart.top + top) / 2);
  }

  Future<void> tapBehind(WidgetTester tester) async {
    await tester.tapAt(behind(tester));
    await settle(tester);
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

      both("the chart behind a plugin's panel is not dimmed", (tester) async {
        await start(tester, v);
        await openPanel(tester);
        // The panel is part of the chart's page: nothing is laid over it.
        expect(barrierOf(tester, sheet), isNull);
        // The sheet's header still holds the MOB button.
        expect(
          find.byKey(const Key('mobButton')).hitTestable(),
          findsOneWidget,
        );
      });

      both('other sheets still dim', (tester) async {
        await start(tester, v);
        await tester.tap(find.byKey(const Key('menuButton')).hitTestable());
        await tester.pumpAndSettle();
        final row = find.byKey(const Key('menuPlace_routes'));
        expect(barrierOf(tester, row)!.a, greaterThan(0));
      });

      both('a tap on a pickable line behind the panel picks it and leaves '
          'the panel open', (tester) async {
        api.panelPick = _hit;
        await start(tester, v);
        await openPanel(tester);
        final spot = behind(tester);
        await tapBehind(tester);
        final a = api.uiActions.single;
        expect((a.plugin, a.panel, a.node), (ringsId, _panel, 'list'));
        expect((a.action.kind, a.action.text), (UiActionKind.pickRow, 'b'));
        expect(sheet, findsOneWidget);
        expect(find.byType(ChartObjectsSheet), findsNothing);
        // Asked about the place that was tapped.
        final (at, zoom, radius) = api.panelPickTaps.single;
        final chart = find.byType(FlutterMap);
        final camera = tester.widget<FlutterMap>(chart).mapController!.camera;
        final want = camera.screenOffsetToLatLng(
          spot - tester.getTopLeft(chart),
        );
        expect(at.lat, closeTo(want.latitude, 1e-6));
        expect(at.lon, closeTo(want.longitude, 1e-6));
        expect(zoom, camera.zoom);
        expect(radius, DhruvaSizes.of(tester.element(chart)).pickRadius);
        // And again: the panel is still there to take another.
        await tapBehind(tester);
        expect(api.uiActions, hasLength(2));
        expect(sheet, findsOneWidget);
      });

      both("a line of another panel takes this panel's place", (tester) async {
        api.pluginPanelList = const [
          PluginPanelInfoDto(
            menu: true,
            plugin: ringsId,
            panel: _panel,
            title: _title,
          ),
          PluginPanelInfoDto(
            menu: false,
            plugin: ringsId,
            panel: 'other',
            title: 'Other panel',
          ),
        ];
        api.panels[(ringsId, 'other')] = _node('root', UiKindDto.column);
        await start(tester, v);
        await openPanel(tester);
        api.panelPick = const PanelPickDto(
          plugin: ringsId,
          panel: 'other',
          node: 'list',
          row: 'b',
        );
        await tapBehind(tester);
        expect(sheet, findsOneWidget);
        expect(find.text('Other panel'), findsOneWidget);
        expect(find.text(_title), findsNothing);
        // One panel, not two: closing it leaves the chart.
        await closePanel(tester);
        expect(sheet, findsNothing);
      });

      both('a tap elsewhere leaves it open', (tester) async {
        await start(tester, v);
        await openPanel(tester);
        await tapBehind(tester);
        expect(api.panelPickTaps, hasLength(1));
        expect(sheet, findsOneWidget);
        expect(api.uiActions, isEmpty);
        expect(find.byType(ChartObjectsSheet), findsNothing);
      });

      both('a tap off the chart asks no plugin', (tester) async {
        api.panelPick = _hit;
        await start(tester, v);
        // A strip over the chart: the banner that says it is simulated.
        api.simulating.value = true;
        await settle(tester);
        await openPanel(tester);
        final chart = tester.getRect(find.byType(FlutterMap));
        expect(chart.top, greaterThan(0));
        await tester.tapAt(Offset(chart.center.dx, chart.top / 2));
        await settle(tester);
        expect(api.panelPickTaps, isEmpty);
        expect(sheet, findsOneWidget);
      });

      both('during man overboard no plugin hears of it', (tester) async {
        api.panelPick = _hit;
        await start(tester, v);
        api.markMob();
        await settle(tester);
        await tester.tap(find.byKey(const Key('mobSilenceButton')));
        await settle(tester);
        await tester.tap(find.byKey(const Key('mobChartButton')));
        await settle(tester);
        await openPanel(tester);
        await tapBehind(tester);
        expect(api.panelPickTaps, isEmpty);
        expect(api.uiActions, isEmpty);
        expect(sheet, findsOneWidget);
      });
    });
  }
}
