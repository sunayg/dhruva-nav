// SPDX-License-Identifier: GPL-3.0-or-later

// One way to choose, three kinds of button, a done mark and rows that only
// tell.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/panel_view.dart';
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
  List<String> options = const [],
  int? selected,
  ButtonStyleDto? style,
  String? off,
  List<UiRowDto> rows = const [],
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  facts: const [],
  columns: const [],
  rows: const [],
  options: options,
  selected: selected,
  cells: const [],
  hints: [
    for (final e in hints.entries) UiHintDto(name: e.key, value: e.value),
  ],
  pickRows: rows,
  buttonStyle: style,
  off: off,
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

  Future<void> open(
    WidgetTester tester,
    Variant v,
    List<UiNodeDto> nodes,
  ) async {
    api.panels[(_id, 'list')] = _node(
      'root',
      UiKindDto.column,
      children: nodes,
    );
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: PluginPanelView(
          api: api,
          plugin: _id,
          pluginName: 'Harbours',
          panel: 'list',
        ),
      ),
    );
  }

  Finder words(String key) =>
      find.descendant(of: find.byKey(Key(key)), matching: find.byType(Text));

  eachVariant('picking in a bar moves and widens nothing', (tester, v) async {
    Future<List<Rect>> places(int selected) async {
      await tester.pumpWidget(const SizedBox.shrink());
      await open(tester, v, [
        _node(
          'c',
          UiKindDto.choice,
          options: const ['Now', 'Later'],
          selected: selected,
        ),
      ]);
      return [
        for (var i = 0; i < 2; i++) tester.getRect(words('choiceSegment_c_$i')),
      ];
    }

    expect(await places(0), await places(1));
    await expectNoWhite(tester, v);
  });

  eachVariant('more than five options are a list with a tick', (
    tester,
    v,
  ) async {
    await open(tester, v, [
      _node(
        'c',
        UiKindDto.choice,
        options: const ['1', '2', '3', '5', '7', '10'],
        selected: 1,
        hints: {'look': 'chips'},
      ),
    ]);
    expect(find.byIcon(Icons.check), findsOneWidget);
    final before = tester.getRect(words('choiceSegment_c_2'));
    await tester.tap(find.byKey(const Key('choiceSegment_c_2')));
    await tester.pump();
    expect(api.uiActions.single.action.index, 2);
    expect(tester.getRect(words('choiceSegment_c_2')), before);
    expect(
      tester.getSize(find.byKey(const Key('choiceSegment_c_0'))).height,
      greaterThanOrEqualTo(v.floor),
    );
    await expectNoWhite(tester, v);
  });

  eachVariant('buttons: main, other, delete, off and done', (tester, v) async {
    await open(tester, v, [
      _node('m', UiKindDto.button, label: 'Go', style: ButtonStyleDto.primary),
      _node('q', UiKindDto.button, label: 'Less', hints: {'look': 'quiet'}),
      _node('d', UiKindDto.button, label: 'Del', style: ButtonStyleDto.danger),
      _node('o', UiKindDto.button, label: 'Cannot', off: 'No way yet'),
      _node(
        's',
        UiKindDto.button,
        label: 'Saved',
        off: '',
        hints: {'look': 'done'},
      ),
    ]);
    final quiet = find.byKey(const Key('panelButton_q'));
    expect(tester.widget(quiet), isA<OutlinedButton>());
    expect(
      tester.widget(find.byKey(const Key('panelButton_d'))),
      isA<OutlinedButton>(),
    );
    final off = tester.widget<ButtonStyleButton>(
      find.byKey(const Key('panelButton_o')),
    );
    expect(off.onPressed, isNull);
    expect(off.style!.side!.resolve({WidgetState.disabled}), BorderSide.none);
    // The reason is above its button.
    expect(
      tester.getBottomLeft(find.text('No way yet')).dy,
      lessThanOrEqualTo(
        tester.getTopLeft(find.byKey(const Key('panelButton_o'))).dy,
      ),
    );
    final done = find.byKey(const Key('panelButton_s'));
    expect(
      find.descendant(of: done, matching: find.byIcon(Icons.check)),
      findsOneWidget,
    );
    expect(
      find.descendant(of: done, matching: find.byType(ButtonStyleButton)),
      findsNothing,
    );
    expectFloor(tester, v.floor, 'buttons');
    await expectNoWhite(tester, v);
  });

  eachVariant('rows that only tell take no touch', (tester, v) async {
    await open(tester, v, [
      _node(
        'r',
        UiKindDto.rows,
        hints: {'look': 'facts'},
        rows: const [
          UiRowDto(
            id: 'a',
            title: 'Strongest wind',
            detail: [],
            level: PluginLevelDto.info,
          ),
        ],
      ),
    ]);
    expect(find.text('Strongest wind'), findsOneWidget);
    expect(find.byKey(const Key('pickRow_a')), findsNothing);
    expect(
      find.ancestor(
        of: find.text('Strongest wind'),
        matching: find.byType(InkWell),
      ),
      findsNothing,
    );
  });
}
