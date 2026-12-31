// SPDX-License-Identifier: GPL-3.0-or-later

// The Download page from the start of a download on: it follows the job
// through every phase, whoever started it, then shows what is on the
// device. Compact and Comfortable, Day, Dusk and Night, and as Linux.

import 'dart:async';

import 'package:dhruva/downloads/download_screen.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/downloads/downloads_list.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/sidebar.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/download_fixtures.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_network_state.dart';

DownloadJobDto job(
  String id,
  JobPhaseDto phase, {
  String name = 'Baltic',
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
  String? detail,
}) => DownloadJobDto(
  id: id,
  sourceId: sourceId,
  packId: packId,
  name: name,
  phase: phase,
  pauseWhy: why,
  failedWhy: failed,
  failedDetail: detail,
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

const installedBaltic = InstalledPackDto(
  folder: '/c/Baltic',
  sourceId: 'osm-kap',
  packId: 'baltic-kap',
  edition: '2026-05-25',
  attribution: osmCredit,
  licence: 'CC BY-SA 2.0 · ODbL',
);

ChartInfoDto chart(String path) => ChartInfoDto(
  path: path,
  name: path,
  kind: ChartKindDto.bsb,
  west: 11,
  south: 54,
  east: 29,
  north: 65,
  scale: 50000,
);

void main() {
  late FakeEngineApi api;
  late DownloadsController controller;
  late FakeNetworkState network;
  late DateTime now;
  late ChartRegion baltic;

  setUp(() {
    api = FakeEngineApi()..sources = fixtureSources();
    now = DateTime(2026, 12, 24, 10);
    controller = DownloadsController(api: api, now: () => now);
    network = FakeNetworkState();
    baltic = regionsOf(fixtureSources()).first;
    api.nextCheck = check();
  });
  tearDown(() async {
    debugDefaultTargetPlatformOverride = null;
    controller.dispose();
    await network.close();
    await api.close();
  });

  Future<void> settle(WidgetTester tester) async {
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
  }

  /// Let a dialog open or close; a moving progress bar never settles.
  Future<void> settleDialog(WidgetTester tester) async {
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
  }

  Future<void> pump(
    WidgetTester tester, {
    ColourModeDto mode = ColourModeDto.day,
    UiDensity density = UiDensity.comfortable,
    bool linux = false,
    bool unknownPack = false,
    DownloadJobDto? job,
    void Function(PackBoxDto, String?)? onShow,
    Size size = const Size(500, 1400),
  }) async {
    linuxIf(linux);
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: DownloadScreen(
          api: api,
          controller: controller,
          network: network,
          region: unknownPack ? null : baltic,
          job: job,
          onShowOnChart: onShow,
        ),
      ),
    );
    await settle(tester);
    await settle(tester);
  }

  Iterable<String> checks() =>
      api.downloadCalls.where((c) => c.startsWith('checkPack'));

  String line(WidgetTester tester) =>
      tester.widget<Text>(find.byKey(const Key('jobLine'))).data!;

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
    for (final density in densities) {
      for (final linux in [false, true]) {
        final where =
            '${mode.name}_${density.name}_${linux ? 'linux' : 'default'}';
        Future<void> open(WidgetTester tester) =>
            pump(tester, mode: mode, density: density, linux: linux);

        testWidgets('follows_the_job_from_start_to_remove_$where', (
          tester,
        ) async {
          PackBoxDto? shown;
          String? shownFolder;
          await pump(
            tester,
            mode: mode,
            density: density,
            linux: linux,
            onShow: (b, f) => (shown, shownFolder) = (b, f),
          );
          await tester.tap(find.byKey(const Key('downloadButton')));
          await settle(tester);
          // Started, not yet reported: no second Download.
          expect(
            tester
                .widget<FilledButton>(find.byKey(const Key('downloadButton')))
                .onPressed,
            isNull,
          );
          api.emitDownload(job('job1', JobPhaseDto.downloading, done: 100));
          await settle(tester);
          expect(find.byKey(const Key('downloadButton')), findsNothing);
          expect(line(tester), '100 of 815 MB');
          now = now.add(const Duration(seconds: 10));
          api.emitDownload(job('job1', JobPhaseDto.downloading, done: 141));
          await settle(tester);
          expect(line(tester), '141 of 815 MB · 4.1 MB/s');
          // 674 MB left at 4.1 MB/s: about 164 s.
          expect(find.text('About 3 min left'), findsOneWidget);
          expectTapFloor(tester, density);
          await tester.tap(find.byKey(const Key('pausejob1')));
          await settle(tester);
          expect(api.downloadCalls, contains('pauseDownload job1'));
          api.emitDownload(
            job('job1', JobPhaseDto.paused, done: 141, why: PauseWhyDto.user),
          );
          await settle(tester);
          expect(line(tester), '141 of 815 MB · Paused');
          await tester.tap(find.byKey(const Key('resumejob1')));
          await settle(tester);
          expect(
            api.downloadCalls,
            contains('resumeDownload job1 metered=false'),
          );
          api.emitDownload(job('job1', JobPhaseDto.unpacking, done: 815));
          await settle(tester);
          expect(line(tester), 'Unpacking');
          expect(find.byKey(const Key('canceljob1')), findsOneWidget);
          expect(find.byKey(const Key('pausejob1')), findsNothing);
          api.emitDownload(job('job1', JobPhaseDto.committing, done: 815));
          await settle(tester);
          expect(line(tester), 'Checking');
          // Moving into place: too late to cancel.
          expect(find.byKey(const Key('downloadPin')), findsNothing);
          api.installed = [installedBaltic];
          api.chartList = [chart('/c/Baltic/a.kap'), chart('/c/Baltic/b.kap')];
          api.emitDownload(
            job(
              'job1',
              JobPhaseDto.done,
              done: 815,
              counts: DoneCountsDto(
                added: BigInt.from(300),
                skipped: BigInt.zero,
                cancelled: const [],
                unreadable: BigInt.from(3),
                unreadableFiles: const ['L16-8-16_16.kap: bad header'],
                bytes: mb(1600),
              ),
            ),
          );
          await settle(tester);
          await settle(tester);
          expect(
            find.text('On this device. 300 charts, 1.6 GB.'),
            findsOneWidget,
          );
          // Nothing was skipped, so no line about it.
          expect(find.text('Skipped (not chart files)'), findsNothing);
          expect(find.text('Could not be read'), findsOneWidget);
          expect(find.text('3'), findsOneWidget);
          expect(find.text('L16-8-16_16.kap: bad header'), findsOneWidget);
          expect(find.text('2 more'), findsOneWidget);
          expect(find.text('Skipped. Your other charts still work.'), findsOne);
          expect(find.text(osmCredit), findsOneWidget);
          expect(
            find.text('Shown on the chart while these charts are on screen.'),
            findsOneWidget,
          );
          expectTapFloor(tester, density);
          if (mode == ColourModeDto.night) {
            expectNoWhite(tester, find.byType(DownloadScreen));
          }
          await tester.tap(find.byKey(const Key('showOnChartButton')));
          expect(shown, box(10, 53, 30, 66));
          expect(shownFolder, api.installed.single.folder);
          await tester.tap(find.byKey(const Key('removeButton')));
          await settleDialog(tester);
          expect(find.text('Remove Baltic?'), findsOneWidget);
          expect(
            find.textContaining(
              RegExp(r'^(Frees [\d.]+ [MG]B\. )?You can download it again\.$'),
            ),
            findsOneWidget,
          );
          await tester.tap(find.byKey(const Key('cancelButton')));
          await settleDialog(tester);
          expect(api.installed, isNotEmpty);
          await tester.tap(find.byKey(const Key('removeButton')));
          await settleDialog(tester);
          // The engine forgets the pack with its folder.
          api.installed = [];
          api.sets = [];
          await tester.tap(find.byKey(const Key('confirmDeleteButton')));
          await settle(tester);
          await settle(tester);
          expect(find.byKey(const Key('onDevice')), findsNothing);
          expect(find.byKey(const Key('downloadButton')), findsOneWidget);
          // Nothing is asked of the server: the saved list's sizes.
          expect(checks(), hasLength(1));
          expect(find.byKey(const Key('freeSpace')), findsNothing);
          expect(find.byKey(const Key('checkedLine')), findsNothing);
        });

        testWidgets('installed_pack_asks_the_server_nothing_$where', (
          tester,
        ) async {
          api.installed = [installedBaltic];
          api.chartList = [chart('/c/Baltic/a.kap')];
          api.sets = [
            LibrarySetDto(path: '/c/Baltic', name: 'Baltic', bytes: mb(9)),
          ];
          await open(tester);
          expect(find.text('On this device. 1 chart, 9 MB.'), findsOneWidget);
          expect(find.byKey(const Key('downloadButton')), findsNothing);
          expect(checks(), isEmpty);
          await tester.tap(find.byKey(const Key('detailsButton')));
          await tester.pump();
          expect(find.byKey(const Key('form0')), findsNothing);
          expect(find.text('Charts / Baltic'), findsOneWidget);
          expect(find.text('25 May 2026'), findsOneWidget);
          expect(checks(), isEmpty);
        });

        testWidgets('job_already_there_and_ending_elsewhere_$where', (
          tester,
        ) async {
          // The other format of the region, started somewhere else.
          api.jobs = [
            job(
              'x',
              JobPhaseDto.downloading,
              sourceId: 'osm-mbtiles',
              packId: 'baltic-mbtiles',
            ),
          ];
          await open(tester);
          expect(line(tester), '342 of 815 MB');
          expect(find.byKey(const Key('downloadButton')), findsNothing);
          expect(checks(), isEmpty);
          await tester.tap(find.byKey(const Key('detailsButton')));
          await tester.pump();
          // The format is fixed while it runs.
          expect(find.byKey(const Key('form0')), findsNothing);
          expect(find.text('MBTiles'), findsOneWidget);
          // Cancelled elsewhere: the offer is back, in that format.
          await controller.cancel('x');
          await settle(tester);
          await settle(tester);
          expect(find.byKey(const Key('downloadButton')), findsOneWidget);
          expect(checks(), isEmpty);
          // The tap asks, then starts.
          await tester.tap(find.byKey(const Key('downloadButton')));
          await settle(tester);
          await settle(tester);
          expect(checks(), ['checkPack osm-mbtiles baltic-mbtiles']);
          expect(api.downloadCalls.where((c) => c.startsWith('downloadPack')), [
            'downloadPack osm-mbtiles baltic-mbtiles metered=false',
          ]);
        });

        testWidgets('cancel_asks_first_$where', (tester) async {
          for (final phase in [
            JobPhaseDto.downloading,
            JobPhaseDto.unpacking,
          ]) {
            api.emitDownload(job(phase.name, phase));
            await settle(tester);
            await open(tester);
            final cancel = find.byKey(Key('cancel${phase.name}'));
            await tester.tap(cancel);
            await settleDialog(tester);
            expect(find.text('Remove the download?'), findsOneWidget);
            expect(find.text('342 MB so far is deleted.'), findsOneWidget);
            expect(
              find.descendant(
                of: find.byKey(const Key('discardConfirmButton')),
                matching: find.text('Remove'),
              ),
              findsOneWidget,
            );
            await tester.tap(find.byKey(const Key('keepButton')));
            await settleDialog(tester);
            expect(
              api.downloadCalls,
              isNot(contains('cancelDownload ${phase.name}')),
            );
            await tester.tap(cancel);
            await settleDialog(tester);
            await tester.tap(find.byKey(const Key('discardConfirmButton')));
            await settleDialog(tester);
            expect(api.downloadCalls, contains('cancelDownload ${phase.name}'));
            expect(cancel, findsNothing);
          }
        });

        testWidgets('paused_says_why_$where', (tester) async {
          const lines = {
            PauseWhyDto.noInternet: 'Connection lost',
            PauseWhyDto.noAnswer: 'The server stopped responding. Tap Resume.',
            PauseWhyDto.metered: 'Waiting for Wi-Fi',
            PauseWhyDto.changed: 'Newer charts found. Starting again.',
            PauseWhyDto.restarted: 'Paused after restart',
            PauseWhyDto.timedOut:
                'Paused by Android after 6 hours. Tap Resume.',
            PauseWhyDto.serviceRefused:
                'Android stopped the download in the background. Tap Resume.',
          };
          await open(tester);
          for (final MapEntry(key: why, value: words) in lines.entries) {
            api.emitDownload(job('p', JobPhaseDto.paused, why: why));
            await settle(tester);
            expect(line(tester), '342 of 815 MB · $words');
          }
          api.emitDownload(
            job('p', JobPhaseDto.paused, why: PauseWhyDto.noInternet),
          );
          await settle(tester);
          expect(find.text('Tap Resume when online.'), findsOneWidget);
          expectTapFloor(tester, density);
        });

        testWidgets('no_room_to_unpack_$where', (tester) async {
          api.jobs = [
            job(
              'z',
              JobPhaseDto.paused,
              done: 316,
              total: 316,
              why: PauseWhyDto.noRoom,
              noRoom: NoRoomDto(needBytes: mb(2010), freeBytes: mb(1800)),
            ),
          ];
          await open(tester);
          expect(
            line(tester),
            'Not enough space. Needs 210 MB more. The download is kept.',
          );
          expect(find.text('Unpack again'), findsOneWidget);
          expectTapFloor(tester, density);
          if (mode == ColourModeDto.night) {
            expectNoWhite(tester, find.byType(DownloadScreen));
          }
        });

        testWidgets('failed_offers_again_or_dismiss_$where', (tester) async {
          // A damaged archive is deleted: nothing kept, download again.
          api.jobs = [
            job(
              'x',
              JobPhaseDto.failed,
              done: 0,
              failed: 'Download damaged: L12-8-8_12.kap',
            ),
          ];
          await open(tester);
          expect(line(tester), 'Download damaged: L12-8-8_12.kap');
          expect(find.text('Download again'), findsOneWidget);
          expect(find.text('Dismiss'), findsOneWidget);
          // Nothing on disk: dismiss needs no question.
          await tester.tap(find.byKey(const Key('cancelx')));
          await settle(tester);
          expect(find.text('Remove the download?'), findsNothing);
          expect(api.downloadCalls, contains('cancelDownload x'));
          // The archive is whole and kept: unpack again, and Remove asks.
          api.emitDownload(
            job(
              'y',
              JobPhaseDto.failed,
              done: 316,
              total: 316,
              failed: 'Could not unpack: disk error',
            ),
          );
          await settle(tester);
          expect(find.text('Unpack again'), findsOneWidget);
          await tester.tap(find.byKey(const Key('resumey')));
          await settle(tester);
          expect(api.downloadCalls, contains('resumeDownload y metered=false'));
          expect(
            find.descendant(
              of: find.byKey(const Key('cancely')),
              matching: find.text('Remove'),
            ),
            findsOneWidget,
          );
          await tester.tap(find.byKey(const Key('cancely')));
          await settleDialog(tester);
          expect(find.text('Remove the download?'), findsOneWidget);
        });

        testWidgets('cancelled_cells_are_old_charts_not_faults_$where', (
          tester,
        ) async {
          await pump(tester, mode: mode, density: density, linux: linux);
          await tester.tap(find.byKey(const Key('downloadButton')));
          await settle(tester);
          api.installed = [installedBaltic];
          api.emitDownload(
            job(
              'job1',
              JobPhaseDto.done,
              done: 815,
              counts: DoneCountsDto(
                added: BigInt.from(43),
                skipped: BigInt.zero,
                cancelled: const ['US2EC03M', 'US2EC04M'],
                unreadable: BigInt.zero,
                unreadableFiles: const [],
                bytes: mb(16),
              ),
            ),
          );
          await settle(tester);
          await settle(tester);
          expect(find.text('2 old charts left out'), findsOneWidget);
          expect(find.text('Could not be read'), findsNothing);
          expect(
            find.text('Skipped. Your other charts still work.'),
            findsNothing,
          );
          expect(find.textContaining('US2EC03M'), findsNothing);
          await tester.tap(find.byKey(const Key('detailsButton')));
          await settle(tester);
          expect(find.text('US2EC03M, US2EC04M'), findsOneWidget);
          expectTapFloor(tester, density);
          if (mode == ColourModeDto.night) {
            expectNoWhite(tester, find.byType(DownloadScreen));
          }
        });

        testWidgets('a_failed_job_has_its_reason_under_details_$where', (
          tester,
        ) async {
          for (final unknown in [false, true]) {
            final failed = job(
              'x$unknown',
              JobPhaseDto.failed,
              sourceId: unknown ? 'gone' : 'osm-kap',
              packId: unknown ? 'gone-kap' : 'baltic-kap',
              done: 0,
              failed: "Can't reach OpenSeaMap. Check the internet.",
              detail: 'CONNECT proxy failed: 403',
            );
            api.jobs = [failed];
            controller.dispose();
            controller = DownloadsController(api: api, now: () => now);
            await tester.pumpWidget(const SizedBox());
            await pump(
              tester,
              mode: mode,
              density: density,
              linux: linux,
              unknownPack: unknown,
              job: unknown ? failed : null,
            );
            expect(find.byKey(const Key('failReason')), findsNothing);
            await tester.tap(find.byKey(const Key('detailsButton')));
            await settle(tester);
            expect(find.text('Reason'), findsOneWidget);
            expect(
              tester.widget<Text>(find.byKey(const Key('failReason'))).data,
              'CONNECT proxy failed: 403',
            );
            // A pack the list no longer has: only the reason is known.
            expect(
              find.byKey(const Key('licence')),
              unknown ? findsNothing : findsOneWidget,
            );
            expectTapFloor(tester, density);
            if (mode == ColourModeDto.night) {
              expectNoWhite(tester, find.byType(DownloadScreen));
            }
          }
        });

        testWidgets('again_over_the_other_form_asks_$where', (tester) async {
          // #99: the other form of the region is in its folder now.
          api.jobs = [
            job(
              'x',
              JobPhaseDto.failed,
              done: 0,
              failed: 'The server answered 500.',
            ),
          ];
          api.replaceNeeded = 'Baltic';
          await open(tester);
          await tester.tap(find.byKey(const Key('resumex')));
          await settleDialog(tester);
          expect(find.text('Replace Baltic?'), findsOneWidget);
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

        testWidgets('waiting_says_for_what_$where', (tester) async {
          // #105: held for the first chart scan, not "in line".
          api.jobs = [
            job('r', JobPhaseDto.queued, done: 100, waitingForScan: true),
          ];
          await open(tester);
          expect(line(tester), 'Waiting for charts to load');
          expect(find.byKey(const Key('cancelr')), findsOneWidget);
          api.emitDownload(
            job(
              'o',
              JobPhaseDto.downloading,
              name: 'Adria',
              packId: 'adria-kap',
            ),
          );
          api.emitDownload(job('r', JobPhaseDto.queued, done: 0));
          await settle(tester);
          expect(line(tester), 'Waiting · starts after Adria');
        });

        testWidgets('paused_update_waits_for_wifi_$where', (tester) async {
          network.set(true);
          api.installed = [installedBaltic];
          api.jobs = [
            job(
              'u',
              JobPhaseDto.paused,
              why: PauseWhyDto.noInternet,
              isUpdate: true,
            ),
          ];
          await open(tester);
          // An update never uses mobile data: it waits, and Resume is off.
          expect(line(tester), '342 of 815 MB · Waiting for Wi-Fi');
          expect(find.text(waitingForWifiLine), findsOneWidget);
          await tester.tap(
            find.byKey(const Key('resumeu')),
            warnIfMissed: false,
          );
          await settleDialog(tester);
          expect(find.byType(AlertDialog), findsNothing);
          expect(
            api.downloadCalls.where((c) => c.startsWith('resume')),
            isEmpty,
          );
          // All bytes here but a check is needed: still the network.
          api.emitDownload(
            job(
              'u',
              JobPhaseDto.paused,
              why: PauseWhyDto.changed,
              done: 815,
              isUpdate: true,
              onlyUnpackLeft: false,
            ),
          );
          await settle(tester);
          expect(line(tester), '815 of 815 MB · Waiting for Wi-Fi');
          expect(find.text('Unpack again'), findsNothing);
          expectTapFloor(tester, density);
        });

        testWidgets('resume_on_mobile_data_asks_first_$where', (tester) async {
          network.set(true);
          api.jobs = [job('p', JobPhaseDto.paused, why: PauseWhyDto.metered)];
          await open(tester);
          expect(find.text(waitingForWifiLine), findsOneWidget);
          await tester.tap(find.byKey(const Key('resumep')));
          await settleDialog(tester);
          expect(find.text('Wait for Wi-Fi?'), findsOneWidget);
          expect(find.text('473 MB on mobile data.'), findsOneWidget);
          await tester.tap(find.byKey(const Key('waitForWifiButton')));
          await settleDialog(tester);
          expect(
            api.downloadCalls.where((c) => c.startsWith('resume')),
            isEmpty,
          );
          await tester.tap(find.byKey(const Key('resumep')));
          await settleDialog(tester);
          await tester.tap(find.byKey(const Key('useMobileDataButton')));
          await settleDialog(tester);
          expect(api.downloadCalls, contains('resumeDownload p metered=true'));
        });

        testWidgets('a_failed_call_is_said_$where', (tester) async {
          api.jobs = [job('a', JobPhaseDto.downloading)];
          api.downloadErrors['pauseDownload'] = const BridgeError(
            kind: BridgeErrorKind.busy,
            message: 'Another change to your charts is running.',
          );
          await open(tester);
          await tester.tap(find.byKey(const Key('pausea')));
          await settle(tester);
          expect(
            find.text('Another change to your charts is running.'),
            findsOneWidget,
          );
        });

        testWidgets('pack_no_longer_listed_$where', (tester) async {
          final gone = job(
            'x',
            JobPhaseDto.paused,
            name: 'Old pack',
            sourceId: 'gone',
            packId: 'gone-kap',
          );
          api.jobs = [gone];
          await pump(
            tester,
            mode: mode,
            density: density,
            linux: linux,
            unknownPack: true,
            job: gone,
          );
          expect(find.text('Old pack'), findsOneWidget);
          expect(line(tester), '342 of 815 MB · Paused');
          // No reason to give, so nothing under Details.
          expect(find.byKey(const Key('detailsButton')), findsNothing);
          expect(find.byKey(const Key('resumex')), findsOneWidget);
          await tester.tap(find.byKey(const Key('cancelx')));
          await settleDialog(tester);
          await tester.tap(find.byKey(const Key('discardConfirmButton')));
          await settleDialog(tester);
          expect(find.text('This download was removed.'), findsOneWidget);
          expect(checks(), isEmpty);
        });
      }
    }
  }

  testWidgets('remove_that_fails_keeps_the_pack', (tester) async {
    final failing = _NoRemove()
      ..sources = fixtureSources()
      ..installed = [installedBaltic];
    await api.close();
    api = failing;
    controller = DownloadsController(api: api);
    await pump(tester);
    await tester.tap(find.byKey(const Key('removeButton')));
    await settleDialog(tester);
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await settle(tester);
    expect(find.text('The folder is in use.'), findsOneWidget);
    expect(find.byKey(const Key('onDevice')), findsOneWidget);
  });

  for (final density in densities) {
    for (final linux in [false, true]) {
      final where = '${density.name}_${linux ? 'linux' : 'default'}';

      Future<void> discarded(WidgetTester tester) async {
        api.jobs = [job('q', JobPhaseDto.queued, done: 0)];
        await pump(tester, density: density, linux: linux);
        await tester.tap(find.byKey(const Key('cancelq')));
        await settle(tester);
        await settle(tester);
        expect(checks(), isEmpty);
      }

      Iterable<String> started() =>
          api.downloadCalls.where((c) => c.startsWith('downloadPack'));

      testWidgets('after_cancel_no_room_is_found_on_the_tap_$where', (
        tester,
      ) async {
        api.nextCheck = check(fits: false, need: 99999, free: 5100);
        await discarded(tester);
        await tester.tap(find.byKey(const Key('downloadButton')));
        await settle(tester);
        await settle(tester);
        expect(checks(), hasLength(1));
        expect(started(), isEmpty);
        expect(find.byKey(const Key('noRoom')), findsOneWidget);
      });

      testWidgets('after_cancel_mobile_data_is_still_said_$where', (
        tester,
      ) async {
        network = FakeNetworkState(true);
        await discarded(tester);
        expect(find.byKey(const Key('meteredWarning')), findsOneWidget);
        expect(find.byKey(const Key('downloadButton')), findsNothing);
        await tester.tap(find.byKey(const Key('useMobileDataButton')));
        await settle(tester);
        await settle(tester);
        expect(started(), ['downloadPack osm-kap baltic-kap metered=true']);
      });

      testWidgets('mobile_data_during_the_tap_check_holds_$where', (
        tester,
      ) async {
        await discarded(tester);
        final hold = Completer<void>();
        api.checkPackHold = hold.future;
        await tester.tap(find.byKey(const Key('downloadButton')));
        await settle(tester);
        network.set(true);
        await settle(tester);
        hold.complete();
        await settle(tester);
        await settle(tester);
        expect(started(), isEmpty);
        expect(find.byKey(const Key('useMobileDataButton')), findsOneWidget);
      });
    }
  }

  testWidgets('queued_job_with_nothing_on_disk_goes_unasked', (tester) async {
    api.jobs = [job('q', JobPhaseDto.queued, done: 0)];
    await pump(tester);
    await tester.tap(find.byKey(const Key('cancelq')));
    await settle(tester);
    expect(find.text('Remove the download?'), findsNothing);
    expect(api.downloadCalls, contains('cancelDownload q'));
  });

  testWidgets('a_discarded_job_does_not_come_back', (tester) async {
    api.jobs = [job('p', JobPhaseDto.paused)];
    await pump(tester);
    await tester.tap(find.byKey(const Key('cancelp')));
    await settleDialog(tester);
    await tester.tap(find.byKey(const Key('discardConfirmButton')));
    await settleDialog(tester);
    // The engine drops the job and says Failed("Cancelled").
    api.emitDownload(job('p', JobPhaseDto.failed, failed: 'Cancelled'));
    await settle(tester);
    expect(find.text('Cancelled'), findsNothing);
    expect(find.byKey(const Key('downloadButton')), findsOneWidget);
  });

  testWidgets('pack_kind_is_under_details', (tester) async {
    baltic = ChartRegion(
      key: 'ca',
      title: 'California',
      forms: [
        ChartForm(
          fixtureSources()[2],
          PackDto(
            id: 'california',
            name: 'California',
            bytes: mb(50),
            unpackedBytes: mb(120),
            bboxApprox: false,
            kind: 'state pack',
          ),
        ),
      ],
    );
    await pump(tester);
    await tester.tap(find.byKey(const Key('detailsButton')));
    await tester.pump();
    expect(find.text('state pack'), findsOneWidget);
  });

  testWidgets('credit_and_area_come_from_the_installed_charts', (tester) async {
    // No area and no credit in the list (NOAA): the installed pack has both.
    final noaa = source(
      'noaa-enc',
      'NOAA ENC',
      SourceFormatDto.s57,
      const [],
      publisher: 'NOAA',
    );
    baltic = ChartRegion(
      key: 'ca',
      title: 'California',
      forms: [ChartForm(noaa, pack('california', 'California', size: 50))],
    );
    api.installed = [
      const InstalledPackDto(
        folder: '/c/California',
        sourceId: 'noaa-enc',
        packId: 'california',
        attribution: 'NOAA Office of Coast Survey',
        licence: 'Public domain',
      ),
    ];
    api.chartList = [chart('/c/California/a.000')];
    PackBoxDto? shown;
    String? shownFolder;
    await pump(tester, onShow: (b, f) => (shown, shownFolder) = (b, f));
    expect(find.text('NOAA Office of Coast Survey'), findsOneWidget);
    await tester.tap(find.byKey(const Key('showOnChartButton')));
    expect(shown, box(11, 54, 29, 65));
    expect(shownFolder, '/c/California');
  });

  testWidgets('rough_box_is_said', (tester) async {
    baltic = ChartRegion(
      key: baltic.key,
      title: baltic.title,
      forms: [
        ChartForm(
          baltic.source,
          PackDto(
            id: 'baltic-kap',
            name: 'Baltic',
            bytes: mb(815),
            unpackedBytes: mb(1600),
            bbox: box(10, 53, 30, 66),
            bboxApprox: true,
          ),
        ),
      ],
    );
    await pump(tester);
    expect(find.text('The box is approximate.'), findsOneWidget);
  });

  testWidgets('still_map_shows_a_box_across_180', (tester) async {
    baltic = regionsOf(fixtureSources()).firstWhere((r) => r.title == 'Fiji');
    await pump(tester);
    final camera = MapCamera.of(
      tester.element(find.byKey(const Key('packOutlines'))),
    );
    // 170° E to 170° W: centred on the date line, the whole box in view.
    expect(camera.center.longitude.abs(), closeTo(180, 0.1));
    expect(camera.center.latitude, closeTo(-15, 0.5));
    expect(
      camera.pixelBounds.width *
          360 /
          (256 * camera.getZoomScale(camera.zoom, 0)),
      greaterThan(20),
    );
  });

  testWidgets('beside_the_chart_there_is_no_map', (tester) async {
    tester.view.physicalSize = const Size(360, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day),
        home: SidebarScope(
          navigatorOf: () => throw StateError('no sidebar navigator'),
          child: DownloadScreen(
            api: api,
            controller: controller,
            network: network,
            region: baltic,
          ),
        ),
      ),
    );
    await settle(tester);
    expect(find.byKey(const Key('packStillMap')), findsNothing);
    expect(find.byKey(const Key('downloadButton')), findsOneWidget);
  });
}

class _NoRemove extends FakeEngineApi {
  @override
  Future<int> removeLibrarySet(String path) async => throw const BridgeError(
    kind: BridgeErrorKind.busy,
    message: 'The folder is in use.',
  );
}
