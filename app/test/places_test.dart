// SPDX-License-Identifier: GPL-3.0-or-later

// Part 3 (#116), task 3.3: on a wide window every page and sheet opens in
// the sidebar, beside the chart. Narrow: as before. A place open when the
// window crosses the width cut-off follows it.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/places.dart';
import 'package:dhruva/map/chart_screen.dart';
import 'package:dhruva/map/cm93_offset_sheet.dart';
import 'package:dhruva/map/overlays.dart' show MarksLayer;
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/settings/chart_view.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/widgets/dhruva_page.dart';
import 'package:dhruva/widgets/dhruva_sheet.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';

final _mob = find.byKey(const Key('mobButton'));
final _sidebar = find.byKey(const Key('sidebar'));
final _settingsPage = find.byKey(const Key('settingsPage'));
final _chartSettings = find.byKey(const Key('myChartsPage'));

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

/// Scrolls the sidebar menu to its end, where its "More below" cue is gone
/// and the last rows are clear to tap.
Future<void> scrollMenuToEnd(WidgetTester tester, Finder row) async {
  final position = Scrollable.of(tester.element(row)).position;
  position.jumpTo(position.maxScrollExtent);
  await settleSome(tester);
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
    await scrollMenuToEnd(tester, find.byKey(const Key('menuPlace_settings')));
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
        api.objectsAtResult = const ObjectsAtDto(
          cell: _cell,
          objects: [_buoy],
          main: 0,
          onObject: true,
        );
        await pump(tester, size: wide, ui: ui, linux: linux);
        await tester.tapAt(tester.getCenter(find.byType(FlutterMap)));
        await settleSome(tester);
        expect(find.text('Details'), findsOneWidget);
        expect(inSidebar(tester, find.text('Details')), isTrue);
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
        // The page under it came too: ‹ on the page shows Settings.
        expect(
          find.byKey(const Key('settingsPage'), skipOffstage: false),
          findsOneWidget,
        );
        // Wide again: back in the sidebar, the root page gone.
        tester.view.physicalSize = wide;
        await settleSome(tester);
        await settleSome(tester);
        expect(tester.takeException(), isNull);
        expect(_sidebar, findsOneWidget);
        expect(_chartSettings, findsOneWidget);
        expect(inSidebar(tester, _chartSettings), isTrue);
        expect(_mob.hitTestable(), findsOneWidget);
        // The whole stack moved: ‹ goes to Settings, then the menu.
        await tester.tap(find.byKey(const Key('backButton')));
        await settleSome(tester);
        expect(_settingsPage, findsOneWidget);
        await tester.tap(find.byKey(const Key('backButton')));
        await settleSome(tester);
        expect(find.byKey(const Key('menuPlace_settings')), findsOneWidget);
        expect(find.byType(FlutterMap), findsOneWidget);
      });

      testWidgets('crossing_cutoff_nested_place_$where', (tester) async {
        await pump(tester, size: const Size(700, 900), ui: ui, linux: linux);
        await tester.tap(find.byKey(const Key('menuButton')));
        await settleSome(tester);
        await tester.tap(find.byKey(const Key('menuPlace_settings')));
        await settleSome(tester);
        await tester.tap(find.byKey(const Key('settingsRow_charts')));
        await settleSome(tester);
        expect(_chartSettings, findsOneWidget);
        expect(_mob.hitTestable(), findsOneWidget);
        tester.view.physicalSize = wide;
        await settleSome(tester);
        await settleSome(tester);
        await settleSome(tester);
        expect(tester.takeException(), isNull);
        expect(_sidebar, findsOneWidget);
        expect(find.byType(FlutterMap).hitTestable(), findsOneWidget);
        expect(_chartSettings, findsOneWidget);
        expect(inSidebar(tester, _chartSettings), isTrue);
        expect(_mob.hitTestable(), findsOneWidget);
        await tester.tap(find.byKey(const Key('backButton')));
        await settleSome(tester);
        expect(_settingsPage, findsOneWidget);
        expect(inSidebar(tester, _settingsPage), isTrue);
        expect(find.byType(FlutterMap).hitTestable(), findsOneWidget);
        expect(_mob.hitTestable(), findsOneWidget);
      });

      testWidgets('cm93_sheet_on_wide_has_one_mob_$where', (tester) async {
        await pump(tester, size: wide, ui: ui, linux: linux);
        final ctx = tester.element(find.byType(FlutterMap));
        unawaited(
          showCm93OffsetSheet(
            ctx,
            api,
            const Cm93AreaDto(
              key: 'set|D 1',
              label: 'D 1',
              scale: 100000,
              year: 2015,
              eastM: 0,
              northM: 0,
              wgsEastM: 0,
              wgsNorthM: 0,
            ),
            ValueNotifier<List<LatLng>?>(null),
          ),
        );
        await settleSome(tester);
        expect(find.byKey(const ValueKey('cm93Sheet')), findsOneWidget);
        expect(_mob.hitTestable(), findsOneWidget);
        final g = await tester.startGesture(
          tester.getCenter(_mob.hitTestable()),
        );
        await tester.pump(mobHoldDuration);
        await g.up();
        await tester.pump();
        expect(api.mobCalls, ['markMob']);
      });

      testWidgets('cm93_sheet_on_narrow_keeps_its_mob_$where', (tester) async {
        await pump(tester, size: const Size(700, 900), ui: ui, linux: linux);
        final ctx = tester.element(find.byType(FlutterMap));
        unawaited(
          showCm93OffsetSheet(
            ctx,
            api,
            const Cm93AreaDto(
              key: 'set|D 1',
              label: 'D 1',
              scale: 100000,
              year: 2015,
              eastM: 0,
              northM: 0,
              wgsEastM: 0,
              wgsNorthM: 0,
            ),
            ValueNotifier<List<LatLng>?>(null),
          ),
        );
        await settleSome(tester);
        expect(find.byKey(const ValueKey('cm93Sheet')), findsOneWidget);
        // The panel over the chart carries it.
        expect(
          find.descendant(
            of: find.byKey(const Key('chartPanel')),
            matching: _mob,
          ),
          findsOneWidget,
        );
      });

      testWidgets('crossing_cutoff_sheet_over_place_keeps_the_place_$where', (
        tester,
      ) async {
        await pump(tester, size: wide, ui: ui, linux: linux);
        await openSettings(tester);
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
        await settleSome(tester);
        expect(tester.takeException(), isNull);
        expect(find.byKey(const Key('aSheet')), findsNothing);
        expect(_settingsPage, findsOneWidget);
        expect(_mob.hitTestable(), findsOneWidget);
      });

      testWidgets('crossing_cutoff_reloads_the_marks_$where', (tester) async {
        await pump(tester, size: wide, ui: ui, linux: linux);
        await scrollMenuToEnd(tester, find.byKey(const Key('menuPlace_marks')));
        await tester.tap(find.byKey(const Key('menuPlace_marks')));
        await settleSome(tester);
        api.waypoints.add(
          const WaypointDto(
            id: 'w1',
            name: 'New mark',
            pos: LatLonDto(lat: 18.92, lon: 72.83),
          ),
        );
        final before = tester
            .widget<MarksLayer>(find.byType(MarksLayer, skipOffstage: false))
            .version;
        tester.view.physicalSize = const Size(700, 900);
        await settleSome(tester);
        await settleSome(tester);
        await tester.pump(const Duration(milliseconds: 500));
        expect(tester.takeException(), isNull);
        expect(
          tester
              .widget<MarksLayer>(find.byType(MarksLayer, skipOffstage: false))
              .version,
          greaterThan(before),
          reason: 'the chart reloads the marks after the crossing',
        );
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
        await settleSome(tester);
        expect(tester.takeException(), isNull);
        expect(find.byKey(const Key('aSheet')), findsNothing);
        expect(_mob.hitTestable(), findsOneWidget);
      });
    }
  }

  testWidgets('sidebar_menu_shows_a_cue_when_it_scrolls', (tester) async {
    await pump(
      tester,
      size: const Size(1280, 600),
      ui: UiSize.comfortable,
      linux: false,
    );
    // The colours are the last thing in the menu.
    final last = find.byKey(const Key('colourChoice_night'));
    expect(last.hitTestable(), findsNothing);
    final fade = find.descendant(
      of: _sidebar,
      matching: find.byKey(const Key('moreBelowFade')),
    );
    expect(fade, findsOneWidget);
    await tester.drag(
      find.byKey(const Key('menuPlace_settings')),
      const Offset(0, -2000),
    );
    await settleSome(tester);
    expect(last.hitTestable(), findsOneWidget);
    expect(fade, findsNothing);
  });

  test('openPlace_is_exported', () {
    // The one way a place is opened.
    expect(openPlace, isA<Function>());
    expect(DhruvaPage, isNotNull);
    expect(ChartView, isNotNull);
  });
}
