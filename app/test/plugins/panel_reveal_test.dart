// SPDX-License-Identifier: GPL-3.0-or-later

// Fields that come after a press are brought into view.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/panel_rows.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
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
  number: kind == UiKindDto.number ? 5 : null,
  min: kind == UiKindDto.number ? 0 : null,
  max: kind == UiKindDto.number ? 50 : null,
  step: kind == UiKindDto.number ? 1 : null,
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

/// [above] and [below] buttons around the fields.
UiNodeDto _page({int above = 6, int below = 8, bool fields = false}) => _node(
  'root',
  UiKindDto.column,
  children: [
    for (var i = 0; i < above; i++)
      _node('a$i', UiKindDto.button, label: 'Choice $i'),
    if (fields) ...[
      _node('speed', UiKindDto.number, label: 'Speed'),
      _node('from', UiKindDto.number, label: 'Direction'),
    ],
    for (var i = 0; i < below; i++)
      _node('b$i', UiKindDto.button, label: 'More $i'),
    _node(
      'done',
      UiKindDto.button,
      label: 'Done',
      hints: const {'pin': 'bottom'},
    ),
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

  Widget view() => Scaffold(
    body: Align(
      alignment: Alignment.topCenter,
      child: SizedBox(
        height: 440,
        child: PluginPanelView(
          api: api,
          plugin: _id,
          pluginName: 'Harbours',
          panel: 'list',
          onClose: () {},
        ),
      ),
    ),
  );

  Future<void> change(WidgetTester tester, UiNodeDto to) async {
    api.panels[(_id, 'list')] = to;
    api.emitPluginEvent(
      const PluginEventDto(
        kind: PluginEventKind.panelChanged,
        plugin: _id,
        panel: 'list',
        extensions: [],
        names: [],
      ),
    );
    await tester.pumpAndSettle();
  }

  double offset(WidgetTester tester) => tester
      .state<ScrollableState>(find.byType(Scrollable).first)
      .position
      .pixels;

  void inView(WidgetTester tester, String label) {
    final r = tester.getRect(find.text(label));
    final done = tester.getRect(find.byKey(const Key('panelButton_done')));
    expect(r.bottom, lessThan(done.top), reason: label);
    expect(find.text(label).hitTestable(), findsOneWidget, reason: label);
  }

  eachVariant('a tap on the words of a number opens it', (tester, v) async {
    api.panels[(_id, 'list')] = _page(above: 0, fields: true);
    await pumpPage(tester, v, view());
    bool typing(String id) => tester
        .widget<TextField>(find.byKey(Key('panelNumber_$id')))
        .focusNode!
        .hasFocus;
    expect(typing('speed'), isFalse);
    await tester.tap(find.text('Speed'));
    await tester.pump();
    expect(typing('speed'), isTrue);
    await tester.tap(find.text('Direction'));
    await tester.pump();
    expect((typing('speed'), typing('from')), (false, true));
    // As large as a switch's words.
    final context = tester.element(find.text('Speed'));
    expect(
      tester.widget<Text>(find.text('Speed')).style,
      DhruvaSizes.of(context).rowTitle(Theme.of(context).textTheme),
    );
  });

  eachVariant('a pinned button is as wide under a message as alone', (
    tester,
    v,
  ) async {
    const pin = {'pin': 'bottom'};
    double wide() =>
        tester.getSize(find.byKey(const Key('panelButton_go'))).width;
    UiNodeDto page(UiNodeDto foot) =>
        _node('root', UiKindDto.column, children: [foot]);
    api.panels[(_id, 'list')] = page(
      _node('go', UiKindDto.button, label: 'Go', hints: pin),
    );
    await pumpPage(tester, v, view());
    final alone = wide();
    await change(
      tester,
      page(
        _node(
          'foot',
          UiKindDto.column,
          hints: pin,
          children: [
            _node('said', UiKindDto.button, label: 'No internet'),
            _node('go', UiKindDto.button, label: 'Go'),
          ],
        ),
      ),
    );
    expect(wide(), alone);
  });

  eachVariant('a list that goes on has a soft edge until its end', (
    tester,
    v,
  ) async {
    final edge = find.byKey(const Key('moreBelowFade'));
    api.panels[(_id, 'list')] = _page();
    await pumpPage(tester, v, view());
    await tester.pumpAndSettle();
    expect(edge, findsOneWidget);
    // Twice: the list learns its length on the way.
    for (var i = 0; i < 2; i++) {
      await tester.drag(find.byType(ListView).first, const Offset(0, -3000));
      await tester.pumpAndSettle();
    }
    expect(edge, findsNothing);
    await change(tester, _page(above: 1, below: 0));
    expect(edge, findsNothing);
  });

  eachVariant('new fields come into view after a press', (tester, v) async {
    api.panels[(_id, 'list')] = _page();
    await pumpPage(tester, v, view());
    await tester.tap(find.text('Choice 0'));
    await change(tester, _page(fields: true));
    expect(offset(tester), greaterThan(0));
    inView(tester, 'Speed');
    inView(tester, 'Direction');
  });

  testWidgets('also when they are far below', (tester) async {
    const v = Variant(UiDensity.comfortable, false, ColourModeDto.day);
    api.panels[(_id, 'list')] = _page(above: 30);
    await pumpPage(tester, v, view());
    await tester.tap(find.text('Choice 0'));
    await change(tester, _page(above: 30, fields: true));
    inView(tester, 'Speed');
    inView(tester, 'Direction');
  });

  testWidgets('the page stays when nobody pressed, or long ago', (
    tester,
  ) async {
    const v = Variant(UiDensity.comfortable, false, ColourModeDto.day);
    var now = DateTime(2026);
    LiveValues.now = () => now;
    addTearDown(() => LiveValues.now = DateTime.now);
    api.panels[(_id, 'list')] = _page();
    await pumpPage(tester, v, view());
    await change(tester, _page(fields: true));
    expect(offset(tester), 0);
    await change(tester, _page());
    await tester.tap(find.text('Choice 0'));
    now = now.add(const Duration(seconds: 4));
    await change(tester, _page(fields: true));
    expect(offset(tester), 0);
  });

  testWidgets('the page stays when the new fields are in view', (tester) async {
    const v = Variant(UiDensity.comfortable, false, ColourModeDto.day);
    api.panels[(_id, 'list')] = _page(above: 1);
    await pumpPage(tester, v, view());
    await tester.tap(find.text('Choice 0'));
    await change(tester, _page(above: 1, fields: true));
    expect(offset(tester), 0);
  });

  testWidgets('a pressed row that grows is seen whole', (tester) async {
    const v = Variant(UiDensity.comfortable, false, ColourModeDto.day);
    UiNodeDto page(int options) => _node(
      'root',
      UiKindDto.column,
      children: [
        for (var i = 0; i < 3; i++)
          _node('a$i', UiKindDto.button, label: 'Choice $i'),
        UiNodeDto(
          id: 'when',
          kind: UiKindDto.rows,
          children: const [],
          facts: const [],
          columns: const [],
          rows: const [],
          options: const [],
          cells: const [],
          hints: const [],
          pickRows: [
            for (var i = 0; i < options; i++)
              UiRowDto(
                id: 'r$i',
                title: 'Row $i',
                detail: const [],
                level: PluginLevelDto.info,
              ),
          ],
        ),
        _node(
          'done',
          UiKindDto.button,
          label: 'Done',
          hints: const {'pin': 'bottom'},
        ),
      ],
    );
    api.panels[(_id, 'list')] = page(1);
    await pumpPage(tester, v, view());
    await tester.tap(find.text('Row 0'));
    await change(tester, page(4));
    inView(tester, 'Row 3');
  });
}
