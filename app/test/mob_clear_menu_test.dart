// SPDX-License-Identifier: GPL-3.0-or-later

// A plugin's list never lies under the man overboard button, and the button
// stays in reach while the list is open (#236).

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart'
    show DatePickerDialog, InkWell, TimePickerDialog;

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugin_ui_support.dart';

const _plugin = 'org.example.lists';

/// Enough options to fill a phone, none of them a word of the app's.
final _options = [for (var i = 0; i < 9; i++) 'Choice number $i'];

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  List<String> options = const [],
  int? selected,
  String? label,
  String? text,
  int? utcMs,
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  text: text,
  selected: selected,
  utcMs: utcMs,
  facts: const [],
  columns: const [],
  rows: const [],
  options: options,
  cells: const [],
  hints: const [],
  pickRows: const [],
);

void main() {
  late FakeEngineApi api;
  setUp(() => api = FakeEngineApi());

  Future<void> open(
    WidgetTester tester,
    Size size,
    UiSize ui, {
    required int selected,
    required int above,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await installInto(
      api,
      offerOf(
        manifest: manifestOf(id: _plugin, name: 'Lists'),
      ),
    );
    api.pluginPanelList = const [
      PluginPanelInfoDto(
        menu: true,
        plugin: _plugin,
        panel: 'main',
        title: 'Pick one',
      ),
    ];
    api.panels[(_plugin, 'main')] = _node(
      'root',
      UiKindDto.column,
      children: [
        for (var i = 0; i < above; i++)
          _node('t$i', UiKindDto.text, text: 'Line $i'),
        _node(
          'c',
          UiKindDto.choice,
          label: 'Value',
          options: _options,
          selected: selected,
        ),
        _node(
          'd',
          UiKindDto.dateTime,
          label: 'Leave at',
          utcMs: DateTime.utc(2026, 12, 15, 12).millisecondsSinceEpoch,
        ),
      ],
    );
    await tester.pumpWidget(DhruvaApp(api: api, initialSize: ui));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
    final menu = find.byKey(const Key('menuButton'));
    if (menu.evaluate().isNotEmpty) {
      await tester.tap(menu);
      await tester.pumpAndSettle();
    }
    final row = find.byKey(const Key('menuExtra_$_plugin/main'));
    await tester.ensureVisible(row);
    await tester.pumpAndSettle();
    await tester.tap(row);
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byKey(const Key('panelChoice_c')));
    await tester.pumpAndSettle();
  }

  const sizes = {
    'phone': Size(411, 866),
    'small phone': Size(360, 640),
    'on its side': Size(800, 411),
    'laptop': Size(1280, 800),
  };
  for (final MapEntry(key: name, value: size) in sizes.entries) {
    for (final ui in [UiSize.comfortable, UiSize.compact]) {
      for (final selected in [0, 8]) {
        testWidgets('every row is clear of MOB: $name ${ui.name} '
            'with $selected picked', (tester) async {
          if (name == 'laptop') {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
          await open(tester, size, ui, selected: selected, above: 3);
          // Each row in turn: open the list, find it, and tap its middle
          // and both ends.
          for (var i = 0; i < _options.length; i++) {
            await tester.tap(find.byKey(const Key('panelChoice_c')));
            await tester.pumpAndSettle();
            final text = find.text(_options[i]).last;
            await tester.ensureVisible(text);
            await tester.pumpAndSettle();
            final row = tester.getRect(
              find.ancestor(of: text, matching: find.byType(InkWell)).first,
            );
            final mob = find.byKey(const Key('mobButton')).hitTestable();
            expect(mob, findsOneWidget, reason: 'MOB stays in reach');
            expect(
              row.overlaps(tester.getRect(mob)),
              isFalse,
              reason: '${_options[i]} at $row, MOB at ${tester.getRect(mob)}',
            );
            final before = api.uiActions.length;
            await tester.tapAt(row.center);
            await tester.pumpAndSettle();
            // Tapping the picked one again sends nothing.
            if (i != selected) {
              expect(api.uiActions.length, before + 1, reason: _options[i]);
              expect(api.uiActions.last.action.index, i);
            }
          }
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }
  }

  Future<void> openList(WidgetTester tester) async {
    await tester.tap(find.byKey(const Key('panelChoice_c')));
    await tester.pumpAndSettle();
  }

  void expectClear(WidgetTester tester) {
    final list = tester.getRect(find.byKey(const Key('choiceMenu')));
    final mob = find.byKey(const Key('mobButton')).hitTestable();
    expect(mob, findsOneWidget);
    expect(list.overlaps(tester.getRect(mob)), isFalse, reason: '$list');
  }

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    testWidgets('the list stays clear when the keyboard closes ${ui.name}', (
      tester,
    ) async {
      tester.view.viewInsets = const FakeViewPadding(bottom: 300);
      addTearDown(tester.view.resetViewInsets);
      await open(tester, const Size(411, 866), ui, selected: 0, above: 3);
      await openList(tester);
      // The field loses the focus to the list, so the keyboard goes and the
      // sheet drops, with MOB.
      tester.view.viewInsets = FakeViewPadding.zero;
      await tester.pumpAndSettle();
      expectClear(tester);
    });

    testWidgets('the list goes with its panel ${ui.name}', (tester) async {
      await open(tester, const Size(411, 866), ui, selected: 0, above: 3);
      await openList(tester);
      api.panels[(_plugin, 'main')] = _node(
        'root',
        UiKindDto.column,
        children: [_node('t', UiKindDto.text, text: 'Changed')],
      );
      api.emitPluginEvent(
        const PluginEventDto(
          kind: PluginEventKind.panelChanged,
          plugin: _plugin,
          panel: 'main',
          extensions: [],
          names: [],
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('choiceMenu')), findsNothing);
      expect(api.uiActions, isEmpty);
    });

    testWidgets('the value is at the end of its row ${ui.name}', (
      tester,
    ) async {
      await open(tester, const Size(411, 866), ui, selected: 0, above: 0);
      api.panels[(_plugin, 'main')] = _node(
        'root',
        UiKindDto.column,
        children: [
          _node(
            'c',
            UiKindDto.choice,
            label: 'Value',
            options: const ['1', '2', '3', '4', '5', '6'],
            selected: 0,
          ),
        ],
      );
      api.emitPluginEvent(
        const PluginEventDto(
          kind: PluginEventKind.panelChanged,
          plugin: _plugin,
          panel: 'main',
          extensions: [],
          names: [],
        ),
      );
      await tester.pumpAndSettle();
      final button = tester.getRect(find.byKey(const Key('panelChoice_c')));
      final label = tester.getRect(find.text('Value'));
      expect(button.right, greaterThan(411 - label.left - 1));
    });
  }

  // #237: the date and time pickers a panel opens.
  final mobButton = find.byKey(const Key('mobButton'));

  /// Exactly one MOB, full size and clear of [targets], each of which a tap
  /// reaches.
  void expectClearOf(WidgetTester tester, Map<String, Finder> targets) {
    final mob = mobButton.hitTestable();
    expect(mob, findsOneWidget, reason: 'MOB stays in reach');
    final sizes = DhruvaSizes.of(tester.element(mob));
    expect(tester.getSize(mob), Size.square(sizes.mobButton));
    final at = tester.getRect(mob);
    final screen = tester.view.physicalSize;
    expect((Offset.zero & screen).contains(at.topLeft), isTrue);
    expect(
      (Offset.zero & screen).contains(at.bottomRight - const Offset(1, 1)),
      isTrue,
      reason: 'MOB on screen: $at',
    );
    for (final MapEntry(key: name, value: finder) in targets.entries) {
      expect(finder, findsOneWidget, reason: name);
      expect(finder.hitTestable(), findsOneWidget, reason: '$name is covered');
      expect(
        tester.getRect(finder).overlaps(at),
        isFalse,
        reason: '$name ${tester.getRect(finder)}, MOB $at',
      );
    }
  }

  for (final MapEntry(key: name, value: size) in sizes.entries) {
    for (final ui in [UiSize.comfortable, UiSize.compact]) {
      testWidgets('every day is clear of MOB: $name ${ui.name}', (
        tester,
      ) async {
        if (name == 'laptop') {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        }
        addTearDown(() => debugDefaultTargetPlatformOverride = null);
        await open(tester, size, ui, selected: 0, above: 0);
        final date = find.byKey(const Key('panelDate_d'));
        await tester.ensureVisible(date);
        await tester.pumpAndSettle();
        await tester.tap(date);
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        final dialog = find.byType(DatePickerDialog);
        Finder inDialog(String text) =>
            find.descendant(of: dialog, matching: find.text(text));
        expectClearOf(tester, {
          for (var day = 1; day <= 31; day++) 'day $day': inDialog('$day'),
          'OK': inDialog('OK'),
          'Cancel': inDialog('Cancel'),
        });
        await tester.tap(inDialog('17'));
        await tester.pump();
        await tester.tap(inDialog('OK'));
        await tester.pumpAndSettle();
        // Then the time.
        final time = find.byType(TimePickerDialog);
        expectClearOf(tester, {
          'OK': find.descendant(of: time, matching: find.text('OK')),
          'Cancel': find.descendant(of: time, matching: find.text('Cancel')),
        });
        await tester.tap(find.descendant(of: time, matching: find.text('OK')));
        await tester.pumpAndSettle();
        expect(api.uiActions.single.action.kind, UiActionKind.setDateTime);
        expect(tester.takeException(), isNull);
        debugDefaultTargetPlatformOverride = null;
      });
    }
  }

  for (final size in const [Size(411, 866), Size(800, 411)]) {
    testWidgets('a hold on MOB over the date picker marks it $size', (
      tester,
    ) async {
      await open(tester, size, UiSize.comfortable, selected: 0, above: 0);
      final date = find.byKey(const Key('panelDate_d'));
      await tester.ensureVisible(date);
      await tester.pumpAndSettle();
      await tester.tap(date);
      await tester.pumpAndSettle();
      final g = await tester.startGesture(
        tester.getCenter(mobButton.hitTestable()),
      );
      await tester.pump(mobHoldDuration);
      await g.up();
      for (var i = 0; i < 6; i++) {
        await tester.pump(const Duration(milliseconds: 100));
      }
      expect(api.mobCalls, ['markMob']);
    });
  }

  for (final size in const [Size(360, 640), Size(800, 411)]) {
    testWidgets('the picker with large text keeps MOB, OK and Cancel $size', (
      tester,
    ) async {
      tester.platformDispatcher.textScaleFactorTestValue = 2;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      await open(tester, size, UiSize.comfortable, selected: 0, above: 0);
      final date = find.byKey(const Key('panelDate_d'));
      await tester.ensureVisible(date);
      await tester.pumpAndSettle();
      await tester.tap(date);
      await tester.pumpAndSettle();
      final dialog = find.byType(DatePickerDialog);
      expectClearOf(tester, {
        'OK': find.descendant(of: dialog, matching: find.text('OK')),
        'Cancel': find.descendant(of: dialog, matching: find.text('Cancel')),
      });
      // Flutter's own picker header overflows at this text size, with or
      // without MOB beside it.
      tester.takeException();
    });
  }
}
