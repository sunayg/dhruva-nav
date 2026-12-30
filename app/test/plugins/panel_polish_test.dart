// SPDX-License-Identifier: GPL-3.0-or-later

// A panel on a phone: nothing under the gesture bar, a new page from its
// top, and a chart button's time written as a row writes it.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/plugins/chart_buttons.dart';
import 'package:dhruva/plugins/panel_rows.dart';
import 'package:dhruva/plugins/panel_units.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/widgets/dhruva_sheet.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import '../plugin_ui_support.dart';

const _id = 'org.example.harbours';

/// The height of the phone's gesture bar.
const _bar = 48.0;

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  String? label,
  String? text,
  List<UiNodeDto> children = const [],
  Map<String, String> hints = const {},
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  text: text,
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

/// A page long enough to scroll, with a button pinned at the bottom.
UiNodeDto _page(String first) => _node(
  'root',
  UiKindDto.column,
  children: [
    _node(first, UiKindDto.text, text: 'Top of $first'),
    for (var i = 0; i < 60; i++) _node('t$i', UiKindDto.text, text: 'Line $i'),
    _node('go', UiKindDto.button, label: 'Go', hints: {'pin': 'bottom'}),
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

  void gestureBar(WidgetTester tester) {
    tester.view.padding = const FakeViewPadding(bottom: _bar);
    tester.view.viewPadding = const FakeViewPadding(bottom: _bar);
  }

  Future<void> page(
    WidgetTester tester,
    Variant v,
    void Function(BuildContext) open,
  ) async {
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: Builder(
          builder: (context) => TextButton(
            key: const Key('open'),
            onPressed: () => open(context),
            child: const Text('Open'),
          ),
        ),
      ),
    );
    gestureBar(tester);
    await tester.pump();
    await tester.tap(find.byKey(const Key('open')));
    await tester.pumpAndSettle();
  }

  eachVariant('a panel sheet keeps its button above the gesture bar', (
    tester,
    v,
  ) async {
    api.panels[(_id, 'list')] = _page('from');
    await page(tester, v, (context) {
      showPluginPanelSheet(
        context,
        api: api,
        plugin: _id,
        pluginName: 'Harbours',
        panel: 'list',
        bearings: BearingMode.trueOnly,
      );
    });
    final button = tester.getRect(
      find.ancestor(
        of: find.text('Go'),
        matching: find.byWidgetPredicate((w) => w is ButtonStyleButton),
      ),
    );
    expect(button.bottom, lessThanOrEqualTo(phone.height - _bar));
    expect(button.height, greaterThanOrEqualTo(v.floor));
  });

  eachVariant('any sheet keeps its last button above the gesture bar', (
    tester,
    v,
  ) async {
    await page(tester, v, (context) {
      showDhruvaSheet<void>(
        context: context,
        builder: (_) => Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            FilledButton(onPressed: () {}, child: const Text('Approve')),
          ],
        ),
      );
    });
    final button = tester.getRect(find.byType(FilledButton));
    expect(button.bottom, lessThanOrEqualTo(phone.height - _bar));
  });

  eachVariant('a new page starts at its top; the same page stays put', (
    tester,
    v,
  ) async {
    api.panels[(_id, 'list')] = _page('from');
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
    double offset() => tester
        .state<ScrollableState>(find.byType(Scrollable).first)
        .position
        .pixels;
    Future<void> show(UiNodeDto tree) async {
      api.panels[(_id, 'list')] = tree;
      api.emitPluginEvent(
        const PluginEventDto(
          extensions: [],
          names: [],
          kind: PluginEventKind.panelChanged,
          plugin: _id,
          panel: 'list',
        ),
      );
      await tester.pumpAndSettle();
    }

    await tester.drag(find.byType(ListView), const Offset(0, -300));
    await tester.pumpAndSettle();
    final at = offset();
    expect(at, greaterThan(0));
    await show(_page('from'));
    expect(offset(), at);
    await show(_page('back'));
    expect(offset(), 0);
  });

  eachVariant('a chart button writes a coming time short', (tester, v) async {
    final now = DateTime.utc(2026, 12, 29, 14).millisecondsSinceEpoch;
    final soon = now + const Duration(hours: 20).inMilliseconds;
    final units = PanelUnits(deviceOffset: (_) => Duration.zero);
    LiveValues.now = () =>
        DateTime.fromMillisecondsSinceEpoch(now, isUtc: true);
    addTearDown(() => LiveValues.now = DateTime.now);
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: ChartButtons(
          buttons: [
            ChartButtonDto(
              plugin: _id,
              id: 'b',
              label: [
                const UiCellDto(
                  kind: UiCellKind.text,
                  text: '5 routes, C arrives',
                  fieldIds: [],
                ),
                UiCellDto(
                  kind: UiCellKind.time,
                  utcMs: soon,
                  fieldIds: const [],
                ),
              ],
              level: PluginLevelDto.info,
              outsideOnly: false,
            ),
          ],
          width: 340,
          cells: (p) => CellContext(plugin: p, units: units),
          onPress: (_) {},
        ),
      ),
    );
    expect(
      find.textContaining('5 routes, C arrives Wed 10:00', findRichText: true),
      findsOneWidget,
    );
  });
}
