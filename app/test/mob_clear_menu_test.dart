// SPDX-License-Identifier: GPL-3.0-or-later

// The date and time pickers a plugin's panel opens never lie under the man
// overboard button, and the button stays in reach while they are open.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart'
    show DatePickerDialog, TimePickerDialog;

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugin_ui_support.dart';

const _plugin = 'org.example.lists';

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
  int? utcMs,
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  utcMs: utcMs,
  facts: const [],
  columns: const [],
  rows: const [],
  options: const [],
  cells: const [],
  hints: const [],
  pickRows: const [],
);

void main() {
  late FakeEngineApi api;
  setUp(() => api = FakeEngineApi());

  Future<void> open(WidgetTester tester, Size size, UiSize ui) async {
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
  }

  const sizes = {
    'phone': Size(411, 866),
    'small phone': Size(360, 640),
    'on its side': Size(800, 411),
    'laptop': Size(1280, 800),
  };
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
        await open(tester, size, ui);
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
      await open(tester, size, UiSize.comfortable);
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
      await open(tester, size, UiSize.comfortable);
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
