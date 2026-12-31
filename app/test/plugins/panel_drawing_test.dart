// SPDX-License-Identifier: GPL-3.0-or-later

/// A plugin whose drawing goes with its panel: the app tells the engine which
/// plugin's panel is open, and such a plugin has no switch of its own.
library;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/plugin_layers_list.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import '../fakes/test_view.dart';
import '../plugin_ui_support.dart';

const _panel = 'main';
const _other = 'org.example.other';
const _row = Key('menuExtra_$ringsId/$_panel');
const _otherRow = Key('menuExtra_$_other/$_panel');
const _bar = Key('placePickBar');
const _pick = Key('panelPosition_to');

/// Compact on a laptop, the panel beside the chart; Comfortable on a phone,
/// the panel in a sheet.
const _laptop = (name: 'Compact laptop', size: Size(1280, 800), beside: true);
const _phone = (name: 'Comfortable phone', size: Size(400, 860), beside: false);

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

UiNodeDto _tree() => _node(
  'root',
  UiKindDto.column,
  children: [
    _node('to', UiKindDto.position, label: 'To'),
    _node('a', UiKindDto.area, label: 'Area'),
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
      PluginPanelInfoDto(
        menu: true,
        plugin: _other,
        panel: _panel,
        title: 'Other panel',
      ),
    ];
    api.panels[(ringsId, _panel)] = _tree();
    api.panels[(_other, _panel)] = _tree();
    api.panelPlugins.add(ringsId);
  });
  tearDown(() => api.close());

  Future<void> settle(WidgetTester tester) async {
    await tester.pumpAndSettle();
  }

  Future<void> tapInMenu(WidgetTester tester, Key key) async {
    // A plugin's panel beside the chart folds the sidebar.
    final folded = find.byKey(const Key('sidebarOpen')).hitTestable();
    if (folded.evaluate().isNotEmpty) {
      await tester.tap(folded);
      await settle(tester);
    }
    final menu = find.byKey(const Key('menuButton')).hitTestable();
    if (menu.evaluate().isNotEmpty) {
      await tester.tap(menu);
      await settle(tester);
    }
    await tester.ensureVisible(find.byKey(key));
    await settle(tester);
    await tester.tap(find.byKey(key));
    await settle(tester);
  }

  void both(
    String name,
    Future<void> Function(
      WidgetTester tester,
      ({String name, Size size, bool beside}) on,
    )
    body,
  ) {
    for (final on in [_laptop, _phone]) {
      testWidgets('$name, ${on.name}', (tester) async {
        if (on.beside) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        }
        try {
          tester.view.physicalSize = on.size;
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            DhruvaApp(
              initialChartView: testView,
              api: api,
              initialSize: on.beside ? UiSize.compact : UiSize.comfortable,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          await tester.pump(const Duration(milliseconds: 100));
          await body(tester, on);
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      });
    }
  }

  Finder panel(({String name, Size size, bool beside}) on) =>
      on.beside ? find.byKey(const Key('pluginSidePanel')) : _pluginPanel;

  Future<void> close(WidgetTester tester) async {
    await tester.tap(find.byKey(const Key('pluginPanelClose')));
    await settle(tester);
  }

  both('opening tells the engine and closing tells none', (tester, on) async {
    expect(api.openPanelCalls, isEmpty);
    await tapInMenu(tester, _row);
    expect(panel(on), findsOneWidget);
    expect(api.openPanelCalls, [ringsId]);
    expect(api.pluginOnChart(ringsId), isTrue);
    await close(tester);
    expect(api.openPanelCalls, [ringsId, null]);
    expect(api.pluginOnChart(ringsId), isFalse);
  });

  both("another plugin's panel takes its place", (tester, on) async {
    await tapInMenu(tester, _row);
    if (!on.beside) {
      // The sheet covers the menu: the other plugin asks for its panel.
      api.emitPluginEvent(
        const PluginEventDto(
          kind: PluginEventKind.openPanel,
          plugin: _other,
          panel: _panel,
          extensions: [],
          names: [],
        ),
      );
      await settle(tester);
    } else {
      await tapInMenu(tester, _otherRow);
    }
    expect(api.openPanelCalls, [ringsId, _other]);
    expect(api.pluginOnChart(ringsId), isFalse);
  });

  both('the plugin closing its panel tells none', (tester, on) async {
    await tapInMenu(tester, _row);
    api.emitPluginEvent(
      const PluginEventDto(
        kind: PluginEventKind.closePanel,
        plugin: ringsId,
        extensions: [],
        names: [],
      ),
    );
    await settle(tester);
    expect(api.openPanelCalls, [ringsId, null]);
  });

  both('it stays open while a place is picked', (tester, on) async {
    await tapInMenu(tester, _row);
    await tester.tap(find.byKey(_pick));
    await settle(tester);
    expect(find.byKey(_bar), findsOneWidget);
    await tester.tapAt(tester.getCenter(find.byType(Scaffold).first));
    await tester.pump(const Duration(milliseconds: 400));
    await settle(tester);
    expect(find.byKey(_bar), findsNothing);
    expect(api.uiActions, isNotEmpty);
    expect(panel(on), findsOneWidget);
    expect(api.openPanelCalls, [ringsId], reason: 'never closed between');
  });

  both('it stays open while a place pick is cancelled', (tester, on) async {
    await tapInMenu(tester, _row);
    await tester.tap(find.byKey(_pick));
    await settle(tester);
    await tester.tap(find.byKey(const Key('placePickCancel')));
    await settle(tester);
    expect(panel(on), findsOneWidget);
    expect(api.openPanelCalls, [ringsId]);
  });

  both('it stays open while an area is picked', (tester, on) async {
    await tapInMenu(tester, _row);
    await tester.tap(find.byKey(const Key('areaDraw_a')));
    await settle(tester);
    expect(find.byKey(const Key('areaDoneButton')), findsOneWidget);
    await tester.tap(find.byKey(const Key('areaDoneButton')));
    await settle(tester);
    expect(panel(on), findsOneWidget);
    expect(api.openPanelCalls, [ringsId]);
    await close(tester);
    expect(api.openPanelCalls, [ringsId, null]);
  });

  both('man overboard closes it', (tester, on) async {
    await tapInMenu(tester, _row);
    await tester.tap(find.byKey(_pick));
    await settle(tester);
    // Held, as a real press is.
    final mob = find.byKey(const Key('mobButton')).hitTestable().first;
    final hold = await tester.startGesture(tester.getCenter(mob));
    await tester.pump(const Duration(seconds: 3));
    await hold.up();
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.byKey(_bar), findsNothing);
    if (on.beside) {
      // The panel beside the chart stays, and so does its drawing.
      expect(
        api.openPluginPanel,
        panel(on).evaluate().isEmpty ? null : ringsId,
      );
    } else {
      expect(panel(on), findsNothing);
      expect(api.openPanelCalls, [ringsId, null]);
    }
  });

  both('an anchor alarm ending a pick closes it', (tester, on) async {
    await tapInMenu(tester, _row);
    await tester.tap(find.byKey(_pick));
    await settle(tester);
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
    expect(api.openPluginPanel, panel(on).evaluate().isEmpty ? null : ringsId);
    if (!on.beside) expect(api.openPluginPanel, isNull);
  });

  both('an engine that refuses does not hurt the panel', (tester, on) async {
    api.openPanelError = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'broken',
    );
    await tapInMenu(tester, _row);
    expect(panel(on), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  both('leaving the chart page tells none', (tester, on) async {
    await tapInMenu(tester, _row);
    await tester.pumpWidget(const SizedBox());
    expect(api.openPanelCalls, [ringsId, null]);
  });

  both('the time bar is there for its timed layer only while open', (
    tester,
    on,
  ) async {
    api.pluginLayerList = [
      const PluginLayerInfoDto(
        plugin: ringsId,
        layer: 'ring',
        name: 'Ring',
        on_: true,
        opacity: 1,
        stopped: false,
        timed: true,
        timeState: 0,
      ),
    ];
    api.emitChartButtonsChanged();
    await settle(tester);
    final bar = find.byKey(const Key('timeBar'));
    expect(bar, findsNothing);
    await tapInMenu(tester, _row);
    expect(bar, findsOneWidget);
    await close(tester);
    expect(bar, findsNothing);
  });

  testWidgets('it stays open while there is no room beside the chart', (
    tester,
  ) async {
    tester.view.physicalSize = _laptop.size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(DhruvaApp(api: api, initialSize: UiSize.compact));
    await settle(tester);
    await tapInMenu(tester, _row);
    tester.view.physicalSize = const Size(500, 800);
    await settle(tester);
    expect(find.byKey(const Key('pluginSidePanel')), findsNothing);
    expect(api.openPanelCalls, [ringsId]);
  });

  for (final density in UiDensity.values) {
    for (final goes in [true, false]) {
      testWidgets('the switch is ${goes ? 'left out' : 'there'} with Layers, '
          '${density.name}', (tester) async {
        if (!goes) api.panelPlugins.remove(ringsId);
        api.pluginLayerList = [
          const PluginLayerInfoDto(
            plugin: ringsId,
            layer: 'ring',
            name: 'Ring',
            on_: true,
            opacity: 1,
            stopped: false,
            timed: false,
            timeState: 0,
          ),
        ];
        await tester.pumpWidget(
          MaterialApp(
            theme: DhruvaTheme.of(ColourModeDto.day, density: density),
            home: Scaffold(
              body: PluginChartControls(api: api, plugin: ringsId),
            ),
          ),
        );
        await settle(tester);
        expect(
          find.byKey(const Key('pluginPanelShown')),
          goes ? findsNothing : findsOneWidget,
        );
        await tester.tap(find.byKey(const Key('pluginLayers')));
        await settle(tester);
        expect(
          find.byKey(const Key('pluginLayerRow_${ringsId}_ring')),
          findsOneWidget,
        );
      });
    }
  }
}
