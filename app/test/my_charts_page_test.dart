// SPDX-License-Identifier: GPL-3.0-or-later

// Settings › My charts: what the page shows and in what order, the scan on
// opening, the credits, Add files on Linux, the download cards and the rows.
// Both sizes, Linux and Android targets, the colour modes and large text.

import 'dart:async';
import 'dart:typed_data';

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/downloads/pack_credit.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/chart_import_controller.dart';
import 'package:dhruva/settings/chart_import_platform.dart';
import 'package:dhruva/settings/my_charts_page.dart';
import 'package:dhruva/settings/problem_files_page.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/app_text.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_chart_import_platform.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_network_state.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'fakes/download_fixtures.dart';
import 'fakes/settings_deps.dart';

ChartInfoDto chart(String path, {ChartKindDto kind = ChartKindDto.bsb}) =>
    ChartInfoDto(
      path: path,
      name: path.split('/').last,
      kind: kind,
      south: 0,
      west: 0,
      north: 1,
      east: 1,
      scale: 50000,
    );

LibrarySetDto aSet(String name, {String? source}) => LibrarySetDto(
  path: '/data/Charts/$name',
  name: name,
  bytes: BigInt.from(3000000),
  source: source,
);

ChartErrorDto problem(String path, {String message = 'bad header'}) =>
    ChartErrorDto(
      path: path,
      message: message,
      noAccess: false,
      kind: ChartProblemDto.unreadable,
    );

DownloadJobDto job(String id, JobPhaseDto phase) => DownloadJobDto(
  id: id,
  sourceId: 'osm-kap',
  packId: 'baltic-kap',
  name: 'Baltic',
  phase: phase,
  doneBytes: mb(100),
  totalBytes: mb(800),
  isUpdate: false,
  onlyUnpackLeft: false,
  keptAfterCancel: false,
  waitingForScan: false,
);

/// An engine whose scan takes as long as the test says.
class SlowScanApi extends FakeEngineApi {
  Completer<void>? hold;
  Object? fail;

  @override
  Future<List<ChartErrorDto>> setChartDirs(List<String> d) async {
    if (hold case final h?) await h.future;
    if (fail != null) throw fail!;
    return super.setChartDirs(d);
  }
}

void main() {
  late SlowScanApi api;
  late FakeSettingsPlatform platform;
  late FakeChartImportPlatform importPlatform;
  late ChartImportController importer;
  late DownloadsController downloads;
  late FakeNetworkState network;
  late AnchorWatch watch;

  setUp(() {
    api = SlowScanApi()..sources = fixtureSources();
    platform = FakeSettingsPlatform();
    importPlatform = FakeChartImportPlatform();
    importer = ChartImportController(api: api, platform: importPlatform);
    downloads = DownloadsController(api: api);
    network = FakeNetworkState();
    watch = AnchorWatch(
      api: api,
      hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
    )..start();
  });
  tearDown(() async {
    watch.dispose();
    importer.dispose();
    downloads.dispose();
    await network.close();
    await api.close();
  });

  Widget app(
    UiDensity density, {
    bool android = false,
    bool withDownloads = true,
    ColourModeDto mode = ColourModeDto.day,
  }) => MaterialApp(
    theme: DhruvaTheme.of(mode, density: density),
    home: MyChartsPage(
      deps: settingsDeps(
        api: api,
        watch: watch,
        platform: platform,
        mode: ValueNotifier(mode),
        chartImport: android ? importer : null,
        downloads: withDownloads ? downloads : null,
        network: network,
      ),
    ),
  );

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 4; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Future<void> pump(
    WidgetTester tester,
    UiDensity density, {
    bool android = false,
    bool linux = false,
    bool withDownloads = true,
    ColourModeDto mode = ColourModeDto.day,
    Size size = const Size(800, 2400),
  }) async {
    if (linux) {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
    }
    platform.isAndroid = android;
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      app(density, android: android, withDownloads: withDownloads, mode: mode),
    );
    await settle(tester);
  }

  Finder k(String key) => find.byKey(Key(key));
  Finder within(String key, String text) =>
      find.descendant(of: k(key), matching: find.textContaining(text));

  Future<void> tapKey(WidgetTester tester, String key) async {
    await tester.ensureVisible(k(key));
    await tester.pump();
    await tester.tap(k(key));
    await settle(tester);
  }

  void withCharts() {
    api
      ..dirs = ['/c/Mine']
      ..sets = [aSet('Rhode Island', source: 'download:osm-kap/baltic-kap')]
      ..chartList = [
        chart('/c/Mine/one.kap'),
        chart('/data/Charts/Rhode Island/a.kap'),
        chart('/data/Charts/Rhode Island/b.kap'),
        chart('base', kind: ChartKindDto.basemap),
      ]
      ..hidden.add('/data/Charts/Rhode Island/b.kap')
      ..folderNames['/data/Charts/Rhode Island'] = 'Rhode Island';
  }

  /// The keys are on the page in this order, top to bottom.
  void expectOrder(WidgetTester tester, List<String> keys) {
    final at = [for (final key in keys) tester.getTopLeft(k(key)).dy];
    expect(at, [...at]..sort(), reason: '$keys $at');
  }

  for (final density in UiDensity.values) {
    for (final linux in [false, true]) {
      final at = '${density.name}${linux ? ' linux' : ''}';

      testWidgets('order_with_charts $at', (tester) async {
        withCharts();
        api
          ..chartErrorList = [problem('/c/Mine/bad.kap')]
          ..jobs = [job('j1', JobPhaseDto.downloading)];
        await pump(tester, density, linux: linux);
        expectOrder(tester, [
          'getChartsButton',
          'card_j1',
          'problemFilesRow',
          'setRow0',
          'setRow1',
        ]);
        expect(k('noChartsText'), findsNothing);
        expect(find.text('On this device'), findsOneWidget);
        expect(within('setRow0', '2 charts, 1 hidden · '), findsOneWidget);
        expect(within('setRow0', 'OpenSeaMap'), findsOneWidget);
        expect(within('setRow1', '1 chart · Your files'), findsOneWidget);
        expect(find.text('1 problem file'), findsOneWidget);
        expect(find.text('Your other charts work'), findsOneWidget);
        expect(find.text('How they look'), findsNothing);
        final floor = DhruvaSizes.forDensity(density).tapFloor;
        for (final key in [
          'getChartsButton',
          'addFilesButton',
          'checkUpdatesButton',
          'card_j1',
          'problemFilesRow',
          'setRow0',
        ]) {
          if (key == 'checkUpdatesButton') continue; // no installed pack
          expect(
            tester.getSize(k(key)).height,
            greaterThanOrEqualTo(floor),
            reason: key,
          );
        }
      });
    }

    testWidgets('page_without_charts ${density.name}', (tester) async {
      await pump(tester, density);
      expect(
        find.text('No charts yet. The world map is too rough to sail by.'),
        findsOneWidget,
      );
      expectOrder(tester, ['noChartsText', 'getChartsButton']);
      expect(find.text('On this device'), findsNothing);
      expect(k('problemFilesRow'), findsNothing);
      // No folder and no library: nothing to read.
      expect(api.setChartDirsCalls, isEmpty);
    });
  }

  testWidgets('without_downloads_there_is_no_get_charts', (tester) async {
    await pump(tester, UiDensity.compact, withDownloads: false);
    expect(k('getChartsButton'), findsNothing);
    expect(k('addFilesButton'), findsOneWidget);
  });

  testWidgets('rows_open', (tester) async {
    withCharts();
    await pump(tester, UiDensity.compact);
    for (final (row, page) in [('setRow0', 'chartFolderPage')]) {
      await tapKey(tester, row);
      expect(k(page), findsOneWidget);
      await tapKey(tester, 'backButton');
    }
  });

  testWidgets('scans_once_on_opening', (tester) async {
    withCharts();
    api.hold = Completer<void>();
    await pump(tester, UiDensity.comfortable);
    expect(find.text('Reading charts…'), findsOneWidget);
    // The list shows while it reads.
    expect(k('setRow0'), findsOneWidget);
    // Built again with the same state, and back from a sub-page.
    await tester.pumpWidget(app(UiDensity.compact));
    await settle(tester);
    api.hold!.complete();
    await settle(tester);
    await tapKey(tester, 'setRow0');
    await tapKey(tester, 'backButton');
    expect(find.text('Reading charts…'), findsNothing);
    expect(api.setChartDirsCalls, [
      ['/c/Mine'],
    ]);
  });

  testWidgets('no_scan_while_an_import_runs', (tester) async {
    api.dirs = ['/c/Mine'];
    await importer.prepare(const ImportFolder());
    expect(importer.busy, isTrue);
    await pump(tester, UiDensity.comfortable, android: true);
    expect(api.setChartDirsCalls, isEmpty);
  });

  testWidgets('a_failed_scan_is_said_and_the_list_stays', (tester) async {
    withCharts();
    api.fail = const BridgeError(
      kind: BridgeErrorKind.invalidInput,
      message: 'The disk is gone',
    );
    await pump(tester, UiDensity.comfortable);
    expect(
      find.descendant(
        of: k('folderError'),
        matching: find.text('The disk is gone'),
      ),
      findsOneWidget,
    );
    expect(k('setRow0'), findsOneWidget);
    expect(k('setRow1'), findsOneWidget);
    expect(k('readingCharts'), findsNothing);
  });

  testWidgets('closing_before_the_scan_ends_is_harmless', (tester) async {
    withCharts();
    api.hold = Completer<void>();
    await pump(tester, UiDensity.comfortable);
    await tester.pumpWidget(const SizedBox());
    api.hold!.complete();
    await settle(tester);
    expect(tester.takeException(), isNull);
  });

  testWidgets('a_folder_added_while_scanning_is_kept', (tester) async {
    api
      ..dirs = ['/a', '/b']
      ..hold = Completer<void>();
    platform.pickedFolders = ['/new'];
    await pump(tester, UiDensity.compact);
    await tapKey(tester, 'addFilesButton');
    await tapKey(tester, 'chooseFolderButton');
    await tapKey(tester, 'addFilesButton');
    platform.pickedFolders = ['/newer'];
    await tapKey(tester, 'chooseFolderButton');
    expect(api.setChartDirsCalls, isEmpty);
    api.hold!.complete();
    await settle(tester);
    expect(api.dirs, ['/a', '/b', '/new', '/newer']);
    expect(k('readingCharts'), findsNothing);
  });

  testWidgets('it_is_My_charts_with_no_reload_groups_depths_or_detail', (
    tester,
  ) async {
    withCharts();
    await pump(tester, UiDensity.comfortable);
    expect(find.text('My charts'), findsOneWidget);
    expect(find.byType(PopupMenuButton<void>), findsNothing);
    for (final words in ['Reload', 'Groups', 'Depths', 'Detail']) {
      expect(find.textContaining(words), findsNothing, reason: words);
    }
  });

  testWidgets('a_hidden_folder_says_Hidden', (tester) async {
    withCharts();
    // Switched off in "Charts on screen".
    api
      ..hidden.clear()
      ..switchedOff.addAll([
        '/data/Charts/Rhode Island/a.kap',
        '/data/Charts/Rhode Island/b.kap',
      ]);
    await pump(tester, UiDensity.compact);
    expect(within('setRow0', '2 charts · Hidden'), findsOneWidget);
    // One of two hidden is not a hidden folder.
    expect(within('setRow1', 'Hidden'), findsNothing);
    // Without asking for the charts of the whole world.
    expect(api.calls.where((c) => c.startsWith('chartsHere')), isEmpty);
  });

  for (final density in UiDensity.values) {
    testWidgets('credits_at_the_foot ${density.name}', (tester) async {
      const osm = '© OpenStreetMap contributors';
      withCharts();
      api.installed = [
        for (final (folder, credit) in [
          ('/c/Mine', osm),
          ('/data/Charts/Rhode Island', 'Imagery © Someone'),
        ])
          InstalledPackDto(
            folder: folder,
            sourceId: 'osm-kap',
            packId: folder,
            attribution: credit,
            licence: 'CC BY-SA 2.0',
          ),
      ];
      await pump(tester, density);
      expectOrder(tester, ['setRow1', 'chartCredits']);
      for (final line in [
        osm,
        'Imagery © Someone',
        osmLicenceNote,
        notForNavigation,
      ]) {
        expect(within('chartCredits', line), findsOneWidget, reason: line);
      }
    });
  }

  testWidgets('no_credits_without_a_pack_that_needs_one', (tester) async {
    withCharts();
    await pump(tester, UiDensity.compact);
    expect(k('chartCredits'), findsNothing);
  });

  for (final density in UiDensity.values) {
    testWidgets('linux_add_files ${density.name}', (tester) async {
      platform.pickedFolders = ['/home/a/Picked'];
      await pump(tester, density, linux: true);
      await tapKey(tester, 'addFilesButton');
      expect(find.text('Folders'), findsOneWidget);
      expect(find.text('Folder'), findsNothing);
      expect(find.text('All charts in one folder'), findsNothing);
      expect(find.text('Type path'), findsNothing);
      expect(k('typePathButton'), findsNothing);
      expect(find.text('Files'), findsOneWidget);
      expect(find.text('Pick one or more'), findsNWidgets(2));
      expect(k('importFilesButton'), findsNothing);
      expectOrder(tester, ['chooseFolderButton', 'chooseFilesButton']);
      expect(k('uninstallLine'), findsNothing);
      expect(k('usbLine'), findsNothing);
      final floor = DhruvaSizes.forDensity(density).tapFloor;
      for (final key in [
        'chooseFolderButton',
        'chooseFilesButton',
        'addCancel',
      ]) {
        expect(tester.getSize(k(key)).height, greaterThanOrEqualTo(floor));
      }
      await tapKey(tester, 'chooseFolderButton');
      expect(api.setChartDirsCalls, [
        ['/home/a/Picked'],
      ]);
      // The same folder again.
      await tapKey(tester, 'addFilesButton');
      await tapKey(tester, 'chooseFolderButton');
      expect(find.text('Already in the list'), findsOneWidget);
      expect(api.setChartDirsCalls, hasLength(1));
      // With no picker, a typed path joins the list.
      platform.pickerMissing = true;
      await tapKey(tester, 'addFilesButton');
      await tapKey(tester, 'chooseFolderButton');
      await tester.enterText(k('folderPathField'), '/sd/C');
      await tapKey(tester, 'folderPathAdd');
      expect(api.setChartDirsCalls.last, ['/home/a/Picked', '/sd/C']);
    });
  }

  Future<void> pickFiles(WidgetTester tester) async {
    await tapKey(tester, 'addFilesButton');
    await tapKey(tester, 'chooseFilesButton');
  }

  for (final density in UiDensity.values) {
    testWidgets('linux_pick_chart_files ${density.name}', (tester) async {
      api.dirs = ['/c/Mine'];
      await pump(tester, density, linux: true);
      api.setChartDirsCalls.clear(); // the scan on opening
      platform.pickedChartFiles = ['/h/a.KAP', '/c/Mine', '/h/b.mbtiles'];
      await pickFiles(tester);
      expect(platform.calls, ['pickChartFiles']);
      // One scan; the listed one is skipped.
      expect(api.setChartDirsCalls, [
        ['/c/Mine', '/h/a.KAP', '/h/b.mbtiles'],
      ]);
      expect(find.text('Already in the list'), findsNothing);
      // All of them again.
      platform.pickedChartFiles = ['/h/b.mbtiles', '/h/a.KAP'];
      await pickFiles(tester);
      expect(find.text('Already in the list'), findsOneWidget);
      expect(api.setChartDirsCalls, hasLength(1));
    });

    testWidgets('linux_pick_chart_files_cancelled ${density.name}', (
      tester,
    ) async {
      await pump(tester, density, linux: true);
      await pickFiles(tester);
      expect(platform.calls, ['pickChartFiles']);
      expect(api.setChartDirsCalls, isEmpty);
      expect(k('folderPathField'), findsNothing);
      expect(k('folderError'), findsNothing);
    });

    testWidgets('linux_no_file_picker_falls_back_to_typing ${density.name}', (
      tester,
    ) async {
      platform.pickerMissing = true;
      await pump(tester, density, linux: true);
      await pickFiles(tester);
      expect(platform.calls, ['pickChartFiles']);
      expect(find.textContaining('picker here'), findsOneWidget);
      await tester.enterText(k('folderPathField'), '/typed/a.kap');
      await tapKey(tester, 'folderPathAdd');
      expect(api.setChartDirsCalls, [
        ['/typed/a.kap'],
      ]);
    });

    testWidgets('android_add_files_is_unchanged ${density.name}', (
      tester,
    ) async {
      await pump(tester, density, android: true);
      await tapKey(tester, 'addFilesButton');
      expect(k('importFolderButton'), findsOneWidget);
      expect(k('importFilesButton'), findsOneWidget);
      expect(k('chooseFilesButton'), findsNothing);
      expect(k('typePathButton'), findsNothing);
      expect(k('usbLine'), findsOneWidget);
      expect(find.text('Folder'), findsOneWidget);
      expect(find.text('All charts in one folder'), findsOneWidget);
      expect(find.text('Folders'), findsNothing);
    });
  }

  Future<void> pickFolders(WidgetTester tester) async {
    await tapKey(tester, 'addFilesButton');
    await tapKey(tester, 'chooseFolderButton');
  }

  for (final density in UiDensity.values) {
    testWidgets('linux_pick_chart_folders ${density.name}', (tester) async {
      api.dirs = ['/c/Mine'];
      await pump(tester, density, linux: true);
      api.setChartDirsCalls.clear(); // the scan on opening
      platform.pickedFolders = ['/h/A', '/c/Mine', '/h/B'];
      await pickFolders(tester);
      expect(platform.calls, ['pickChartFolders']);
      // One scan; the listed one is skipped.
      expect(api.setChartDirsCalls, [
        ['/c/Mine', '/h/A', '/h/B'],
      ]);
      expect(find.text('Already in the list'), findsNothing);
      // All of them again.
      platform.pickedFolders = ['/h/B', '/h/A'];
      await pickFolders(tester);
      expect(find.text('Already in the list'), findsOneWidget);
      expect(api.setChartDirsCalls, hasLength(1));
    });

    testWidgets('linux_pick_chart_folders_cancelled ${density.name}', (
      tester,
    ) async {
      await pump(tester, density, linux: true);
      await pickFolders(tester);
      expect(platform.calls, ['pickChartFolders']);
      expect(api.setChartDirsCalls, isEmpty);
      expect(k('folderPathField'), findsNothing);
      expect(k('folderError'), findsNothing);
    });
  }

  testWidgets('no_picker_falls_back_to_typing', (tester) async {
    platform.pickerMissing = true;
    await pump(tester, UiDensity.compact);
    await tapKey(tester, 'addFilesButton');
    await tapKey(tester, 'chooseFolderButton');
    expect(
      find.textContaining('No folder picker here. Type the path.'),
      findsOneWidget,
    );
    await tester.enterText(k('folderPathField'), '/typed');
    await tapKey(tester, 'folderPathAdd');
    expect(api.setChartDirsCalls, [
      ['/typed'],
    ]);
  });

  for (final density in UiDensity.values) {
    testWidgets('the end of an import opens Problem files ${density.name}', (
      tester,
    ) async {
      importPlatform.files = const [
        PickedFile(
          relPath: 'broken.kap',
          docUri: 'doc://b',
          size: 1,
          modifiedMs: 1,
        ),
      ];
      api.nextPlan = ImportPlanDto(
        id: 'imp1',
        dest: '/data/Charts/Imported files',
        files: [
          SourceEntryDto(
            relPath: 'broken.kap',
            size: 1,
            modifiedMs: 1,
            docUri: 'doc://b',
          ),
        ],
        sources: Uint32List.fromList([0]),
        skipped: 0,
        bytes: BigInt.one,
        totalBytes: BigInt.one,
        doneFiles: 0,
        freeBytes: BigInt.from(1000000000),
        needsBytes: BigInt.zero,
        fits: true,
        update: false,
      );
      api.report = const ImportReportDto(
        charts: 0,
        unreadable: 1,
        firstUnreadable: 'broken.kap',
        cancelled: 0,
      );
      await pump(tester, density, android: true);
      await tapKey(tester, 'addFilesButton');
      await tapKey(tester, 'importFilesButton');
      await tapKey(tester, 'importButton');
      api.emitImportEnded('imp1', done: true);
      await settle(tester);
      expect(find.text('No charts added'), findsOneWidget);
      await tapKey(tester, 'importProblemsButton');
      expect(find.byType(ProblemFilesPage), findsOneWidget);
      await tester.tap(k('backButton').last);
      await settle(tester);
      expect(find.byType(ProblemFilesPage), findsNothing);
      expect(find.text('broken.kap can’t be read.'), findsOneWidget);
    });
  }

  testWidgets('cards_follow_the_downloads', (tester) async {
    await pump(tester, UiDensity.comfortable);
    expect(k('card_j1'), findsNothing);
    api.emitDownload(job('j1', JobPhaseDto.downloading));
    await settle(tester);
    expect(k('card_j1'), findsOneWidget);
    await tapKey(tester, 'job_j1');
    expect(find.text('Baltic'), findsWidgets);
    await tapKey(tester, 'backButton');
    api.emitDownload(job('j1', JobPhaseDto.done));
    await settle(tester);
    expect(k('card_j1'), findsNothing);
  });

  testWidgets('problem_files_row_opens_the_list', (tester) async {
    api.chartErrorList = [problem('/c/a.kap'), problem('/c/b.kap')];
    await pump(tester, UiDensity.comfortable);
    expect(find.text('2 problem files'), findsOneWidget);
    await tapKey(tester, 'problemFilesRow');
    expect(k('problemFilesPage'), findsOneWidget);
  });

  testWidgets('a cancelled chart is no problem file', (tester) async {
    api.chartErrorList = [
      problem('/c/a.kap'),
      const ChartErrorDto(
        path: '/c/US2EC03M.001',
        message: 'chart cancelled: x',
        noAccess: false,
        kind: ChartProblemDto.cancelled,
      ),
    ];
    await pump(tester, UiDensity.comfortable);
    expect(find.text('1 problem file'), findsOneWidget);
  });

  testWidgets('a_change_in_the_charts_shows', (tester) async {
    await pump(tester, UiDensity.comfortable);
    expect(k('noChartsText'), findsOneWidget);
    api
      ..dirs = ['/c']
      ..chartList = [chart('/c/a.kap')];
    api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
    await settle(tester);
    expect(k('noChartsText'), findsNothing);
    expect(within('setRow0', '1 chart · Your files'), findsOneWidget);
  });

  for (final mode in ColourModeDto.values) {
    for (final density in UiDensity.values) {
      for (final android in [false, true]) {
        testWidgets('large_text_fits ${mode.name} ${density.name}'
            '${android ? ' android' : ''}', (tester) async {
          tester.platformDispatcher.textScaleFactorTestValue = 2;
          addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
          withCharts();
          api
            ..installed = [
              const InstalledPackDto(
                folder: '/c/Mine',
                sourceId: 'osm-kap',
                packId: 'p',
                attribution: '© OpenStreetMap contributors',
                licence: 'CC BY-SA 2.0',
              ),
            ]
            ..chartErrorList = [problem('/c/Mine/bad.kap')]
            ..jobs = [job('j1', JobPhaseDto.downloading)]
            ..s52RestoreErrorText = 'unreadable';
          await pump(
            tester,
            density,
            android: android,
            linux: !android,
            mode: mode,
            size: const Size(360, 640),
          );
          expect(tester.takeException(), isNull);
          await tester.scrollUntilVisible(
            k('chartCredits'),
            200,
            scrollable: find.byType(Scrollable).first,
          );
          expect(tester.takeException(), isNull);
          if (mode == ColourModeDto.night) {
            expect(find.byType(FilledButton), findsNothing);
            for (final t in tester.widgetList<RichText>(
              find.byType(RichText),
            )) {
              expect(t.text.style?.color, isNot(const Color(0xFFFFFFFF)));
            }
          }
          await tester.ensureVisible(k('addFilesButton'));
          await tester.pump();
          await tester.tap(k('addFilesButton'));
          await settle(tester);
          expect(tester.takeException(), isNull);
          await tapKey(tester, 'addCancel');
        });
      }
    }
  }
}
