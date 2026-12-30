// SPDX-License-Identifier: GPL-3.0-or-later

// Settings › Charts: the order of the page, the ⋯ menu of a folder, the
// add step, the Vector charts row and Remove asking first. Both sizes and
// Linux density.

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/chart_import_controller.dart';
import 'package:dhruva/settings/chart_settings_page.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_chart_import_platform.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'fakes/settings_deps.dart';
import 'helpers/folder_menu.dart';

ChartInfoDto chart(String path) => ChartInfoDto(
  path: path,
  name: path.split('/').last,
  kind: ChartKindDto.bsb,
  south: 0,
  west: 0,
  north: 1,
  east: 1,
  scale: 50000,
);

LibrarySetDto aSet(String name, {String? source}) => LibrarySetDto(
  path: '/data/Charts/$name',
  name: name,
  bytes: BigInt.from(800000000),
  source: source,
);

void main() {
  late FakeEngineApi api;
  late FakeSettingsPlatform platform;
  late FakeChartImportPlatform importPlatform;
  late ChartImportController importer;
  late DownloadsController downloads;
  late AnchorWatch watch;

  setUp(() {
    api = FakeEngineApi();
    platform = FakeSettingsPlatform();
    importPlatform = FakeChartImportPlatform();
    importer = ChartImportController(api: api, platform: importPlatform);
    downloads = DownloadsController(api: api);
    watch = AnchorWatch(
      api: api,
      hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
    )..start();
  });
  tearDown(() async {
    watch.dispose();
    importer.dispose();
    downloads.dispose();
    await api.close();
  });

  Future<void> pump(
    WidgetTester tester,
    UiDensity density, {
    bool android = false,
    bool linux = false,
  }) async {
    if (linux) {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
    }
    platform.isAndroid = android;
    tester.view.physicalSize = const Size(800, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day, density: density),
        home: ChartSettingsPage(
          deps: settingsDeps(
            api: api,
            watch: watch,
            platform: platform,
            chartImport: android ? importer : null,
            downloads: downloads,
          ),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> openMenu(WidgetTester tester, String key) async {
    await tester.ensureVisible(find.byKey(Key(key)));
    await tester.tap(find.byKey(Key(key)));
    await tester.pumpAndSettle();
  }

  for (final density in UiDensity.values) {
    for (final linux in [false, true]) {
      final at = '${density.name}${linux ? ' linux' : ''}';

      testWidgets('charts_page_order $at', (tester) async {
        api.dirs = ['/home/a/Charts', '/home/a/ENC'];
        api.chartList = [chart('/home/a/Charts/one.kap')];
        await pump(tester, density, linux: linux);
        final keys = [
          'getChartsButton',
          'foldersHeading',
          'folderRow0',
          'folderRow1',
          'addFolderButton',
          'chartGroupsButton',
          'chartListButton',
          'vectorChartsButton',
          'chartDetailSlider',
          'rebuildChartListButton',
        ];
        for (final k in keys) {
          final f = find.byKey(Key(k));
          expect(f, findsOneWidget, reason: k);
          await tester.ensureVisible(f);
          await tester.pump();
        }
        // Scrolling moved the page: compare in page order, not screen order.
        final page = <double>[];
        for (final k in keys) {
          final f = find.byKey(Key(k));
          final scroll = tester.state<ScrollableState>(
            find.byType(Scrollable).first,
          );
          page.add(tester.getTopLeft(f).dy + scroll.position.pixels);
        }
        expect(page, [...page]..sort(), reason: 'order');
        expect(find.text('Download chart packs'), findsOneWidget);
        expect(find.text('Folders'), findsOneWidget);
        expect(find.text('1 chart'), findsOneWidget);
        expect(find.text('0 charts'), findsOneWidget);
        expect(find.text('+ Add folder'), findsOneWidget);
        expect(find.text('Safety depth 3 m · Standard'), findsOneWidget);
        expect(find.byKey(const Key('typePathButton')), findsNothing);
        expect(find.byKey(const Key('folderPathField')), findsNothing);
      });

      testWidgets('folder_menu_has_remove_and_update $at', (tester) async {
        api.sets = [
          aSet('OpenSeaMap Baltic', source: 'download:osm-kap/baltic-kap'),
          aSet('My charts'),
        ];
        await pump(tester, density, linux: linux);
        // Nothing in the row itself but the ⋯.
        expect(find.byKey(const Key('updateSet0')), findsNothing);
        expect(find.byKey(const Key('removeSet0')), findsNothing);
        await openMenu(tester, 'setMenu0');
        expect(find.byKey(const Key('updateSet0')), findsOneWidget);
        expect(find.byKey(const Key('removeSet0')), findsOneWidget);
        await tester.tapAt(const Offset(2, 2));
        await tester.pumpAndSettle();
        await openMenu(tester, 'setMenu1');
        expect(find.byKey(const Key('updateSet1')), findsNothing);
        expect(find.byKey(const Key('removeSet1')), findsOneWidget);
        final size = DhruvaSizes.forDensity(density);
        expect(
          tester.getSize(find.byKey(const Key('removeSet1'))).height,
          greaterThanOrEqualTo(size.tapFloor),
        );
      });

      testWidgets('remove_still_asks $at', (tester) async {
        api.dirs = ['/a', '/b'];
        api.sets = [aSet('My charts')];
        await pump(tester, density, linux: linux);
        await openMenu(tester, 'folderMenu0');
        await tester.tap(find.byKey(const Key('removeFolder0')));
        await tester.pumpAndSettle();
        expect(find.text('Remove chart folder?'), findsOneWidget);
        await tester.tap(find.byKey(const Key('cancelButton')));
        await tester.pumpAndSettle();
        expect(api.setChartDirsCalls, isEmpty);
        await openMenu(tester, 'folderMenu0');
        await tester.tap(find.byKey(const Key('removeFolder0')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('confirmDeleteButton')));
        await tester.pumpAndSettle();
        expect(api.setChartDirsCalls, [
          ['/b'],
        ]);
        // A set asks too.
        await openMenu(tester, 'setMenu0');
        await tester.tap(find.byKey(const Key('removeSet0')));
        await tester.pumpAndSettle();
        expect(find.text('Remove My charts?'), findsOneWidget);
      });

      testWidgets('type_path_only_in_add_step $at', (tester) async {
        platform.pickerMissing = true;
        await pump(tester, density, linux: linux);
        expect(find.byKey(const Key('typePathButton')), findsNothing);
        expect(find.byKey(const Key('folderPathField')), findsNothing);
        await tapAddFolder(tester);
        await tester.pumpAndSettle();
        // The picker's fallback: a dialog with the path box.
        expect(
          find.descendant(
            of: find.byType(AlertDialog),
            matching: find.byKey(const Key('folderPathField')),
          ),
          findsOneWidget,
        );
        expect(
          find.textContaining("The folder picker isn't available here"),
          findsOneWidget,
        );
        await tester.enterText(
          find.byKey(const Key('folderPathField')),
          '/home/a/Typed',
        );
        await tester.tap(find.byKey(const Key('folderPathAdd')));
        await tester.pumpAndSettle();
        expect(api.setChartDirsCalls, [
          ['/home/a/Typed'],
        ]);
        expect(find.byType(AlertDialog), findsNothing);
      });

      testWidgets('add_folder_offers_choose_or_type $at', (tester) async {
        platform.picked = '/home/a/Picked';
        await pump(tester, density, linux: linux);
        final floor = DhruvaSizes.forDensity(density).tapFloor;
        final add = find.byKey(const Key('addFolderButton'));
        await tester.ensureVisible(add);
        await tester.tap(add);
        await tester.pumpAndSettle();
        for (final k in ['chooseFolderButton', 'typePathButton']) {
          final f = find.byKey(Key(k));
          expect(f, findsOneWidget, reason: k);
          expect(tester.getSize(f).height, greaterThanOrEqualTo(floor));
        }
        expect(find.text('Choose a folder'), findsOneWidget);
        expect(find.text('Type a path'), findsOneWidget);
        // Choose: the picker, even though a path could be typed.
        await tester.tap(find.byKey(const Key('chooseFolderButton')));
        await tester.pumpAndSettle();
        expect(platform.calls, contains('pick'));
        expect(api.setChartDirsCalls, [
          ['/home/a/Picked'],
        ]);
        // Type a path: the box opens without the picker's complaint.
        platform.calls.clear();
        await tapAddFolder(tester, how: 'typePathButton');
        await tester.pumpAndSettle();
        expect(platform.calls, isEmpty);
        expect(find.byKey(const Key('folderPathField')), findsOneWidget);
        expect(find.textContaining("picker isn't available"), findsNothing);
        await tester.enterText(
          find.byKey(const Key('folderPathField')),
          '/sd/C',
        );
        await tester.tap(find.byKey(const Key('folderPathAdd')));
        await tester.pumpAndSettle();
        expect(api.setChartDirsCalls.last, ['/home/a/Picked', '/sd/C']);
      });

      testWidgets('vector_charts_row_opens_its_page $at', (tester) async {
        await pump(tester, density, linux: linux);
        await tester.ensureVisible(find.byKey(const Key('vectorChartsButton')));
        await tester.tap(find.byKey(const Key('vectorChartsButton')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('vectorChartsPage')), findsOneWidget);
        expect(
          find.descendant(
            of: find.byKey(const Key('vectorChartsPage')),
            matching: find.text('Vector charts'),
          ),
          findsOneWidget,
        );
      });
    }

    testWidgets('add_charts_offers_folder_or_files ${density.name}', (
      tester,
    ) async {
      await pump(tester, density, android: true);
      expect(find.byKey(const Key('addFolderButton')), findsNothing);
      expect(find.byKey(const Key('importFolderButton')), findsNothing);
      expect(find.text('+ Add charts'), findsOneWidget);
      await tester.ensureVisible(find.byKey(const Key('addChartsButton')));
      await tester.tap(find.byKey(const Key('addChartsButton')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('importFolderButton')), findsOneWidget);
      expect(find.byKey(const Key('importFilesButton')), findsOneWidget);
      expect(find.text('Import a folder'), findsOneWidget);
      expect(find.text('Import files'), findsOneWidget);
      importPlatform.listing = const [];
      await tester.tap(find.byKey(const Key('importFolderButton')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 400));
      expect(importPlatform.calls.first, startsWith('pickTree'));
    });

    testWidgets('android_menu_has_import_for_a_folder_without_access '
        '${density.name}', (tester) async {
      api.dirs = ['/storage/emulated/0/Charts'];
      api.chartErrorList = const [
        ChartErrorDto(
          path: '/storage/emulated/0/Charts',
          message: 'No access to /storage/emulated/0/Charts',
          noAccess: true,
          kind: ChartProblemDto.noAccess,
        ),
      ];
      await pump(tester, density, android: true);
      expect(
        find.text('No access to /storage/emulated/0/Charts'),
        findsOneWidget,
      );
      await openMenu(tester, 'oldFolderMenu0');
      expect(find.byKey(const Key('importOldFolder0')), findsOneWidget);
      expect(find.byKey(const Key('removeOldFolder0')), findsOneWidget);
    });
  }
}
