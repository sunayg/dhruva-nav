// SPDX-License-Identifier: GPL-3.0-or-later

// Simpler plugin panels: one title, the caption above the rows, a pinned
// main button, short choices as buttons, short times, quiet buttons and
// arrows. General to any plugin.

import 'package:dhruva/theme.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/panel_rows.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/plugins/panel_widgets.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugin_ui_support.dart';

const _id = 'org.example.harbours';
const _kn = 1852 / 3600;

// Saturday 29 December 2026, 14:00 UTC.
final _now = DateTime.utc(2026, 12, 29, 14);

int _ms(int day, int hour) =>
    DateTime.utc(2026, 12, day, hour).millisecondsSinceEpoch;

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
  String? text,
  List<String> options = const [],
  int? selected,
  List<UiRowDto> pickRows = const [],
  String? picked,
  String? off,
  Map<String, String> hints = const {},
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  text: text,
  options: options,
  selected: selected,
  pickRows: pickRows,
  pickedRow: picked,
  off: off,
  facts: const [],
  columns: const [],
  rows: const [],
  cells: const [],
  hints: [
    for (final e in hints.entries) UiHintDto(name: e.key, value: e.value),
  ],
);

UiCellDto _cell(UiCellKind kind, {String? text, int? utcMs, int? oldAfter}) =>
    UiCellDto(
      kind: kind,
      text: text,
      utcMs: utcMs,
      oldAfterMs: oldAfter,
      fieldIds: const ['w'],
    );

UiRowDto _row(
  String id, {
  List<UiCellDto> detail = const [],
  UiCellDto? value,
}) => UiRowDto(
  id: id,
  title: id,
  detail: detail,
  value: value,
  level: PluginLevelDto.info,
);

void main() {
  late FakeEngineApi api;
  late LiveValues live;

  setUp(() async {
    LiveValues.now = () => _now;
    api = FakeEngineApi()..pluginNowMs = _now.millisecondsSinceEpoch;
    await installInto(
      api,
      offerOf(
        manifest: manifestOf(id: _id, name: 'Harbours'),
      ),
    );
    live = LiveValues(
      api: api,
      mid: () => const LatLonDto(lat: 19.5, lon: 72),
      boat: () => const LatLonDto(lat: 18.9, lon: 72.8),
    );
  });
  tearDown(() {
    LiveValues.now = DateTime.now;
    live.dispose();
    api.close();
  });

  Future<void> open(
    WidgetTester tester,
    Variant v,
    List<UiNodeDto> nodes, {
    String? title,
    Size size = phone,
    double textScale = 1,
  }) async {
    api.panels[(_id, 'list')] = _node(
      'root',
      UiKindDto.column,
      children: nodes,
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
              title: title,
              live: live,
            ),
          ),
        ),
      ),
      view: size,
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  // The test ends with the panel gone, so its timers go too.
  Future<void> close(WidgetTester tester) =>
      tester.pumpWidget(const SizedBox.shrink());

  eachVariant('one title: the panel\'s own, read with the plugin\'s name', (
    tester,
    v,
  ) async {
    final semantics = tester.ensureSemantics();
    await open(tester, v, const [], title: 'Find a berth');
    expect(find.text('Find a berth'), findsOneWidget);
    expect(find.text('Harbours'), findsNothing);
    expect(find.bySemanticsLabel('Find a berth, Harbours'), findsOneWidget);
    await close(tester);
    await open(tester, v, const []);
    expect(find.text('Harbours'), findsOneWidget);
    expect(find.bySemanticsLabel('Harbours'), findsOneWidget);
    semantics.dispose();
    await close(tester);
  });

  eachVariant('where values were read is above the rows, with the time', (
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
    await open(tester, v, [
      _node(
        'rows',
        UiKindDto.rows,
        pickRows: [_row('a', value: _cell(UiCellKind.fieldHere))],
      ),
    ]);
    final caption = find.text('At the boat, now');
    expect(caption, findsOneWidget);
    expect(
      tester.getRect(caption).bottom,
      lessThanOrEqualTo(
        tester.getRect(find.byKey(const Key('pickRow_a'))).top + 0.5,
      ),
    );
    // The value ends where the caption does, at the right edge.
    expect(
      tester.getRect(find.text('12 kn from 270°')).right,
      closeTo(tester.getRect(caption).right, 0.5),
    );
    // Sunday 09:00 on the chart; the value read is the same.
    atBoat = false;
    api.chartTimeMs = _ms(30, 9);
    live.changed();
    await tester.pump(LiveValues.gap);
    await tester.pump();
    expect(find.text('Middle of the chart, Wed 09:00'), findsOneWidget);
    await close(tester);
  });

  eachVariant('short times in rows, with no loose dots', (tester, v) async {
    await open(tester, v, [
      _node(
        'rows',
        UiKindDto.rows,
        pickRows: [
          _row(
            'a',
            detail: [
              _cell(UiCellKind.age, utcMs: _ms(29, 8)),
              _cell(UiCellKind.text, text: 'ends'),
              _cell(UiCellKind.time, utcMs: _ms(30, 9)),
            ],
            value: _cell(UiCellKind.time, utcMs: _ms(31, 12)),
          ),
          _row(
            'b',
            detail: [
              _cell(UiCellKind.text, text: 'Made up'),
              _cell(UiCellKind.text, text: 'on'),
              _cell(
                UiCellKind.time,
                utcMs: DateTime.utc(2027, 1, 20, 6).millisecondsSinceEpoch,
              ),
            ],
          ),
        ],
      ),
    ]);
    expect(
      find.textContaining('6 h old, ends Wed 09:00', findRichText: true),
      findsOneWidget,
    );
    expect(find.text('Thu 12:00'), findsOneWidget);
    // Further off than six days: the day and month too.
    expect(
      find.textContaining('Made up, on Wed 20 Jan 06:00', findRichText: true),
      findsOneWidget,
    );
    await close(tester);
  });

  eachVariant('a pinned button stays in view under the list', (
    tester,
    v,
  ) async {
    final nodes = [
      for (var i = 0; i < 40; i++)
        _node('t$i', UiKindDto.text, text: 'Line $i'),
      _node(
        'go',
        UiKindDto.button,
        label: 'Get it',
        off: 'No internet',
        hints: const {'pin': 'bottom'},
      ),
      _node(
        'second',
        UiKindDto.button,
        label: 'Second',
        hints: const {'pin': 'bottom'},
      ),
    ];
    await open(tester, v, nodes);
    await tester.pump();
    final go = find.byKey(const Key('panelButton_go'));
    expect(go, findsOneWidget);
    expect(tester.getRect(go).bottom, lessThanOrEqualTo(phone.height));
    expect(find.text('No internet'), findsOneWidget);
    expect(find.byKey(const Key('panelButton_second')), findsNothing);
    expect(
      find.ancestor(of: go, matching: find.byType(Scrollable)),
      findsNothing,
    );
    expect(tester.takeException(), isNull);
    await close(tester);
  });

  eachVariant('a pinned button goes back into a list it would squeeze', (
    tester,
    v,
  ) async {
    final nodes = [
      for (var i = 0; i < 40; i++)
        _node('t$i', UiKindDto.text, text: 'Line $i'),
      _node(
        'go',
        UiKindDto.button,
        label: 'Get it',
        off: 'There is no internet connection on this device just now',
        hints: const {'pin': 'bottom'},
      ),
    ];
    // A keyboard or huge text leaves little room.
    await open(tester, v, nodes, size: const Size(360, 260), textScale: 2);
    await tester.pump();
    await tester.pump();
    final go = find.byKey(const Key('panelButton_go'));
    expect(go, findsNothing, reason: 'back at the end of the list');
    await tester.scrollUntilVisible(go, 200);
    expect(
      find.ancestor(of: go, matching: find.byType(Scrollable)),
      findsWidgets,
    );
    // The room comes back: pinned again.
    tester.view.physicalSize = const Size(360, 1400);
    await tester.pump();
    await tester.pump();
    expect(
      find.ancestor(of: go, matching: find.byType(Scrollable)),
      findsNothing,
    );
    expect(tester.takeException(), isNull);
    await close(tester);
  });

  for (final kind in [UiKindDto.column, UiKindDto.section]) {
    eachVariant('a pinned ${kind.name} stays in view as a whole', (
      tester,
      v,
    ) async {
      await open(tester, v, [
        for (var i = 0; i < 40; i++)
          _node('t$i', UiKindDto.text, text: 'Line $i'),
        _node(
          'ask',
          kind,
          label: 'Ask',
          hints: const {'pin': 'bottom'},
          children: [
            _node('q', UiKindDto.text, text: 'Get 10 MB?'),
            _node('go', UiKindDto.button, label: 'Get it'),
          ],
        ),
      ]);
      await tester.pump();
      for (final f in [
        find.text('Get 10 MB?'),
        find.byKey(const Key('panelButton_go')),
      ]) {
        expect(f, findsOneWidget);
        expect(tester.getRect(f).bottom, lessThanOrEqualTo(phone.height));
      }
      expect(tester.takeException(), isNull);
      await close(tester);
    });
  }

  eachVariant('a short choice is a row of buttons', (tester, v) async {
    await open(tester, v, [
      _node(
        'days',
        UiKindDto.choice,
        label: 'Days ahead',
        options: const ['2', '3', '5', '7', '10'],
        selected: 1,
      ),
    ]);
    expect(find.byType(PanelChoiceList), findsNothing);
    for (var i = 0; i < 5; i++) {
      final b = find.byKey(Key('choiceSegment_days_$i'));
      expect(tester.getSize(b).height, greaterThanOrEqualTo(v.floor));
      expect(tester.getSize(b).width, greaterThanOrEqualTo(v.floor));
    }
    // Picked by shape too.
    expect(
      find.descendant(
        of: find.byKey(const Key('choiceSegment_days_1')),
        matching: find.byIcon(Icons.check),
      ),
      findsOneWidget,
    );
    expect(find.byIcon(Icons.check), findsOneWidget);
    // At Night filled red is for MOB only.
    final picked = tester.widget<Ink>(
      find.ancestor(
        of: find.byKey(const Key('choiceSegment_days_1')),
        matching: find.byType(Ink),
      ),
    );
    final fill = (picked.decoration as BoxDecoration?)?.color;
    expect(fill, v.night ? isNull : isNotNull);
    await tester.tap(find.byKey(const Key('choiceSegment_days_3')));
    await tester.pump();
    final sent = api.uiActions.single.action;
    expect((sent.kind, sent.index), (UiActionKind.setChoice, 3));
    expect(tester.takeException(), isNull);
    await expectNoWhite(tester, v);
    await close(tester);
  });

  eachVariant('a choice whose labels do not fit is a list with a tick', (
    tester,
    v,
  ) async {
    UiNodeDto choice(String id, List<String> options) =>
        _node(id, UiKindDto.choice, label: id, options: options, selected: 0);
    await open(tester, v, [
      choice('long', const ['A rather long first name', 'And a second one']),
      choice('many', const ['1', '2', '3', '4', '5', '6']),
      choice('one', const ['Only']),
    ]);
    expect(find.byType(PanelChoiceList), findsNWidgets(3));
    await close(tester);
    await open(tester, v, [
      choice('words', const ['North', 'South', 'East']),
    ], textScale: 3);
    expect(find.byType(PanelChoiceList), findsOneWidget);
    expect(tester.takeException(), isNull);
    await close(tester);
  });

  eachVariant(
    'a quiet button is outlined at its own width, the same size to tap',
    (tester, v) async {
      await open(tester, v, [
        _node('t', UiKindDto.text, text: 'Some words'),
        _node(
          'more',
          UiKindDto.button,
          label: 'More',
          hints: const {'look': 'quiet'},
        ),
      ]);
      // It starts where the words above it do.
      final b = find.byKey(const Key('panelButton_more'));
      expect(
        tester.getRect(b).left,
        closeTo(tester.getRect(find.text('Some words')).left, 0.5),
      );
      expect(tester.getSize(b).width, lessThan(phone.width / 2));
      expect(tester.widget(b), isA<OutlinedButton>());
      expect(tester.getSize(b).height, greaterThanOrEqualTo(v.floor));
      await tester.tap(b);
      await tester.pump();
      expect(api.uiActions.single.action.kind, UiActionKind.press);
      await close(tester);
    },
  );

  eachVariant('rows that open something end in an arrow', (tester, v) async {
    await open(tester, v, [
      _node(
        'rows',
        UiKindDto.rows,
        pickRows: [_row('a'), _row('b')],
        hints: const {'opens': 'more'},
      ),
    ]);
    expect(find.byIcon(Icons.chevron_right), findsNWidgets(2));
    final row = tester.getRect(find.byKey(const Key('pickRow_a')));
    // No room is kept for a tick: only what the grey reaches past the words.
    final past = DhruvaSizes.of(tester.element(find.text('a'))).gapSmall;
    expect(tester.getRect(find.text('a')).left, closeTo(row.left + past, 0.5));
    expect(
      tester.getRect(find.byIcon(Icons.chevron_right).first).right,
      closeTo(row.right - past, 0.5),
    );
    await close(tester);
  });

  // Dusk and large text, everything at once, on the smallest phone and in a
  // laptop's side panel.
  for (final density in UiDensity.values) {
    for (final size in const [Size(360, 640), Size(360, 768)]) {
      for (final scale in const [1.0, 2.0]) {
        testWidgets(
          'all of it at Dusk [${density.name} ${size.height} x$scale]',
          (tester) async {
            api.fieldHereResult = (plugin, ids) => const FieldHereDto(
              quantity: FieldQuantityDto.wind,
              vector: true,
              a: 12 * _kn,
              b: 0,
              atBoat: false,
            );
            final v = Variant(density, false, ColourModeDto.dusk);
            await open(
              tester,
              v,
              [
                _node(
                  'days',
                  UiKindDto.choice,
                  label: 'Days ahead',
                  options: const ['2', '3', '5', '7', '10'],
                  selected: 4,
                ),
                _node(
                  'rows',
                  UiKindDto.rows,
                  label: 'Saved',
                  pickRows: [
                    _row(
                      'A long name for a saved forecast',
                      detail: [
                        _cell(UiCellKind.age, utcMs: _ms(29, 8)),
                        _cell(UiCellKind.text, text: 'ends'),
                        _cell(UiCellKind.time, utcMs: _ms(30, 9)),
                      ],
                      value: _cell(UiCellKind.fieldHere),
                    ),
                  ],
                  hints: const {'opens': 'more'},
                ),
                _node(
                  'more',
                  UiKindDto.button,
                  label: 'More models',
                  hints: const {'look': 'quiet'},
                ),
                _node(
                  'go',
                  UiKindDto.button,
                  label: 'Get the forecast for this area',
                  hints: const {'pin': 'bottom'},
                ),
              ],
              title: 'Get a forecast for another area',
              size: size,
              textScale: scale,
            );
            await tester.pump();
            await tester.pump();
            expect(tester.takeException(), isNull);
            final go = find.byKey(const Key('panelButton_go'));
            if (go.evaluate().isEmpty) {
              await tester.scrollUntilVisible(go, 100);
            }
            expect(go, findsOneWidget);
            expect(tester.takeException(), isNull);
            await close(tester);
          },
        );
      }
    }
  }
}
