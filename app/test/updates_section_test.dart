// SPDX-License-Identifier: GPL-3.0-or-later

// "Check updates" on Settings › Charts: nothing is asked before the tap, the
// answer shows in place, and updates run on Wi-Fi only. Compact and
// Comfortable, Day, Dusk and Night, and as Linux.

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/my_charts_page.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_network_state.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'fakes/download_fixtures.dart';
import 'fakes/settings_deps.dart';

InstalledPackDto installed(String packId, String folder) => InstalledPackDto(
  folder: folder,
  sourceId: 'osm-kap',
  packId: packId,
  edition: '2026-01-02',
  attribution: '© OpenSeaMap',
  licence: 'ODbL',
);

PackUpdateDto update(
  InstalledPackDto pack, {
  bool newer = true,
  int bytes = 5,
  String? error,
}) => PackUpdateDto(pack: pack, newer: newer, length: mb(bytes), error: error);

/// The two size variants: Comfortable on Android, Compact on Linux.
const variants = [(UiDensity.comfortable, false), (UiDensity.compact, true)];

void main() {
  late FakeEngineApi api;
  late DownloadsController downloads;
  late FakeNetworkState network;
  late AnchorWatch watch;

  final baltic = installed('baltic-kap', '/c/Baltic');
  final north = installed('north-sea-kap', '/c/North Sea');

  setUp(() {
    api = FakeEngineApi()
      ..sources = fixtureSources()
      ..dirs = ['/c/Baltic', '/c/North Sea']
      ..installed = [baltic, north];
    downloads = DownloadsController(api: api);
    network = FakeNetworkState();
    watch = AnchorWatch(
      api: api,
      hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
    )..start();
  });
  tearDown(() async {
    watch.dispose();
    downloads.dispose();
    await network.close();
    await api.close();
  });

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 3; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Widget page(UiDensity density, ColourModeDto mode) => MaterialApp(
    theme: DhruvaTheme.of(mode, density: density),
    home: MyChartsPage(
      deps: settingsDeps(
        api: api,
        watch: watch,
        platform: FakeSettingsPlatform(),
        downloads: downloads,
        network: network,
      ),
    ),
  );

  Future<void> pump(
    WidgetTester tester, {
    UiDensity density = UiDensity.comfortable,
    bool linux = false,
    ColourModeDto mode = ColourModeDto.day,
  }) async {
    if (linux) {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
    }
    tester.view.physicalSize = const Size(500, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(page(density, mode));
    await settle(tester);
  }

  Finder k(String key) => find.byKey(Key(key));

  Future<void> tapKey(WidgetTester tester, String key) async {
    await tester.tap(k(key));
    await settle(tester);
  }

  bool enabled(WidgetTester tester, String key) =>
      tester
          .widget<ButtonStyleButton>(
            find.descendant(
              of: k(key),
              matching: find.bySubtype<ButtonStyleButton>(),
              matchRoot: true,
            ),
          )
          .onPressed !=
      null;

  Iterable<String> asked() =>
      api.downloadCalls.where((c) => c.startsWith('downloadPack'));

  testWidgets('no_check_button_without_downloaded_packs', (tester) async {
    api.installed = [];
    await pump(tester);
    expect(find.text('On this device'), findsOneWidget);
    expect(k('checkUpdatesButton'), findsNothing);
  });

  for (final mode in ColourModeDto.values) {
    for (final (density, linux) in variants) {
      final where = '${mode.name}_${density.name}';

      testWidgets('one_update_after_the_tap_only_$where', (tester) async {
        api.updates = [update(baltic), update(north, newer: false)];
        await pump(tester, density: density, linux: linux, mode: mode);
        expect(api.downloadCalls, isNot(contains('checkUpdates')));
        expect(find.text('Check updates'), findsOneWidget);
        final floor = DhruvaSizes.forDensity(density).tapFloor;
        expect(
          tester.getSize(k('checkUpdatesButton')).height,
          greaterThanOrEqualTo(floor),
        );
        await tapKey(tester, 'checkUpdatesButton');
        expect(find.text('1 update'), findsOneWidget);
        expect(find.text('5 MB to download'), findsOneWidget);
        expect(
          tester.getSize(k('updateAllButton')).height,
          greaterThanOrEqualTo(floor),
        );
        expect(downloads.newerOnServer, {'osm-kap/baltic-kap'});
        if (mode == ColourModeDto.night) {
          expect(find.byType(FilledButton), findsNothing);
        }
        await tapKey(tester, 'updateAllButton');
        expect(asked(), ['downloadPack osm-kap baltic-kap metered=false']);
      });

      testWidgets('mobile_data_waits_for_wifi_$where', (tester) async {
        api.updates = [update(baltic)];
        network = FakeNetworkState(true);
        await pump(tester, density: density, linux: linux, mode: mode);
        await tapKey(tester, 'checkUpdatesButton');
        expect(find.text('Updates wait for Wi-Fi.'), findsOneWidget);
        expect(enabled(tester, 'updateAllButton'), isFalse);
        await tester.tap(k('updateAllButton'), warnIfMissed: false);
        await settle(tester);
        expect(asked(), isEmpty);
        network.set(false);
        await settle(tester);
        expect(find.text('Updates wait for Wi-Fi.'), findsNothing);
        expect(enabled(tester, 'updateAllButton'), isTrue);
      });
    }
  }

  testWidgets('several_updates_queue_one_after_another', (tester) async {
    api
      ..updates = [update(baltic), update(north, bytes: 7)]
      ..nextJobId = 'j1';
    await pump(tester);
    await tapKey(tester, 'checkUpdatesButton');
    expect(find.text('2 updates'), findsOneWidget);
    expect(find.text('12 MB to download'), findsOneWidget);
    await tapKey(tester, 'updateAllButton');
    expect(asked(), [
      'downloadPack osm-kap baltic-kap metered=false',
      'downloadPack osm-kap north-sea-kap metered=false',
    ]);
  });

  for (final (density, linux) in variants) {
    testWidgets('a_removed_pack_is_no_longer_offered ${density.name}', (
      tester,
    ) async {
      api.updates = [update(baltic), update(north, bytes: 7)];
      await pump(tester, density: density, linux: linux);
      await tapKey(tester, 'checkUpdatesButton');
      expect(find.text('2 updates'), findsOneWidget);
      // Removed on its folder page: the engine says the charts changed.
      api
        ..installed = [north]
        ..dirs = ['/c/North Sea']
        ..emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
      await settle(tester);
      expect(find.text('1 update'), findsOneWidget);
      expect(find.text('7 MB to download'), findsOneWidget);
      expect(downloads.newerOnServer, {'osm-kap/north-sea-kap'});
      await tapKey(tester, 'updateAllButton');
      expect(asked(), ['downloadPack osm-kap north-sea-kap metered=false']);
    });
  }

  testWidgets('a_pack_removed_during_the_check_is_not_offered', (tester) async {
    api
      ..updates = [update(baltic)]
      ..holdCheckUpdates();
    await pump(tester);
    await tapKey(tester, 'checkUpdatesButton');
    api
      ..installed = [north]
      ..emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
    await settle(tester);
    api.releaseCheckUpdates();
    await settle(tester);
    expect(k('updateAllButton'), findsNothing);
    expect(downloads.newerOnServer, isEmpty);
  });

  testWidgets('progress_is_the_card_and_a_finished_one_goes', (tester) async {
    api.updates = [update(baltic)];
    await pump(tester);
    await tapKey(tester, 'checkUpdatesButton');
    DownloadJobDto job(JobPhaseDto phase) => DownloadJobDto(
      id: 'u1',
      sourceId: 'osm-kap',
      packId: 'baltic-kap',
      name: 'Baltic',
      phase: phase,
      doneBytes: mb(1),
      totalBytes: mb(5),
      isUpdate: true,
      onlyUnpackLeft: false,
      keptAfterCancel: false,
      waitingForScan: false,
    );
    api.emitDownload(job(JobPhaseDto.downloading));
    await settle(tester);
    expect(k('card_u1'), findsOneWidget);
    expect(k('updateAllButton'), findsNothing);
    expect(find.text('Everything is up to date.'), findsNothing);
    api.emitDownload(job(JobPhaseDto.done));
    await settle(tester);
    expect(k('card_u1'), findsNothing);
    expect(k('updateAllButton'), findsNothing);
    expect(find.text('Everything is up to date.'), findsOneWidget);
    expect(downloads.newerOnServer, isEmpty);
  });

  testWidgets('the_answer_stays_when_a_folder_appears', (tester) async {
    api.updates = [update(baltic)];
    await pump(tester);
    await tapKey(tester, 'checkUpdatesButton');
    api.dirs = [...api.dirs, '/c/New'];
    api.chartErrorList = const [
      ChartErrorDto(
        path: '/c/New/a.kap',
        message: 'bad header',
        noAccess: false,
        kind: ChartProblemDto.unreadable,
      ),
    ];
    api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
    await settle(tester);
    expect(find.text('New'), findsOneWidget);
    expect(find.text('1 update'), findsOneWidget);
  });

  testWidgets('nothing_newer_is_up_to_date', (tester) async {
    api.updates = [update(baltic, newer: false), update(north, newer: false)];
    await pump(tester);
    await tapKey(tester, 'checkUpdatesButton');
    expect(find.text('Everything is up to date.'), findsOneWidget);
    expect(k('updateAllButton'), findsNothing);
  });

  testWidgets('a_pack_that_could_not_be_checked_is_named', (tester) async {
    api.updates = [
      update(baltic, newer: false),
      update(north, newer: false, error: 'The server stopped responding.'),
    ];
    await pump(tester);
    await tapKey(tester, 'checkUpdatesButton');
    expect(
      find.text('Could not check North Sea. The server stopped responding.'),
      findsOneWidget,
    );
    expect(find.text('Everything is up to date.'), findsNothing);
  });

  testWidgets('a_failed_check_is_said_in_the_engines_words', (tester) async {
    api.downloadErrors['checkUpdates'] = const BridgeError(
      kind: BridgeErrorKind.noAnswer,
      message: 'The server stopped responding. Try again.',
    );
    await pump(tester);
    await tapKey(tester, 'checkUpdatesButton');
    expect(
      find.text('The server stopped responding. Try again.'),
      findsOneWidget,
    );
    expect(enabled(tester, 'checkUpdatesButton'), isTrue);
  });

  for (final (density, linux) in variants) {
    testWidgets('a_server_that_fails_is_said_in_plain_words ${density.name}', (
      tester,
    ) async {
      await pump(tester, density: density, linux: linux);
      for (final (kind, shown) in [
        (
          BridgeErrorKind.unreachable,
          "Can't reach the chart list. Check the internet and try again.",
        ),
        (
          BridgeErrorKind.serverError,
          "Can't check for updates. Try again later.",
        ),
      ]) {
        api.downloadErrors['checkUpdates'] = BridgeError(
          kind: kind,
          message: 'proxy answered 403',
        );
        await tapKey(tester, 'checkUpdatesButton');
        expect(find.text(shown), findsOneWidget);
        expect(find.textContaining('403'), findsNothing);
      }
    });

    testWidgets('an_update_that_cannot_start_is_plain ${density.name}', (
      tester,
    ) async {
      api
        ..updates = [update(baltic)]
        ..downloadErrors['downloadPack'] = const BridgeError(
          kind: BridgeErrorKind.unreachable,
          message: 'proxy answered 403',
        );
      await pump(tester, density: density, linux: linux);
      await tapKey(tester, 'checkUpdatesButton');
      await tapKey(tester, 'updateAllButton');
      expect(
        find.text(
          "Baltic: Can't reach the chart server. Check the internet and try "
          'again.',
        ),
        findsOneWidget,
      );
    });
  }

  testWidgets('a_refused_update_is_said_and_the_rest_go_on', (tester) async {
    api
      ..updates = [update(baltic), update(north)]
      ..downloadErrors['downloadPack'] = const BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'Updates wait for Wi-Fi',
      );
    await pump(tester);
    await tapKey(tester, 'checkUpdatesButton');
    await tapKey(tester, 'updateAllButton');
    expect(asked(), hasLength(2));
    expect(find.text('Baltic: Updates wait for Wi-Fi'), findsOneWidget);
  });

  testWidgets('no_update_until_the_network_answers', (tester) async {
    api.updates = [update(baltic)];
    network.hold();
    await pump(tester);
    await tapKey(tester, 'checkUpdatesButton');
    expect(enabled(tester, 'updateAllButton'), isFalse);
    network.release(false);
    await settle(tester);
    expect(enabled(tester, 'updateAllButton'), isTrue);
  });

  for (final density in UiDensity.values) {
    // #98: with no way to tell the network type, the user may still update.
    testWidgets('unknown_network_asks_first ${density.name}', (tester) async {
      api.updates = [update(baltic)];
      network.unknownNetwork = true;
      await pump(tester, density: density, linux: true);
      await tapKey(tester, 'checkUpdatesButton');
      await tapKey(tester, 'updateAllButton');
      expect(
        find.text("Can't tell if this is Wi-Fi. Don't update on mobile data."),
        findsOne,
      );
      await tapKey(tester, 'confirmCancel');
      expect(asked(), isEmpty);
      await tapKey(tester, 'updateAllButton');
      await tapKey(tester, 'updateAnywayOk');
      expect(asked(), ['downloadPack osm-kap baltic-kap metered=false']);
    });
  }

  testWidgets('a_second_check_waits_for_the_first', (tester) async {
    api
      ..updates = [update(baltic)]
      ..holdCheckUpdates();
    await pump(tester);
    await tapKey(tester, 'checkUpdatesButton');
    expect(find.text('Checking…'), findsOneWidget);
    expect(enabled(tester, 'checkUpdatesButton'), isFalse);
    api.releaseCheckUpdates();
    await settle(tester);
    expect(find.text('1 update'), findsOneWidget);
  });

  testWidgets('leaving_the_page_drops_the_answer', (tester) async {
    api
      ..updates = [update(baltic)]
      ..holdCheckUpdates();
    await pump(tester);
    await tapKey(tester, 'checkUpdatesButton');
    await tester.pumpWidget(const SizedBox());
    api.releaseCheckUpdates();
    await settle(tester);
    expect(tester.takeException(), isNull);
    expect(downloads.newerOnServer, isEmpty);
    await tester.pumpWidget(page(UiDensity.comfortable, ColourModeDto.day));
    await settle(tester);
    expect(find.text('1 update'), findsNothing);
  });
}
