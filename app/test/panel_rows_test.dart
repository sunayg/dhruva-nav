// SPDX-License-Identifier: GPL-3.0-or-later

// A plugin's rows to pick from, and the cells that change by themselves: a
// field's value at the boat or mid-chart.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/chart_buttons.dart';
import 'package:dhruva/plugins/panel_rows.dart';
import 'package:dhruva/plugins/panel_units.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show Int64List;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugin_ui_support.dart';

const _id = 'org.example.harbours';
const _kn = 1852 / 3600;
const _boat = LatLonDto(lat: 18.9, lon: 72.8);
const _mid = LatLonDto(lat: 19.5, lon: 72.0);

UiCellDto cell(
  UiCellKind kind, {
  String? text,
  double? number,
  QuantityDto? quantity,
  List<String> ids = const [],
}) => UiCellDto(
  kind: kind,
  text: text,
  number: number,
  quantity: quantity,
  fieldIds: ids,
);

UiRowDto row(
  String id,
  String title, {
  List<UiCellDto> detail = const [],
  UiCellDto? value,
}) => UiRowDto(
  id: id,
  title: title,
  detail: detail,
  value: value,
  level: PluginLevelDto.info,
);

UiNodeDto rowsNode(List<UiRowDto> rows, {String? picked}) => UiNodeDto(
  id: 'rows',
  kind: UiKindDto.rows,
  children: const [],
  label: 'Harbours',
  facts: const [],
  columns: const [],
  rows: const [],
  options: const [],
  cells: const [],
  hints: const [],
  pickRows: rows,
  pickedRow: picked,
);

void main() {
  late FakeEngineApi api;
  late LiveValues live;

  setUp(() async {
    api = FakeEngineApi();
    await installInto(
      api,
      offerOf(
        manifest: manifestOf(id: _id, name: 'Harbours'),
      ),
    );
    live = LiveValues(api: api, mid: () => _mid, boat: () => _boat);
    api.pluginPanelList = [
      const PluginPanelInfoDto(
        menu: true,
        plugin: _id,
        panel: 'list',
        title: '',
      ),
    ];
  });
  tearDown(() {
    live.dispose();
    api.close();
  });

  void show(List<UiRowDto> rows, {String? picked}) {
    api.panels[(_id, 'list')] = rowsNode(rows, picked: picked);
  }

  Future<void> open(
    WidgetTester tester,
    Variant v, {
    PanelUnits units = const PanelUnits(),
  }) async {
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: PluginPanelView(
          api: api,
          plugin: _id,
          pluginName: 'Harbours',
          panel: 'list',
          units: units,
          live: live,
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  // The test ends with the panel gone, so its timers go too.
  Future<void> close(WidgetTester tester) =>
      tester.pumpWidget(const SizedBox.shrink());

  eachVariant(
    'rows show values in the person\'s units and send the row\'s id',
    (tester, v) async {
      show([
        row(
          'north',
          'North Quay',
          detail: [
            cell(UiCellKind.text, text: 'Made up'),
            cell(UiCellKind.number, number: 3, quantity: QuantityDto.heightM),
          ],
        ),
        row('east', 'East Basin'),
      ], picked: 'east');
      await open(tester, v, units: const PanelUnits(height: HeightUnit.feet));
      expect(find.text('Harbours'), findsWidgets);
      expect(
        find.textContaining('Made up 9.8 ft', findRichText: true),
        findsOneWidget,
      );
      final first = find.byKey(const Key('pickRow_north'));
      expect(tester.getSize(first).height, greaterThanOrEqualTo(v.floor));
      expect(
        find.descendant(
          of: find.byKey(const Key('pickRow_east')),
          matching: find.byIcon(Icons.check),
        ),
        findsOneWidget,
      );
      await tester.tap(first);
      await tester.pump();
      final sent = api.uiActions.single;
      expect((sent.plugin, sent.panel, sent.node), (_id, 'list', 'rows'));
      expect(
        (sent.action.kind, sent.action.text),
        (UiActionKind.pickRow, 'north'),
      );
      await expectNoWhite(tester, v);
      await close(tester);
    },
  );

  for (final look in ['list', 'big']) {
    eachVariant('a row with no title draws only its detail, $look', (
      tester,
      v,
    ) async {
      final semantics = tester.ensureSemantics();
      final detail = [cell(UiCellKind.text, text: 'Wind forecast')];
      final rows = [
        row('a', '', detail: detail),
        row('b', '', detail: [cell(UiCellKind.text, text: 'Thu 07:01')]),
      ];
      final node = rowsNode(rows, picked: 'b');
      api.panels[(_id, 'list')] = look == 'list'
          ? node
          : UiNodeDto(
              id: node.id,
              kind: node.kind,
              children: const [],
              facts: const [],
              columns: const [],
              rows: const [],
              options: const [],
              cells: const [],
              hints: const [UiHintDto(name: 'look', value: 'big')],
              pickRows: rows,
              pickedRow: 'b',
            );
      await open(tester, v);
      expect(find.text(''), findsNothing);
      final first = find.byKey(const Key('pickRow_a'));
      final words = find.text('Wind forecast', findRichText: true);
      expect(tester.getSize(first).height, greaterThanOrEqualTo(v.floor));
      expect(tester.getSize(first).width, greaterThanOrEqualTo(v.floor));
      expect(
        tester.getCenter(words).dy,
        moreOrLessEquals(tester.getCenter(first).dy, epsilon: 0.5),
      );
      final picked = find.byKey(const Key('pickRow_b'));
      expect(
        tester.getCenter(find.text('Thu 07:01', findRichText: true)).dy,
        moreOrLessEquals(tester.getCenter(picked).dy, epsilon: 0.5),
      );
      // The picked one keeps its tick.
      expect(
        find.descendant(
          of: find.byKey(const Key('pickRow_b')),
          matching: find.byIcon(Icons.check),
        ),
        findsOneWidget,
      );
      expect(find.semantics.byLabel(RegExp('Wind forecast')), findsOne);
      await tester.tap(first);
      await tester.pump();
      expect(api.uiActions.single.action.text, 'a');
      expect(tester.takeException(), isNull);
      semantics.dispose();
      await close(tester);
    });
  }

  eachVariant('field-here is at the boat, else mid-chart, and says which', (
    tester,
    v,
  ) async {
    var atBoat = true;
    api.fieldHereResult = (plugin, ids) => FieldHereDto(
      quantity: FieldQuantityDto.wind,
      vector: true,
      a: 12 * _kn,
      b: 0,
      atBoat: atBoat,
    );
    show([
      row('a', 'Wind', value: cell(UiCellKind.fieldHere, ids: ['w'])),
      row('b', 'Wind again', value: cell(UiCellKind.fieldHere, ids: ['w'])),
    ]);
    await open(tester, v);
    expect(find.text('12 kn from 270°'), findsNWidgets(2));
    expect(find.text('At the boat, now'), findsOneWidget);
    expect(api.fieldHereCalls, hasLength(1), reason: 'one ask for one field');
    expect(api.fieldHereCalls.single.$3, _boat);
    expect(api.fieldHereCalls.single.$4, _mid);
    atBoat = false;
    live.changed();
    await tester.pump(LiveValues.gap);
    await tester.pump();
    expect(find.text('Middle of the chart, now'), findsOneWidget);
    expect(find.text('At the boat, now'), findsNothing);
    await close(tester);
  });

  testWidgets('a field is asked at most 4 times a second', (tester) async {
    show([
      row('a', 'Wind', value: cell(UiCellKind.fieldHere, ids: ['w'])),
    ]);
    await open(tester, variants.first);
    api.fieldHereCalls.clear();
    for (var i = 0; i < 100; i++) {
      live.changed();
      await tester.pump(const Duration(milliseconds: 10));
    }
    expect(api.fieldHereCalls.length, lessThanOrEqualTo(5));
    expect(api.fieldHereCalls.length, greaterThanOrEqualTo(3));
    await close(tester);
  });

  eachVariant('buttons and the scale keep the floor and Night has no white', (
    tester,
    v,
  ) async {
    api.fieldLegendBands = const [
      FieldLegendBandDto(lo: 0, argb: 0xFF400000, ground: 0),
      FieldLegendBandDto(lo: 5, argb: 0xFF800000, ground: 0),
    ];
    final button = ChartButtonDto(
      plugin: _id,
      id: 'list',
      label: [cell(UiCellKind.text, text: '3 harbours')],
      level: PluginLevelDto.warning,
      outsideOnly: false,
    );
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: Column(
          children: [
            FieldScale(
              api: api,
              layer: _wind,
              mode: v.mode,
              units: const PanelUnits(),
            ),
            ChartButtons(
              buttons: [button],
              width: 300,
              cells: (p) => CellContext(plugin: p),
              onPress: (_) {},
            ),
          ],
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.byKey(const Key('fieldScale')), findsOneWidget);
    expect(find.text('kn'), findsOneWidget);
    expectFloor(tester, v.floor, v.name);
    await expectNoWhite(tester, v);
  });
}

final _wind = FieldLayerDto(
  id: 'w',
  plugin: _id,
  quantity: FieldQuantityDto.wind,
  source: 'Made up',
  runMs: 0,
  validTimes: Int64List(0),
  on_: true,
  look: FieldLookDto.shading,
  looks: const [FieldLookDto.shading],
  wash: true,
  marks: false,
  inRangeAtChartTime: true,
  stopped: false,
  generation: 1,
);
