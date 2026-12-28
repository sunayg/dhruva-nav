// SPDX-License-Identifier: GPL-3.0-or-later

// Part 3 (#116), whole-branch review I1: Esc and Android back in the
// sidebar ask the page first (PopScope), as narrow Back and the ‹ do. The
// chart group editor saves its ticks only through its PopScope; the GPX
// import sheet refuses to close while it imports.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_gpx_files.dart';

Future<void> settleSome(WidgetTester tester) async {
  await tester.pump();
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

ChartInfoDto _chart(String path) => ChartInfoDto(
  path: path,
  name: path.split('/').last.split('.').first,
  kind: ChartKindDto.bsb,
  south: 0,
  west: 0,
  north: 1,
  east: 1,
  scale: 50000,
);

void main() {
  late FakeEngineApi api;
  late FakeGpxFiles files;

  setUp(() {
    api = FakeEngineApi();
    files = FakeGpxFiles();
  });
  tearDown(() => api.close());

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      final where = '${ui.name}${linux ? '_linux' : ''}';

      Future<void> pump(WidgetTester tester) async {
        tester.view.devicePixelRatio = 1;
        tester.view.physicalSize = const Size(1280, 800);
        addTearDown(tester.view.reset);
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        await tester.pumpWidget(
          DhruvaApp(api: api, gpxFiles: files, initialSize: ui),
        );
        await tester.pump(const Duration(milliseconds: 100));
      }

      Future<void> tapKey(WidgetTester tester, String key) async {
        final f = find.byKey(Key(key));
        await tester.ensureVisible(f);
        await settleSome(tester);
        await tester.tap(f);
        await settleSome(tester);
      }

      /// Opens the group editor in the sidebar and ticks one folder.
      Future<void> editGroupAndTick(WidgetTester tester) async {
        api.dirs = ['/c'];
        api.chartList = [_chart('/c/A/a1.kap'), _chart('/c/B/b1.kap')];
        api.groups.add(
          const ChartGroupDto(id: 'g1', name: 'West', elements: []),
        );
        await pump(tester);
        for (final key in [
          'menuPlace_settings',
          'settingsRow_charts',
          'chartGroupsButton',
          'editGroup_g1',
          'tick_/c/A',
        ]) {
          await tapKey(tester, key);
        }
        expect(find.text('1 chart in this group'), findsOneWidget);
        expect(api.groups.single.elements, isEmpty, reason: 'not saved yet');
      }

      testWidgets('esc_in_the_group_editor_saves_the_ticks_$where', (
        tester,
      ) async {
        await editGroupAndTick(tester);
        await tester.sendKeyEvent(LogicalKeyboardKey.escape);
        await settleSome(tester);
        expect(tester.takeException(), isNull);
        expect(api.groups.single.elements.map((e) => e.path), ['/c/A']);
        expect(find.byKey(const Key('groupChartCount')), findsNothing);
      });

      testWidgets('android_back_in_the_group_editor_saves_the_ticks_$where', (
        tester,
      ) async {
        await editGroupAndTick(tester);
        await tester.binding.handlePopRoute();
        await settleSome(tester);
        expect(tester.takeException(), isNull);
        expect(api.groups.single.elements.map((e) => e.path), ['/c/A']);
        expect(find.byKey(const Key('groupChartCount')), findsNothing);
      });

      /// Marks › Import GPX › Import, held open by the engine.
      Future<Finder> importing(WidgetTester tester) async {
        api.gpxImportGate = Completer<void>();
        api.gpxPreviewResult = const GpxPreviewDto(
          fileName: 'trip.gpx',
          waypoints: [PreviewItemDto(index: 0, name: 'Anchorage', points: 1)],
          routes: [],
          tracks: [],
          problems: [],
        );
        api.gpxImportResult = const GpxImportReportDto(
          waypoints: 1,
          routes: 0,
          tracks: 0,
          skippedCount: 0,
          skipped: [],
        );
        await pump(tester);
        await tapKey(tester, 'menuPlace_marks');
        await tapKey(tester, 'pageMenu');
        await tapKey(tester, 'importGpxButton');
        await tapKey(tester, 'importButton');
        expect(find.byKey(const Key('importProgress')), findsOneWidget);
        return find.byKey(const Key('gpxImportSheet'));
      }

      testWidgets('esc_does_not_close_the_gpx_sheet_while_importing_$where', (
        tester,
      ) async {
        final sheet = await importing(tester);
        await tester.sendKeyEvent(LogicalKeyboardKey.escape);
        await settleSome(tester);
        expect(sheet, findsOneWidget);
        await tester.binding.handlePopRoute();
        await settleSome(tester);
        expect(sheet, findsOneWidget, reason: 'Android back too');
        expect(files.deleted, isEmpty);
        api.gpxImportGate!.complete();
        await settleSome(tester);
        expect(sheet, findsOneWidget, reason: 'the summary is up');
      });
    }
  }
}
