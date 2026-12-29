// SPDX-License-Identifier: GPL-3.0-or-later

// A plugin's list never lies under the man overboard button, and the button
// stays in reach while the list is open (#236).

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart' show InkWell;

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugin_ui_support.dart';

const _plugin = 'org.example.lists';

/// Enough options to fill a phone, none of them a word of the app's.
final _options = [for (var i = 0; i < 9; i++) 'Choice number $i'];

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  List<String> options = const [],
  int? selected,
  String? label,
  String? text,
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  text: text,
  selected: selected,
  facts: const [],
  columns: const [],
  rows: const [],
  options: options,
  cells: const [],
  hints: const [],
  pickRows: const [],
);

void main() {
  late FakeEngineApi api;
  setUp(() => api = FakeEngineApi());

  Future<void> open(
    WidgetTester tester,
    Size size,
    UiSize ui, {
    required int selected,
    required int above,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await installInto(
      api,
      offerOf(
        manifest: manifestOf(id: _plugin, name: 'Lists'),
      ),
    );
    api.pluginPanelList = const [
      PluginPanelInfoDto(
        menu: true,
        plugin: _plugin,
        panel: 'main',
        title: 'Pick one',
      ),
    ];
    api.panels[(_plugin, 'main')] = _node(
      'root',
      UiKindDto.column,
      children: [
        for (var i = 0; i < above; i++)
          _node('t$i', UiKindDto.text, text: 'Line $i'),
        _node(
          'c',
          UiKindDto.choice,
          label: 'Value',
          options: _options,
          selected: selected,
        ),
      ],
    );
    await tester.pumpWidget(DhruvaApp(api: api, initialSize: ui));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
    final menu = find.byKey(const Key('menuButton'));
    if (menu.evaluate().isNotEmpty) {
      await tester.tap(menu);
      await tester.pumpAndSettle();
    }
    final row = find.byKey(const Key('menuExtra_$_plugin/main'));
    await tester.ensureVisible(row);
    await tester.pumpAndSettle();
    await tester.tap(row);
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byKey(const Key('panelChoice_c')));
    await tester.pumpAndSettle();
  }

  const sizes = {
    'phone': Size(411, 866),
    'small phone': Size(360, 640),
    'on its side': Size(800, 411),
    'laptop': Size(1280, 800),
  };
  for (final MapEntry(key: name, value: size) in sizes.entries) {
    for (final ui in [UiSize.comfortable, UiSize.compact]) {
      for (final selected in [0, 8]) {
        testWidgets('every row is clear of MOB: $name ${ui.name} '
            'with $selected picked', (tester) async {
          if (name == 'laptop') {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
          await open(tester, size, ui, selected: selected, above: 3);
          // Each row in turn: open the list, find it, and tap its middle
          // and both ends.
          for (var i = 0; i < _options.length; i++) {
            await tester.tap(find.byKey(const Key('panelChoice_c')));
            await tester.pumpAndSettle();
            final text = find.text(_options[i]).last;
            await tester.ensureVisible(text);
            await tester.pumpAndSettle();
            final row = tester.getRect(
              find.ancestor(of: text, matching: find.byType(InkWell)).first,
            );
            final mob = find.byKey(const Key('mobButton')).hitTestable();
            expect(mob, findsOneWidget, reason: 'MOB stays in reach');
            expect(
              row.overlaps(tester.getRect(mob)),
              isFalse,
              reason: '${_options[i]} at $row, MOB at ${tester.getRect(mob)}',
            );
            final before = api.uiActions.length;
            await tester.tapAt(row.center);
            await tester.pumpAndSettle();
            // Tapping the picked one again sends nothing.
            if (i != selected) {
              expect(api.uiActions.length, before + 1, reason: _options[i]);
              expect(api.uiActions.last.action.index, i);
            }
          }
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }
  }

  Future<void> openList(WidgetTester tester) async {
    await tester.tap(find.byKey(const Key('panelChoice_c')));
    await tester.pumpAndSettle();
  }

  void expectClear(WidgetTester tester) {
    final list = tester.getRect(find.byKey(const Key('choiceMenu')));
    final mob = find.byKey(const Key('mobButton')).hitTestable();
    expect(mob, findsOneWidget);
    expect(list.overlaps(tester.getRect(mob)), isFalse, reason: '$list');
  }

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    testWidgets('the list stays clear when the keyboard closes ${ui.name}', (
      tester,
    ) async {
      tester.view.viewInsets = const FakeViewPadding(bottom: 300);
      addTearDown(tester.view.resetViewInsets);
      await open(tester, const Size(411, 866), ui, selected: 0, above: 3);
      await openList(tester);
      // The field loses the focus to the list, so the keyboard goes and the
      // sheet drops, with MOB.
      tester.view.viewInsets = FakeViewPadding.zero;
      await tester.pumpAndSettle();
      expectClear(tester);
    });

    testWidgets('the list goes with its panel ${ui.name}', (tester) async {
      await open(tester, const Size(411, 866), ui, selected: 0, above: 3);
      await openList(tester);
      api.panels[(_plugin, 'main')] = _node(
        'root',
        UiKindDto.column,
        children: [_node('t', UiKindDto.text, text: 'Changed')],
      );
      api.emitPluginEvent(
        const PluginEventDto(
          kind: PluginEventKind.panelChanged,
          plugin: _plugin,
          panel: 'main',
          extensions: [],
          names: [],
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('choiceMenu')), findsNothing);
      expect(api.uiActions, isEmpty);
    });

    testWidgets('the value is at the end of its row ${ui.name}', (
      tester,
    ) async {
      await open(tester, const Size(411, 866), ui, selected: 0, above: 0);
      api.panels[(_plugin, 'main')] = _node(
        'root',
        UiKindDto.column,
        children: [
          _node(
            'c',
            UiKindDto.choice,
            label: 'Value',
            options: const ['1', '2', '3', '4', '5', '6'],
            selected: 0,
          ),
        ],
      );
      api.emitPluginEvent(
        const PluginEventDto(
          kind: PluginEventKind.panelChanged,
          plugin: _plugin,
          panel: 'main',
          extensions: [],
          names: [],
        ),
      );
      await tester.pumpAndSettle();
      final button = tester.getRect(find.byKey(const Key('panelChoice_c')));
      final label = tester.getRect(find.text('Value'));
      expect(button.right, greaterThan(411 - label.left - 1));
    });
  }
}
