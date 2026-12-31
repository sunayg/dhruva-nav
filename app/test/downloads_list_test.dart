// SPDX-License-Identifier: GPL-3.0-or-later

// The job card in lists. Compact and Comfortable, Day, Dusk and Night,
// and as Linux.

import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/downloads/downloads_list.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/download_fixtures.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_network_state.dart';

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
  List<String> cancelled = const [],
  num bytes = 1600,
}) => DoneCountsDto(
  added: BigInt.from(added),
  skipped: BigInt.from(skipped),
  cancelled: cancelled,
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

  /// The cards of the controller's jobs, as a list page shows them.
  Future<void> pumpCards(
    WidgetTester tester, {
    required ColourModeDto mode,
    required UiDensity density,
    required bool linux,
    required List<String> tapped,
    bool metered = false,
    double textScale = 1,
    Size size = const Size(500, 2000),
  }) async {
    linuxIf(linux);
    sizeView(tester, size);
    tester.platformDispatcher.textScaleFactorTestValue = textScale;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: Scaffold(
          body: ListenableBuilder(
            listenable: controller,
            builder: (_, _) => ListView(
              children: [
                for (final j in controller.jobs)
                  JobCard(
                    job: j,
                    controller: controller,
                    metered: metered,
                    onTap: () => tapped.add(j.id),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
    await controller.load();
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> settle(WidgetTester tester) async {
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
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

  for (final mode in ColourModeDto.values) {
    for (final (density, linux) in variants) {
      final where = '${mode.name}_${density.name}';

      testWidgets('cards_say_it_in_one_line_and_open_$where', (tester) async {
        api.jobs = [
          job('a', JobPhaseDto.downloading, done: 100),
          job('q', JobPhaseDto.queued, name: 'Biscay', done: 0, total: 400),
          job(
            'u',
            JobPhaseDto.paused,
            why: PauseWhyDto.noInternet,
            isUpdate: true,
          ),
          job(
            'f',
            JobPhaseDto.failed,
            done: 0,
            failed: 'Download damaged: L12-8-8_12.kap',
          ),
          job(
            'z',
            JobPhaseDto.paused,
            done: 316,
            total: 316,
            why: PauseWhyDto.noRoom,
          ),
          job('d', JobPhaseDto.done, counts: counts()),
        ];
        final tapped = <String>[];
        await pumpCards(
          tester,
          mode: mode,
          density: density,
          linux: linux,
          metered: true,
          tapped: tapped,
        );
        for (final line in [
          '100 of 815 MB',
          'Waiting · starts after OpenSeaMap Baltic',
          '342 of 815 MB · Waiting for Wi-Fi',
          'Download damaged: L12-8-8_12.kap',
          'Not enough space. The download is kept.',
          '300 charts added',
        ]) {
          expect(find.text(line), findsOneWidget);
        }
        // The buttons are on the job's page, not here.
        expect(find.byType(FilledButton), findsNothing);
        expect(find.byType(OutlinedButton), findsNothing);
        now = now.add(const Duration(seconds: 10));
        api.emitDownload(job('a', JobPhaseDto.downloading, done: 141));
        await settle(tester);
        expect(
          find.text('141 of 815 MB · 4.1 MB/s · About 3 min left'),
          findsOneWidget,
        );
        await tester.tap(find.byKey(const Key('job_a')));
        expect(tapped, ['a']);
        expectTapFloor(tester, density);
        if (mode == ColourModeDto.night) {
          expectNoWhite(tester, find.byType(Scaffold));
        }
      });

      testWidgets('cards_fit_large_text_$where', (tester) async {
        api.jobs = [
          job('a', JobPhaseDto.downloading),
          job('p', JobPhaseDto.paused, why: PauseWhyDto.noAnswer),
        ];
        await pumpCards(
          tester,
          mode: mode,
          density: density,
          linux: linux,
          textScale: 2,
          size: const Size(360, 640),
          tapped: [],
        );
        expect(tester.takeException(), isNull);
      });
    }
  }
}
