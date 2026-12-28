// SPDX-License-Identifier: GPL-3.0-or-later

// Downloads list, result and updates (mocks D, D2, E, F) and the Settings
// row of a downloaded set. Compact and Comfortable, Day, Dusk and Night,
// and as Linux.

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/downloads/download_result.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/downloads/downloads_list.dart';
import 'package:dhruva/downloads/get_charts_screen.dart';
import 'package:dhruva/downloads/updates_list.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/chart_import_controller.dart';
import 'package:dhruva/settings/settings_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/download_fixtures.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_chart_import_platform.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_network_state.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'helpers/folder_menu.dart';
import 'helpers/open_settings_row.dart';

DownloadJobDto job(
  String id,
  JobPhaseDto phase, {
  String name = 'OpenSeaMap Baltic',
  String sourceId = 'osm-kap',
  String packId = 'baltic-kap',
  num done = 342,
  num total = 815,
  PauseWhyDto? why,
  String? failed,
  bool isUpdate = false,
  bool? onlyUnpackLeft,
  DoneCountsDto? counts,
  NoRoomDto? noRoom,
  bool waitingForScan = false,
}) => DownloadJobDto(
  id: id,
  sourceId: sourceId,
  packId: packId,
  name: name,
  phase: phase,
  pauseWhy: why,
  failedWhy: failed,
  doneBytes: mb(done),
  totalBytes: mb(total),
  counts: counts,
  noRoom: noRoom,
  isUpdate: isUpdate,
  // As the engine says it for a whole, checked archive.
  onlyUnpackLeft: onlyUnpackLeft ?? (total > 0 && done >= total),
  keptAfterCancel: false,
  waitingForScan: waitingForScan,
);

DoneCountsDto counts({
  int added = 300,
  int skipped = 0,
  List<String> unreadable = const ['L16-8-16_16.kap: bad header'],
  num bytes = 1600,
}) => DoneCountsDto(
  added: BigInt.from(added),
  skipped: BigInt.from(skipped),
  unreadable: BigInt.from(unreadable.length),
  unreadableFiles: unreadable,
  bytes: mb(bytes),
);

InstalledPackDto installed(
  String packId, {
  String sourceId = 'osm-kap',
  String folder = '/charts/OpenSeaMap Baltic',
  String? edition = '2026-05-25',
  String attribution = '© OpenStreetMap contributors, © OpenSeaMap',
}) => InstalledPackDto(
  folder: folder,
  sourceId: sourceId,
  packId: packId,
  edition: edition,
  attribution: attribution,
  licence: 'CC BY-SA 2.0 · ODbL',
);

const credit = '© OpenStreetMap contributors, © OpenSeaMap';

/// The two size variants: Comfortable on Android, Compact on Linux.
const variants = [(UiDensity.comfortable, false), (UiDensity.compact, true)];

void main() {
  late FakeEngineApi api;
  late DownloadsController controller;
  late FakeNetworkState network;
  late DateTime now;

  setUp(() {
    api = FakeEngineApi()..sources = fixtureSources();
    now = DateTime(2026, 12, 24, 10);
    controller = DownloadsController(api: api, now: () => now);
    network = FakeNetworkState();
  });
  tearDown(() async {
    debugDefaultTargetPlatformOverride = null;
    controller.dispose();
    await network.close();
    await api.close();
  });

  void sizeView(WidgetTester tester, Size size) {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
  }

  Future<void> pumpList(
    WidgetTester tester, {
    required ColourModeDto mode,
    required UiDensity density,
    required bool linux,
    void Function(PackBoxDto)? onShow,
  }) async {
    linuxIf(linux);
    sizeView(tester, const Size(500, 2000));
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: GetChartsScreen(
          api: api,
          controller: controller,
          network: network,
          mode: ValueNotifier(mode),
          centre: const LatLng(60, 20),
          onShowOnChart: onShow,
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> pumpUpdates(
    WidgetTester tester, {
    required ColourModeDto mode,
    required UiDensity density,
    required bool linux,
  }) async {
    linuxIf(linux);
    sizeView(tester, const Size(500, 1400));
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: UpdatesScreen(api: api, controller: controller, network: network),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> settle(WidgetTester tester) async {
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
  }

  /// Let a dialog open or close; a moving progress bar never settles.
  Future<void> settleDialog(WidgetTester tester) async {
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
  }

  /// Every tappable widget is at least the floor of [density].
  void expectTapFloor(WidgetTester tester, UiDensity density) {
    final floor = DhruvaSizes.forDensity(density).tapFloor;
    final tappable = find.byWidgetPredicate(
      (w) =>
          w is FilledButton ||
          w is OutlinedButton ||
          w is TextButton ||
          (w is InkWell && w.onTap != null),
    );
    expect(tappable, findsWidgets);
    for (final e in tappable.evaluate()) {
      final size = tester.getSize(find.byWidget(e.widget));
      expect(size.height, greaterThanOrEqualTo(floor), reason: '${e.widget}');
      expect(size.width, greaterThanOrEqualTo(floor), reason: '${e.widget}');
    }
  }

  test('charts_box_covers_the_pack_folder', () {
    ChartInfoDto c(String path, double w, double s, double e, double n) =>
        ChartInfoDto(
          path: path,
          name: path,
          kind: ChartKindDto.enc,
          west: w,
          south: s,
          east: e,
          north: n,
          scale: 50000,
        );
    final charts = [
      c('/c/NOAA California/a.000', -124, 33, -120, 36),
      c('/c/NOAA California/b/b.000', -122, 35, -117, 41),
      // Same start, other folder: not in the pack.
      c('/c/NOAA California North/x.000', -130, 45, -128, 48),
    ];
    final b = chartsBox(charts, '/c/NOAA California')!;
    expect(
      (b.westDeg, b.southDeg, b.eastDeg, b.northDeg),
      (-124.0, 33.0, -117.0, 41.0),
    );
    expect(chartsBox(charts, '/c/Elsewhere'), isNull);
  });

  test('no_room_line_is_the_shortfall', () {
    NoRoomDto r(num need, num free) =>
        NoRoomDto(needBytes: mb(need), freeBytes: mb(free));
    expect(
      noRoomLine(r(2010, 1800)),
      'Needs 210 MB more. The download is kept.',
    );
    expect(
      noRoomLine(r(5300, 1200)),
      'Needs 4.1 GB more. The download is kept.',
    );
    // Under 1 MB short still says 1 MB.
    expect(noRoomLine(r(100.2, 100)), 'Needs 1 MB more. The download is kept.');
    // No figure (an older record), or room now: no number.
    expect(noRoomLine(null), 'The download is kept.');
    expect(noRoomLine(r(10, 20)), 'The download is kept.');
  });

  for (final mode in ColourModeDto.values) {
    for (final (density, linux) in variants) {
      final where = '${mode.name}_${density.name}';

      testWidgets('progress_and_pause_resume_$where', (tester) async {
        api.jobs = [
          job('a', JobPhaseDto.downloading, done: 100),
          job(
            'q',
            JobPhaseDto.queued,
            name: 'OpenSeaMap Gulf of Biscay',
            done: 0,
            total: 400,
          ),
        ];
        await pumpList(tester, mode: mode, density: density, linux: linux);
        expect(find.text('OpenSeaMap Baltic · downloading'), findsOneWidget);
        // No speed until two progress reports came.
        expect(find.text('100 of 815 MB'), findsOneWidget);
        now = now.add(const Duration(seconds: 10));
        api.emitDownload(job('a', JobPhaseDto.downloading, done: 141));
        await settle(tester);
        expect(find.text('141 of 815 MB · 4.1 MB/s'), findsOneWidget);
        // 674 MB left at 4.1 MB/s: about 164 s.
        expect(find.text('About 3 min left'), findsOneWidget);
        expect(
          find.text('Waiting · starts after OpenSeaMap Baltic'),
          findsOneWidget,
        );
        expect(find.byKey(const Key('cancelq')), findsOneWidget);
        expect(find.text('Remove'), findsOneWidget);
        await tester.tap(find.byKey(const Key('pausea')));
        await settle(tester);
        expect(api.downloadCalls, contains('pauseDownload a'));
        api.emitDownload(
          job('a', JobPhaseDto.paused, done: 141, why: PauseWhyDto.user),
        );
        await settle(tester);
        expect(find.text('OpenSeaMap Baltic · paused'), findsOneWidget);
        expect(find.text('141 of 815 MB · Paused'), findsOneWidget);
        await tester.tap(find.byKey(const Key('resumea')));
        await settle(tester);
        expect(api.downloadCalls, contains('resumeDownload a metered=false'));
        expectTapFloor(tester, density);
      });

      testWidgets('cancel_asks_first_$where', (tester) async {
        api.jobs = [
          job('d', JobPhaseDto.downloading),
          job('u', JobPhaseDto.unpacking),
          job('c', JobPhaseDto.committing),
        ];
        await pumpList(tester, mode: mode, density: density, linux: linux);
        for (final id in ['d', 'u']) {
          await tester.tap(find.byKey(Key('cancel$id')));
          await settleDialog(tester);
          expect(find.text('Discard the download?'), findsOneWidget);
          await tester.tap(find.byKey(const Key('keepButton')));
          await settleDialog(tester);
          expect(api.downloadCalls, isNot(contains('cancelDownload $id')));
          await tester.tap(find.byKey(Key('cancel$id')));
          await settleDialog(tester);
          await tester.tap(find.byKey(const Key('discardConfirmButton')));
          await settleDialog(tester);
          expect(api.downloadCalls, contains('cancelDownload $id'));
          expect(find.byKey(Key('job_$id')), findsNothing);
        }
        // Checking (the move into place) cannot be cancelled.
        expect(find.text('OpenSeaMap Baltic · checking'), findsOneWidget);
        expect(find.byKey(const Key('cancelc')), findsNothing);
      });

      testWidgets('paused_reasons_shown_$where', (tester) async {
        api.jobs = [
          for (final w in PauseWhyDto.values)
            job(w.name, JobPhaseDto.paused, done: 95, total: 316, why: w),
        ];
        await pumpList(tester, mode: mode, density: density, linux: linux);
        for (final line in [
          '95 of 316 MB · Connection lost',
          '95 of 316 MB · Waiting for Wi-Fi',
          '95 of 316 MB · Paused after restart',
          '95 of 316 MB · This pack changed on the server. Starting again.',
          '95 of 316 MB · Paused by Android after 6 hours. Tap Resume.',
        ]) {
          await tester.scrollUntilVisible(
            find.text(line),
            200,
            scrollable: find.byType(Scrollable).last,
          );
          expect(find.text(line), findsOneWidget);
        }
        await tester.scrollUntilVisible(
          find.text('OpenSeaMap Baltic · not enough space'),
          200,
          scrollable: find.byType(Scrollable).last,
        );
        expect(find.text('The download is kept.'), findsOneWidget);
      });

      testWidgets('no_room_says_how_much_$where', (tester) async {
        api.jobs = [
          job(
            'z',
            JobPhaseDto.paused,
            name: 'OpenSeaMap Saimaa',
            done: 316,
            total: 316,
            why: PauseWhyDto.noRoom,
            noRoom: NoRoomDto(needBytes: mb(2010), freeBytes: mb(1800)),
          ),
        ];
        await pumpList(tester, mode: mode, density: density, linux: linux);
        expect(find.text('OpenSeaMap Saimaa · not enough space'), findsOne);
        // What to free: the need less the free space (mock D2).
        final line = find.text('Needs 210 MB more. The download is kept.');
        expect(line, findsOneWidget);
        // Sized as the other rows' lines.
        final style = tester.widget<Text>(line).style;
        expect(style, Theme.of(tester.element(line)).textTheme.bodyMedium);
        expect(find.text('Unpack again'), findsOneWidget);
        expectTapFloor(tester, density);
        if (mode == ColourModeDto.night) {
          expectNoWhite(tester, find.byKey(const Key('job_z')));
        }
      });

      testWidgets('failed_names_file_$where', (tester) async {
        api.jobs = [
          // A damaged archive is deleted: nothing kept, download again.
          job(
            'x',
            JobPhaseDto.failed,
            name: 'OpenSeaMap Adria',
            done: 0,
            total: 358,
            failed: 'Download damaged: L12-8-8_12.kap',
          ),
          // The archive is whole and kept: unpack again.
          job(
            'y',
            JobPhaseDto.failed,
            name: 'OpenSeaMap Saimaa',
            done: 316,
            total: 316,
            failed: 'Could not unpack: disk error',
          ),
          job(
            'z',
            JobPhaseDto.paused,
            done: 316,
            total: 316,
            why: PauseWhyDto.noRoom,
          ),
        ];
        await pumpList(tester, mode: mode, density: density, linux: linux);
        expect(find.text('OpenSeaMap Adria · failed'), findsOneWidget);
        expect(find.text('Download damaged: L12-8-8_12.kap'), findsOneWidget);
        expect(find.text('Download again'), findsOneWidget);
        expect(find.text('Dismiss'), findsOneWidget);
        expect(find.text('Unpack again'), findsNWidgets(2));
        expect(find.byKey(const Key('cancely')), findsOneWidget);
        // Nothing on disk: dismiss needs no question.
        await tester.tap(find.byKey(const Key('cancelx')));
        await tester.pumpAndSettle();
        expect(find.text('Discard the download?'), findsNothing);
        expect(api.downloadCalls, contains('cancelDownload x'));
        await tester.tap(find.byKey(const Key('resumey')));
        await settle(tester);
        expect(api.downloadCalls, contains('resumeDownload y metered=false'));
        // The kept archive: Discard asks.
        await tester.tap(find.byKey(const Key('cancely')));
        await tester.pumpAndSettle();
        expect(find.text('Discard the download?'), findsOneWidget);
        await tester.tap(find.byKey(const Key('keepButton')));
        await tester.pumpAndSettle();
      });

      testWidgets('done_shows_counts_$where', (tester) async {
        PackBoxDto? shown;
        api.jobs = [job('d', JobPhaseDto.done, counts: counts())];
        await pumpList(
          tester,
          mode: mode,
          density: density,
          linux: linux,
          onShow: (b) => shown = b,
        );
        expect(find.text('OpenSeaMap Baltic · done'), findsOneWidget);
        expect(find.text('300 charts added'), findsOneWidget);
        // The pack's row says so too.
        expect(
          find.byKey(const Key('rowStatus_OpenSeaMap|baltic')),
          findsOneWidget,
        );
        await tester.tap(find.byKey(const Key('detailsd')));
        await tester.pumpAndSettle();
        expect(find.byType(DownloadResultScreen), findsOneWidget);
        expect(find.text('OpenSeaMap Baltic: 300 charts added'), findsOne);
        expect(find.text('1.6 GB'), findsOneWidget);
        expect(find.text('Skipped (not chart files)'), findsOneWidget);
        expect(find.text('0'), findsOneWidget);
        expect(find.text('Could not be read'), findsOneWidget);
        expect(find.text('1'), findsOneWidget);
        expect(find.text('L16-8-16_16.kap: bad header'), findsOneWidget);
        expect(find.text('Skipped; every other chart loads.'), findsOne);
        expect(find.text(credit), findsOneWidget);
        expectTapFloor(tester, density);
        if (mode == ColourModeDto.night) {
          expectNoWhite(tester, find.byType(DownloadResultScreen));
        }
        await tester.tap(find.byKey(const Key('showOnChartButton')));
        await tester.pumpAndSettle();
        expect(shown, box(10, 53, 30, 66));
        expect(find.byType(DownloadResultScreen), findsNothing);
      });

      testWidgets('download_again_over_the_other_form_asks_$where', (
        tester,
      ) async {
        // #99: the other form of the region is in its folder now.
        api.jobs = [
          job(
            'x',
            JobPhaseDto.failed,
            done: 0,
            failed: 'The server answered 500.',
          ),
        ];
        api.replaceNeeded = 'OpenSeaMap Baltic';
        await pumpList(tester, mode: mode, density: density, linux: linux);
        await tester.tap(find.byKey(const Key('resumex')));
        await tester.pumpAndSettle();
        expect(find.text('Replace OpenSeaMap Baltic?'), findsOneWidget);
        if (mode == ColourModeDto.night) {
          expectNoWhite(tester, find.byType(AlertDialog));
        }
        await tester.tap(find.byKey(const Key('confirmDeleteButton')));
        await settle(tester);
        expect(api.downloadCalls.where((c) => c.startsWith('resume')), [
          'resumeDownload x metered=false',
          'resumeDownload x metered=false replace',
        ]);
      });

      testWidgets('resumed_job_waits_for_the_chart_scan_$where', (
        tester,
      ) async {
        // #105: held for the first chart scan, not "in line".
        api.jobs = [
          job('r', JobPhaseDto.queued, done: 100, waitingForScan: true),
          job(
            'q',
            JobPhaseDto.queued,
            name: 'OpenSeaMap Gulf of Biscay',
            done: 0,
            total: 400,
          ),
        ];
        await pumpList(tester, mode: mode, density: density, linux: linux);
        await settle(tester);
        expect(find.text('Waiting for the chart scan'), findsOneWidget);
        expect(find.byKey(const Key('cancelr')), findsOneWidget);
        expectTapFloor(tester, density);
        if (mode == ColourModeDto.night) {
          expectNoWhite(tester, find.byType(GetChartsScreen));
        }
      });

      testWidgets('paused_server_stopped_responding_$where', (tester) async {
        // Not "Connection lost": the server stopped answering (#100).
        api.jobs = [job('n', JobPhaseDto.paused, why: PauseWhyDto.noAnswer)];
        await pumpList(tester, mode: mode, density: density, linux: linux);
        await settle(tester);
        expect(
          find.text(
            '342 of 815 MB · The server stopped responding. Tap Resume.',
          ),
          findsOneWidget,
        );
        expect(find.textContaining('Connection lost'), findsNothing);
        expect(find.byKey(const Key('resumen')), findsOneWidget);
        expectTapFloor(tester, density);
        if (mode == ColourModeDto.night) {
          expectNoWhite(tester, find.byType(GetChartsScreen));
        }
      });

      testWidgets('updates_server_stopped_responding_$where', (tester) async {
        api.installed = [installed('baltic-kap')];
        api.downloadErrors['checkUpdates'] = const BridgeError(
          kind: BridgeErrorKind.noAnswer,
          message: 'The server stopped responding. Try again.',
        );
        await pumpUpdates(tester, mode: mode, density: density, linux: linux);
        await tester.tap(find.byKey(const Key('checkUpdatesButton')));
        await settle(tester);
        expect(
          find.text('The server stopped responding. Try again.'),
          findsOneWidget,
        );
        expect(find.textContaining('No internet'), findsNothing);
        // One pack's answer says the same.
        api.downloadErrors.clear();
        api.updates = [
          PackUpdateDto(
            pack: api.installed[0],
            newer: false,
            length: BigInt.zero,
            error: 'The server stopped responding. Try again.',
          ),
        ];
        await tester.tap(find.byKey(const Key('checkUpdatesButton')));
        await settle(tester);
        expect(
          find.text('The server stopped responding. Try again.'),
          findsOneWidget,
        );
      });

      testWidgets('paused_update_waits_for_wifi_$where', (tester) async {
        network.set(true);
        api.jobs = [
          job(
            'u',
            JobPhaseDto.paused,
            why: PauseWhyDto.noInternet,
            isUpdate: true,
          ),
          job(
            'f',
            JobPhaseDto.paused,
            why: PauseWhyDto.noInternet,
            name: 'Adria',
          ),
        ];
        await pumpList(tester, mode: mode, density: density, linux: linux);
        await settle(tester);
        // An update never uses mobile data: it waits, and Resume is off.
        expect(find.text('342 of 815 MB · Waiting for Wi-Fi'), findsOneWidget);
        expect(find.text(waitingForWifiLine), findsOneWidget);
        expect(waitingForWifiLine, 'Tap Resume when you are on Wi-Fi.');
        final resume = find.byKey(const Key('resumeu'));
        expect(resume, findsOneWidget);
        await tester.tap(resume, warnIfMissed: false);
        await settleDialog(tester);
        expect(find.byType(AlertDialog), findsNothing);
        expect(api.downloadCalls.where((c) => c.startsWith('resume')), isEmpty);
        // A first download still offers mobile data.
        await tester.tap(find.byKey(const Key('resumef')));
        await settleDialog(tester);
        expect(find.byType(AlertDialog), findsOneWidget);
        expectTapFloor(tester, density);
      });

      testWidgets('resume_needs_network_when_engine_says_$where', (
        tester,
      ) async {
        network.set(true);
        api.jobs = [
          // All bytes are here, but the engine must check the pack again
          // first (it changed on the server): Resume uses the network.
          job(
            'c',
            JobPhaseDto.paused,
            why: PauseWhyDto.changed,
            done: 815,
            total: 815,
            isUpdate: true,
            onlyUnpackLeft: false,
          ),
        ];
        await pumpList(tester, mode: mode, density: density, linux: linux);
        await settle(tester);
        expect(find.text('Resume'), findsOneWidget);
        expect(find.text('Unpack again'), findsNothing);
        final resume = find.byKey(const Key('resumec'));
        await tester.tap(resume, warnIfMissed: false);
        await settleDialog(tester);
        expect(api.downloadCalls.where((c) => c.startsWith('resume')), isEmpty);
        expect(find.text('815 of 815 MB · Waiting for Wi-Fi'), findsOneWidget);
        expectTapFloor(tester, density);
      });

      testWidgets('result_area_and_credit_from_installed_$where', (
        tester,
      ) async {
        PackBoxDto? shown;
        api.sources = [
          for (final s in fixtureSources())
            s.id != 'noaa-enc'
                ? s
                : source(
                    'noaa-enc',
                    'NOAA ENC',
                    SourceFormatDto.s57,
                    [pack('california', 'California', size: 50)],
                    publisher: 'NOAA',
                    licence: 'Public domain',
                  ),
        ];
        api.installed = [
          installed(
            'california',
            sourceId: 'noaa-enc',
            folder: '/c/NOAA California',
            attribution: 'NOAA Office of Coast Survey',
          ),
        ];
        api.chartList = [
          ChartInfoDto(
            path: '/c/NOAA California/a.000',
            name: 'a',
            kind: ChartKindDto.enc,
            west: -124,
            south: 33,
            east: -117,
            north: 41,
            scale: 50000,
          ),
        ];
        api.jobs = [
          job(
            'd',
            JobPhaseDto.done,
            name: 'NOAA California',
            sourceId: 'noaa-enc',
            packId: 'california',
            counts: counts(),
          ),
        ];
        await pumpList(
          tester,
          mode: mode,
          density: density,
          linux: linux,
          onShow: (b) => shown = b,
        );
        await tester.tap(find.byKey(const Key('detailsd')));
        await tester.pumpAndSettle();
        expect(find.byType(DownloadResultScreen), findsOneWidget);
        expect(find.textContaining('NOAA Office of Coast Survey'), findsOne);
        // No area in the list: the installed charts' box.
        await tester.tap(find.byKey(const Key('showOnChartButton')));
        await tester.pumpAndSettle();
        expect(shown, box(-124, 33, -117, 41));
      });

      testWidgets('updates_wifi_only_$where', (tester) async {
        api.installed = [
          installed(
            'north-sea-kap',
            folder: '/c/OpenSeaMap North Sea',
            edition: '2026-01-02',
          ),
          installed('baltic-kap'),
          installed('gone', sourceId: 'old', folder: '/c/Old', edition: null),
          // The server's file changed but the list has the same edition.
          installed(
            'adria-kap',
            folder: '/c/OpenSeaMap Adria',
            edition: '2026-05-11',
          ),
        ];
        api.updates = [
          PackUpdateDto(pack: api.installed[0], newer: true, length: mb(829)),
          PackUpdateDto(pack: api.installed[1], newer: false, length: mb(815)),
          PackUpdateDto(
            pack: api.installed[2],
            newer: false,
            length: BigInt.zero,
            error: 'Not listed',
          ),
          PackUpdateDto(pack: api.installed[3], newer: true, length: mb(358)),
        ];
        network = FakeNetworkState(true);
        await pumpUpdates(tester, mode: mode, density: density, linux: linux);
        // Nothing is asked of the server until the tap.
        expect(api.downloadCalls, isNot(contains('checkUpdates')));
        await tester.tap(find.byKey(const Key('checkUpdatesButton')));
        await settle(tester);
        expect(api.downloadCalls, contains('checkUpdates'));
        expect(find.text('Checked just now · 4 downloaded packs'), findsOne);
        expect(
          find.text('Yours: 2026-05-11 · newer on server · 358 MB'),
          findsOneWidget,
        );
        expect(
          find.text('Yours: 2026-01-02 · server: 2026-03-02 · 829 MB'),
          findsOneWidget,
        );
        expect(find.text('Up to date · 2026-05-25'), findsOneWidget);
        expect(find.text('Not listed'), findsOneWidget);
        final button = tester.widget<FilledButton>(
          find.byKey(const Key('update_north-sea-kap')),
        );
        expect(button.onPressed, isNull);
        expect(find.text('Update on Wi-Fi'), findsNWidgets(2));
        expect(
          find.textContaining('Updates download on Wi-Fi only.'),
          findsOneWidget,
        );
        expectTapFloor(tester, density);
        if (mode == ColourModeDto.night) {
          expectNoWhite(tester, find.byType(UpdatesScreen));
        }
        // On Wi-Fi the button starts the update.
        network.set(false);
        await settle(tester);
        expect(find.text('Update · 829 MB'), findsOneWidget);
        await tester.tap(find.byKey(const Key('update_north-sea-kap')));
        await settle(tester);
        expect(
          api.downloadCalls,
          contains('downloadPack osm-kap north-sea-kap metered=false'),
        );
      });

      testWidgets('update_off_until_network_answers_$where', (tester) async {
        api.installed = [
          installed(
            'north-sea-kap',
            folder: '/c/OpenSeaMap North Sea',
            edition: '2026-01-02',
          ),
        ];
        api.updates = [
          PackUpdateDto(pack: api.installed[0], newer: true, length: mb(829)),
        ];
        network.hold();
        await pumpUpdates(tester, mode: mode, density: density, linux: linux);
        await tester.tap(find.byKey(const Key('checkUpdatesButton')));
        await settle(tester);
        // Not yet known whether this is mobile data: no Update yet.
        final key = find.byKey(const Key('update_north-sea-kap'));
        expect(tester.widget<FilledButton>(key).onPressed, isNull);
        await tester.tap(key, warnIfMissed: false);
        await settle(tester);
        expect(
          api.downloadCalls.where((c) => c.startsWith('downloadPack')),
          isEmpty,
        );
        expectTapFloor(tester, density);
        network.release(false);
        await settle(tester);
        expect(tester.widget<FilledButton>(key).onPressed, isNotNull);
        expect(find.text('Update · 829 MB'), findsOneWidget);
      });

      testWidgets('updates_check_can_be_cancelled_$where', (tester) async {
        api.installed = [installed('baltic-kap')];
        api.updates = [
          PackUpdateDto(pack: api.installed[0], newer: true, length: mb(815)),
        ];
        api.holdCheckUpdates();
        await pumpUpdates(tester, mode: mode, density: density, linux: linux);
        await tester.tap(find.byKey(const Key('checkUpdatesButton')));
        await settle(tester);
        expect(find.byKey(const Key('checkingUpdates')), findsOneWidget);
        expect(
          tester
              .widget<FilledButton>(find.byKey(const Key('checkUpdatesButton')))
              .onPressed,
          isNull,
        );
        await tester.tap(find.byKey(const Key('cancelCheckButton')));
        await settle(tester);
        expect(find.byKey(const Key('checkingUpdates')), findsNothing);
        // The engine's call runs on: Check waits for it (a second call
        // would only be refused as busy).
        final check = find.byKey(const Key('checkUpdatesButton'));
        expect(tester.widget<FilledButton>(check).onPressed, isNull);
        api.releaseCheckUpdates();
        await settle(tester);
        // The late answer is dropped, and Check is back.
        expect(find.byKey(const Key('update_baltic-kap')), findsNothing);
        expect(tester.widget<FilledButton>(check).onPressed, isNotNull);
        expect(
          api.downloadCalls.where((c) => c == 'checkUpdates'),
          hasLength(1),
        );
      });

      if (mode == ColourModeDto.night) {
        testWidgets('night_has_no_white_$where', (tester) async {
          api.jobs = [
            job('a', JobPhaseDto.downloading),
            job('q', JobPhaseDto.queued),
            job('u', JobPhaseDto.unpacking),
            job('p', JobPhaseDto.paused, why: PauseWhyDto.noRoom),
            job('f', JobPhaseDto.failed, done: 0, failed: 'Check failed.'),
            job('d', JobPhaseDto.done, counts: counts()),
          ];
          await pumpList(tester, mode: mode, density: density, linux: linux);
          expectNoWhite(tester, find.byType(GetChartsScreen));
        });
      }
    }
  }

  group('list', () {
    for (final (density, linux) in variants) {
      testWidgets('offline_line_dates_the_saved_list_${density.name}', (
        tester,
      ) async {
        api.sources = [
          for (final s in fixtureSources())
            SourceDto(
              id: s.id,
              name: s.name,
              publisher: s.publisher,
              home: s.home,
              format: s.format,
              official: s.official,
              planningOnly: s.planningOnly,
              licence: s.licence,
              licenceUrl: s.licenceUrl,
              attribution: s.attribution,
              warning: s.warning,
              needsReader: s.needsReader,
              listDate: '2026-12-23',
              packs: [
                for (final p in s.packs)
                  s.id == 'noaa-enc'
                      ? PackDto(
                          id: p.id,
                          name: p.name,
                          bytes: p.bytes,
                          unpackedBytes: p.unpackedBytes,
                          edition: p.edition,
                          bbox: p.bbox,
                          bboxApprox: p.bboxApprox,
                          region: p.region,
                          kind: 'state pack',
                        )
                      : p,
              ],
            ),
        ];
        // Nothing installed yet: the menu offers Refresh list only.
        api.installed = [];
        api.downloadErrors['refreshChartSources'] = const BridgeError(
          kind: BridgeErrorKind.noInternet,
          message: 'No internet.',
        );
        linuxIf(linux);
        sizeView(tester, const Size(500, 2000));
        await tester.pumpWidget(
          MaterialApp(
            theme: DhruvaTheme.of(ColourModeDto.day, density: density),
            home: GetChartsScreen(
              api: api,
              controller: controller,
              network: network,
              // Adria and Europa1 are under the cross.
              centre: const LatLng(42, 16),
            ),
          ),
        );
        await settle(tester);
        await tester.tap(find.byKey(const Key('moreButton')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('refreshListButton')));
        await tester.pumpAndSettle();
        expect(
          find.text(
            'No internet. Showing the saved list (from 23 Dec 2026). Your '
            'charts, alarms and routes work as usual.',
          ),
          findsOneWidget,
        );
        // A download that finishes while the list is open marks its row.
        api.installed = [installed('baltic-kap'), installed('adria-kap')];
        api.emitDownload(
          job('n', JobPhaseDto.done, packId: 'adria-kap', name: 'Adria'),
        );
        await settle(tester);
        await tester.scrollUntilVisible(
          find.byKey(const Key('region_OpenSeaMap|adria')),
          -200,
          scrollable: find.byType(Scrollable).last,
        );
        expect(
          find.descendant(
            of: find.byKey(const Key('region_OpenSeaMap|adria')),
            matching: find.text('Downloaded · 2026-05-25'),
          ),
          findsOneWidget,
        );
        // With a downloaded pack: Check for updates as well as Refresh
        // list, in the ⋯ menu.
        await tester.tap(find.byKey(const Key('moreButton')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('refreshListButton')), findsOneWidget);
        final open = find.byKey(const Key('openUpdatesButton'));
        expect(tester.getSize(open).height, greaterThanOrEqualTo(40));
        await tester.tap(open);
        await tester.pumpAndSettle();
        expect(find.byType(UpdatesScreen), findsOneWidget);
        expect(api.downloadCalls, isNot(contains('checkUpdates')));
        // A check that finds a newer Adria marks its row (mock F).
        api.updates = [
          PackUpdateDto(
            pack: installed('adria-kap'),
            newer: true,
            length: mb(358),
          ),
        ];
        await tester.tap(find.byKey(const Key('checkUpdatesButton')));
        await settle(tester);
        await tester.pageBack();
        await settle(tester);
        final adria = find.descendant(
          of: find.byKey(const Key('region_OpenSeaMap|adria')),
          matching: find.text('Downloaded · newer on server'),
        );
        expect(adria, findsOneWidget);
      });
    }
  });

  group('page menu', () {
    for (final (density, linux) in variants) {
      for (final width in [360.0, 1024.0]) {
        testWidgets('more_button_${width.toInt()}_${density.name}', (
          tester,
        ) async {
          api.installed = [installed('baltic-kap')];
          linuxIf(linux);
          sizeView(tester, Size(width, 900));
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(ColourModeDto.day, density: density),
              home: GetChartsScreen(
                api: api,
                controller: controller,
                network: network,
              ),
            ),
          );
          await settle(tester);
          final floor = DhruvaSizes.forDensity(density).tapFloor;
          final title = tester.getRect(find.text('Get charts'));
          final more = find.byKey(const Key('moreButton'));
          final r = tester.getRect(more);
          expect(r.width, greaterThanOrEqualTo(floor));
          expect(r.height, greaterThanOrEqualTo(floor));
          expect(r.right, lessThanOrEqualTo(width));
          expect(r.overlaps(title), isFalse);
          expect(r.center.dy, closeTo(title.center.dy, 2));
          // The title keeps its room: one line, not squeezed.
          expect(title.width, greaterThan(60));
          // Both entries are whole and at least the floor high.
          await tester.tap(more);
          await tester.pumpAndSettle();
          for (final k in ['refreshListButton', 'openUpdatesButton']) {
            final b = tester.getRect(find.byKey(Key(k)));
            expect(b.height, greaterThanOrEqualTo(floor), reason: k);
            expect(b.left, greaterThanOrEqualTo(0), reason: k);
            expect(b.right, lessThanOrEqualTo(width), reason: k);
          }
        });
      }
    }
  });

  // Running downloads stay on the page whatever the chart shows, and a job
  // whose pack the list does not know still has its controls.
  group('jobs stay listed', () {
    for (final (density, linux) in variants) {
      testWidgets('job_stays_when_its_region_is_out_of_view_${density.name}', (
        tester,
      ) async {
        api.jobs = [
          job('a', JobPhaseDto.downloading),
          job('d', JobPhaseDto.done, packId: 'adria-kap', name: 'Adria'),
        ];
        linuxIf(linux);
        sizeView(tester, const Size(500, 2000));
        await tester.pumpWidget(
          MaterialApp(
            theme: DhruvaTheme.of(ColourModeDto.day, density: density),
            home: GetChartsScreen(
              api: api,
              controller: controller,
              network: network,
              // The Pacific: Baltic and Adria are far away.
              centre: const LatLng(-40, -150),
            ),
          ),
        );
        await settle(tester);
        // The running one is on the page, in its own row.
        expect(find.byKey(const Key('region_OpenSeaMap|baltic')), findsOne);
        expect(find.byKey(const Key('job_a')), findsOneWidget);
        expect(find.byKey(const Key('pausea')), findsOneWidget);
        // A finished one goes with its row when the row is out of view.
        expect(find.byKey(const Key('region_OpenSeaMap|adria')), findsNothing);
        expect(find.byKey(const Key('job_d')), findsNothing);
      });

      testWidgets('job_of_an_unknown_pack_is_listed_${density.name}', (
        tester,
      ) async {
        api.jobs = [
          job('x', JobPhaseDto.paused, sourceId: 'gone', packId: 'gone-kap'),
        ];
        linuxIf(linux);
        sizeView(tester, const Size(500, 2000));
        await tester.pumpWidget(
          MaterialApp(
            theme: DhruvaTheme.of(ColourModeDto.day, density: density),
            home: GetChartsScreen(
              api: api,
              controller: controller,
              network: network,
              centre: const LatLng(60, 20),
            ),
          ),
        );
        await settle(tester);
        expect(find.byKey(const Key('job_x')), findsOneWidget);
        expect(find.byKey(const Key('resumex')), findsOneWidget);
      });

      testWidgets('state_pack_kind_replaces_the_edition_${density.name}', (
        tester,
      ) async {
        api.sources = [
          for (final s in fixtureSources())
            SourceDto(
              id: s.id,
              name: s.name,
              publisher: s.publisher,
              home: s.home,
              format: s.format,
              official: s.official,
              planningOnly: s.planningOnly,
              licence: s.licence,
              licenceUrl: s.licenceUrl,
              attribution: s.attribution,
              warning: s.warning,
              needsReader: s.needsReader,
              packs: [
                for (final p in s.packs)
                  s.id == 'noaa-enc'
                      ? PackDto(
                          id: p.id,
                          name: p.name,
                          bytes: p.bytes,
                          unpackedBytes: p.unpackedBytes,
                          edition: p.edition,
                          bbox: p.bbox,
                          bboxApprox: p.bboxApprox,
                          region: p.region,
                          kind: 'state pack',
                        )
                      : p,
              ],
            ),
        ];
        linuxIf(linux);
        sizeView(tester, const Size(500, 2000));
        await tester.pumpWidget(
          MaterialApp(
            theme: DhruvaTheme.of(ColourModeDto.day, density: density),
            home: GetChartsScreen(
              api: api,
              controller: controller,
              network: network,
              centre: const LatLng(37, -120),
            ),
          ),
        );
        await settle(tester);
        final row = find.byKey(const Key('region_noaa-enc|california'));
        expect(
          find.descendant(of: row, matching: find.text('state pack')),
          findsOneWidget,
        );
        expect(
          find.descendant(of: row, matching: find.text('S-57')),
          findsOneWidget,
        );
        expect(find.text('2026-11-30'), findsNothing);
      });
    }
  });

  group('settings', () {
    for (final mode in ColourModeDto.values) {
      for (final (density, linux) in variants) {
        testWidgets('downloaded_set_not_picker_update_'
            '${mode.name}_${density.name}', (tester) async {
          linuxIf(linux);
          api.sets = [
            LibrarySetDto(
              path: '/charts/OpenSeaMap Baltic',
              name: 'OpenSeaMap Baltic',
              bytes: mb(1600),
              source: 'download:osm-kap/baltic-kap',
            ),
            LibrarySetDto(
              path: '/charts/My charts',
              name: 'My charts',
              bytes: mb(20),
              source: 'content://tree/my',
            ),
          ];
          final importPlatform = FakeChartImportPlatform();
          final importer = ChartImportController(
            api: api,
            platform: importPlatform,
          );
          final watch = AnchorWatch(
            api: api,
            hub: AlarmHub(
              service: FakeAlarmService(),
              player: FakeAlarmPlayer(),
            ),
          )..start();
          addTearDown(() {
            watch.dispose();
            importer.dispose();
          });
          sizeView(tester, const Size(800, 2400));
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(mode, density: density),
              home: SettingsScreen(
                api: api,
                watch: watch,
                mode: ValueNotifier(mode),
                size: ValueNotifier(UiSize.auto),
                onSizeChanged: (_) {},
                mapCentre: () => const LatLng(60, 20),
                platform: FakeSettingsPlatform()..isAndroid = true,
                chartImport: importer,
                downloads: controller,
                network: network,
              ),
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          await tester.pump(const Duration(milliseconds: 100));
          await openSettingsRow(tester, 'charts');
          expect(find.text('Downloaded · OpenSeaMap'), findsOneWidget);
          final update = find.byKey(const Key('updateSet0'));
          await tester.scrollUntilVisible(
            find.byKey(const Key('setMenu0')),
            200,
            scrollable: find.byType(Scrollable).first,
          );
          await tester.tap(find.byKey(const Key('setMenu0')));
          await tester.pumpAndSettle();
          expect(
            tester.getSize(update).height,
            greaterThanOrEqualTo(DhruvaSizes.forDensity(density).tapFloor),
          );
          await tester.tap(update);
          await tester.pumpAndSettle();
          expect(find.byType(UpdatesScreen), findsOneWidget);
          expect(importPlatform.calls, isEmpty, reason: 'no picker');
          // Opening the updates asks nothing of the server.
          expect(api.downloadCalls, isNot(contains('checkUpdates')));
          await tester.tap(find.byKey(const Key('backButton')).last);
          await tester.pumpAndSettle();
          // An imported set still opens the picker.
          await tapFolderMenu(tester, 'setMenu1', 'updateSet1');
          await tester.pumpAndSettle();
          expect(find.byType(UpdatesScreen), findsNothing);
          expect(importPlatform.calls, isNotEmpty);
        });
      }
    }
  });

  group('linux', () {
    // #98: with no way to tell the network type, the user may still
    // update, one update at a time.
    for (final density in UiDensity.values) {
      for (final mode in [ColourModeDto.day, ColourModeDto.night]) {
        final where = '${mode.name}_${density.name}';
        testWidgets('unknown_network_offers_update_anyway_$where', (
          tester,
        ) async {
          api.installed = [
            installed(
              'north-sea-kap',
              folder: '/c/OpenSeaMap North Sea',
              edition: '2026-01-02',
            ),
          ];
          api.updates = [
            PackUpdateDto(pack: api.installed[0], newer: true, length: mb(829)),
          ];
          network = FakeNetworkState()..unknownNetwork = true;
          await pumpUpdates(tester, mode: mode, density: density, linux: true);
          await tester.tap(find.byKey(const Key('checkUpdatesButton')));
          await settle(tester);
          expect(find.byKey(const Key('wifiUnknownNotice')), findsOneWidget);
          expect(find.text(unknownLine), findsOneWidget);
          expect(find.byKey(const Key('wifiOnlyNotice')), findsNothing);
          final key = find.byKey(const Key('update_north-sea-kap'));
          expect(find.text('Update anyway · 829 MB'), findsOneWidget);
          expect(tester.widget<FilledButton>(key).onPressed, isNotNull);
          expectTapFloor(tester, density);
          if (mode == ColourModeDto.night) {
            expectNoWhite(tester, find.byType(UpdatesScreen));
          }
          await tester.tap(key);
          await settle(tester);
          // The yes goes to the engine as "not metered", for this update.
          expect(
            api.downloadCalls,
            contains('downloadPack osm-kap north-sea-kap metered=false'),
          );
          expect(find.text('In Downloads'), findsOneWidget);
        });
      }
    }

    testWidgets('known_mobile_data_still_holds_updates_on_linux', (
      tester,
    ) async {
      api.installed = [installed('baltic-kap')];
      api.updates = [
        PackUpdateDto(pack: api.installed[0], newer: true, length: mb(815)),
      ];
      network = FakeNetworkState(true);
      await pumpUpdates(
        tester,
        mode: ColourModeDto.day,
        density: UiDensity.compact,
        linux: true,
      );
      await tester.tap(find.byKey(const Key('checkUpdatesButton')));
      await settle(tester);
      final key = find.byKey(const Key('update_baltic-kap'));
      expect(tester.widget<FilledButton>(key).onPressed, isNull);
      expect(find.text('Update on Wi-Fi'), findsOneWidget);
      expect(find.textContaining('Update anyway'), findsNothing);
    });

    testWidgets('settings_lists_downloaded_sets_on_linux', (tester) async {
      linuxIf(true);
      api.sets = [
        LibrarySetDto(
          path: '/data/Charts/OpenSeaMap Baltic',
          name: 'OpenSeaMap Baltic',
          bytes: mb(1600),
          source: 'download:osm-kap/baltic-kap',
        ),
        LibrarySetDto(
          path: '/data/Charts/My charts',
          name: 'My charts',
          bytes: mb(20),
          source: null,
        ),
      ];
      final watch = AnchorWatch(
        api: api,
        hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
      )..start();
      addTearDown(watch.dispose);
      sizeView(tester, const Size(800, 2400));
      await tester.pumpWidget(
        MaterialApp(
          theme: DhruvaTheme.of(ColourModeDto.day, density: UiDensity.compact),
          home: SettingsScreen(
            api: api,
            watch: watch,
            mode: ValueNotifier(ColourModeDto.day),
            size: ValueNotifier(UiSize.auto),
            onSizeChanged: (_) {},
            mapCentre: () => const LatLng(60, 20),
            platform: FakeSettingsPlatform(),
            downloads: controller,
            network: network,
          ),
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 100));
      await openSettingsRow(tester, 'charts');
      expect(find.text('OpenSeaMap Baltic'), findsOneWidget);
      expect(find.text('Downloaded · OpenSeaMap'), findsOneWidget);
      expect(find.text('My charts'), findsOneWidget);
      // A download updates; a plain folder has nothing to update here.
      await tester.tap(find.byKey(const Key('setMenu1')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('updateSet1')), findsNothing);
      expect(find.byKey(const Key('removeSet1')), findsOneWidget);
      await tester.tapAt(const Offset(2, 2));
      await tester.pumpAndSettle();
      expect(find.text('No chart folders yet.'), findsNothing);
      await tester.tap(find.byKey(const Key('setMenu0')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('updateSet0')), findsOneWidget);
      final update = find.byKey(const Key('updateSet0'));
      expect(
        tester.getSize(update).height,
        greaterThanOrEqualTo(
          DhruvaSizes.forDensity(UiDensity.compact).tapFloor,
        ),
      );
      await tester.tap(update);
      await tester.pumpAndSettle();
      expect(find.byType(UpdatesScreen), findsOneWidget);
    });
  });
}
