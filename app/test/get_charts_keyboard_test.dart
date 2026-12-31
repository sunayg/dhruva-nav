// SPDX-License-Identifier: GPL-3.0-or-later

// Get charts on a phone on its side with the keyboard up: the results stay in
// view under the search field, and the field keeps its text and focus.

import 'package:dhruva/app.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/download_fixtures.dart';
import 'fakes/test_view.dart';
import 'helpers/open_settings_row.dart';

class _MemStore implements TidePrefsStore {
  @override
  Future<void> save(TidePrefs prefs) async {}
}

final _field = find.byKey(const Key('searchPlace'));
final _back = find.byKey(const Key('backButton'));
final _mob = find.byKey(const Key('mobButton')).hitTestable();
final _rows = find.byWidgetPredicate(
  (w) =>
      w.key is ValueKey<String> &&
      (w.key! as ValueKey<String>).value.startsWith('region_'),
);

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi()..sources = fixtureSources());
  tearDown(() => api.close());

  Future<void> open(WidgetTester tester, {double textScale = 1}) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(800, 1600);
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = textScale;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        tidePrefs: TidePrefsController(store: _MemStore()),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
    await openSettingsRow(tester, 'charts');
    await tester.ensureVisible(find.byKey(const Key('getChartsButton')));
    await tester.tap(find.byKey(const Key('getChartsButton')));
    await tester.pumpAndSettle();
  }

  Future<void> phone(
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
    await tester.pumpAndSettle();
  }

  Future<void> type(WidgetTester tester, Size size, {String text = 'a'}) async {
    await phone(tester, size);
    // At 200 % the page without a keyboard is already too tall for this
    // height: not what is tested here.
    tester.takeException();
    await tester.tap(_field);
    await tester.enterText(_field, text);
    await tester.pumpAndSettle();
    await phone(tester, size, keyboard: 220);
  }

  /// Rows wholly between the top of the screen and the keyboard.
  int inView(WidgetTester tester, double bottom) => _rows
      .evaluate()
      .map((e) => tester.getRect(find.byWidget(e.widget)))
      .where((r) => r.top >= 0 && r.bottom <= bottom + 0.1)
      .length;

  for (final (size, scale, least) in [
    (const Size(914, 411), 1.0, 2),
    (const Size(914, 411), 2.0, 1),
    (const Size(640, 360), 1.0, 1),
    (const Size(640, 360), 2.0, 1),
  ]) {
    testWidgets('keyboard_up_shows_results_${size.width.toInt()}_x$scale', (
      tester,
    ) async {
      await open(tester, textScale: scale);
      await phone(tester, size);
      final mobSize = tester.getSize(_mob);
      await type(tester, size);
      final bottom = size.height - 220;
      expect(inView(tester, bottom), greaterThanOrEqualTo(least));
      expect(find.text('Get charts'), findsNothing);
      expect(tester.getRect(_field).bottom, lessThanOrEqualTo(bottom));
      expect(_back.hitTestable(), findsOneWidget);
      expect(tester.getSize(_mob), mobSize);
      expect(tester.takeException(), isNull);
    }, variant: TargetPlatformVariant.only(TargetPlatform.android));
  }

  testWidgets('the_field_is_the_same_one_in_and_out', (tester) async {
    const size = Size(914, 411);
    await open(tester);
    await phone(tester, size);
    await tester.tap(_field);
    await tester.enterText(_field, 'Baltic');
    await tester.pumpAndSettle();
    final element = tester.element(_field);
    bool focused() => tester
        .state<EditableTextState>(find.byType(EditableText))
        .widget
        .focusNode
        .hasFocus;
    for (final keyboard in [220.0, 0.0, 220.0]) {
      await phone(tester, size, keyboard: keyboard);
      expect(tester.element(_field), same(element));
      expect(focused(), isTrue);
      expect(find.text('Baltic'), findsWidgets);
      expect(
        find.text('Get charts'),
        keyboard == 0 ? findsOneWidget : findsNothing,
      );
      expect(tester.testTextInput.isVisible, isTrue);
    }
  });

  testWidgets('upright_keeps_the_title', (tester) async {
    await open(tester);
    await type(tester, const Size(411, 914));
    expect(find.text('Get charts'), findsOneWidget);
  });
}
