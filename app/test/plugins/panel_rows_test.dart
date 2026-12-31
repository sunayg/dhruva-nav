// SPDX-License-Identifier: GPL-3.0-or-later

// A plugin's rows drawn as large figures (`look` = `big`) or in aligned
// columns with headings (`columns`, `heads`), at 360 px and large text.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/panel_rows.dart' show shortTime;
import 'package:dhruva/plugins/panel_units.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tides/tide_prefs.dart' show TideTimeZone;
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import '../plugin_ui_support.dart';

const _id = 'org.example.harbours';

final _variants = [
  ...variants,
  for (final v in variants)
    if (!v.night) Variant(v.density, v.linux, ColourModeDto.dusk),
];

UiRowDto _row(
  String id, {
  String? title,
  List<String> detail = const [],
  String? value,
  PluginLevelDto level = PluginLevelDto.info,
}) => UiRowDto(
  id: id,
  title: title ?? id,
  detail: [for (final d in detail) _cell(d)],
  value: value == null ? null : _cell(value),
  level: level,
);

UiCellDto _cell(String text) =>
    UiCellDto(kind: UiCellKind.text, text: text, fieldIds: const []);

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
    for (final v in _variants) {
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
    List<UiRowDto> rows, {
    Map<String, String> hints = const {},
    String? picked,
    double textScale = 1,
  }) async {
    api.panels[(_id, 'list')] = UiNodeDto(
      id: 'rows',
      kind: UiKindDto.rows,
      children: const [],
      facts: const [],
      columns: const [],
      rows: const [],
      options: const [],
      cells: const [],
      hints: [
        for (final e in hints.entries) UiHintDto(name: e.key, value: e.value),
      ],
      pickRows: rows,
      pickedRow: picked,
    );
    await pumpPage(
      tester,
      v,
      Builder(
        builder: (context) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(textScaler: TextScaler.linear(textScale)),
          child: Scaffold(
            body: PluginPanelView(
              api: api,
              plugin: _id,
              pluginName: 'Harbours',
              panel: 'list',
            ),
          ),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  Finder rowOf(String id) => find.byKey(Key('pickRow_$id'));

  /// Nothing drawn reaches past the screen's sides.
  void expectInside(WidgetTester tester) {
    expect(tester.takeException(), isNull);
    for (final e in find.byType(RichText).evaluate()) {
      final r = tester.getRect(find.byElementPredicate((x) => x == e));
      expect(r.left, greaterThanOrEqualTo(0));
      expect(r.right, lessThanOrEqualTo(phone.width + 0.5));
    }
  }

  final figures = [
    _row('a', title: 'Arrive', value: '08:00'),
    _row('b', title: 'Time', value: '8h'),
    _row('c', title: 'Way', value: '52nm'),
  ];

  each('big rows stand side by side and wrap at 200 % text', (tester, v) async {
    await open(tester, v, figures, hints: {'look': 'big'}, picked: 'b');
    final tops = [for (final id in 'abc'.split('')) tester.getRect(rowOf(id))];
    expect(tops[1].top, tops[0].top);
    expect(tops[2].top, tops[0].top);
    expect(tops[1].left, greaterThanOrEqualTo(tops[0].right));
    for (final r in tops) {
      expect(r.width, greaterThanOrEqualTo(v.floor));
      expect(r.height, greaterThanOrEqualTo(v.floor));
    }
    // Title small, value large.
    double size(String text) => tester.getSize(find.text(text)).height;
    expect(size('08:00'), greaterThan(size('Arrive')));
    // The picked one is marked by a shape.
    expect(
      find.descendant(of: rowOf('b'), matching: find.byIcon(Icons.check)),
      findsOneWidget,
    );
    await tester.tap(rowOf('a'));
    await tester.pump();
    expect(api.uiActions.single.action.text, 'a');
    expectInside(tester);
    await expectNoWhite(tester, v);

    await open(tester, v, figures, hints: {'look': 'big'}, textScale: 2);
    expect(
      tester.getRect(rowOf('c')).top,
      greaterThan(tester.getRect(rowOf('a')).top),
    );
    expectInside(tester);
  });

  each('a screen reader hears a figure\'s title and value together', (
    tester,
    v,
  ) async {
    final semantics = tester.ensureSemantics();
    await open(tester, v, figures, hints: {'look': 'big'});
    expect(find.bySemanticsLabel(RegExp(r'^Arrive\n08:00$')), findsOneWidget);
    semantics.dispose();
  });

  final trips = [
    _row('A', detail: ['6h', '7h', 'Quickest'], value: '1 kn'),
    _row('B', detail: ['16h', '8h', 'Late'], value: '12kn'),
  ];
  const table = {'columns': '2', 'heads': 'Out|In|Top'};

  each('columns line up and headings name them', (tester, v) async {
    await open(tester, v, trips, hints: table, picked: 'B');
    double left(String text) => tester.getRect(find.text(text)).left;
    double right(String text) => tester.getRect(find.text(text)).right;
    expect(left('16h'), left('6h'));
    expect(left('8h'), left('7h'));
    expect(left('7h'), greaterThan(right('6h')));
    expect(right('12kn'), right('1 kn'));
    // The headings stand over their columns, above the first row.
    expect(left('Out'), left('6h'));
    expect(left('In'), left('7h'));
    expect(right('Top'), right('1 kn'));
    expect(
      tester.getRect(find.text('Out')).bottom,
      lessThanOrEqualTo(tester.getRect(rowOf('A')).top + 0.5),
    );
    expect(tester.getSize(rowOf('A')).height, greaterThanOrEqualTo(v.floor));
    expect(
      find.descendant(of: rowOf('B'), matching: find.byIcon(Icons.check)),
      findsOneWidget,
    );
    await tester.tap(rowOf('A'));
    await tester.pump();
    expect(api.uiActions.single.action.text, 'A');
    expectInside(tester);
    await expectNoWhite(tester, v);
  });

  each('cells past the columns go on the second line', (tester, v) async {
    await open(tester, v, trips, hints: table);
    final rest = find.text('Quickest', findRichText: true);
    expect(
      tester.getRect(rest).top,
      greaterThanOrEqualTo(tester.getRect(find.text('6h')).bottom - 0.5),
    );
    expect(tester.getRect(rest).left, tester.getRect(find.text('6h')).left);
  });

  each('a screen reader hears heading and value together', (tester, v) async {
    final semantics = tester.ensureSemantics();
    await open(tester, v, trips, hints: table);
    expect(
      find.bySemanticsLabel(RegExp('A\nOut 6h\nIn 7h\nTop 1 kn\nQuickest')),
      findsOneWidget,
    );
    // The headings are not read on their own.
    expect(find.bySemanticsLabel('Out'), findsNothing);
    semantics.dispose();
  });

  each('at 200 % text columns fall back to the plain row', (tester, v) async {
    // Cells that fit at 100 % and no longer do at 200 %.
    final long = [
      _row('A', detail: ['Sun 06:00', 'Sun 14:05', 'Quickest'], value: '18 kn'),
    ];
    await open(tester, v, long, hints: table, textScale: 2);
    expect(find.text('Out'), findsNothing);
    expect(
      find.text('Sun 06:00, Sun 14:05, Quickest', findRichText: true),
      findsOneWidget,
    );
    expect(find.text('18 kn'), findsOneWidget);
    expectInside(tester);
  });

  each('a bad columns value is ignored', (tester, v) async {
    for (final bad in ['9', 'x', '0', '']) {
      await open(tester, v, trips, hints: {'columns': bad, 'heads': 'Out|In'});
      expect(find.text('Out'), findsNothing, reason: bad);
      expect(
        find.text('6h, 7h, Quickest', findRichText: true),
        findsOneWidget,
        reason: bad,
      );
      await tester.pumpWidget(const SizedBox.shrink());
    }
  });

  final routes = [
    _row('A', detail: ['6:00', '6:50', '47m', 'Quickest'], value: '13kn'),
    _row(
      'B',
      detail: ['9:00', '9:50', '48m', 'Arrives first', 'In the dark'],
      value: '14kn',
      level: PluginLevelDto.warning,
    ),
  ];
  const board = {
    'look': 'board',
    'columns': '3',
    'heads': 'Leave|Arrive|Time|Wind',
    'words': 'Leave|Arrive about||top wind',
  };

  each('a board: large figures in columns, the picked row has an edge', (
    tester,
    v,
  ) async {
    await open(tester, v, routes, hints: board, picked: 'B');
    double left(String text) => tester.getRect(find.text(text)).left;
    expect(left('9:00'), left('6:00'));
    expect(left('Arrive'), left('6:50'));
    expect(find.byKey(const Key('pickedRow_B')), findsOneWidget);
    expect(find.byKey(const Key('pickedRow_A')), findsNothing);
    expect(find.byIcon(Icons.check), findsNothing);
    expect(find.text('Quickest', findRichText: true), findsOneWidget);
    // Only what is wrong is marked (⚠, read as "Warning"), and it is last.
    expect(
      find.text('Arrives first · Warning: In the dark', findRichText: true),
      findsOneWidget,
    );
    // The sign as a letter is a yellow picture on Android, also at night.
    expect(find.textContaining('⚠', findRichText: true), findsNothing);
    expect(tester.getSize(rowOf('A')).height, greaterThanOrEqualTo(v.floor));
    await tester.tap(rowOf('A'));
    await tester.pump();
    expect(api.uiActions.single.action.text, 'A');
    expectInside(tester);
    await expectNoWhite(tester, v);
  });

  each('a board at 200 % text says each figure in words', (tester, v) async {
    final long = [
      routes.first,
      _row(
        'B',
        detail: [
          'Fri 09:00',
          '09:50',
          '48 min',
          'Arrives first',
          'In the dark',
        ],
        value: '14 kn',
        level: PluginLevelDto.warning,
      ),
    ];
    await open(tester, v, long, hints: board, picked: 'B', textScale: 2);
    expect(find.text('Arrive'), findsNothing);
    expect(find.text('B  Leave Fri 09:00'), findsOneWidget);
    expect(find.text('48 min'), findsOneWidget);
    expect(
      find.text(
        'Arrive about 09:50, top wind 14 kn · Arrives first · Warning: In the dark',
        findRichText: true,
      ),
      findsOneWidget,
    );
    expect(find.byKey(const Key('pickedRow_B')), findsOneWidget);
    expectInside(tester);
  });

  test('a time further off says its day and month', () {
    const units = PanelUnits(zone: TideTimeZone.utc);
    final now = DateTime.utc(2026, 12, 31).millisecondsSinceEpoch;
    String at(DateTime t) => shortTime(t.millisecondsSinceEpoch, units, now);
    expect(at(DateTime.utc(2027, 1, 3, 5, 30)), 'Sun 05:30 UTC');
    expect(at(DateTime.utc(2027, 1, 10, 5, 30)), 'Sun 10 Jan 05:30 UTC');
    expect(at(DateTime.utc(2028, 1, 10, 5, 30)), '2028-01-10 05:30 UTC');
  });

  each('a board gives a second time of the same day without its day', (
    tester,
    v,
  ) async {
    UiCellDto time(int h) => UiCellDto(
      kind: UiCellKind.time,
      utcMs: DateTime.utc(2026, 1, 7, h).millisecondsSinceEpoch,
      fieldIds: const [],
    );
    await open(
      tester,
      v,
      [
        UiRowDto(
          id: 'A',
          title: 'A',
          detail: [time(9), time(10)],
          level: PluginLevelDto.info,
        ),
      ],
      hints: {'look': 'board', 'columns': '2'},
    );
    final texts = [
      for (final t in tester.widgetList<Text>(find.byType(Text))) ?t.data,
    ].join('|');
    expect(RegExp('2026-01-07').allMatches(texts), hasLength(1));
    expectInside(tester);
  });

  each('field rows: a small name, its value larger under it', (
    tester,
    v,
  ) async {
    await open(
      tester,
      v,
      [
        _row('wind', title: 'Wind', detail: ['GFS', 'ends Sat']),
        _row(
          'stop',
          title: 'Pass here',
          detail: ['Buoy 3', 'On land. Move it'],
          level: PluginLevelDto.warning,
        ),
      ],
      hints: {'look': 'field', 'opens': 'more'},
    );
    final value = find.text('GFS, ends Sat', findRichText: true);
    expect(
      tester.getRect(value).top,
      greaterThanOrEqualTo(tester.getRect(find.text('Wind')).bottom),
    );
    expect(
      tester.getSize(value).height,
      greaterThan(tester.getSize(find.text('Wind')).height),
    );
    expect(find.text('Buoy 3', findRichText: true), findsOneWidget);
    expect(find.text('On land. Move it', findRichText: true), findsOneWidget);
    // The grey of the row reaches past its words, on both sides.
    final grey = tester.getRect(rowOf('wind'));
    final past = DhruvaSizes.of(tester.element(value)).gapSmall;
    expect(tester.getRect(value).left - grey.left, past);
    expect(
      grey.right - tester.getRect(find.byIcon(Icons.chevron_right).first).right,
      past,
    );
    expect(find.byIcon(Icons.chevron_right), findsNWidgets(2));
    expect(tester.getSize(rowOf('wind')).height, greaterThanOrEqualTo(v.floor));
    await tester.tap(rowOf('wind'));
    await tester.pump();
    expect(api.uiActions.single.action.text, 'wind');
    expectInside(tester);
    await expectNoWhite(tester, v);
  });
}
