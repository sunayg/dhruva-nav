// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/chart_view.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'helpers/segment_chosen.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'helpers/open_settings_row.dart';

class FakeUiPrefsStore implements UiPrefsStore {
  final sizes = <UiSize>[];
  final bearings = <BearingMode>[];
  final folds = <bool>[];
  final views = <ChartView>[];
  @override
  Future<void> saveSize(UiSize size) async => sizes.add(size);
  @override
  Future<void> saveBearings(BearingMode mode) async => bearings.add(mode);
  @override
  Future<void> saveInstrumentsFolded(bool folded) async => folds.add(folded);
  @override
  Future<void> saveSidebarFolded(bool folded) async {}
  @override
  Future<void> saveChartView(ChartView view) async => views.add(view);
  @override
  Future<void> saveHoldHintSeen() async {}
}

DhruvaSizes sizesAt(WidgetTester tester, Key key) =>
    DhruvaSizes.of(tester.element(find.byKey(key)));

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  test('comfortable_theme_matches_today', () {
    final t = DhruvaTheme.of(ColourModeDto.day);
    expect(t.iconTheme.size, 32);
    expect(
      t.floatingActionButtonTheme.sizeConstraints,
      const BoxConstraints.tightFor(width: 64, height: 64),
    );
    expect(t.floatingActionButtonTheme.iconSize, 34);
    expect(t.listTileTheme.minTileHeight, 64);
    expect(t.extension<DhruvaSizes>(), DhruvaSizes.comfortable);
  });

  test('compact_theme_values', () {
    final t = DhruvaTheme.of(ColourModeDto.day, density: UiDensity.compact);
    expect(t.iconTheme.size, 24);
    expect(
      t.floatingActionButtonTheme.sizeConstraints,
      const BoxConstraints.tightFor(width: 40, height: 40),
    );
    expect(t.listTileTheme.minTileHeight, 48);
    expect(t.extension<DhruvaSizes>()!.numeral, 40);
  });

  test('numerals_never_below_40', () {
    expect(DhruvaSizes.comfortable.numeral, greaterThanOrEqualTo(40));
    expect(DhruvaSizes.compact.numeral, greaterThanOrEqualTo(40));
  });

  testWidgets('app_uses_saved_size', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.android;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    await tester.pumpWidget(DhruvaApp(api: api, initialSize: UiSize.compact));
    await tester.pump(const Duration(milliseconds: 100));
    expect(sizesAt(tester, const Key('menuButton')), DhruvaSizes.compact);
    debugDefaultTargetPlatformOverride = null;
  });

  testWidgets('changing_size_saves_it', (tester) async {
    tester.view.physicalSize = const Size(800, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final store = FakeUiPrefsStore();
    await tester.pumpWidget(DhruvaApp(api: api, uiPrefsStore: store));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
    await openSettingsRow(tester, 'display');
    final compact = find.byKey(const Key('size_compact'));
    await tester.ensureVisible(compact);
    await tester.tap(compact);
    await tester.pumpAndSettle();
    expect(store.sizes, [UiSize.compact]);
    expect(sizesAt(tester, const Key('size_compact')), DhruvaSizes.compact);
  });

  Future<void> openSettings(WidgetTester tester) async {
    tester.view.physicalSize = const Size(800, 3000);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
    await openSettingsRow(tester, 'display');
  }

  testWidgets('changing_bearings_saves_it', (tester) async {
    final store = FakeUiPrefsStore();
    await tester.pumpWidget(DhruvaApp(api: api, uiPrefsStore: store));
    await tester.pump(const Duration(milliseconds: 100));
    await openSettings(tester);
    final both = find.byKey(const Key('bearings_both'));
    await tester.ensureVisible(both);
    await tester.tap(both);
    await tester.pumpAndSettle();
    expect(store.bearings, [BearingMode.both]);
    expect(segmentChosen(tester, 'bearings_both'), isTrue);
  });

  testWidgets('app_uses_saved_bearings', (tester) async {
    await tester.pumpWidget(
      DhruvaApp(api: api, initialBearings: BearingMode.magnetic),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await openSettings(tester);
    expect(segmentChosen(tester, 'bearings_magnetic'), isTrue);
    expect(segmentChosen(tester, 'bearings_trueOnly'), isFalse);
  });

  testWidgets('fold_is_saved', (tester) async {
    final store = FakeUiPrefsStore();
    await tester.pumpWidget(
      DhruvaApp(api: api, initialSize: UiSize.compact, uiPrefsStore: store),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('instrumentsFoldButton')));
    await tester.pump();
    expect(store.folds, [true]);
    expect(find.byKey(const Key('instrumentsFolded')), findsOneWidget);
  });

  testWidgets('auto_on_linux_is_compact', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    await tester.pumpWidget(DhruvaApp(api: api));
    await tester.pump(const Duration(milliseconds: 100));
    expect(sizesAt(tester, const Key('menuButton')), DhruvaSizes.compact);
    debugDefaultTargetPlatformOverride = null;
  });

  test('mob_alarm_sizes', () {
    final c = DhruvaSizes.forDensity(UiDensity.comfortable);
    final k = DhruvaSizes.forDensity(UiDensity.compact);
    expect(c.mobArrow, 140);
    expect(k.mobArrow, 140);
    expect(c.mobArrowSounding, 112);
    expect(k.mobArrowSounding, 96);
    expect(c.mobFigure, 48);
    expect(k.mobFigure, 40);
    expect(c.mobDrawingFloor, 64);
    expect(k.mobDrawingFloor, 56);
    expect(c.mobFiguresWidth, 300);
    expect(k.mobFiguresWidth, 260);
    expect(c.mobFigure, greaterThanOrEqualTo(40));
    expect(k.mobFigure, greaterThanOrEqualTo(40));
  });

  test('silence_colours_by_mode', () {
    DhruvaColors of(ColourModeDto m) => DhruvaTheme.of(
      m,
      density: UiDensity.comfortable,
    ).extension<DhruvaColors>()!;
    expect(
      of(ColourModeDto.day).alarmSilenceBackground,
      const Color(0xFFFFFFFF),
    );
    expect(of(ColourModeDto.day).alarmSilenceText, const Color(0xFFB00000));
    expect(
      of(ColourModeDto.dusk).alarmSilenceBackground,
      const Color(0xFFE0C48A),
    );
    expect(of(ColourModeDto.dusk).alarmSilenceText, const Color(0xFF8E1010));
    expect(
      of(ColourModeDto.night).alarmSilenceBackground,
      const Color(0xFFFF2020),
    );
    expect(of(ColourModeDto.night).alarmSilenceText, const Color(0xFF000000));
  });
}
