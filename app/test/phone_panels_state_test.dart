// SPDX-License-Identifier: GPL-3.0-or-later

// What the chart screen does while a plugin's panel is over a narrow chart:
// its job's chip while it is low, Get charts after a pan, and a plugin that
// goes, in both UI sizes.

import 'package:dhruva/app.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/downloads/get_charts_screen.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/chart_panel.dart';
import 'package:dhruva/layout/chart_panel_size.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_network_state.dart';

import 'fakes/test_view.dart';
import 'plugin_ui_support.dart' show installInto, offerOf;
import 'sheet_fixes_test.dart' show loadRoboto;

const _upright = Size(411, 731);
const _side = Size(731, 411);
const _plugin = 'org.example.rings';
const _chip = Key('jobChip_$_plugin');
const _cancel = Key('jobChipCancel_$_plugin');

final _panel = find.byKey(const Key('chartPanel'));

PluginJobDto _job(PluginJobState state, String text) => PluginJobDto(
  plugin: _plugin,
  job: 7,
  panel: 'main',
  state: state,
  fraction: state == PluginJobState.running ? 0.4 : null,
  text: text,
  showed: false,
);

const _tree = UiNodeDto(
  id: 'root',
  kind: UiKindDto.text,
  text: 'Rings',
  children: [],
  facts: [],
  columns: [],
  rows: [],
  options: [],
  cells: [],
  hints: [],
  pickRows: [],
);

void main() {
  late FakeEngineApi api;
  late MapController map;
  late DownloadsController downloads;

  setUpAll(loadRoboto);
  setUp(() {
    api = FakeEngineApi();
    map = MapController();
    downloads = DownloadsController(api: api);
  });
  tearDown(() {
    downloads.dispose();
    map.dispose();
    api.close();
  });

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Future<void> tap(WidgetTester tester, Key key) async {
    final f = find.byKey(key);
    if (f.hitTestable().evaluate().isEmpty) {
      await tester.ensureVisible(f.last);
      await settle(tester);
    }
    await tester.tap(f.hitTestable().last);
    await settle(tester);
  }

  Future<void> start(
    WidgetTester tester,
    UiSize size, {
    Size view = _upright,
  }) async {
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await installInto(api, offerOf());
    api.pluginPanelList = const [
      PluginPanelInfoDto(
        menu: true,
        plugin: _plugin,
        panel: 'main',
        title: 'Rings panel',
      ),
    ];
    api.panels[(_plugin, 'main')] = _tree;
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        downloads: downloads,
        networkState: FakeNetworkState(),
        mapController: map,
        initialChartView: testView,
        initialSize: size,
        initialHoldHintSeen: true,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
      ),
    );
    await settle(tester);
  }

  Future<void> openPanel(WidgetTester tester) async {
    await tap(tester, const Key('menuButton'));
    await tap(tester, const Key('menuExtra_$_plugin/main'));
  }

  Future<void> setHeight(WidgetTester tester, PanelHeight h) async {
    tester.widget<ChartPanel>(find.byType(ChartPanel)).controller.height = h;
    await settle(tester);
  }

  Future<void> jobs(WidgetTester tester, List<PluginJobDto> list) async {
    api.emitPluginJobs(list);
    await settle(tester);
  }

  for (final size in [UiSize.comfortable, UiSize.compact]) {
    final n = size.name;

    for (final view in [_upright, _side]) {
      final way = view == _upright ? 'upright' : 'side';

      testWidgets('a_low_panel_leaves_the_job_chip_${way}_$n', (tester) async {
        await start(tester, size, view: view);
        await openPanel(tester);
        await jobs(tester, [_job(PluginJobState.running, 'Working')]);
        expect(find.byKey(_chip), findsNothing);
        await setHeight(tester, PanelHeight.low);
        expect(find.byKey(_cancel).hitTestable(), findsOneWidget);
        expect(
          tester.getRect(find.byKey(_chip)).overlaps(tester.getRect(_panel)),
          isFalse,
        );
        await setHeight(tester, PanelHeight.half);
        expect(find.byKey(_chip), findsNothing);
      });
    }

    testWidgets('a_job_that_failed_at_low_is_told_$n', (tester) async {
      await start(tester, size);
      await openPanel(tester);
      await setHeight(tester, PanelHeight.low);
      await jobs(tester, [_job(PluginJobState.failed, 'No wind data')]);
      expect(find.text('No wind data'), findsOneWidget);
      expect(api.pluginJobs(), isNotEmpty);
      // Brought up: the panel shows the result itself.
      await setHeight(tester, PanelHeight.half);
      expect(api.pluginJobs(), isEmpty);
    });

    testWidgets('get_charts_opens_where_the_chart_is_now_$n', (tester) async {
      await start(tester, size);
      await tap(tester, const Key('groupButton'));
      final before = map.camera.center;
      await tester.dragFrom(const Offset(200, 120), const Offset(-150, 0));
      await settle(tester);
      final now = map.camera.center;
      expect(now, isNot(before));
      await tester.tap(find.byKey(const Key('getCharts_all')));
      await settle(tester);
      expect(
        tester.widget<GetChartsScreen>(find.byType(GetChartsScreen)).centre,
        now,
      );
    });

    testWidgets('a_removed_plugin_takes_its_panel_$n', (tester) async {
      await start(tester, size);
      await openPanel(tester);
      expect(_panel, findsOneWidget);
      api.pluginPanelList = const [];
      await api.pluginRemove(_plugin);
      await settle(tester);
      expect(_panel, findsNothing);
    });
  }
}
