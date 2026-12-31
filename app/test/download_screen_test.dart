// SPDX-License-Identifier: GPL-3.0-or-later

// The Download page before a download: the format choice, sizes, no room,
// mobile data, no internet and replacing. Compact and Comfortable, Day,
// Dusk and Night, and as Linux. After the download starts:
// download_job_page_test.dart.

import 'dart:async';

import 'package:dhruva/downloads/download_screen.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/download_fixtures.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_network_state.dart';

/// Its size check fails with something that is not a [BridgeError].
class _ThrowingApi extends FakeEngineApi {
  @override
  Future<PackCheckDto> checkPack(String sourceId, String packId) =>
      throw StateError('boom');
}

void main() {
  late FakeEngineApi api;
  late DownloadsController controller;
  late FakeNetworkState network;
  late ChartRegion baltic;

  /// The colour mode of the group of tests that runs.
  var theme = ColourModeDto.day;

  setUp(() {
    api = FakeEngineApi();
    controller = DownloadsController(api: api);
    network = FakeNetworkState();
    baltic = regionsOf(fixtureSources())
        .firstWhere((r) => r.key == 'OpenSeaMap|baltic');
    api.nextCheck = check();
  });
  tearDown(() async {
    debugDefaultTargetPlatformOverride = null;
    controller.dispose();
    await network.close();
    await api.close();
  });

  Future<void> pump(
    WidgetTester tester, {
    UiDensity density = UiDensity.comfortable,
    ColourModeDto? mode,
    bool linux = false,
    ChartRegion? region,
    Size size = const Size(500, 1400),
  }) async {
    mode ??= theme;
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
          region: region ?? baltic,
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  String text(WidgetTester tester, String key) =>
      tester.widget<Text>(find.byKey(Key(key))).data!;

  bool enabled(WidgetTester tester, String key) =>
      tester.widget<FilledButton>(find.byKey(Key(key))).onPressed != null;

  Future<void> details(WidgetTester tester) async {
    await tester.ensureVisible(find.byKey(const Key('detailsButton')));
    await tester.tap(find.byKey(const Key('detailsButton')));
    await tester.pump();
  }

  Future<void> choose(WidgetTester tester, int form) async {
    await tester.tap(find.byKey(Key('form$form')));
    await tester.pump();
    await tester.pump();
  }

  List<String> checks() =>
      api.downloadCalls.where((c) => c.startsWith('checkPack')).toList();

  for (final density in densities) {
    for (final linux in [false, true]) {
      testWidgets('large_text_on_a_phone_${density.name}_$linux', (
        tester,
      ) async {
        network = FakeNetworkState(true);
        api.nextCheck = check(fits: false, need: 99999, free: 5100);
        tester.platformDispatcher.textScaleFactorTestValue = 2;
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        await pump(
          tester,
          density: density,
          linux: linux,
          size: const Size(360, 640),
        );
        expect(tester.takeException(), isNull, reason: 'no overflow');
        // The buttons stay on screen; the rest scrolls.
        for (final k in ['useMobileDataButton', 'waitForWifiButton']) {
          expect(
            tester.getRect(find.byKey(Key(k))).bottom,
            lessThanOrEqualTo(640),
          );
        }
        await tester.scrollUntilVisible(
          find.byKey(const Key('detailsButton')),
          100,
          scrollable: find.byType(Scrollable).first,
        );
        await details(tester);
        await tester.drag(
          find.byKey(const Key('downloadBody')),
          const Offset(0, -2000),
        );
        await tester.pump();
        expect(tester.takeException(), isNull, reason: 'no overflow');
      });
    }
  }

  testWidgets('any_error_in_the_check_is_shown_with_try_again', (tester) async {
    await api.close();
    api = _ThrowingApi();
    controller = DownloadsController(api: api);
    await pump(tester);
    expect(find.byKey(const Key('checking')), findsNothing);
    expect(find.textContaining('boom'), findsOneWidget);
    expect(enabled(tester, 'downloadButton'), isFalse);
    expect(find.byKey(const Key('tryAgainButton')), findsOneWidget);
  });

  testWidgets('one_server_call_at_a_time', (tester) async {
    // The engine says Busy to a second call: the screen's own calls wait
    // for each other, and Download and Try again are off meanwhile.
    final hold = Completer<void>();
    api.checkPackHold = hold.future;
    await pump(tester);
    await details(tester);
    await choose(tester, 1);
    expect(checks(), ['checkPack osm-kap baltic-kap']);
    expect(enabled(tester, 'downloadButton'), isFalse);
    api.checkPackHold = null;
    hold.complete();
    await tester.pump();
    await tester.pump();
    await tester.pump();
    expect(checks(), [
      'checkPack osm-kap baltic-kap',
      'checkPack osm-mbtiles baltic-mbtiles',
    ]);
    expect(enabled(tester, 'downloadButton'), isTrue);
  });

  testWidgets('busy_is_shown_as_it_is', (tester) async {
    api.downloadErrors['checkPack'] = const BridgeError(
      kind: BridgeErrorKind.busy,
      message: 'Still checking. Try again soon.',
    );
    await pump(tester);
    expect(
      find.textContaining('Still checking. Try again soon.'),
      findsOneWidget,
    );
    expect(find.byKey(const Key('tryAgainButton')), findsOneWidget);
  });

  for (final groupMode in ColourModeDto.values) {
    group(groupMode.name, () {
      setUp(() => theme = groupMode);
      for (final density in densities) {
        for (final linux in [false, true]) {
          final where = '${density.name}_${linux ? 'linux' : 'default'}';

          testWidgets('shows_the_pack_$where', (tester) async {
            await pump(tester, density: density, linux: linux);
            expect(
              text(tester, 'sourceLine'),
              'OpenSeaMap · for planning only',
            );
            expect(find.text('Not official'), findsOneWidget);
            expect(find.textContaining('for planning only'), findsOneWidget);
            expect(
              find.text('"$osmWarning"'),
              findsOneWidget,
              reason: 'the source warning, quoted',
            );
            expect(find.byKey(const Key('packStillMap')), findsOneWidget);
            expect(find.byKey(const Key('packCross')), findsNothing);
            expect(text(tester, 'downloadSize'), '815 MB');
            expect(text(tester, 'unpackedSize'), '1.6 GB');
            expect(text(tester, 'freeSpace'), '23.4 GB');
            expect(find.byKey(const Key('licence')), findsNothing);
            await details(tester);
            expect(find.text('KAP'), findsOneWidget);
            expect(find.text('MBTiles'), findsOneWidget);
            expect(find.text('KAP is the smaller download.'), findsOneWidget);
            expect(text(tester, 'edition'), '25 May 2026');
            expect(text(tester, 'licence'), 'CC BY-SA 2.0 · ODbL');
            expect(text(tester, 'savedTo'), 'Charts / OpenSeaMap Baltic');
            expect(find.text(uninstallDownloadsLine), findsOneWidget);
            expect(enabled(tester, 'downloadButton'), isTrue);
          });

          testWidgets('no_folder_before_the_check_answers_$where', (
            tester,
          ) async {
            // The pack's name is its title, not the folder's name.
            api.checkPackHold = Completer<void>().future;
            await pump(tester, density: density, linux: linux);
            await details(tester);
            expect(find.byKey(const Key('checking')), findsOneWidget);
            expect(find.text('Checking size…'), findsOneWidget);
            expect(find.byKey(const Key('savedTo')), findsNothing);
          });

          testWidgets('open_pack_checks_size_once_$where', (tester) async {
            await pump(tester, density: density, linux: linux);
            expect(checks(), ['checkPack osm-kap baltic-kap']);
            expect(find.textContaining('Size checked'), findsNothing);
            expect(find.textContaining('unpacked after'), findsNothing);
            // Redraws and a network change do not ask again.
            network.set(false);
            await tester.pump();
            await tester.pump(const Duration(seconds: 1));
            expect(checks(), hasLength(1));
            // Nothing was started.
            expect(
              api.downloadCalls.where((c) => c.startsWith('downloadPack')),
              isEmpty,
            );
          });

          testWidgets('form_choice_switches_sizes_$where', (tester) async {
            await pump(tester, density: density, linux: linux);
            expect(text(tester, 'downloadSize'), '815 MB');
            await details(tester);
            api.nextCheck = check(
              download: 1830,
              unpacked: 1830,
              dest: 'OpenSeaMap Baltic',
              replaces: null,
            );
            await choose(tester, 1);
            expect(checks(), [
              'checkPack osm-kap baltic-kap',
              'checkPack osm-mbtiles baltic-mbtiles',
            ]);
            expect(text(tester, 'downloadSize'), '1.8 GB');
            expect(text(tester, 'unpackedSize'), '1.8 GB');
            expect(find.textContaining('unpacked after'), findsNothing);
            // Back to the first form: its answer is kept, nobody is asked.
            await tester.tap(find.byKey(const Key('form0')));
            await tester.pump();
            expect(text(tester, 'downloadSize'), '815 MB');
            expect(checks(), hasLength(2));
            // Download the single file.
            await tester.tap(find.byKey(const Key('form1')));
            await tester.pump();
            await tester.tap(find.byKey(const Key('downloadButton')));
            await tester.pump();
            expect(
              api.downloadCalls.where((c) => c.startsWith('downloadPack')),
              ['downloadPack osm-mbtiles baltic-mbtiles metered=false'],
            );
          });

          testWidgets('no_room_disables_download_$where', (tester) async {
            api.nextCheck = check(
              download: 2200,
              unpacked: 4300,
              free: 5100,
              fits: false,
              need: 6700,
            );
            await pump(tester, density: density, linux: linux);
            expect(
              find.text('Not enough space. Free up 1.6 GB first.'),
              findsOneWidget,
            );
            expect(enabled(tester, 'downloadButton'), isFalse);
            await tester.tap(
              find.byKey(const Key('downloadButton')),
              warnIfMissed: false,
            );
            await tester.pump();
            expect(
              api.downloadCalls.where((c) => c.startsWith('downloadPack')),
              isEmpty,
            );
            // Space freed in another app: Try again sees it.
            api.nextCheck = check();
            await tester.tap(find.byKey(const Key('tryAgainButton')));
            await tester.pump();
            await tester.pump();
            expect(checks(), hasLength(2));
            expect(find.byKey(const Key('noRoom')), findsNothing);
            expect(find.byKey(const Key('tryAgainButton')), findsNothing);
            expect(enabled(tester, 'downloadButton'), isTrue);
          });

          testWidgets('metered_warning_and_choice_$where', (tester) async {
            network = FakeNetworkState(true);
            await pump(tester, density: density, linux: linux);
            expect(
              find.text('815 MB on mobile data. Wait for Wi-Fi?'),
              findsOneWidget,
            );
            expect(find.byKey(const Key('downloadButton')), findsNothing);
            expect(find.text('Download'), findsOneWidget);
            expect(find.text('Wait'), findsOneWidget);
            await tester.tap(find.byKey(const Key('useMobileDataButton')));
            await tester.pump();
            expect(
              api.downloadCalls.where((c) => c.startsWith('downloadPack')),
              ['downloadPack osm-kap baltic-kap metered=true'],
            );
          });

          testWidgets('metered_wait_for_wifi_holds_only_this_job_$where', (
            tester,
          ) async {
            network = FakeNetworkState(true);
            await pump(tester, density: density, linux: linux);
            await tester.tap(find.byKey(const Key('waitForWifiButton')));
            await tester.pumpAndSettle();
            // Held for Wi-Fi by the engine, this job only. The engine is
            // not told the network is metered: on a network of unknown
            // type that would hold updates and other jobs for good (#121).
            final calls = api.downloadCalls;
            expect(calls.where((c) => c.startsWith('downloadPack')), [
              'downloadPack osm-kap baltic-kap metered=false wifi',
            ]);
            expect(calls.where((c) => c.startsWith('setMetered')), isEmpty);
          });

          testWidgets('metered_and_no_room_both_off_$where', (tester) async {
            network = FakeNetworkState(true);
            api.nextCheck = check(fits: false, need: 99999, free: 5100);
            await pump(tester, density: density, linux: linux);
            expect(enabled(tester, 'useMobileDataButton'), isFalse);
            expect(
              find.textContaining(
                RegExp(r'^Not enough space\. Free up \d[\d.]* [MG]B first\.$'),
              ),
              findsOneWidget,
            );
          });

          testWidgets('network_turns_metered_while_open_$where', (
            tester,
          ) async {
            await pump(tester, density: density, linux: linux);
            expect(find.byKey(const Key('meteredWarning')), findsNothing);
            network.set(true);
            await tester.pump();
            await tester.pump();
            expect(find.byKey(const Key('meteredWarning')), findsOneWidget);
            expect(find.byKey(const Key('downloadButton')), findsNothing);
          });

          testWidgets('offline_shows_saved_sizes_$where', (tester) async {
            api.downloadErrors['checkPack'] = const BridgeError(
              kind: BridgeErrorKind.noInternet,
              message: 'No internet.',
            );
            await pump(tester, density: density, linux: linux);
            expect(find.textContaining('No internet.'), findsOneWidget);
            // The saved list's sizes, no free space (nobody measured it).
            expect(text(tester, 'downloadSize'), '815 MB');
            expect(text(tester, 'unpackedSize'), '1.6 GB');
            expect(find.byKey(const Key('freeSpace')), findsNothing);
            expect(enabled(tester, 'downloadButton'), isFalse);
            // Try again asks once more, and works when the network is back.
            api.downloadErrors.clear();
            await tester.tap(find.byKey(const Key('tryAgainButton')));
            await tester.pump();
            await tester.pump();
            expect(checks(), hasLength(2));
            expect(find.textContaining('No internet.'), findsNothing);
            expect(enabled(tester, 'downloadButton'), isTrue);
          });

          testWidgets('server_stopped_responding_$where', (tester) async {
            // A server that stops answering is not "No internet" (#100).
            api.downloadErrors['checkPack'] = const BridgeError(
              kind: BridgeErrorKind.noAnswer,
              message: 'The server stopped responding. Try again.',
            );
            await pump(tester, density: density, linux: linux);
            expect(
              find.text('The server stopped responding. Try again.'),
              findsOneWidget,
            );
            expect(find.byKey(const Key('noInternet')), findsNothing);
            expect(find.textContaining('No internet.'), findsNothing);
            expect(find.byKey(const Key('tryAgainButton')), findsOneWidget);
          });

          testWidgets('a_server_that_fails_is_said_in_plain_words_$where', (
            tester,
          ) async {
            for (final (kind, shown) in [
              (
                BridgeErrorKind.serverError,
                'OpenSeaMap answered with an error. Try again later.',
              ),
              (
                BridgeErrorKind.unreachable,
                "Can't reach OpenSeaMap. Check the internet and try again.",
              ),
              (
                BridgeErrorKind.badArchive,
                "This download can't be used. Try again later.",
              ),
            ]) {
              api.downloadErrors['checkPack'] = BridgeError(
                kind: kind,
                message: 'proxy answered 403 for ${kind.name}',
              );
              await tester.pumpWidget(const SizedBox());
              await pump(tester, density: density, linux: linux);
              expect(find.text(shown), findsOneWidget);
              expect(find.textContaining('403'), findsNothing);
              expect(enabled(tester, 'downloadButton'), isFalse);
              await details(tester);
              expect(find.text('Reason'), findsOneWidget);
              expect(
                text(tester, 'failReason'),
                'proxy answered 403 for ${kind.name}',
              );
            }
          });

          testWidgets('a_failed_start_gives_its_reason_$where', (tester) async {
            api.downloadErrors['downloadPack'] = const BridgeError(
              kind: BridgeErrorKind.unreachable,
              message: 'CONNECT proxy failed: 403',
            );
            await pump(tester, density: density, linux: linux);
            await details(tester);
            expect(find.byKey(const Key('failReason')), findsNothing);
            await tester.tap(find.byKey(const Key('downloadButton')));
            await tester.pump();
            await tester.pump();
            expect(
              find.text(
                "Can't reach OpenSeaMap. Check the internet and try again.",
              ),
              findsOneWidget,
            );
            expect(text(tester, 'failReason'), 'CONNECT proxy failed: 403');
          });

          testWidgets('the_publisher_is_named_short_$where', (tester) async {
            api.downloadErrors['checkPack'] = const BridgeError(
              kind: BridgeErrorKind.serverError,
              message: 'The server answered 503.',
            );
            final noaa = regionsOf([
              source(
                'noaa-enc',
                'NOAA ENC',
                SourceFormatDto.s57,
                [pack('ri', 'Rhode Island', size: 9)],
                publisher: 'NOAA Office of Coast Survey',
                official: true,
                planningOnly: false,
              ),
            ]).single;
            await pump(tester, density: density, linux: linux, region: noaa);
            expect(
              find.text('NOAA answered with an error. Try again later.'),
              findsOneWidget,
            );
          });

          testWidgets('no_reason_when_the_text_says_it_all_$where', (
            tester,
          ) async {
            for (final kind in [
              BridgeErrorKind.busy,
              BridgeErrorKind.noInternet,
            ]) {
              api.downloadErrors['checkPack'] = BridgeError(
                kind: kind,
                message: 'No internet.',
              );
              await tester.pumpWidget(const SizedBox());
              await pump(tester, density: density, linux: linux);
              await details(tester);
              expect(find.byKey(const Key('failReason')), findsNothing);
              expect(find.text('Reason'), findsNothing);
            }
          });

          testWidgets('a_long_reason_wraps_at_large_text_$where', (
            tester,
          ) async {
            api.downloadErrors['checkPack'] = BridgeError(
              kind: BridgeErrorKind.unreachable,
              message: 'CONNECT proxy failed: ${'x' * 120} and more words',
            );
            tester.platformDispatcher.textScaleFactorTestValue = 2;
            addTearDown(
              tester.platformDispatcher.clearTextScaleFactorTestValue,
            );
            await pump(
              tester,
              density: density,
              linux: linux,
              size: const Size(360, 1400),
            );
            Future<void> scrollTo(String key) => tester.scrollUntilVisible(
              find.byKey(Key(key)),
              100,
              scrollable: find.byType(Scrollable).first,
            );
            await scrollTo('detailsButton');
            await tester.pump();
            await details(tester);
            await scrollTo('failReason');
            expect(tester.takeException(), isNull, reason: 'no overflow');
            final reason = find.byKey(const Key('failReason'));
            expect(tester.getSize(reason).width, lessThanOrEqualTo(360));
            // Under its label, not beside it.
            expect(
              tester.getTopLeft(reason).dy,
              greaterThanOrEqualTo(
                tester.getBottomLeft(find.text('Reason')).dy,
              ),
            );
          });

          testWidgets('download_error_stays_on_screen_$where', (tester) async {
            api.downloadErrors['downloadPack'] = const BridgeError(
              kind: BridgeErrorKind.busy,
              message: 'Another change to your charts is running.',
            );
            await pump(tester, density: density, linux: linux);
            await tester.tap(find.byKey(const Key('downloadButton')));
            await tester.pump();
            await tester.pump();
            expect(
              find.text('Another change to your charts is running.'),
              findsOneWidget,
            );
            expect(find.byType(DownloadScreen), findsOneWidget);
          });

          testWidgets('replacing_asks_first_$where', (tester) async {
            api.nextCheck = check(replaces: 'OpenSeaMap Baltic');
            await pump(tester, density: density, linux: linux);
            expect(
              find.text('Replaces the charts in OpenSeaMap Baltic.'),
              findsOne,
            );
            await tester.tap(find.byKey(const Key('downloadButton')));
            await tester.pumpAndSettle();
            expect(find.text('Replace OpenSeaMap Baltic?'), findsOneWidget);
            expect(
              find.text(
                'The old charts stay in use until the new ones are ready.',
              ),
              findsOneWidget,
            );
            expect(
              api.downloadCalls.where((c) => c.startsWith('downloadPack')),
              isEmpty,
            );
            await tester.tap(find.byKey(const Key('confirmDeleteButton')));
            await tester.pumpAndSettle();
            expect(
              api.downloadCalls.where((c) => c.startsWith('downloadPack')),
              ['downloadPack osm-kap baltic-kap metered=false replace'],
            );
          });

          testWidgets('old_size_check_still_asks_replace_$where', (
            tester,
          ) async {
            // #99: the size check ran before the other form's folder was
            // there; the engine asks for a yes, and so does the screen.
            api.replaceNeeded = 'OpenSeaMap Baltic';
            await pump(tester, density: density, linux: linux);
            expect(find.byKey(const Key('replaces')), findsNothing);
            await tester.tap(find.byKey(const Key('downloadButton')));
            await tester.pumpAndSettle();
            expect(find.text('Replace OpenSeaMap Baltic?'), findsOneWidget);
            final floor = DhruvaSizes.forDensity(density).tapFloor;
            for (final k in ['cancelButton', 'confirmDeleteButton']) {
              expect(
                tester.getSize(find.byKey(Key(k)).last).height,
                greaterThanOrEqualTo(floor),
              );
            }
            // No: nothing starts, the screen stays.
            await tester.tap(find.byKey(const Key('cancelButton')).last);
            await tester.pumpAndSettle();
            expect(find.byType(DownloadScreen), findsOneWidget);
            expect(enabled(tester, 'downloadButton'), isTrue);
            // Yes: started with the yes.
            await tester.tap(find.byKey(const Key('downloadButton')));
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('confirmDeleteButton')));
            await tester.pumpAndSettle();
            expect(
              api.downloadCalls.where((c) => c.startsWith('downloadPack')),
              [
                'downloadPack osm-kap baltic-kap metered=false',
                'downloadPack osm-kap baltic-kap metered=false',
                'downloadPack osm-kap baltic-kap metered=false replace',
              ],
            );
            // The page stays open, and no second download meanwhile.
            expect(find.byType(DownloadScreen), findsOneWidget);
            expect(enabled(tester, 'downloadButton'), isFalse);
          });

          testWidgets('one_form_has_no_choice_$where', (tester) async {
            final noaa = regionsOf(fixtureSources())
                .firstWhere((r) => r.title == 'California');
            api.nextCheck = check(
              download: 50,
              unpacked: 120,
              dest: 'NOAA California',
            );
            await pump(tester, density: density, linux: linux, region: noaa);
            await details(tester);
            expect(find.byKey(const Key('form0')), findsNothing);
            expect(text(tester, 'format'), 'S-57');
            expect(text(tester, 'sourceLine'), 'Official, NOAA');
            expect(find.textContaining('for planning only'), findsNothing);
            expect(find.byKey(const Key('sourceWarning')), findsNothing);
          });

          testWidgets('tap_targets_min_size_$where', (tester) async {
            api.nextCheck = check(fits: false, need: 99999, free: 5100);
            network = FakeNetworkState(true);
            await pump(tester, density: density, linux: linux);
            await details(tester);
            final floor = DhruvaSizes.forDensity(density).tapFloor;
            expect(floor, density == UiDensity.compact ? 40 : 48);
            final tappable = find.byWidgetPredicate(
              (w) =>
                  w is FilledButton ||
                  w is OutlinedButton ||
                  w is TextButton ||
                  w is IconButton ||
                  (w is InkWell && w.onTap != null),
            );
            expect(tappable, findsWidgets);
            for (final e in tappable.evaluate()) {
              final size = tester.getSize(find.byWidget(e.widget));
              expect(
                size.height,
                greaterThanOrEqualTo(floor),
                reason: '${e.widget}',
              );
              expect(
                size.width,
                greaterThanOrEqualTo(floor),
                reason: '${e.widget}',
              );
            }
          });

          if (groupMode == ColourModeDto.night) {
            testWidgets('night_has_no_white_$where', (tester) async {
              api.nextCheck = check(
                fits: false,
                need: 99999,
                free: 5100,
                replaces: 'OpenSeaMap Baltic',
              );
              network = FakeNetworkState(true);
              await pump(
                tester,
                density: density,
                linux: linux,
                mode: ColourModeDto.night,
              );
              await details(tester);
              expectNoWhite(tester, find.byType(DownloadScreen));
              final page = tester.widget<Scaffold>(find.byType(Scaffold));
              expect(page.backgroundColor, const Color(0xFF000000));
            });
          }
        }
      }
    });
  }
}
