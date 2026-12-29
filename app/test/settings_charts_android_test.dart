// SPDX-License-Identifier: GPL-3.0-or-later

// Settings → Charts on Android (screen A) and the v0.1.0 folder row
// (screen D), in Compact and Comfortable, Day, Dusk and Night, and with
// Linux density. Linux keeps its folder buttons.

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

const uninstallLine =
    'Uninstalling Dhruva deletes imported charts. Keep your originals.';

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

  Future<void> see(WidgetTester tester, Finder f) async {
    await tester.ensureVisible(f);
    await tester.pump();
  }

  for (final (d, m) in variants) {
    final tag = '${d.name} ${m.name}';

    testWidgets(
      'android_shows_two_import_buttons_one_list_usb_and_uninstall_line $tag',
      (tester) async {
        api.sets = [aSet('Maps', source: 'content://tree/maps')];
        api.dirs = ['/storage/emulated/0/Charts'];
        api.chartErrorList = const [
          ChartErrorDto(
            path: '/storage/emulated/0/Charts',
            message: 'No access to /storage/emulated/0/Charts',
            noAccess: true,
          ),
        ];
        await pump(tester, d, m);
        expect(find.text('+ Add charts'), findsOneWidget);
        expect(find.text('Maps'), findsOneWidget);
        expect(
          find.text('No access to /storage/emulated/0/Charts'),
          findsOneWidget,
        );
        // One list: the set's size is shown, and nothing says "failed" for
        // the no-access folder.
        expect(find.text('800 MB'), findsOneWidget);
        expect(find.textContaining('failed'), findsNothing);
        await see(tester, find.byKey(const Key('usbLine')));
        expect(
          tester.widget<Text>(find.byKey(const Key('usbLine'))).data,
          'To add charts by USB, copy them into /data/Charts, then rescan.',
        );
        await see(tester, find.byKey(const Key('rescanButton')));
        expect(find.text('Rescan charts'), findsOneWidget);
        await see(tester, find.text(uninstallLine));
        expect(find.text(uninstallLine), findsOneWidget);
        // The old way is gone.
        expect(find.text('Import a folder'), findsNothing);
        expect(find.byKey(const Key('addFolderButton')), findsNothing);
        expect(find.byKey(const Key('typePathButton')), findsNothing);
      },
    );

    testWidgets('update_shown_only_with_source $tag', (tester) async {
      api.sets = [aSet('Maps', source: 'content://tree/maps'), aSet('UsbCopy')];
      await pump(tester, d, m);
      await tester.tap(find.byKey(const Key('setMenu1')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('updateSet1')), findsNothing);
      expect(find.byKey(const Key('removeSet1')), findsOneWidget);
      await tester.tapAt(const Offset(2, 2));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('setMenu0')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('updateSet0')), findsOneWidget);
      expect(find.byKey(const Key('removeSet0')), findsOneWidget);
      // Update opens the picker at the set's folder, then the check.
      importPlatform.listing = const [];
      await tester.tap(find.byKey(const Key('updateSet0')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 400));
      expect(importPlatform.calls.first, 'pickTree content://tree/maps');
      expect(find.byType(ChartImportCheckScreen), findsOneWidget);
    });

    testWidgets('imported_files_row_has_no_update $tag', (tester) async {
      // Single files have no folder to update from: the engine gives no
      // source, so the row has Remove only.
      api.sets = [aSet('Imported files')];
      await pump(tester, d, m);
      expect(find.text('Imported files'), findsOneWidget);
      await tester.tap(find.byKey(const Key('setMenu0')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('updateSet0')), findsNothing);
      expect(find.byKey(const Key('removeSet0')), findsOneWidget);
    });

    testWidgets('old_folder_named_with_import_and_remove $tag', (tester) async {
      api.dirs = ['/storage/emulated/0/Charts', '/storage/AAAA-BBBB/Maps'];
      api.chartErrorList = const [
        ChartErrorDto(
          path: '/storage/emulated/0/Charts',
          message: 'No access to /storage/emulated/0/Charts',
          noAccess: true,
        ),
      ];
      await pump(tester, d, m);
      expect(
        find.text('No access to /storage/emulated/0/Charts'),
        findsOneWidget,
      );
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
      await tapFolderMenu(tester, 'oldFolderMenu0', 'removeOldFolder0');
      await tester.pumpAndSettle();
      final dialog = find.byType(AlertDialog);
      expect(
        find.descendant(
          of: dialog,
          matching: find.textContaining('files themselves are not deleted'),
        ),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const Key('cancelButton')));
      await tester.pumpAndSettle();
      expect(api.setChartDirsCalls, isEmpty);

      // Yes: only the saved list changes; no charts are deleted.
      await tapFolderMenu(tester, 'oldFolderMenu0', 'removeOldFolder0');
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('confirmDeleteButton')));
      await tester.pumpAndSettle();
      expect(api.setChartDirsCalls, [
        ['/storage/AAAA-BBBB/Maps'],
      ]);
      expect(api.sets, isEmpty);
    });

    testWidgets('no_access_rows_come_from_the_flag $tag', (tester) async {
      api.dirs = ['/storage/emulated/0/Charts', '/storage/AAAA-BBBB/Maps'];
      api.chartErrorList = const [
        // The engine's words may change; the flag decides.
        ChartErrorDto(
          path: '/storage/emulated/0/Charts',
          message: 'Android does not let Dhruva read this folder',
          noAccess: true,
        ),
        ChartErrorDto(
          path: '/storage/AAAA-BBBB/Maps/No access to.kap',
          message: 'No access to the header',
          noAccess: false,
        ),
      ];
      await pump(tester, d, m);
      expect(
        find.text('No access to /storage/emulated/0/Charts'),
        findsOneWidget,
      );
      expect(find.byKey(const Key('oldFolderRow0')), findsOneWidget);
      expect(find.byKey(const Key('oldFolderRow1')), findsNothing);
      await see(tester, find.text('No access to the header'));
      expect(find.text('1 file failed'), findsOneWidget);
    });

    testWidgets('a_folder_among_the_failures_is_a_problem $tag', (
      tester,
    ) async {
      api.chartErrorList = const [
        ChartErrorDto(
          path: '/card/Charts',
          message: 'Cannot find /card/Charts.',
          noAccess: false,
          folder: true,
        ),
      ];
      await pump(tester, d, m);
      await see(tester, find.text('Cannot find /card/Charts.'));
      expect(find.text('1 problem'), findsOneWidget);
      expect(find.textContaining('failed'), findsNothing);
    });

    testWidgets('files_and_a_folder_are_counted_as_problems $tag', (
      tester,
    ) async {
      api.chartErrorList = const [
        ChartErrorDto(path: '/a.kap', message: 'Bad', noAccess: false),
        ChartErrorDto(
          path: '/card/Charts',
          message: 'Cannot find /card/Charts.',
          noAccess: false,
          folder: true,
        ),
      ];
      await pump(tester, d, m);
      await see(tester, find.text('2 problems'));
      expect(find.text('2 problems'), findsOneWidget);
    });

    testWidgets('a_folder_with_no_access_says_what_checks_miss $tag', (
      tester,
    ) async {
      const folder = '/storage/emulated/0/Charts';
      const sentence =
          "Route checks can't say clear where its charts lay until this "
          'folder is back or removed.';
      api.dirs = [folder];
      api.chartErrorList = const [
        ChartErrorDto(
          path: folder,
          message: 'No access to $folder. $sentence',
          noAccess: true,
          folder: true,
        ),
      ];
      await pump(tester, d, m);
      await see(tester, find.text(sentence));
      expect(
        find.descendant(
          of: find.byKey(const Key('oldFolderRow0')),
          matching: find.text(sentence),
        ),
        findsOneWidget,
      );
    });

    testWidgets('a_charts_folder_on_a_card_that_is_out_is_named $tag', (
      tester,
    ) async {
      const card =
          '/storage/AAAA-BBBB/Android/data/org.dhruvanav.dhruva/files/'
          'Charts';
      api.chartErrorList = const [
        ChartErrorDto(
          path: card,
          message:
              'Cannot find $card. If it is on a memory card, put the card '
              'back in.',
          noAccess: false,
        ),
      ];
      await pump(tester, d, m);
      await see(tester, find.textContaining('put the card back in'));
      expect(find.textContaining('put the card back in'), findsOneWidget);
      expect(find.byKey(const Key('oldFolderRow0')), findsNothing);
    });

    testWidgets('remove_set_asks_first_with_space $tag', (tester) async {
      api.sets = [aSet('Maps', source: 'content://tree/maps', mb: 1400)];
      await pump(tester, d, m);
      await tapFolderMenu(tester, 'setMenu0', 'removeSet0');
      await tester.pumpAndSettle();
      final dialog = find.byType(AlertDialog);
      expect(
        find.descendant(of: dialog, matching: find.textContaining('1.4 GB')),
        findsOneWidget,
      );
      expect(
        find.descendant(
          of: dialog,
          matching: find.textContaining('originals are not touched'),
        ),
        findsOneWidget,
      );
      expect(api.sets, hasLength(1));

      // Cancel: nothing happens.
      await tester.tap(find.byKey(const Key('cancelButton')));
      await tester.pumpAndSettle();
      expect(api.sets, hasLength(1));

      await tapFolderMenu(tester, 'setMenu0', 'removeSet0');
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('confirmDeleteButton')));
      await tester.pumpAndSettle();
      expect(api.sets, isEmpty);
      expect(find.text('Maps'), findsNothing);
    });

    testWidgets('rescan_calls_engine $tag', (tester) async {
      api.dirs = ['/storage/AAAA-BBBB/Maps'];
      await pump(tester, d, m);
      await see(tester, find.byKey(const Key('rescanButton')));
      await tester.tap(find.byKey(const Key('rescanButton')));
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.setChartDirsCalls, [
        ['/storage/AAAA-BBBB/Maps'],
      ]);
    });

    testWidgets('no_all_files_dialog_on_android $tag', (tester) async {
      await pump(tester, d, m);
      await tester.tap(find.byKey(const Key('addChartsButton')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Import a folder'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 400));
      expect(find.byKey(const Key('allFilesContinue')), findsNothing);
      expect(find.textContaining('All files access'), findsNothing);
      expect(platform.calls, isEmpty);
      expect(importPlatform.calls.first, 'pickTree');
      expect(find.byType(ChartImportCheckScreen), findsOneWidget);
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
      expect(find.byKey(const Key('importProgressLine')), findsOneWidget);
      await tester.tap(find.byKey(const Key('importProgressLine')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 400));
      expect(find.byType(ChartImportProgressScreen), findsOneWidget);
      api.emitImportEnded('imp1', done: true);
      await tester.pumpAndSettle();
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
      await tester.tap(find.byKey(const Key('importProgressLine')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 400));
      expect(find.byType(ChartImportProgressScreen), findsOneWidget);
      expect(find.byKey(const Key('importResumeButton')), findsOneWidget);
    });
  }

  // An SD card put back (or taken out) is told to the engine before the
  // scan, so Rescan sees it (#168).
  testWidgets('rescan_tells_the_engine_the_current_charts_folders', (
    tester,
  ) async {
    api.dirs = ['/storage/AAAA-BBBB/Maps'];
    importPlatform.dirs = ['/data/Charts'];
    await pump(tester, UiDensity.comfortable, ColourModeDto.day);
    await see(tester, find.byKey(const Key('rescanButton')));
    importPlatform.dirs = ['/data/Charts', '/sd/Charts'];
    api.calls.clear();
    await tester.tap(find.byKey(const Key('rescanButton')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.setLibraryDirsCalls, [
      ['/data/Charts', '/sd/Charts'],
    ]);
    expect(api.setLibraryDirsRescans, [false]);
    expect(api.calls.where((c) => c.startsWith('set') && c.endsWith('Dirs')), [
      'setLibraryDirs',
      'setChartDirs',
    ]);
  });

  testWidgets('rescan_goes_on_when_the_platform_cannot_name_the_folders', (
    tester,
  ) async {
    api.dirs = ['/storage/AAAA-BBBB/Maps'];
    await pump(tester, UiDensity.comfortable, ColourModeDto.day);
    await see(tester, find.byKey(const Key('rescanButton')));
    importPlatform.libraryDirsError = const ChartImportPlatformError(
      'io',
      'No storage',
    );
    await tester.tap(find.byKey(const Key('rescanButton')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.setLibraryDirsCalls, isEmpty);
    expect(api.setChartDirsCalls, hasLength(1));
  });

  for (final (density, floor) in [
    (UiDensity.comfortable, 48.0),
    (UiDensity.compact, 40.0),
  ]) {
    testWidgets('linux_keeps_add_folder ${density.name}', (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
      platform.isAndroid = false;
      final semantics = tester.ensureSemantics();
      await pump(tester, density, ColourModeDto.day, withImport: false);
      expect(find.byKey(const Key('addFolderButton')), findsOneWidget);
      expect(find.byKey(const Key('typePathButton')), findsNothing);
      expect(find.text('Import a folder'), findsNothing);
      expect(find.byKey(const Key('rescanButton')), findsNothing);
      expect(find.text(uninstallLine), findsNothing);
      expect(
        tester.getSize(find.byKey(const Key('addFolderButton'))).height,
        greaterThanOrEqualTo(floor),
      );
      semantics.dispose();
    });

    testWidgets('android tap targets are $floor px as Linux ${density.name}', (
      tester,
    ) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
      api.sets = [aSet('Maps', source: 'content://tree/maps')];
      api.dirs = ['/storage/emulated/0/Charts'];
      api.chartErrorList = const [
        ChartErrorDto(
          path: '/storage/emulated/0/Charts',
          message: 'No access to /storage/emulated/0/Charts',
          noAccess: true,
        ),
      ];
      await pump(tester, density, ColourModeDto.day);
      Future<void> big(String key, {String? menu}) async {
        if (menu != null) {
          await see(tester, find.byKey(Key(menu)));
          expect(
            tester.getSize(find.byKey(Key(menu))).shortestSide,
            greaterThanOrEqualTo(floor),
            reason: menu,
          );
          await tester.tap(find.byKey(Key(menu)));
          await tester.pumpAndSettle();
        } else {
          await see(tester, find.byKey(Key(key)));
        }
        final f = find.byKey(Key(key));
        final s = tester.getSize(f);
        expect(s.height, greaterThanOrEqualTo(floor), reason: key);
        expect(s.width, greaterThanOrEqualTo(floor), reason: key);
        if (menu != null) {
          await tester.tapAt(const Offset(2, 2));
          await tester.pumpAndSettle();
        }
      }

      await big('addChartsButton');
      await big('updateSet0', menu: 'setMenu0');
      await big('removeSet0', menu: 'setMenu0');
      await big('importOldFolder0', menu: 'oldFolderMenu0');
      await big('removeOldFolder0', menu: 'oldFolderMenu0');
      await big('rescanButton');
    });
  }
}
