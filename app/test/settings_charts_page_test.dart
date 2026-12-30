// SPDX-License-Identifier: GPL-3.0-or-later

// Settings › Charts: what the page shows and in what order, the scan on
// opening, Reload, Add files on Linux, the download cards and the rows.
// Both sizes, Linux and Android targets, the colour modes and large text.

import 'dart:async';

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
    home: ChartSettingsPage(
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
          'depthsRow',
          'detailRow',
          'chartGroupsButton',
        ]);
        expect(k('noChartsText'), findsNothing);
        expect(find.text('On this device'), findsOneWidget);
        expect(find.text('How they look'), findsOneWidget);
        expect(within('setRow0', '2 charts, 1 hidden · '), findsOneWidget);
        expect(within('setRow0', 'OpenSeaMap'), findsOneWidget);
        expect(within('setRow1', '1 chart · Your files'), findsOneWidget);
        expect(find.text('1 problem file'), findsOneWidget);
        expect(find.text('Your other charts work'), findsOneWidget);
        expect(within('depthsRow', 'Safety depth 3 m'), findsOneWidget);
        expect(within('detailRow', 'Standard'), findsOneWidget);
        expect(within('chartGroupsButton', 'None yet'), findsOneWidget);
        final floor = DhruvaSizes.forDensity(density).tapFloor;
        for (final key in [
          'getChartsButton',
          'addFilesButton',
          'chartsMenu',
          'checkUpdatesButton',
          'card_j1',
          'problemFilesRow',
          'setRow0',
          'depthsRow',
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
        find.text(
          'No charts yet. You see only a rough world map, not for sailing by.',
        ),
        findsOneWidget,
      );
      expectOrder(tester, [
        'noChartsText',
        'getChartsButton',
        'depthsRow',
        'detailRow',
      ]);
      expect(find.text('On this device'), findsNothing);
      expect(k('chartGroupsButton'), findsNothing);
      expect(k('chartsMenu'), findsNothing);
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

  testWidgets('lost_depths_and_least_are_warned', (tester) async {
    api
      ..s52RestoreErrorText = 'unreadable'
      ..s52 = const S52SettingsDto(
        shallowM: 2,
        safetyM: 3,
        deepM: 6,
        category: DisplayCategoryDto.base,
        text: true,
        showNames: false,
        showLightDescriptions: false,
      );
    await pump(tester, UiDensity.comfortable);
    final warning = DhruvaTheme.of(ColourModeDto.day)
        .extension<DhruvaColors>()!
        .warning;
    for (final (key, words) in [
      ('depthsRow', 'Back to the defaults. Check them.'),
      ('detailRow', 'Least. Buoys and lights are hidden.'),
    ]) {
      final f = find.descendant(of: k(key), matching: find.text(words));
      expect(f, findsOneWidget);
      expect(tester.widget<Text>(f).style?.color, warning);
    }
  });

  testWidgets('groups_line_names_the_groups_and_rows_open', (tester) async {
    withCharts();
    api.groups.addAll(const [
      ChartGroupDto(id: 'g1', name: 'Bay', elements: []),
      ChartGroupDto(id: 'g2', name: 'West', elements: []),
    ]);
    await pump(tester, UiDensity.compact);
    expect(within('chartGroupsButton', 'Bay, West'), findsOneWidget);
    for (final (row, page) in [
      ('depthsRow', 'depthsPage'),
      ('detailRow', 'detailPage'),
      ('setRow0', 'chartFolderPage'),
    ]) {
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
    await tapKey(tester, 'depthsRow');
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
    platform.picked = '/new';
    await pump(tester, UiDensity.compact);
    await tapKey(tester, 'addFilesButton');
    await tapKey(tester, 'chooseFolderButton');
    await tapKey(tester, 'addFilesButton');
    platform.picked = '/newer';
    await tapKey(tester, 'chooseFolderButton');
    expect(api.setChartDirsCalls, isEmpty);
    api.hold!.complete();
    await settle(tester);
    expect(api.dirs, ['/a', '/b', '/new', '/newer']);
    expect(k('readingCharts'), findsNothing);
  });

  testWidgets('reload_asks_first', (tester) async {
    withCharts();
    await pump(tester, UiDensity.comfortable);
    await tapKey(tester, 'chartsMenu');
    await tapKey(tester, 'reloadItem');
    expect(find.text('Reload charts?'), findsOneWidget);
    expect(
      find.text(
        'Use this if a chart looks wrong. Every chart is read again, which '
        'can take a few minutes. Nothing is deleted.',
      ),
      findsOneWidget,
    );
    await tapKey(tester, 'confirmCancel');
    expect(api.rebuildChartListCalls, 0);
    await tapKey(tester, 'chartsMenu');
    await tapKey(tester, 'reloadItem');
    await tapKey(tester, 'reloadOk');
    expect(api.rebuildChartListCalls, 1);
  });

  for (final density in UiDensity.values) {
    testWidgets('linux_add_files ${density.name}', (tester) async {
      platform.picked = '/home/a/Picked';
      await pump(tester, density, linux: true);
      await tapKey(tester, 'addFilesButton');
      expect(find.text('Folder'), findsOneWidget);
      expect(find.text('Type path'), findsOneWidget);
      expect(find.text('Files'), findsNothing);
      expect(k('uninstallLine'), findsNothing);
      expect(k('usbLine'), findsNothing);
      final floor = DhruvaSizes.forDensity(density).tapFloor;
      for (final key in ['chooseFolderButton', 'typePathButton', 'addCancel']) {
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
      // A typed path, without the picker's complaint.
      platform.calls.clear();
      await tapKey(tester, 'addFilesButton');
      await tapKey(tester, 'typePathButton');
      expect(platform.calls, isEmpty);
      expect(find.textContaining("picker isn't available"), findsNothing);
      await tester.enterText(k('folderPathField'), '/sd/C');
      await tapKey(tester, 'folderPathAdd');
      expect(api.setChartDirsCalls.last, ['/home/a/Picked', '/sd/C']);
    });
  }

  testWidgets('no_picker_falls_back_to_typing', (tester) async {
    platform.pickerMissing = true;
    await pump(tester, UiDensity.compact);
    await tapKey(tester, 'addFilesButton');
    await tapKey(tester, 'chooseFolderButton');
    expect(
      find.textContaining("The folder picker isn't available here"),
      findsOneWidget,
    );
    await tester.enterText(k('folderPathField'), '/typed');
    await tapKey(tester, 'folderPathAdd');
    expect(api.setChartDirsCalls, [
      ['/typed'],
    ]);
  });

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
            k('chartGroupsButton'),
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
          await tapKey(tester, 'chartsMenu');
          await tapKey(tester, 'reloadItem');
          expect(tester.takeException(), isNull);
        });
      }
    }
  }
}
