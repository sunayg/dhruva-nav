// SPDX-License-Identifier: GPL-3.0-or-later

// The sets of charts on the device and the page of one folder: switches,
// search, Show, Import again, Rename, Remove, and closing when it is gone.

import 'dart:async';
import 'dart:typed_data';

import 'package:dhruva/downloads/downloads_controller.dart' show sourceLine;
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/chart_folder_page.dart';
import 'package:dhruva/settings/chart_import_controller.dart';
import 'package:dhruva/settings/chart_import_platform.dart';
import 'package:dhruva/settings/chart_import_screen.dart';
import 'package:dhruva/settings/chart_set.dart';
import 'package:dhruva/settings/problem_files_page.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'helpers/charts_deps.dart';

const lib = '/data/Charts';

LibrarySetDto aSet(String name, {String? source, int mb = 48}) => LibrarySetDto(
  path: '$lib/$name',
  name: name,
  bytes: BigInt.from(mb * 1000000),
  source: source,
);

const noaa = SourceDto(
  id: 'noaa-enc',
  name: 'NOAA charts',
  publisher: 'NOAA Office of Coast Survey',
  home: 'https://example.org',
  format: SourceFormatDto.s57,
  official: true,
  planningOnly: false,
  licence: 'Public domain',
  licenceUrl: 'https://example.org',
  needsReader: false,
  packs: [],
);

void main() {
  late ChartsFixture f;

  setUp(() => f = ChartsFixture());
  tearDown(() => f.close());

  Finder key(String k) => find.byKey(Key(k));

  /// A library set "Harbour" of [n] charts.
  void harbour({int n = 2, String? source, bool android = false}) {
    f.api.sets = [aSet('Harbour', source: source)];
    f.api.chartList = [
      for (var i = 0; i < n; i++)
        aChart('$lib/Harbour/C${i.toString().padLeft(4, '0')}'),
    ];
  }

  Future<void> open(
    WidgetTester tester, {
    String path = '$lib/Harbour',
    bool android = false,
    bool show = true,
    UiDensity density = UiDensity.comfortable,
    ColourModeDto mode = ColourModeDto.day,
    Size view = const Size(360, 640),
    double textScale = 1,
  }) => pumpPushed(
    tester,
    ChartFolderPage(
      deps: f.deps(android: android, show: show),
      path: path,
    ),
    density: density,
    mode: mode,
    view: view,
    textScale: textScale,
  );

  Future<void> tapKey(WidgetTester tester, String k) async {
    await tester.ensureVisible(key(k));
    await tester.pumpAndSettle();
    await tester.tap(key(k));
    await tester.pumpAndSettle();
  }

  ChartErrorDto cancelled(String path) => ChartErrorDto(
    path: path,
    message: 'chart cancelled: edition 0',
    noAccess: false,
    kind: ChartProblemDto.cancelled,
  );

  for (final density in UiDensity.values) {
    testWidgets('old charts are counted, their names under Details '
        '${density.name}', (tester) async {
      harbour();
      f.api.chartErrorList = [
        cancelled('$lib/Harbour/US3NY01M/US3NY01M.001'),
        cancelled('$lib/Harbour/US2EC03M/US2EC03M.006'),
        cancelled('$lib/Other/US4CN22M/US4CN22M.002'),
      ];
      await open(tester, density: density);
      expect(find.text('2 old charts left out'), findsOneWidget);
      expect(find.textContaining('US2EC03M'), findsNothing);
      await tapKey(tester, 'oldChartsDetails');
      expect(find.text('US2EC03M, US3NY01M'), findsOneWidget);
      final floor = DhruvaSizes.forDensity(density).tapFloor;
      expect(
        tester.getSize(key('oldChartsDetails')).height,
        greaterThanOrEqualTo(floor),
      );
    });
  }

  testWidgets('no old charts, no line', (tester) async {
    harbour();
    await open(tester);
    expect(key('oldCharts'), findsNothing);
    expect(key('oldChartsDetails'), findsNothing);
  });

  /// "code · Harbour · 1:12,000": what follows the code keeps together.
  String coded(String code) => '$code · Harbour\u00a0·\u00a01:12,000';
  const bare = 'Harbour · 1:12,000';

  Finder chartRow(String code, String text) => find.descendant(
    of: key('chart_$lib/Harbour/$code.000'),
    matching: find.text(text),
  );

  testWidgets('charts are titled by their place, the code below', (
    tester,
  ) async {
    f.api.sets = [aSet('Harbour')];
    f.api.chartList = [
      aChart('$lib/Harbour/US5PVDBB.000'),
      aChart('$lib/Harbour/US5PVDCB.000'),
    ];
    f.api.chartList = [
      for (final c in f.api.chartList)
        ChartInfoDto(
          path: c.path,
          // An ENC is named by its code.
          name: c.name.replaceAll('.000', ''),
          kind: c.kind,
          south: c.south,
          west: c.west,
          north: c.north,
          east: c.east,
          scale: c.scale,
          adjustedAreas: 0,
        ),
    ];
    final answer = Completer<void>();
    f.api.chartPlacesHold = answer.future;
    f.api.chartPlacesMap = {'$lib/Harbour/US5PVDCB.000': 'Wakefield'};
    await open(tester);
    // Codes until the places are known, in rows as tall as after.
    expect(chartRow('US5PVDCB', 'US5PVDCB'), findsOneWidget);
    expect(chartRow('US5PVDCB', coded('US5PVDCB')), findsOneWidget);
    final row = key('chart_$lib/Harbour/US5PVDCB.000');
    final height = tester.getSize(row).height;
    answer.complete();
    await tester.pumpAndSettle();
    expect(chartRow('US5PVDCB', 'Wakefield'), findsOneWidget);
    expect(chartRow('US5PVDCB', coded('US5PVDCB')), findsOneWidget);
    expect(tester.getSize(row).height, height);
    // No place near: the code is the title and is not said twice.
    expect(chartRow('US5PVDBB', 'US5PVDBB'), findsOneWidget);
    expect(chartRow('US5PVDBB', bare), findsOneWidget);
  });

  testWidgets('a chart with a title keeps it, and search matches places', (
    tester,
  ) async {
    harbour(n: 13);
    f.api.chartList = [
      const ChartInfoDto(
        path: '$lib/Harbour/K1.kap',
        name: 'The Solent',
        kind: ChartKindDto.bsb,
        south: 1,
        west: 1,
        north: 2,
        east: 2,
        scale: 12000,
        adjustedAreas: 0,
      ),
      ...f.api.chartList,
    ];
    f.api.chartPlacesMap = {
      '$lib/Harbour/K1.kap': 'Cowes',
      '$lib/Harbour/C0003': 'Ryde',
    };
    await open(tester, view: const Size(400, 3000));
    expect(find.text('The Solent'), findsOneWidget);
    expect(find.text(coded('K1')), findsOneWidget);
    await tester.enterText(key('chartSearch'), 'ryd');
    await tester.pumpAndSettle();
    expect(find.text('Ryde'), findsOneWidget);
    expect(find.text('The Solent'), findsNothing);
    await tester.enterText(key('chartSearch'), 'cowes');
    await tester.pumpAndSettle();
    expect(find.text('The Solent'), findsOneWidget);
  });

  group('chartSetsOf', () {
    test('a chart counts in the deepest folder that holds it', () {
      f.api.sets = [aSet('Harbour')];
      f.api.dirs = ['/usb', '/usb/inner/', '/empty'];
      f.api.chartList = [
        aChart('$lib/Harbour/sub/B'),
        aChart('$lib/Harbour/A'),
        aChart('/usb/C'),
        aChart('/usb/inner/D'),
        aChart('$lib/loose.kap'),
        aChart('/base', kind: ChartKindDto.basemap),
      ];
      f.api.hidden.add('/usb/inner/D');
      final sets = chartSetsOf(f.api, sets: f.api.sets, sources: const []);
      expect(sets.map((s) => s.path), [
        '$lib/Harbour',
        '/usb',
        '/usb/inner',
        '/empty',
        lib,
      ]);
      expect(sets.map((s) => s.charts.map((c) => c.name).join(',')), [
        'A,B',
        'C',
        'D',
        '',
        'loose.kap',
      ]);
      expect(sets.map((s) => s.hidden), [0, 0, 1, 0, 0]);
      expect(sets.first.isLibrary, isTrue);
      expect(sets.first.bytes, BigInt.from(48000000));
      expect(sets[1].isLibrary, isFalse);
      expect(sets[1].bytes, isNull);
    });

    test('a listed chart file is one set holding its one chart', () {
      f.api.dirs = ['/home/x/Downloads/a.mbtiles'];
      f.api.chartList = [aChart('/home/x/Downloads/a.mbtiles')];
      final sets = chartSetsOf(f.api, sets: const [], sources: const []);
      expect(sets.map((s) => s.path), ['/home/x/Downloads/a.mbtiles']);
      expect(sets.single.charts.map((c) => c.path), [
        '/home/x/Downloads/a.mbtiles',
      ]);
      expect(sets.single.isLibrary, isFalse);
    });

    test('says where a set is from', () {
      f.api.sets = [
        aSet('a', source: 'download:noaa-enc/state-ri'),
        aSet('b', source: 'content://tree/maps'),
        aSet('c', source: 'download:gone/x'),
      ];
      f.api.folderNames['$lib/a'] = 'Rhode Island';
      final sets = chartSetsOf(f.api, sets: f.api.sets, sources: const [noaa]);
      expect(sets.map((s) => s.from), [
        'Official, NOAA',
        'Your files',
        'Downloaded',
      ]);
      expect(sets.first.sourceId, 'noaa-enc');
      expect(sets.first.packId, 'state-ri');
      expect(sets.first.name, 'Rhode Island');
      expect(sets[1].sourceId, isNull);
    });

    test('a source is official, a volunteer one or for planning', () {
      SourceDto s(
        String publisher, {
        bool official = false,
        bool plan = false,
      }) {
        return SourceDto(
          id: 'x',
          name: 'x',
          publisher: publisher,
          home: '',
          format: SourceFormatDto.kap,
          official: official,
          planningOnly: plan,
          licence: '',
          licenceUrl: '',
          needsReader: false,
          packs: const [],
        );
      }

      expect(sourceLine(noaa), 'Official, NOAA');
      expect(sourceLine(s('OpenSeaMap')), 'OpenSeaMap');
      expect(sourceLine(s('SOEST', plan: true)), 'SOEST · for planning only');
    });
  });

  testWidgets('shows where it is from, its charts and their kind', (
    tester,
  ) async {
    f.api.sets = [aSet('Harbour', source: 'download:noaa-enc/state-ri')];
    f.api.sources = [noaa];
    f.api.chartList = [
      aChart('$lib/Harbour/US5PVDCD'),
      aChart('$lib/Harbour/US4RI1CE', scale: 45000),
      aChart('$lib/Harbour/world', scale: 3000000),
      aChart(
        '$lib/Harbour/cm93a',
        kind: ChartKindDto.cm93,
        scale: 4294967294,
        adjusted: 3,
      ),
      aChart('$lib/Harbour/cm93b', kind: ChartKindDto.cm93, adjusted: 1),
    ];
    await open(tester, view: const Size(800, 1600));
    expect(find.text('Official, NOAA · 48 MB'), findsOneWidget);
    expect(find.text('Harbour'), findsOneWidget);
    expect(find.text('5 charts'), findsOneWidget);
    expect(find.text('Shown on the chart'), findsNothing);
    expect(find.byType(Switch), findsNothing);
    expect(find.text('Harbour · 1:12,000'), findsOneWidget);
    expect(find.text('Approach · 1:45,000'), findsOneWidget);
    expect(find.text('Overview · 1:3,000,000'), findsOneWidget);
    expect(find.text('CM93 (not official) · 3 areas adjusted'), findsOneWidget);
    expect(find.text('CM93 (not official) · 1 area adjusted'), findsOneWidget);
    expect(key('chartSearch'), findsNothing);
    expect(key('folderPath'), findsNothing);
  });

  testWidgets('a chart with a title shows it, its code under it', (
    tester,
  ) async {
    harbour();
    ChartInfoDto kap(String file, String name) => ChartInfoDto(
      path: '$lib/Harbour/$file',
      name: name,
      kind: ChartKindDto.bsb,
      south: 0,
      west: 0,
      north: 1,
      east: 1,
      scale: 45000,
    );
    f.api.chartList = [
      kap('11001_1.kap', 'Approaches to the Sound'),
      kap('US4AA1AA.000', 'US4AA1AA'),
    ];
    await open(tester);
    expect(find.text('Approaches to the Sound'), findsOneWidget);
    expect(
      find.text('11001_1 · Approach\u00a0·\u00a01:45,000'),
      findsOneWidget,
    );
    expect(find.text('US4AA1AA'), findsOneWidget);
    expect(find.text('Approach · 1:45,000'), findsOneWidget);
  });

  testWidgets('a chart with a title is found by its code too', (tester) async {
    harbour(n: 13);
    f.api.chartList = [
      ...f.api.chartList,
      const ChartInfoDto(
        path: '$lib/Harbour/11001_1.kap',
        name: 'Approaches',
        kind: ChartKindDto.bsb,
        south: 0,
        west: 0,
        north: 1,
        east: 1,
        scale: 45000,
      ),
    ];
    await open(tester);
    await tester.enterText(key('chartSearch'), '11001');
    await tester.pumpAndSettle();
    expect(find.byType(ListTile), findsOneWidget);
    expect(find.text('Approaches'), findsOneWidget);
  });

  testWidgets('two folders of one name show the path', (tester) async {
    f.api.dirs = ['/a/maps', '/b/maps'];
    await open(tester, path: '/b/maps');
    expect(find.text('Your files'), findsOneWidget);
    expect(find.text('/b/maps'), findsOneWidget);
  });

  testWidgets('no switch: the charts are only listed', (tester) async {
    harbour();
    await open(tester);
    expect(find.byType(Switch), findsNothing);
    expect(key('chart_$lib/Harbour/C0000'), findsOneWidget);
    // Show, Rename and Remove come before the list.
    final top = tester.getTopLeft(key('chart_$lib/Harbour/C0000')).dy;
    for (final k in ['showSet', 'renameSet', 'removeSet']) {
      expect(tester.getTopLeft(key(k)).dy, lessThan(top), reason: k);
    }
  });

  testWidgets('13 charts get a search', (tester) async {
    harbour(n: 12);
    await open(tester);
    expect(key('chartSearch'), findsNothing);
    harbour(n: 13);
    chartsChanged(f.api);
    await tester.pumpAndSettle();
    await tester.enterText(key('chartSearch'), 'c0012');
    await tester.pumpAndSettle();
    expect(find.byType(ListTile), findsOneWidget);
    await tester.enterText(key('chartSearch'), 'nowhere');
    await tester.pumpAndSettle();
    expect(find.byType(ListTile), findsNothing);
    expect(find.text('No chart by that name.'), findsOneWidget);
  });

  testWidgets('5,000 charts build only what is on screen', (tester) async {
    harbour(n: 5000);
    await open(tester);
    expect(find.byType(ListTile).evaluate().length, lessThan(30));
    // The buttons are not under 5,000 rows.
    expect(key('removeSet'), findsOneWidget);
    await tester.enterText(key('chartSearch'), 'C4999');
    await tester.pumpAndSettle();
    expect(find.byType(ListTile), findsOneWidget);
  });

  testWidgets('Show moves the chart to the box of the set', (tester) async {
    f.api.sets = [aSet('Harbour')];
    f.api.chartList = [
      aChart('$lib/Harbour/A'),
      aChart('$lib/Harbour/B', west: 20),
    ];
    await open(tester);
    await tapKey(tester, 'showSet');
    final box = f.shownAreas.single;
    expect((box.westDeg, box.eastDeg), (10, 21));
    expect(f.shownFolders, ['$lib/Harbour']);
  });

  testWidgets('no Show without a chart or a way to show', (tester) async {
    f.api.sets = [aSet('Harbour')];
    await open(tester);
    expect(key('showSet'), findsNothing);
    harbour();
    await open(tester, show: false);
    expect(key('showSet'), findsNothing);
  });

  testWidgets('Rename, and a blank name goes back', (tester) async {
    harbour();
    await open(tester);
    Future<void> rename(String name) async {
      await tapKey(tester, 'renameSet');
      await tester.enterText(key('folderNameField'), name);
      await tapKey(tester, 'folderNameSave');
    }

    await rename('Bay');
    expect(f.api.chartFolderName('$lib/Harbour'), 'Bay');
    expect(find.text('Bay'), findsOneWidget);
    await rename('');
    expect(find.text('Harbour'), findsOneWidget);
  });

  testWidgets('a refused rename says why', (tester) async {
    harbour();
    await open(tester);
    f.api.failFolder = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'disk full',
    );
    await tapKey(tester, 'renameSet');
    await tapKey(tester, 'folderNameSave');
    expect(find.text('disk full'), findsOneWidget);
  });

  for (final (source, words) in [
    (
      null,
      'Removes 2 charts and frees 48 MB. The files in this folder are '
          'deleted.',
    ),
    (
      'content://tree/maps',
      'Removes 2 charts and frees 48 MB. Your originals stay.',
    ),
    ('download:noaa-enc/state-ri', 'Frees 48 MB. You can download it again.'),
  ]) {
    testWidgets('Remove of a set deletes the copy: $source', (tester) async {
      harbour(source: source);
      await open(tester);
      await tapKey(tester, 'removeSet');
      expect(find.text('Remove Harbour?'), findsOneWidget);
      expect(find.text(words), findsOneWidget);
      await tapKey(tester, 'cancelButton');
      expect(f.api.sets, hasLength(1));
      // The engine's charts go with the set.
      await tapKey(tester, 'removeSet');
      f.api.chartList = [];
      await tapKey(tester, 'confirmDeleteButton');
      expect(f.api.sets, isEmpty);
      expect(f.api.setChartDirsCalls, isEmpty);
      expect(find.text('home'), findsOneWidget);
    });
  }

  testWidgets('Remove of a listed folder only leaves the list', (tester) async {
    f.api.dirs = ['/usb/maps', '/other'];
    f.api.chartList = [aChart('/usb/maps/A')];
    await open(tester, path: '/usb/maps/', android: true);
    await tapKey(tester, 'removeSet');
    expect(
      find.text('Removes 1 chart from Dhruva. The files stay where they are.'),
      findsOneWidget,
    );
    f.api.chartList = [];
    await tapKey(tester, 'confirmDeleteButton');
    expect(f.api.setChartDirsCalls, [
      ['/other'],
    ]);
    // Android: the Charts folders were told before the scan.
    expect(
      f.api.calls.indexOf('setLibraryDirs'),
      lessThan(f.api.calls.indexOf('setChartDirs')),
    );
    expect(find.text('home'), findsOneWidget);
  });

  testWidgets('a failed Remove says why and stays', (tester) async {
    f.api.dirs = ['/usb/maps'];
    f.api.failSetChartDirs = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'disk full',
    );
    await open(tester, path: '/usb/maps');
    await tapKey(tester, 'removeSet');
    await tapKey(tester, 'confirmDeleteButton');
    expect(find.text('disk full'), findsOneWidget);
    expect(key('chartFolderPage'), findsOneWidget);
  });

  testWidgets('files loose in the Charts folder have no Remove', (
    tester,
  ) async {
    f.api.chartList = [aChart('$lib/loose.kap')];
    await open(tester, path: lib);
    expect(key('renameSet'), findsOneWidget);
    expect(key('removeSet'), findsNothing);
  });

  testWidgets('closes when its folder goes, a dialog over it or not', (
    tester,
  ) async {
    harbour();
    await open(tester);
    await tapKey(tester, 'renameSet');
    f.api.sets = [];
    f.api.chartList = [];
    chartsChanged(f.api);
    await tester.pumpAndSettle();
    expect(key('chartFolderPage'), findsNothing);
    expect(key('folderNameField'), findsOneWidget);
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(find.text('home'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('Import again opens the check, for own imports on Android', (
    tester,
  ) async {
    harbour(source: 'content://tree/maps');
    await open(tester, android: true);
    await tester.ensureVisible(key('importAgain'));
    await tester.tap(key('importAgain'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    final check = tester.widget<ChartImportCheckScreen>(
      find.byType(ChartImportCheckScreen),
    );
    expect((check.request as UpdateSet).set.path, '$lib/Harbour');
  });

  testWidgets('the end of Import again opens Problem files', (tester) async {
    harbour(source: 'content://tree/maps');
    f.importPlatform.listing = const [
      PickedFile(
        relPath: 'broken.kap',
        docUri: 'doc://b',
        size: 1,
        modifiedMs: 1,
      ),
    ];
    f.api.nextPlan = ImportPlanDto(
      id: 'imp1',
      dest: '/data/Charts/Harbour',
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
    f.api.report = const ImportReportDto(
      charts: 0,
      unreadable: 1,
      firstUnreadable: 'broken.kap',
      cancelled: 0,
    );
    await open(tester, android: true);
    await tapKey(tester, 'importAgain');
    await tapKey(tester, 'importButton');
    f.api.emitImportEnded('imp1', done: true);
    await tester.pumpAndSettle();
    await tapKey(tester, 'importProblemsButton');
    expect(find.byType(ProblemFilesPage), findsOneWidget);
    await tester.tap(key('backButton').last);
    await tester.pumpAndSettle();
    expect(find.byType(ProblemFilesPage), findsNothing);
    expect(find.text('broken.kap can’t be read.'), findsOneWidget);
  });

  testWidgets('the end of Import again opens Problem files', (tester) async {
    harbour(source: 'content://tree/maps');
    f.importPlatform.listing = const [
      PickedFile(
        relPath: 'broken.kap',
        docUri: 'doc://b',
        size: 1,
        modifiedMs: 1,
      ),
    ];
    f.api.nextPlan = ImportPlanDto(
      id: 'imp1',
      dest: '/data/Charts/Harbour',
      files: const [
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
      update: true,
    );
    f.api.report = const ImportReportDto(
      charts: 0,
      unreadable: 1,
      firstUnreadable: 'broken.kap',
      cancelled: 0,
    );
    await open(tester, android: true);
    await tapKey(tester, 'importAgain');
    await tapKey(tester, 'importButton');
    f.api.emitImportEnded('imp1', done: true);
    await tester.pumpAndSettle();
    await tapKey(tester, 'importProblemsButton');
    expect(find.byType(ProblemFilesPage), findsOneWidget);
    await tester.tap(key('backButton').last);
    await tester.pumpAndSettle();
    expect(find.byType(ProblemFilesPage), findsNothing);
    expect(find.text('broken.kap can’t be read.'), findsOneWidget);
  });

  for (final (name, android, source) in [
    ('on Linux', false, 'content://tree/maps'),
    ('for a download', true, 'download:noaa-enc/state-ri'),
    ('without a record', true, null),
  ]) {
    testWidgets('no Import again $name', (tester) async {
      harbour(source: source);
      await open(tester, android: android);
      expect(key('importAgain'), findsNothing);
    });
  }

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      for (final mode in ColourModeDto.values) {
        final floor = density == UiDensity.comfortable ? 48.0 : 40.0;
        testWidgets(
          'large text on a phone: ${density.name} ${mode.name} linux=$linux',
          (tester) async {
            debugDefaultTargetPlatformOverride = linux
                ? TargetPlatform.linux
                : TargetPlatform.android;
            f.api.sets = [aSet('Harbour', source: 'content://tree/maps')];
            f.api.chartList = [
              aChart(
                '$lib/Harbour/a_very_long_chart_name_that_will_not_fit_a_row',
                kind: ChartKindDto.cm93,
                adjusted: 12,
              ),
            ];
            await open(
              tester,
              android: true,
              density: density,
              mode: mode,
              textScale: 2,
            );
            expect(tester.takeException(), isNull);
            final list = find.byType(Scrollable).first;
            for (final k in [
              'showSet',
              'importAgain',
              'renameSet',
              'removeSet',
            ]) {
              await tester.scrollUntilVisible(key(k), 100, scrollable: list);
              final size = tester.getSize(key(k));
              expect(size.height, greaterThanOrEqualTo(floor), reason: k);
              expect(size.width, greaterThanOrEqualTo(floor), reason: k);
            }
            await tapKey(tester, 'removeSet');
            expect(tester.takeException(), isNull);
            await tapKey(tester, 'cancelButton');
            await tapKey(tester, 'renameSet');
            expect(tester.takeException(), isNull);
            debugDefaultTargetPlatformOverride = null;
          },
        );
      }
    }
  }
}
