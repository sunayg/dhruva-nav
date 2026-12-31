// SPDX-License-Identifier: GPL-3.0-or-later

// A panel's pages: the way back in the header (`nav` = `back`), and the
// plugin's settings inside the panel.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/services.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import '../plugin_ui_support.dart';

const _id = 'org.example.harbours';

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  String? label,
  List<UiNodeDto> children = const [],
  Map<String, String> hints = const {},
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
  hints: [
    for (final e in hints.entries) UiHintDto(name: e.key, value: e.value),
  ],
  pickRows: const [],
);

UiNodeDto _page({bool sub = true}) => _node(
  'root',
  UiKindDto.column,
  children: [
    if (sub)
      _node(
        'back',
        UiKindDto.button,
        label: '‹ When to leave',
        hints: {'nav': 'back'},
      ),
    _node('go', UiKindDto.button, label: 'Go'),
  ],
);

const _name = Key('pluginPanelName');
const _back = Key('pluginPanelBack');

void main() {
  late FakeEngineApi api;

  setUp(() async {
    api = FakeEngineApi();
    await installInto(
      api,
      offerOf(
        manifest: manifestOf(id: _id, name: 'Harbours'),
      ),
    );
  });
  tearDown(() => api.close());

  Widget view({PanelBack? back, bool popsBack = false}) => Scaffold(
    body: PluginPanelView(
      api: api,
      plugin: _id,
      pluginName: 'Harbours',
      panel: 'list',
      back: back,
      popsBack: popsBack,
      onClose: () {},
    ),
  );

  eachVariant('a sub page has its way back and title in the header', (
    tester,
    v,
  ) async {
    api.panels[(_id, 'list')] = _page();
    final back = PanelBack();
    await pumpPage(tester, v, view(back: back));
    expect(find.text('When to leave'), findsOneWidget);
    expect(find.byKey(const Key('panelButton_back')), findsNothing);
    expect(find.byKey(const Key('pluginPanelClose')), findsOneWidget);
    expect(
      tester.getSize(find.byKey(_back)).height,
      greaterThanOrEqualTo(v.floor),
    );
    await tester.tap(find.byKey(_back));
    await tester.pump();
    expect(api.uiActions.single.node, 'back');
    expect(back.go, isNotNull);
  });

  eachVariant('a first page has no way back', (tester, v) async {
    api.panels[(_id, 'list')] = _page(sub: false);
    final back = PanelBack();
    await pumpPage(tester, v, view(back: back));
    expect(find.byKey(_back), findsNothing);
    expect(back.go, isNull);
  });

  testWidgets('the system Back goes a page back before the sheet closes', (
    tester,
  ) async {
    api.panels[(_id, 'list')] = _page();
    await pumpPage(tester, variants.first, const Scaffold());
    final navigator = tester.state<NavigatorState>(find.byType(Navigator));
    navigator.push(
      MaterialPageRoute<void>(builder: (_) => view(popsBack: true)),
    );
    await tester.pumpAndSettle();
    await navigator.maybePop();
    await tester.pumpAndSettle();
    expect(find.byKey(_name), findsOneWidget);
    expect(api.uiActions.single.node, 'back');
  });

  for (final size in [const Size(1400, 800), const Size(500, 900)]) {
    testWidgets('Back and Escape go a page back on the chart, ${size.width}', (
      tester,
    ) async {
      api.pluginPanelList = const [
        PluginPanelInfoDto(
          menu: true,
          plugin: _id,
          panel: 'list',
          title: 'Harbour list',
        ),
      ];
      api.panels[(_id, 'list')] = _page();
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(DhruvaApp(api: api, initialSize: UiSize.compact));
      await tester.pumpAndSettle();
      final menu = find.byKey(const Key('menuButton')).hitTestable();
      if (menu.evaluate().isNotEmpty) {
        await tester.tap(menu);
        await tester.pumpAndSettle();
      }
      const row = Key('menuExtra_$_id/list');
      await tester.ensureVisible(find.byKey(row));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(row));
      await tester.pumpAndSettle();
      expect(find.byKey(_back), findsOneWidget);
      if (size.width > 1000) {
        await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      } else {
        await tester.binding.handlePopRoute();
      }
      await tester.pumpAndSettle();
      expect(api.uiActions.map((a) => a.node), ['back']);
      expect(find.byKey(_name), findsOneWidget);
    });
  }
}
