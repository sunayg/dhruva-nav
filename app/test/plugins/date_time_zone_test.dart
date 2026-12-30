// SPDX-License-Identifier: GPL-3.0-or-later

// Days and times of a DateTime control, worked out in the zone the user's
// times are shown in. The zone is given by each test, never the machine's.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_button.dart';
import 'package:dhruva/mob/mob_scope.dart';
import 'package:dhruva/plugins/panel_rows.dart';
import 'package:dhruva/plugins/panel_units.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import '../plugin_ui_support.dart';

const _id = 'org.example.harbours';

int _utc(int y, int mo, int d, [int h = 0, int mi = 0]) =>
    DateTime.utc(y, mo, d, h, mi).millisecondsSinceEpoch;

Duration _india(DateTime _) => const Duration(hours: 5, minutes: 30);

/// New York in 2027: summer time from 14 March 07:00 UTC to 7 November
/// 06:00 UTC.
Duration _newYork(DateTime t) {
  final summer =
      !t.isBefore(DateTime.utc(2027, 3, 14, 7)) &&
      t.isBefore(DateTime.utc(2027, 11, 7, 6));
  return Duration(hours: summer ? -4 : -5);
}

final _inIndia = PanelUnits(deviceOffset: _india);
final _inNewYork = PanelUnits(deviceOffset: _newYork);
final _inUtc = PanelUnits(zone: TideTimeZone.utc, deviceOffset: _india);

/// 31 December in India, 30 December in New York and in UTC.
final _newYearsEve = _utc(2026, 12, 30, 20);

final _variants = [
  ...variants,
  for (final v in variants)
    if (!v.night) Variant(v.density, v.linux, ColourModeDto.dusk),
];

UiNodeDto _when({
  Map<String, String> hints = const {'look': 'when'},
  int? utcMs,
  String? off,
}) => UiNodeDto(
  id: 'when',
  kind: UiKindDto.dateTime,
  children: const [],
  label: 'Leave',
  facts: const [],
  columns: const [],
  rows: const [],
  options: const [],
  cells: const [],
  hints: [
    for (final e in hints.entries) UiHintDto(name: e.key, value: e.value),
  ],
  pickRows: const [],
  utcMs: utcMs,
  off: off,
);

const _pickNow = {'look': 'when', 'now': 'no'};

final _segNow = find.byKey(const Key('choiceSegment_when_0'));
final _segPick = find.byKey(const Key('choiceSegment_when_1'));
final _time = find.byKey(const Key('panelTime_when'));
final _anyDate = find.byKey(const Key('panelAnyDate_when'));
final _plain = find.byKey(const Key('panelDate_when'));
Finder _chip(int i) => find.byKey(Key('choiceChip_when_$i'));
Finder _anyChip = find.byWidgetPredicate(
  (w) =>
      w.key is ValueKey<String> &&
      (w.key! as ValueKey<String>).value.startsWith('choiceChip_when_'),
);
Finder _inside(Finder of, String text) =>
    find.descendant(of: of, matching: find.text(text));

void main() {
  late FakeEngineApi api;

  setUp(() async {
    api = FakeEngineApi();
    LiveValues.now = () =>
        DateTime.fromMillisecondsSinceEpoch(_newYearsEve, isUtc: true);
    await installInto(
      api,
      offerOf(
        manifest: manifestOf(id: _id, name: 'Harbours'),
      ),
    );
  });
  tearDown(() {
    LiveValues.now = DateTime.now;
    return api.close();
  });

  void at(int utcMs) =>
      LiveValues.now = () =>
          DateTime.fromMillisecondsSinceEpoch(utcMs, isUtc: true);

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
    UiNodeDto node, {
    PanelUnits? units,
    Variant? v,
    double textScale = 1,
    bool mob = false,
  }) async {
    final variant = v ?? _variants.first;
    api.panels[(_id, 'list')] = node;
    api.uiActions.clear();
    tester.view.physicalSize = phone;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(variant.mode, density: variant.density),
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
            units: units ?? _inIndia,
          ),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> press(WidgetTester tester, Finder f) async {
    await tester.ensureVisible(f);
    await tester.pumpAndSettle();
    await tester.tap(f);
    await tester.pumpAndSettle();
  }

  int sent() {
    final a = api.uiActions.single.action;
    expect(a.kind, UiActionKind.setDateTime);
    return a.utcMs!;
  }

  /// In the open time picker, types [hour]:[minute] and accepts.
  Future<void> typeTime(WidgetTester tester, int hour, int minute) async {
    expect(find.byType(TimePickerDialog), findsOneWidget);
    await tester.tap(find.byIcon(Icons.keyboard_outlined));
    await tester.pumpAndSettle();
    final fields = find.descendant(
      of: find.byType(TimePickerDialog),
      matching: find.byType(TextField),
    );
    await tester.tap(find.text(hour < 12 ? 'AM' : 'PM'));
    await tester.enterText(fields.first, '${(hour + 11) % 12 + 1}');
    await tester.enterText(fields.last, '$minute');
    await tester.tap(find.text('OK'));
    await tester.pumpAndSettle();
  }

  Future<void> ok(WidgetTester tester) async {
    await tester.tap(find.text('OK'));
    await tester.pumpAndSettle();
  }

  group('a moment from a clock time', () {
    test('in the user\'s zone, also over a change of summer time', () {
      expect(_inIndia.toUtcMs(2027, 1, 1, 6, 0), _utc(2027, 1, 1, 0, 30));
      expect(_inUtc.toUtcMs(2027, 1, 1, 6, 0), _utc(2027, 1, 1, 6));
      expect(_inNewYork.toUtcMs(2027, 3, 13, 6, 0), _utc(2027, 3, 13, 11));
      expect(_inNewYork.toUtcMs(2027, 3, 14, 6, 0), _utc(2027, 3, 14, 10));
      // Skipped: moves on by the hour.
      expect(_inNewYork.toUtcMs(2027, 3, 14, 2, 30), _utc(2027, 3, 14, 7, 30));
      // Twice: the first.
      expect(_inNewYork.toUtcMs(2027, 11, 7, 1, 30), _utc(2027, 11, 7, 5, 30));
      // Past the end of a month.
      expect(_inUtc.toUtcMs(2026, 12, 32, 6, 0), _utc(2027, 1, 1, 6));
    });
  });

  testWidgets('Pick a time sends tomorrow 06:00 in the user\'s zone', (
    tester,
  ) async {
    const yes = {'look': 'when', 'now': 'yes'};
    await open(tester, _when(hints: yes), units: _inIndia);
    await press(tester, _segPick);
    expect(sent(), _utc(2027, 1, 1, 0, 30));

    await open(tester, _when(hints: yes), units: _inNewYork);
    await press(tester, _segPick);
    expect(sent(), _utc(2026, 12, 31, 11));

    await open(tester, _when(hints: {...yes, 'first': '17:45'}), units: _inUtc);
    await press(tester, _segPick);
    expect(sent(), _utc(2026, 12, 31, 17, 45));
  });

  each('with UTC chosen, the when look is all UTC and says so', (
    tester,
    v,
  ) async {
    final value = _utc(2027, 1, 1, 6);
    final node = _when(hints: _pickNow, utcMs: value);
    await open(tester, node, units: _inUtc, v: v);
    // Today is 30 December in UTC, though India is a day on.
    expect(_inside(_chip(0), 'Today\n30 Dec'), findsOneWidget);
    expect(_inside(_chip(2), 'Fri\n1 Jan'), findsOneWidget);
    expect(_inside(_time, '06:00 UTC'), findsOneWidget);
    expect(_inside(_anyDate, '2027-01-01'), findsOneWidget);
    expect(find.text('Days and times are UTC'), findsOneWidget);

    await press(tester, _chip(1));
    expect(sent(), _utc(2026, 12, 31, 6));

    await open(tester, node, units: _inUtc, v: v);
    await press(tester, _time);
    expect(find.text('Select time (UTC)'), findsOneWidget);
    await typeTime(tester, 14, 37);
    expect(sent(), _utc(2027, 1, 1, 14, 37));

    await open(tester, node, units: _inUtc, v: v);
    await press(tester, _anyDate);
    expect(find.text('Select date (UTC)'), findsOneWidget);
    await tester.tap(find.text('20'));
    await ok(tester);
    expect(sent(), _utc(2027, 1, 20, 6));
  });

  for (final (name, looks) in const [
    ('a plain one', <String, String>{}),
    ('a row', {'look': 'row'}),
  ]) {
    each('$name shows and sends the user\'s zone', (tester, v) async {
      final value = _utc(2026, 12, 30, 20, 15);
      final node = _when(hints: looks, utcMs: value);
      for (final (units, shown, want) in [
        (_inUtc, '2026-12-30 20:15 UTC', value),
        (_inIndia, '2026-12-31 01:45', value),
        (_inNewYork, '2026-12-30 15:15', value),
      ]) {
        await open(tester, node, units: units, v: v);
        expect(_inside(_plain, shown), findsOneWidget);
        // Accepting what the pickers start at sends the same moment.
        await press(tester, _plain);
        expect(find.byType(DatePickerDialog), findsOneWidget);
        await ok(tester);
        await ok(tester);
        expect(sent(), want);
      }
    });
  }

  each('time only shows, keeps the day and sends in the user\'s zone', (
    tester,
    v,
  ) async {
    // 31 December 01:45 in India.
    final node = _when(
      hints: {'look': 'time'},
      utcMs: _utc(2026, 12, 30, 20, 15),
    );
    await open(tester, node, units: _inIndia, v: v);
    expect(_inside(_plain, '01:45'), findsOneWidget);
    await press(tester, _plain);
    await typeTime(tester, 14, 37);
    expect(sent(), _utc(2026, 12, 31, 9, 7));

    await open(tester, node, units: _inUtc, v: v);
    expect(_inside(_plain, '20:15 UTC'), findsOneWidget);
    await press(tester, _plain);
    await typeTime(tester, 14, 37);
    expect(sent(), _utc(2026, 12, 30, 14, 37));
  });

  testWidgets('another day keeps the clock time over a change of summer time', (
    tester,
  ) async {
    at(_utc(2027, 3, 13, 9));
    await open(
      tester,
      _when(hints: _pickNow, utcMs: _utc(2027, 3, 13, 11)),
      units: _inNewYork,
    );
    expect(_inside(_time, '06:00'), findsOneWidget);
    await press(tester, _chip(1));
    expect(sent(), _utc(2027, 3, 14, 10));
  });

  testWidgets('a time that day does not have moves on', (tester) async {
    at(_utc(2027, 3, 13, 9));
    // 13 March 02:30 in New York.
    await open(
      tester,
      _when(hints: _pickNow, utcMs: _utc(2027, 3, 13, 7, 30)),
      units: _inNewYork,
    );
    await press(tester, _chip(1));
    final moved = sent();
    expect(moved, _utc(2027, 3, 14, 7, 30));
    await open(
      tester,
      _when(hints: _pickNow, utcMs: moved),
      units: _inNewYork,
    );
    expect(_inside(_time, '03:30'), findsOneWidget);
  });

  testWidgets('days run from today to until, ten at most', (tester) async {
    // 31 December 01:30 in India: 2 January 23:00 there is until.
    await open(
      tester,
      _when(hints: {'look': 'when', 'until': '${_utc(2027, 1, 2, 17, 30)}'}),
    );
    expect(_anyChip, findsNWidgets(3));
    expect(_inside(_chip(0), 'Today\n31 Dec'), findsOneWidget);
    expect(_inside(_chip(2), 'Sat\n2 Jan'), findsOneWidget);

    await open(
      tester,
      _when(hints: {'look': 'when', 'until': '${_utc(2027, 3, 1)}'}),
    );
    expect(_anyChip, findsNWidgets(10));
  });

  testWidgets('with no until, ten', (tester) async {
    await open(tester, _when());
    expect(_anyChip, findsNWidgets(10));
    expect(_inside(_chip(9), 'Sat\n9 Jan'), findsOneWidget);
  });

  testWidgets('the first day is the user\'s today, not UTC\'s', (tester) async {
    await open(tester, _when(), units: _inIndia);
    expect(_inside(_chip(0), 'Today\n31 Dec'), findsOneWidget);
    await open(tester, _when(), units: _inNewYork);
    expect(_inside(_chip(0), 'Today\n30 Dec'), findsOneWidget);
  });

  testWidgets('past midnight the chips move on', (tester) async {
    await open(tester, _when(), units: _inUtc);
    expect(_inside(_chip(0), 'Today\n30 Dec'), findsOneWidget);
    at(_utc(2026, 12, 31, 0, 0));
    await tester.pump(const Duration(seconds: 11));
    expect(_inside(_chip(0), 'Today\n31 Dec'), findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  each('the picked day is ticked; a date outside the chips is not', (
    tester,
    v,
  ) async {
    await open(
      tester,
      _when(hints: _pickNow, utcMs: _utc(2027, 1, 1, 0, 30)),
      v: v,
    );
    Finder ticked() => find.descendant(
      of: find.byKey(const Key('panelDays_when')),
      matching: find.byIcon(Icons.check),
    );
    expect(ticked(), findsOneWidget);
    expect(
      find.descendant(of: _chip(1), matching: find.byIcon(Icons.check)),
      findsOneWidget,
    );
    await open(
      tester,
      _when(hints: _pickNow, utcMs: _utc(2027, 2, 14, 6)),
      v: v,
    );
    expect(ticked(), findsNothing);
    expect(_inside(_anyDate, '2027-02-14'), findsOneWidget);
    await expectNoWhite(tester, v);
  });

  testWidgets('Now sends the present moment', (tester) async {
    await open(tester, _when(hints: _pickNow, utcMs: _utc(2027, 1, 1, 0, 30)));
    await press(tester, _segNow);
    expect(sent(), _newYearsEve);
  });

  testWidgets('with Now picked there are no days or time', (tester) async {
    await open(tester, _when(hints: {'look': 'when', 'now': 'yes'}));
    expect(_anyChip, findsNothing);
    expect(_time, findsNothing);
    expect(_anyDate, findsNothing);
    await press(tester, _segNow);
    expect(api.uiActions, isEmpty);
  });

  testWidgets('without the now hint there is no Now', (tester) async {
    for (final hints in [
      {'look': 'when'},
      {'look': 'when', 'now': 'maybe'},
    ]) {
      await open(tester, _when(hints: hints));
      expect(_segNow, findsNothing);
      expect(_time, findsOneWidget);
    }
  });

  testWidgets('a bad first or until is ignored', (tester) async {
    for (final bad in ['6:00', '24:00', '06:60', 'soon', '']) {
      await open(
        tester,
        _when(hints: {'look': 'when', 'now': 'yes', 'first': bad}),
      );
      await press(tester, _segPick);
      expect(sent(), _utc(2027, 1, 1, 0, 30), reason: bad);
    }
    for (final bad in ['soon', '', '1.5', '999999999999999999999']) {
      await open(tester, _when(hints: {'look': 'when', 'until': bad}));
      expect(_anyChip, findsNWidgets(10), reason: bad);
      expect(tester.takeException(), isNull);
    }
  });

  each('a time no date can hold does not break it', (tester, v) async {
    await open(
      tester,
      _when(hints: _pickNow, utcMs: 9223372036854775807),
      v: v,
    );
    expect(tester.takeException(), isNull);
    expect(_inside(_time, 'Set'), findsOneWidget);
    await press(tester, _anyDate);
    expect(find.byType(DatePickerDialog), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  each('nothing is sent before a press', (tester, v) async {
    for (final hints in const [
      {'look': 'when'},
      {'look': 'when', 'now': 'yes'},
      {'look': 'when', 'now': 'no', 'first': '06:00'},
    ]) {
      await open(tester, _when(hints: hints), v: v);
      await tester.pump(const Duration(seconds: 30));
      expect(api.uiActions, isEmpty);
    }
    // Nor by a picker that is closed again.
    await open(
      tester,
      _when(hints: _pickNow, utcMs: _newYearsEve),
      v: v,
    );
    for (final f in [_time, _anyDate]) {
      await press(tester, f);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
    }
    expect(api.uiActions, isEmpty);
  });

  each('greyed out, nothing picks', (tester, v) async {
    await open(
      tester,
      _when(hints: _pickNow, utcMs: _newYearsEve, off: 'Not now'),
      v: v,
    );
    for (final f in [_segNow, _chip(1), _time, _anyDate]) {
      await tester.tap(f, warnIfMissed: false);
      await tester.pumpAndSettle();
    }
    expect(api.uiActions, isEmpty);
    expect(find.byType(Dialog), findsNothing);
  });

  each('360 px and text at 200 %: full targets and nothing outside', (
    tester,
    v,
  ) async {
    for (final scale in [1.0, 2.0]) {
      await open(
        tester,
        _when(hints: _pickNow, utcMs: _utc(2027, 1, 1, 0, 30)),
        v: v,
        textScale: scale,
      );
      expect(tester.takeException(), isNull);
      for (final f in [_segNow, _segPick, _chip(0), _time, _anyDate]) {
        await tester.ensureVisible(f);
        await tester.pumpAndSettle();
        final r = tester.getRect(f);
        expect(r.width, greaterThanOrEqualTo(v.floor), reason: '$f');
        expect(r.height, greaterThanOrEqualTo(v.floor), reason: '$f');
        expect(r.left, greaterThanOrEqualTo(0), reason: '$f');
        expect(r.right, lessThanOrEqualTo(phone.width + 0.5), reason: '$f');
      }
      // The last day is reached by scrolling the row.
      await press(tester, _chip(9));
      expect(api.uiActions, hasLength(1));
      await expectNoWhite(tester, v);
    }
  });

  each('the pickers carry the man overboard button', (tester, v) async {
    final node = _when(hints: _pickNow, utcMs: _newYearsEve);
    for (final f in [_time, _anyDate]) {
      await open(tester, node, v: v, mob: true);
      await press(tester, f);
      expect(find.byType(Dialog), findsOneWidget);
      expect(find.byType(MobButton).hitTestable(), findsOneWidget);
      await expectNoWhite(tester, v);
    }
  });
}
