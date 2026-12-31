// SPDX-License-Identifier: GPL-3.0-or-later

// Fields drawn as a list row (`look` = `row`), a choice as chips (`look` =
// `chips`) and a date-time that asks only the time (`look` = `time`).

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_button.dart';
import 'package:dhruva/mob/mob_scope.dart';
import 'package:dhruva/plugins/panel_rows.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/theme.dart';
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

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  String? label,
  Map<String, String> hints = const {},
  List<String> looks = const [],
  List<String> options = const [],
  int? selected,
  LatLonDto? at,
  String? placeName,
  int? utcMs,
  String? off,
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: const [],
  label: label,
  facts: const [],
  columns: const [],
  rows: const [],
  options: options,
  selected: selected,
  cells: const [],
  hints: [
    for (final e in hints.entries) UiHintDto(name: e.key, value: e.value),
    for (final l in looks) UiHintDto(name: 'look', value: l),
  ],
  pickRows: const [],
  at: at,
  placeName: placeName,
  utcMs: utcMs,
  off: off,
);

final _ten = [for (var i = 1; i <= 10; i++) 'Harbour number $i'];

int _ms(int y, int mo, int d, int h, int mi) =>
    DateTime(y, mo, d, h, mi).millisecondsSinceEpoch;

void main() {
  late FakeEngineApi api;
  late List<String> picks;

  setUp(() async {
    api = FakeEngineApi();
    picks = [];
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
    UiNodeDto node, {
    double textScale = 1,
    bool mob = false,
  }) async {
    api.panels[(_id, 'list')] = node;
    tester.view.physicalSize = phone;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(v.mode, density: v.density),
        builder: (context, child) {
          final page = RepaintBoundary(
            key: shot,
            child: MediaQuery(
              data: MediaQuery.of(context)
                  .copyWith(textScaler: TextScaler.linear(textScale)),
              child: child!,
            ),
          );
          return mob ? MobScope(onPress: () {}, child: page) : page;
        },
        home: Scaffold(
          body: PluginPanelView(
            api: api,
            plugin: _id,
            pluginName: 'Harbours',
            panel: 'list',
            pickPlace: (node) async {
              picks.add(node);
              return (at: const LatLonDto(lat: 1, lon: 2), name: 'Picked');
            },
          ),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  void expectInside(WidgetTester tester) {
    expect(tester.takeException(), isNull);
    for (final e in find.byType(RichText).evaluate()) {
      final r = tester.getRect(find.byElementPredicate((x) => x == e));
      expect(r.left, greaterThanOrEqualTo(0));
      expect(r.right, lessThanOrEqualTo(phone.width + 0.5));
    }
  }

  const posKey = Key('panelPosition_to');
  const dateKey = Key('panelDate_when');

  UiNodeDto position({String? off, LatLonDto? at, String? name}) => _node(
    'to',
    UiKindDto.position,
    label: 'Going to',
    looks: const ['row'],
    at: at,
    placeName: name,
    off: off,
  );

  UiNodeDto when({
    int? utcMs,
    List<String> looks = const ['time'],
    String? off,
  }) => _node(
    'when',
    UiKindDto.dateTime,
    label: 'At',
    looks: looks,
    utcMs: utcMs,
    off: off,
  );

  each('a row position starts the pick from anywhere on the row', (
    tester,
    v,
  ) async {
    await open(tester, v, position());
    expect(find.byType(OutlinedButton), findsNothing);
    expect(find.text('Not set'), findsOneWidget);
    final row = tester.getRect(find.byKey(posKey));
    expect(row.height, greaterThanOrEqualTo(v.floor));
    expect(row.width, greaterThan(phone.width * 0.8));
    await tester.tap(find.text('Going to'));
    await tester.pump();
    await tester.tap(find.byIcon(Icons.chevron_right));
    await tester.pump();
    // The grey reaches this far past the row's own end.
    final past = DhruvaSizes.of(tester.element(find.byKey(posKey))).gapSmall;
    await tester.tapAt(row.centerRight - Offset(past + 2, 0));
    await tester.pump();
    expect(picks, ['to', 'to', 'to']);
    expect(api.uiActions.last.action.name, 'Picked');
    expectInside(tester);
    await expectNoWhite(tester, v);

    await open(
      tester,
      v,
      position(
        at: const LatLonDto(lat: 1, lon: 2),
        name: 'A long harbour name',
      ),
      textScale: 2,
    );
    expect(find.text('A long harbour name'), findsOneWidget);
    expectInside(tester);
  });

  each('a greyed-out row does not pick', (tester, v) async {
    await open(tester, v, position(off: 'Not now'));
    await tester.tap(find.byKey(posKey), warnIfMissed: false);
    await tester.pump();
    expect(picks, isEmpty);
    expect(find.text('Not now'), findsOneWidget);
  });

  each('a row date and time picks from anywhere on the row', (tester, v) async {
    final at = _ms(2026, 12, 30, 6, 0);
    await open(tester, v, when(utcMs: at, looks: const ['row']));
    expect(find.byType(OutlinedButton), findsNothing);
    expect(find.text('2026-12-30 06:00'), findsOneWidget);
    expect(
      tester.getSize(find.byKey(dateKey)).height,
      greaterThanOrEqualTo(v.floor),
    );
    await tester.tap(find.text('At'));
    await tester.pumpAndSettle();
    expect(find.byType(DatePickerDialog), findsOneWidget);
  });

  each('ten options are a list with a tick, each a full target', (
    tester,
    v,
  ) async {
    UiNodeDto chips(int selected) => _node(
      'boat',
      UiKindDto.choice,
      label: 'Which one',
      looks: const ['chips'],
      options: _ten,
      selected: selected,
    );
    Finder row(int i) => find.byKey(Key('choiceSegment_boat_$i'));
    await open(tester, v, chips(2));
    final tops = <double>{};
    for (var i = 0; i < 10; i++) {
      final r = tester.getRect(row(i));
      expect(r.width, greaterThanOrEqualTo(v.floor));
      expect(r.height, greaterThanOrEqualTo(v.floor));
      tops.add(r.top);
    }
    expect(tops.length, 10);
    // The picked one has a tick, not only a colour, and only it.
    expect(find.byIcon(Icons.check), findsOneWidget);
    expect(
      find.descendant(of: row(2), matching: find.byIcon(Icons.check)),
      findsOneWidget,
    );
    await tester.tap(row(4));
    await tester.pump();
    expect(api.uiActions.single.action.kind, UiActionKind.setChoice);
    expect(api.uiActions.single.action.index, 4);
    expectInside(tester);
    await expectNoWhite(tester, v);

    await open(tester, v, chips(2), textScale: 2);
    await tester.ensureVisible(row(9));
    expectInside(tester);
  });

  each('a few options are one bar, and a screen reader hears the pick', (
    tester,
    v,
  ) async {
    final semantics = tester.ensureSemantics();
    await open(
      tester,
      v,
      _node(
        'boat',
        UiKindDto.choice,
        label: 'Which one',
        looks: const ['chips'],
        options: const ['One', 'Two'],
        selected: 1,
      ),
    );
    expect(find.byKey(const Key('choiceSegment_boat_0')), findsOneWidget);
    expect(
      tester.getSemantics(find.bySemanticsLabel('Two')),
      matchesSemantics(
        label: 'Two',
        isButton: true,
        isSelected: true,
        hasSelectedState: true,
        isInMutuallyExclusiveGroup: true,
        hasEnabledState: true,
        isEnabled: true,
        isFocusable: true,
        hasTapAction: true,
        hasFocusAction: true,
      ),
    );
    semantics.dispose();
  });

  each('unknown look values are ignored', (tester, v) async {
    await open(
      tester,
      v,
      _node('to', UiKindDto.position, label: 'To', looks: const ['chips']),
    );
    expect(find.widgetWithText(OutlinedButton, 'Pick'), findsOneWidget);
    await open(tester, v, when(looks: const ['wide']));
    expect(find.widgetWithText(OutlinedButton, 'Set'), findsOneWidget);
  });

  /// Opens the time picker, types [hour]:[minute] and accepts.
  Future<void> pickTime(WidgetTester tester, int hour, int minute) async {
    await tester.tap(find.byKey(dateKey));
    await tester.pumpAndSettle();
    expect(find.byType(DatePickerDialog), findsNothing);
    expect(find.byType(TimePickerDialog), findsOneWidget);
    await tester.tap(find.byIcon(Icons.keyboard_outlined));
    await tester.pumpAndSettle();
    final fields = find.descendant(
      of: find.byType(TimePickerDialog),
      matching: find.byType(TextField),
    );
    // A 12 hour clock: the period is a button of its own.
    await tester.tap(find.text(hour < 12 ? 'AM' : 'PM'));
    await tester.enterText(fields.first, '${(hour + 11) % 12 + 1}');
    await tester.enterText(fields.last, '$minute');
    await tester.tap(find.text('OK'));
    await tester.pumpAndSettle();
  }

  DateTime sent() =>
      DateTime.fromMillisecondsSinceEpoch(api.uiActions.single.action.utcMs!);

  each('time only: asks no date and keeps the day', (tester, v) async {
    await open(tester, v, when(utcMs: _ms(2026, 12, 30, 6, 0)));
    // Only the time is written: the day is not this field's to show.
    expect(find.text('06:00'), findsOneWidget);
    await pickTime(tester, 14, 37);
    expect(api.uiActions.single.action.kind, UiActionKind.setDateTime);
    expect(api.uiActions.single.action.utcMs, _ms(2026, 12, 30, 14, 37));
  });

  each('time only in a row, with both looks', (tester, v) async {
    await open(
      tester,
      v,
      when(utcMs: _ms(2026, 12, 30, 6, 0), looks: const ['row', 'time']),
    );
    expect(find.byType(OutlinedButton), findsNothing);
    expect(find.text('06:00'), findsOneWidget);
    await pickTime(tester, 14, 37);
    expect(sent(), DateTime(2026, 12, 30, 14, 37));
  });

  // Run with TZ=Europe/London or America/New_York to cross a real change.
  for (final (month, day) in const [(3, 8), (3, 29), (10, 25), (11, 1)]) {
    testWidgets('time only on a day the clocks change sends the time shown '
        '[$month-$day]', (tester) async {
      await open(
        tester,
        variants.first,
        when(utcMs: _ms(2026, month, day, 0, 0)),
      );
      await pickTime(tester, 14, 37);
      expect(sent(), DateTime(2026, month, day, 14, 37));
    });
  }

  each('with no value yet, time only uses today', (tester, v) async {
    LiveValues.now = () => DateTime(2027, 2, 3, 9, 15);
    addTearDown(() => LiveValues.now = DateTime.now);
    await open(tester, v, when());
    expect(find.text('Set'), findsOneWidget);
    await pickTime(tester, 14, 37);
    expect(sent(), DateTime(2027, 2, 3, 14, 37));
  });

  each('the time picker carries the man overboard button', (tester, v) async {
    await open(tester, v, when(), mob: true);
    await tester.tap(find.byKey(dateKey));
    await tester.pumpAndSettle();
    expect(find.byType(TimePickerDialog), findsOneWidget);
    expect(find.byType(MobButton).hitTestable(), findsOneWidget);
    await expectNoWhite(tester, v);
  });
}
