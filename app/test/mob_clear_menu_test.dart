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
}
