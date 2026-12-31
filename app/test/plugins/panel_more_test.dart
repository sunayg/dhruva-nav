// SPDX-License-Identifier: GPL-3.0-or-later

// A plugin's lesser actions behind the header's ⋯ (`nav` = `more`), a place
// to add as a button (`look` = `add`), and where the layers stand when the
// drawing goes with the panel.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/plugins/place_pick.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import '../plugin_ui_support.dart';

const _id = 'org.example.harbours';

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  String? label,
  bool? on,
  String? off,
  ButtonStyleDto? style,
  Map<String, String> hints = const {},
  List<UiNodeDto> children = const [],
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  on_: on,
  off: off,
  buttonStyle: style,
  facts: const [],
  columns: const [],
  rows: const [],
  options: const [],
  cells: const [],
  pickRows: const [],
  hints: [
    for (final e in hints.entries) UiHintDto(name: e.key, value: e.value),
  ],
);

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

  void each(
    String name,
    Future<void> Function(WidgetTester tester, Variant v) body,
  ) {
    for (final v in variants) {
      testWidgets('$name [${v.name}]', (tester) async {
        if (v.linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        try {
          await body(tester, v);
          await tester.pumpWidget(const SizedBox.shrink());
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      });
    }
  }

  Future<void> open(
    WidgetTester tester,
    Variant v,
    List<UiNodeDto> children, {
    Map<String, String> root = const {},
    PickPlace? pickPlace,
  }) async {
    api.panels[(_id, 'main')] = _node(
      'root',
      UiKindDto.column,
      hints: root,
      children: children,
    );
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: PluginPanelView(
          api: api,
          plugin: _id,
          pluginName: 'Harbours',
          panel: 'main',
          pickPlace: pickPlace,
        ),
      ),
    );
    await tester.pumpAndSettle();
  }

  const more = {'nav': 'more'};
  final page = [
    _node('go', UiKindDto.button, label: 'Go'),
    _node('lines', UiKindDto.toggle, label: 'Lines', on: true, hints: more),
    _node('times', UiKindDto.button, label: 'Times', off: 'No', hints: more),
    _node(
      'drop',
      UiKindDto.button,
      label: 'Drop',
      style: ButtonStyleDto.danger,
      hints: more,
    ),
  ];

  each('lesser actions stand behind the ⋯, not in the page', (tester, v) async {
    await open(tester, v, page);
    expect(find.text('Go'), findsOneWidget);
    expect(find.text('Lines'), findsNothing);
    expect(find.text('Drop'), findsNothing);
    final dots = find.byKey(const Key('pluginPanelMore'));
    expect(tester.getSize(dots).shortestSide, greaterThanOrEqualTo(v.floor));

    await tester.tap(dots);
    await tester.pumpAndSettle();
    expect(
      tester
          .widget<CheckedPopupMenuItem<UiNodeDto>>(
            find.byKey(const Key('panelMore_lines')),
          )
          .checked,
      isTrue,
    );
    expect(
      tester
          .widget<PopupMenuItem<UiNodeDto>>(
            find.byKey(const Key('panelMore_times')),
          )
          .enabled,
      isFalse,
    );
    await expectNoWhite(tester, v);
    await tester.tap(find.byKey(const Key('panelMore_lines')));
    await tester.pumpAndSettle();
    await tester.tap(dots);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('panelMore_drop')));
    await tester.pumpAndSettle();
    expect(
      [for (final a in api.uiActions) (a.node, a.action.kind, a.action.on_)],
      [
        ('lines', UiActionKind.setBool, false),
        ('drop', UiActionKind.press, null),
      ],
    );
  });

  each('a page with none has no ⋯', (tester, v) async {
    await open(tester, v, [page.first]);
    expect(find.byKey(const Key('pluginPanelMore')), findsNothing);
  });

  each('a place to add is a button', (tester, v) async {
    final asked = <String>[];
    await open(
      tester,
      v,
      [
        _node(
          'addStop',
          UiKindDto.position,
          label: 'Add stop',
          hints: const {'look': 'add'},
        ),
      ],
      pickPlace: (node) async {
        asked.add(node);
        return null;
      },
    );
    expect(find.text('Not set'), findsNothing);
    final add = find.widgetWithText(OutlinedButton, '+ Add stop');
    expect(tester.getSize(add).height, greaterThanOrEqualTo(v.floor));
    await tester.tap(add);
    await tester.pump();
    expect(asked, ['addStop']);
  });
}
