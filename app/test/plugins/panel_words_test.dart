// SPDX-License-Identifier: GPL-3.0-or-later

// How a plugin's short words sit among its values, and that a part a plugin
// leaves without words takes no room.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/off_frame.dart';
import 'package:dhruva/plugins/panel_rows.dart';
import 'package:dhruva/plugins/panel_units.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/plugins/panel_widgets.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import '../plugin_ui_support.dart';

const _id = 'org.example.words';

UiCellDto _words(String text) =>
    UiCellDto(kind: UiCellKind.text, text: text, fieldIds: const []);

UiCellDto _number(double number, QuantityDto quantity) => UiCellDto(
  kind: UiCellKind.number,
  number: number,
  quantity: quantity,
  fieldIds: const [],
);

UiCellDto _time(int utcMs) =>
    UiCellDto(kind: UiCellKind.time, utcMs: utcMs, fieldIds: const []);

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  String label = '',
  String? off,
  List<UiNodeDto> children = const [],
  List<String> options = const [],
  List<UiRowDto> rows = const [],
  int? utcMs,
  List<UiHintDto> hints = const [],
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  off: off,
  facts: const [],
  columns: const [],
  rows: const [],
  options: options,
  selected: options.isEmpty ? null : 0,
  cells: const [],
  hints: hints,
  pickRows: rows,
  utcMs: utcMs,
);

void main() {
  final now = DateTime.utc(2026, 12, 30, 12);
  final at = DateTime.utc(2026, 12, 31, 4, 1).millisecondsSinceEpoch;
  late DateTime Function() clock;
  setUp(() {
    clock = LiveValues.now;
    LiveValues.now = () => now;
  });
  tearDown(() => LiveValues.now = clock);

  group('words between values', () {
    const ctx = CellContext(units: PanelUnits(zone: TideTimeZone.utc));
    final speed = _number(12, QuantityDto.speedKn);
    final from = _number(225, QuantityDto.bearingDegTrue);
    String row(List<UiCellDto> c) => ctx.rowLine(c, Colors.red).toPlainText();
    String line(List<UiCellDto> c) => ctx.line(c, Colors.red).toPlainText();
    String t() => ctx.rowText(_time(at));

    test('words between two numbers take a space on both sides', () {
      final cells = [speed, _words('from'), from];
      expect(row(cells), '12.0 kn from 225°T');
      expect(line(cells), '12.0 kn from 225°T');
    });

    test('words before a number lead to it', () {
      final cells = [_time(at), _words('wind'), speed];
      expect(row(cells), '${t()}, wind 12.0 kn');
      expect(line(cells), '${t()} · wind 12.0 kn');
    });

    test('words after a value stay apart', () {
      expect(
        row([_words('4 h old'), _words('ends'), _time(at), _words('2 areas')]),
        '4 h old, ends ${t()}, 2 areas',
      );
      expect(row([speed, _words('gusts')]), '12.0 kn, gusts');
      expect(row([speed, from]), '12.0 kn, 225°T');
      // A length of time is a value, not words that lead to the distance.
      expect(row([_words('3 h 20 min'), speed]), '3 h 20 min, 12.0 kn');
    });
  });

  group('a part with no words takes no room', () {
    late FakeEngineApi api;
    late LiveValues live;

    setUp(() async {
      api = FakeEngineApi();
      await installInto(
        api,
        offerOf(
          manifest: manifestOf(id: _id, name: 'Words'),
        ),
      );
      live = LiveValues(api: api, mid: () => null, boat: () => null);
      api.pluginPanelList = [
        const PluginPanelInfoDto(
          menu: true,
          plugin: _id,
          panel: 'p',
          title: '',
        ),
      ];
    });
    tearDown(() {
      live.dispose();
      api.close();
    });

    Future<void> open(WidgetTester tester, Variant v, UiNodeDto child) async {
      api.panels[(_id, 'p')] = _node(
        'root',
        UiKindDto.column,
        children: [child],
      );
      await pumpPage(
        tester,
        v,
        Scaffold(
          body: PluginPanelView(
            api: api,
            plugin: _id,
            pluginName: 'Words',
            panel: 'p',
            units: const PanelUnits(zone: TideTimeZone.utc),
            live: live,
          ),
        ),
      );
      await tester.pumpAndSettle();
    }

    double gap(Variant v) => DhruvaSizes.forDensity(v.density).gapSmall;
    Finder emptyText() => find.text('');

    for (final look in ['chips', 'segments']) {
      eachVariant('a choice with no label, $look', (tester, v) async {
        await open(
          tester,
          v,
          _node(
            'c',
            UiKindDto.choice,
            options: const ['One', 'Two'],
            hints: [
              if (look == 'chips')
                const UiHintDto(name: 'look', value: 'chips'),
            ],
          ),
        );
        expect(emptyText(), findsNothing);
        final part = find.byType(PanelSegments);
        final node = find.byKey(const Key('panelNode_c'));
        expect(tester.getTopLeft(part).dy, tester.getTopLeft(node).dy + gap(v));
        expect(tester.takeException(), isNull);
      });
    }

    eachVariant('a date and time with no label', (tester, v) async {
      await open(
        tester,
        v,
        _node(
          'w',
          UiKindDto.dateTime,
          utcMs: at,
          hints: const [UiHintDto(name: 'look', value: 'when')],
        ),
      );
      expect(emptyText(), findsNothing);
      // Only the line that names the zone, and its gap, stand above the days.
      final column = find.byKey(const Key('panelWhen_w'));
      expect(
        tester.getTopLeft(find.text('Days and times are UTC')).dy,
        tester.getTopLeft(column).dy,
      );
      expect(tester.takeException(), isNull);
    });

    eachVariant('rows with no label', (tester, v) async {
      await open(
        tester,
        v,
        _node(
          'r',
          UiKindDto.rows,
          rows: const [
            UiRowDto(
              id: 'a',
              title: 'A',
              detail: [],
              level: PluginLevelDto.info,
            ),
          ],
        ),
      );
      expect(emptyText(), findsNothing);
    });

    eachVariant('a greyed button with an empty reason', (tester, v) async {
      await open(
        tester,
        v,
        _node('go', UiKindDto.button, label: 'Go', off: ''),
      );
      expect(emptyText(), findsNothing);
      final button = find.byKey(const Key('panelButton_go'));
      // No frame and no line: just the button and the panel's spacing.
      expect(find.byType(OffFrame), findsNothing);
      expect(
        tester.getRect(find.text('Go')).top,
        lessThan(tester.getRect(button).bottom),
      );
      expect(
        find.descendant(
          of: find.byType(PluginPanelView),
          matching: find.text(''),
        ),
        findsNothing,
      );
    });
  });
}
