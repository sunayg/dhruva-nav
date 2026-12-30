// SPDX-License-Identifier: GPL-3.0-or-later

// The job card in lists, the updates page and the Settings row of a
// downloaded set. Compact and Comfortable, Day, Dusk and Night, and as
// Linux.

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/downloads/downloads_list.dart';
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
    }
  }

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
