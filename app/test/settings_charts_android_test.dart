// SPDX-License-Identifier: GPL-3.0-or-later

// Settings → Charts on Android: Add files, the import line, the folders
// Android no longer lets us read and the scan on opening. Compact and
// Comfortable, Day, Dusk and Night, and with Linux density.

import 'dart:async';
import 'dart:typed_data';

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/chart_import_controller.dart';
import 'package:dhruva/settings/chart_import_platform.dart';
import 'package:dhruva/settings/chart_import_screen.dart';
import 'package:dhruva/settings/settings_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_chart_import_platform.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'helpers/folder_menu.dart';
import 'helpers/open_settings_row.dart';

const noAccessDir = '/storage/emulated/0/Charts';

const noAccess = ChartErrorDto(
  path: noAccessDir,
  message: 'No access to $noAccessDir',
  noAccess: true,
  kind: ChartProblemDto.noAccess,
);

LibrarySetDto aSet(String name, {String? source, int mb = 800}) =>
    LibrarySetDto(
      path: '/data/Charts/$name',
      name: name,
      bytes: BigInt.from(mb * 1000000),
      source: source,
    );

void main() {
  late FakeEngineApi api;
  late FakeSettingsPlatform platform;
  late FakeChartImportPlatform importPlatform;
  late ChartImportController controller;
  late AnchorWatch watch;

  setUp(() {
    api = FakeEngineApi();
    platform = FakeSettingsPlatform()..isAndroid = true;
    importPlatform = FakeChartImportPlatform();
    controller = ChartImportController(api: api, platform: importPlatform);
    watch = AnchorWatch(
      api: api,
      hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
    )..start();
  });
  tearDown(() async {
    watch.dispose();
    controller.dispose();
    await api.close();
  });

  final variants = [
    for (final d in UiDensity.values)
      for (final m in ColourModeDto.values) (d, m),
  ];

  Future<void> pump(
    WidgetTester tester,
    UiDensity density,
    ColourModeDto mode, {
    bool withImport = true,
  }) async {
    tester.view.physicalSize = const Size(800, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: SettingsScreen(
          api: api,
          watch: watch,
          mode: ValueNotifier(mode),
          size: ValueNotifier(UiSize.auto),
          onSizeChanged: (_) {},
          mapCentre: () => const LatLng(10.5, 70.25),
          platform: platform,
          chartImport: withImport ? controller : null,
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
    await openSettingsRow(tester, 'charts');
  }

  Future<void> tapKey(WidgetTester tester, String key) async {
    await tester.ensureVisible(find.byKey(Key(key)));
    await tester.pump();
    await tester.tap(find.byKey(Key(key)));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
  }

  for (final (d, m) in variants) {
    final tag = '${d.name} ${m.name}';

    testWidgets('one_list_and_no_access_has_its_own_row $tag', (tester) async {
      api.sets = [aSet('Maps', source: 'content://tree/maps')];
      api.dirs = [noAccessDir];
      api.chartErrorList = const [noAccess];
      await pump(tester, d, m);
      expect(find.byKey(const Key('setRow0')), findsOneWidget);
      expect(find.byKey(const Key('setRow1')), findsNothing);
      expect(find.text('Maps'), findsOneWidget);
      expect(find.text('No access to $noAccessDir'), findsOneWidget);
      // Its own row, not a problem file.
      expect(find.byKey(const Key('problemFilesRow')), findsNothing);
      // The uninstall and USB lines belong to Add files.
      expect(find.textContaining('Uninstalling'), findsNothing);
      expect(find.byKey(const Key('usbLine')), findsNothing);
    });

    testWidgets('add_files_offers_folder_files_and_usb $tag', (tester) async {
      await pump(tester, d, m);
      await tapKey(tester, 'addFilesButton');
      expect(find.text('Folder'), findsOneWidget);
      expect(find.text('Files'), findsOneWidget);
      expect(find.text('Type path'), findsNothing);
      expect(
        tester.widget<Text>(find.byKey(const Key('usbLine'))).data,
        'By USB: copy charts into /data/Charts. They show up here by '
        'themselves.',
      );
      expect(
        find.text(
          'Uninstalling Dhruva deletes its copies. Keep your originals.',
        ),
        findsOneWidget,
      );
      await tapKey(tester, 'importFolderButton');
      expect(importPlatform.calls.first, 'pickTree');
      expect(platform.calls, isEmpty, reason: 'no folder picker of Linux');
      expect(find.byType(ChartImportCheckScreen), findsOneWidget);
    });

    testWidgets('old_folder_named_with_import_and_remove $tag', (tester) async {
      api.dirs = [noAccessDir, '/storage/AAAA-BBBB/Maps'];
      api.chartErrorList = const [noAccess];
      await pump(tester, d, m);
      await tester.ensureVisible(find.byKey(const Key('oldFolderMenu0')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('oldFolderMenu0')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('importOldFolder0')), findsOneWidget);
      expect(find.byKey(const Key('removeOldFolder0')), findsOneWidget);

      // Import: the picker opens at that folder, then the check.
      await tester.tap(find.byKey(const Key('importOldFolder0')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 400));
      expect(
        importPlatform.calls.first,
        'pickTree content://com.android.externalstorage.documents/document/'
        'primary%3ACharts',
      );
      expect(find.byType(ChartImportCheckScreen), findsOneWidget);
      await controller.discard();
      tester.state<NavigatorState>(find.byType(Navigator).first).pop();
      await tester.pumpAndSettle();

      // Remove asks first, saying nothing is deleted.
      api.setChartDirsCalls.clear();
      await tapFolderMenu(tester, 'oldFolderMenu0', 'removeOldFolder0');
      await tester.pumpAndSettle();
      expect(
        find.descendant(
          of: find.byType(AlertDialog),
          matching: find.textContaining('files themselves are not deleted'),
        ),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const Key('cancelButton')));
      await tester.pumpAndSettle();
      expect(api.setChartDirsCalls, isEmpty);

      // Yes: only the saved list changes.
      await tapFolderMenu(tester, 'oldFolderMenu0', 'removeOldFolder0');
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('confirmDeleteButton')));
      await tester.pumpAndSettle();
      expect(api.setChartDirsCalls, [
        ['/storage/AAAA-BBBB/Maps'],
      ]);
    });

    testWidgets('running_import_shows_progress_line $tag', (tester) async {
      importPlatform.listing = const [
        PickedFile(relPath: 'a.kap', docUri: 'doc://a', size: 1, modifiedMs: 1),
      ];
      api.nextPlan = ImportPlanDto(
        id: 'imp1',
        dest: '/data/Charts/Maps',
        files: const [
          SourceEntryDto(
            relPath: 'a.kap',
            size: 1,
            modifiedMs: 1,
            docUri: 'doc://x',
          ),
        ],
        sources: Uint32List.fromList([0]),
        skipped: 0,
        bytes: BigInt.from(1400000000),
        totalBytes: BigInt.from(1400000000),
        doneFiles: 0,
        freeBytes: BigInt.from(5000000000),
        needsBytes: BigInt.zero,
        fits: true,
        update: false,
      );
      await pump(tester, d, m);
      expect(find.byKey(const Key('importProgressLine')), findsNothing);
      await controller.prepare(const ImportFolder());
      unawaited(controller.begin());
      await tester.pump();
      await tester.pump();
      expect(find.textContaining('Importing '), findsOneWidget);
      api.emitImportEnded('imp1', done: true);
      await tester.pumpAndSettle();
      await tapKey(tester, 'importProgressLine');
      expect(find.byType(ChartImportProgressScreen), findsOneWidget);
    });

    testWidgets('finished_and_cancelled_imports_are_said $tag', (tester) async {
      await pump(tester, d, m);
      for (final (done, words) in [
        (true, 'Import finished. Tap to see it.'),
        (false, 'Import cancelled. Tap to see it.'),
      ]) {
        controller.dismiss();
        api.nextPlan = ImportPlanDto(
          id: 'imp$done',
          dest: '/data/Charts/Maps',
          files: const [],
          sources: Uint32List(0),
          skipped: 0,
          bytes: BigInt.one,
          totalBytes: BigInt.one,
          doneFiles: 0,
          freeBytes: BigInt.from(5000000000),
          needsBytes: BigInt.zero,
          fits: true,
          update: false,
        );
        await controller.prepare(const ImportFolder());
        unawaited(controller.begin());
        await tester.pump();
        await tester.pump();
        api.emitImportEnded('imp$done', done: done, cancelled: !done);
        await tester.pumpAndSettle();
        expect(find.text(words), findsOneWidget);
      }
    });

    testWidgets('a_failed_import_is_said $tag', (tester) async {
      await pump(tester, d, m);
      importPlatform.libraryDirsError = const ChartImportPlatformError(
        'io',
        'No storage',
      );
      await controller.prepare(const ImportFolder());
      await tester.pump();
      expect(find.text('Import stopped. Tap to see why.'), findsOneWidget);
    });
  }

  for (final (d, m) in variants) {
    testWidgets('chartsLineOffersResume ${d.name} ${m.name}', (tester) async {
      await pump(tester, d, m);
      api.state = ImportStateDto(
        id: 'imp1',
        name: 'set173',
        running: false,
        bytesDone: BigInt.from(1300000000),
        bytesTotal: BigInt.from(3000000000),
        filesDone: 1,
        filesTotal: 3,
        source: 'content://tree/maps',
        update: false,
      );
      await controller.load();
      await tester.pump();
      await tester.pump();
      expect(
        find.text('Import of set173 stopped at 43%. Tap to resume.'),
        findsOneWidget,
      );
      await tapKey(tester, 'importProgressLine');
      expect(find.byType(ChartImportProgressScreen), findsOneWidget);
      expect(find.byKey(const Key('importResumeButton')), findsOneWidget);
    });
  }

  // An SD card put back (or taken out) is told to the engine before the
  // scan on opening sees it (#168). A USB copy shows up the same way.
  testWidgets('opening_tells_the_engine_the_charts_folders_then_scans', (
    tester,
  ) async {
    importPlatform.dirs = ['/data/Charts', '/sd/Charts'];
    await pump(tester, UiDensity.comfortable, ColourModeDto.day);
    expect(api.setLibraryDirsCalls, [
      ['/data/Charts', '/sd/Charts'],
    ]);
    expect(api.setLibraryDirsRescans, [false]);
    expect(api.calls.where((c) => c.startsWith('set') && c.endsWith('Dirs')), [
      'setLibraryDirs',
      'setChartDirs',
    ]);
  });

  testWidgets('scan_goes_on_when_the_platform_cannot_name_the_folders', (
    tester,
  ) async {
    importPlatform.libraryDirsError = const ChartImportPlatformError(
      'io',
      'No storage',
    );
    await pump(tester, UiDensity.comfortable, ColourModeDto.day);
    // Never an empty list: that would mark the folders as out.
    expect(api.setLibraryDirsCalls, isEmpty);
    expect(api.setChartDirsCalls, hasLength(1));
  });

  for (final (density, floor) in [
    (UiDensity.comfortable, 48.0),
    (UiDensity.compact, 40.0),
  ]) {
    testWidgets('android tap targets are $floor px as Linux ${density.name}', (
      tester,
    ) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
      api.dirs = [noAccessDir];
      api.chartErrorList = const [noAccess];
      await pump(tester, density, ColourModeDto.day);
      void big(String key) {
        final s = tester.getSize(find.byKey(Key(key)));
        expect(s.height, greaterThanOrEqualTo(floor), reason: key);
        expect(s.width, greaterThanOrEqualTo(floor), reason: key);
      }

      big('addFilesButton');
      big('oldFolderMenu0');
      await tester.tap(find.byKey(const Key('oldFolderMenu0')));
      await tester.pumpAndSettle();
      big('importOldFolder0');
      big('removeOldFolder0');
      await tester.tapAt(const Offset(2, 2));
      await tester.pumpAndSettle();
      await tapKey(tester, 'addFilesButton');
      big('importFolderButton');
      big('importFilesButton');
      big('addCancel');
      debugDefaultTargetPlatformOverride = null;
    });
  }
}
