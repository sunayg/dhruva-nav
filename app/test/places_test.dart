// SPDX-License-Identifier: GPL-3.0-or-later

// Part 3 (#116), task 3.3: on a wide window every page and sheet opens in
// the sidebar, beside the chart. Narrow: as before. A place open when the
// window crosses the width cut-off follows it.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/places.dart';
import 'package:dhruva/map/chart_screen.dart';
import 'package:dhruva/settings/chart_view.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/widgets/dhruva_page.dart';
import 'package:dhruva/widgets/dhruva_sheet.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_engine_api.dart';
import 'fakes/test_view.dart';

final _mob = find.byKey(const Key('mobButton'));
final _sidebar = find.byKey(const Key('sidebar'));
final _settingsPage = find.byKey(const Key('settingsPage'));
final _chartSettings = find.byKey(const Key('chartSettingsPage'));

const _cell = CellSummaryDto(
  name: 'US5NY1BE',
  edition: 3,
  update: 2,
  issueDate: '20260101',
  scale: 22000,
);
const _buoy = ChartObjectDto(
  classAcronym: 'BOYLAT',
  className: 'Lateral buoy',
  name: 'Gong 4',
  prim: 'point',
  attributes: [],
);

Future<void> settleSome(WidgetTester tester) async {
  await tester.pump();
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> pump(
    WidgetTester tester, {
    required Size size,
    required UiSize ui,
    required bool linux,
  }) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = size;
    addTearDown(tester.view.reset);
    if (linux) {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
    }
    await tester.pumpWidget(
      DhruvaApp(api: api, initialSize: ui, initialChartView: testView),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  bool inSidebar(WidgetTester tester, Finder f) =>
      tester.getRect(_sidebar).contains(tester.getCenter(f));

  Future<void> openSettings(WidgetTester tester) async {
    // On a short window the menu scrolls in the sidebar.
    await tester.ensureVisible(find.byKey(const Key('menuPlace_settings')));
    await tester.pump();
    await tester.tap(find.byKey(const Key('menuPlace_settings')));
    await settleSome(tester);
  }

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      final where = '${ui.name}${linux ? '_linux' : ''}';
      const wide = Size(1280, 800);

      testWidgets('settings_opens_in_sidebar_on_wide_$where', (tester) async {
        await pump(tester, size: wide, ui: ui, linux: linux);
        await openSettings(tester);
        expect(tester.takeException(), isNull);
        expect(_settingsPage, findsOneWidget);
        expect(inSidebar(tester, _settingsPage), isTrue);
        expect(find.byType(FlutterMap), findsOneWidget);
        expect(find.byKey(const Key('settingsRow_charts')), findsOneWidget);
        expect(_mob.hitTestable(), findsOneWidget);
        // The chart is not covered: its middle is clear of the sidebar.
        final chart = tester.getRect(find.byType(FlutterMap));
        expect(chart.right, lessThanOrEqualTo(tester.getRect(_sidebar).left));
        // ‹ goes back to the menu.
        final back = find.byKey(const Key('backButton'));
        expect(back, findsOneWidget);
        expect(inSidebar(tester, back), isTrue);
        await tester.tap(back);
        await settleSome(tester);
        expect(_settingsPage, findsNothing);
        expect(find.byKey(const Key('menuPlace_settings')), findsOneWidget);
      });

      testWidgets('sheet_opens_in_sidebar_and_returns_value_$where', (
        tester,
      ) async {
        await pump(tester, size: wide, ui: ui, linux: linux);
        final context = tester.element(find.byType(ChartScreen));
        final result = showDhruvaSheet<bool>(
          context: context,
          builder: (sheet) => TextButton(
            key: const Key('sheetYes'),
            onPressed: () => Navigator.of(sheet).pop(true),
            child: const Text('Yes'),
          ),
        );
        await settleSome(tester);
        expect(find.byType(BottomSheet), findsNothing);
        expect(find.byKey(const Key('sheetYes')), findsOneWidget);
        expect(inSidebar(tester, find.byKey(const Key('sheetYes'))), isTrue);
        expect(_mob.hitTestable(), findsOneWidget);
        await tester.tap(find.byKey(const Key('sheetYes')));
        await settleSome(tester);
        expect(await result, isTrue);
        expect(find.byKey(const Key('sheetYes')), findsNothing);
        expect(find.byKey(const Key('menuPlace_settings')), findsOneWidget);
      });

      testWidgets('objects_at_point_open_in_sidebar_$where', (tester) async {
        api.objectsAtResult = const ObjectsAtDto(cell: _cell, objects: [_buoy]);
        await pump(tester, size: wide, ui: ui, linux: linux);
        await tester.tapAt(tester.getCenter(find.byType(FlutterMap)));
        await settleSome(tester);
        expect(find.text('Chart objects'), findsOneWidget);
        expect(inSidebar(tester, find.text('Chart objects')), isTrue);
        expect(find.byType(BottomSheet), findsNothing);
        expect(find.text('Gong 4'), findsOneWidget);
        expect(_mob.hitTestable(), findsOneWidget);
      });

      testWidgets('narrow_still_pushes_pages_$where', (tester) async {
        await pump(tester, size: const Size(700, 900), ui: ui, linux: linux);
        expect(_sidebar, findsNothing);
        await tester.tap(find.byKey(const Key('menuButton')));
        await settleSome(tester);
        await tester.tap(find.byKey(const Key('menuPlace_settings')));
        await settleSome(tester);
        expect(_settingsPage, findsOneWidget);
        // A full page: the chart is under it, MOB in its header.
        expect(find.byType(FlutterMap), findsNothing);
        expect(_mob.hitTestable(), findsOneWidget);
        expect(find.byType(Scaffold), findsWidgets);
      });

      testWidgets('crossing_cutoff_keeps_place_$where', (tester) async {
        await pump(tester, size: wide, ui: ui, linux: linux);
        await openSettings(tester);
        await tester.tap(find.byKey(const Key('settingsRow_charts')));
        await settleSome(tester);
        expect(_chartSettings, findsOneWidget);
        expect(inSidebar(tester, _chartSettings), isTrue);
        // Narrow: the same place, full window.
        tester.view.physicalSize = const Size(700, 900);
        await settleSome(tester);
        expect(tester.takeException(), isNull);
        expect(_sidebar, findsNothing);
        expect(_chartSettings, findsOneWidget);
        expect(
          tester.getSize(_chartSettings).width,
          greaterThan(600),
          reason: 'a full page',
        );
        expect(_mob.hitTestable(), findsOneWidget);
        // Wide again: back in the sidebar, the root page gone.
        tester.view.physicalSize = wide;
        await settleSome(tester);
        expect(tester.takeException(), isNull);
        expect(_sidebar, findsOneWidget);
        expect(_chartSettings, findsOneWidget);
        expect(inSidebar(tester, _chartSettings), isTrue);
        expect(_mob.hitTestable(), findsOneWidget);
        // ‹ goes to the menu (the place that was open is the one that moved),
        // and nothing is left on the app's own Navigator.
        await tester.tap(find.byKey(const Key('backButton')));
        await settleSome(tester);
        expect(find.byKey(const Key('menuPlace_settings')), findsOneWidget);
        expect(find.byType(FlutterMap), findsOneWidget);
      });

      testWidgets('crossing_cutoff_closes_a_sheet_$where', (tester) async {
        await pump(tester, size: wide, ui: ui, linux: linux);
        final context = tester.element(find.byType(ChartScreen));
        unawaited(
          showDhruvaSheet<void>(
            context: context,
            builder: (_) => const SizedBox(key: Key('aSheet'), height: 80),
          ),
        );
        await settleSome(tester);
        expect(find.byKey(const Key('aSheet')), findsOneWidget);
        tester.view.physicalSize = const Size(700, 900);
        await settleSome(tester);
        expect(tester.takeException(), isNull);
        expect(find.byKey(const Key('aSheet')), findsNothing);
        expect(_mob.hitTestable(), findsOneWidget);
      });
    }
  }

  test('openPlace_is_exported', () {
    // The one way a place is opened.
    expect(openPlace, isA<Function>());
    expect(DhruvaPage, isNotNull);
    expect(ChartView, isNotNull);
  });
}
