// SPDX-License-Identifier: GPL-3.0-or-later

// The rename dialog on a phone on its side with the keyboard up: the name
// field with Cancel and Save beside it, whole, above the keyboard and clear
// of MOB.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/widgets/dhruva_page.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

final _field = find.byKey(const Key('nameField'));
final _save = find.byKey(const Key('okButton'));
final _cancel = find.widgetWithText(TextButton, 'Cancel');
final _mob = find.byKey(const Key('mobButton')).hitTestable();
Finder get _surface => find
    .descendant(of: find.byType(Dialog), matching: find.byType(Material))
    .first;

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi()..boat = true);
  tearDown(() => api.close());

  Future<void> screen(
    WidgetTester tester,
    Size size, {
    double keyboard = 0,
  }) async {
    tester.view.physicalSize = size;
    final side = size.width > size.height;
    final pad = FakeViewPadding(
      left: side ? 48 : 0,
      top: side ? 24 : 48,
      bottom: keyboard > 0 ? 0 : 24,
    );
    tester.view.padding = pad;
    tester.view.viewPadding = pad;
    tester.view.viewInsets = FakeViewPadding(bottom: keyboard);
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Future<void> open(
    WidgetTester tester,
    Size size, {
    double textScale = 1,
  }) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = size;
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = textScale;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
      ),
    );
    await screen(tester, size);
    unawaited(
      askText(
        tester.element(find.byType(Scaffold).first),
        title: 'Rename route',
        initial: 'Harbour to anchorage',
      ),
    );
    await screen(tester, size);
  }

  for (final size in const [Size(914, 411), Size(640, 360)]) {
    for (final scale in [1.0, 2.0]) {
      testWidgets('one_row_over_the_keyboard_${size.width.toInt()}_x$scale', (
        tester,
      ) async {
        await open(tester, size, textScale: scale);
        await screen(tester, size, keyboard: 220);
        final seen = Rect.fromLTRB(0, 0, size.width, size.height - 220);
        final surface = tester.getRect(_surface);
        expect(surface.top, greaterThanOrEqualTo(0));
        expect(surface.bottom, lessThanOrEqualTo(seen.bottom + 0.1));
        expect(surface.overlaps(tester.getRect(_mob)), isFalse);
        expect(find.text('Rename route'), findsNothing);
        expect(find.bySemanticsLabel(RegExp('Rename route')), findsWidgets);
        final field = tester.getRect(_field);
        // Narrower here than on a phone: the test font is very wide.
        expect(field.width, greaterThanOrEqualTo(150));
        expect(field.height, greaterThanOrEqualTo(48));
        for (final f in [_field, _cancel, _save]) {
          final r = tester.getRect(f);
          expect(r.top >= surface.top && r.bottom <= surface.bottom, isTrue);
          expect(f.hitTestable(), findsOneWidget);
        }
        for (final b in [_cancel, _save]) {
          expect(tester.getRect(b).left, greaterThanOrEqualTo(field.right));
          expect(tester.getRect(b).height, greaterThanOrEqualTo(48));
        }
        expect(tester.takeException(), isNull);
      }, variant: TargetPlatformVariant.only(TargetPlatform.android));
    }
  }

  testWidgets('the_field_keeps_text_and_cursor', (tester) async {
    const size = Size(914, 411);
    await open(tester, size);
    expect(find.text('Rename route'), findsOneWidget);
    await tester.enterText(_field, 'Home');
    final element = tester.element(_field);
    final text = tester.widget<TextField>(_field).controller!;
    text.selection = const TextSelection.collapsed(offset: 2);
    for (final keyboard in [220.0, 0.0, 220.0]) {
      await screen(tester, size, keyboard: keyboard);
      expect(tester.element(_field), same(element));
      expect(text.text, 'Home');
      expect(text.selection.baseOffset, 2);
      expect(tester.testTextInput.isVisible, isTrue);
    }
    await tester.tap(_save);
    await screen(tester, size, keyboard: 220);
    expect(_field, findsNothing);
  });

  testWidgets('upright_keeps_the_title', (tester) async {
    const size = Size(411, 914);
    await open(tester, size);
    await screen(tester, size, keyboard: 300);
    expect(find.text('Rename route'), findsOneWidget);
  });
}
