// SPDX-License-Identifier: GPL-3.0-or-later

// The Download screen (mocks C, C2, G): the form choice, sizes, no room,
// mobile data and no internet. Compact and Comfortable, Day, Dusk and
// Night, and as Linux.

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
    baltic = regionsOf(fixtureSources()).regions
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

  List<String> checks() =>
      api.downloadCalls.where((c) => c.startsWith('checkPack')).toList();

  testWidgets('narrow_phone_fits', (tester) async {
    await pump(tester, size: const Size(360, 740));
    expect(tester.takeException(), isNull, reason: 'no overflow');
    expect(find.byKey(const Key('form1')), findsOneWidget);
    await tester.tap(find.byKey(const Key('form1')));
    await tester.pump();
    await tester.pump();
    expect(tester.takeException(), isNull, reason: 'no overflow');
  });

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
    await tester.tap(find.byKey(const Key('form1')));
    await tester.pump();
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
      message: 'Another check with the server is still running.',
    );
    await pump(tester);
    expect(
      find.textContaining('Another check with the server is still running.'),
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

          {
            testWidgets('shows_the_pack_$where', (tester) async {
              await pump(tester, density: density, linux: linux);
              expect(find.text('OpenSeaMap'), findsOneWidget);
              expect(find.text('Not official'), findsOneWidget);
              expect(find.text('Planning only'), findsOneWidget);
              expect(
                find.text('"$osmWarning"'),
                findsOneWidget,
                reason: 'the source warning, quoted',
              );
              expect(find.text('Smaller download · KAP'), findsOneWidget);
              expect(find.text('Single file · MBTiles'), findsOneWidget);
              expect(text(tester, 'downloadSize'), '815 MB');
              expect(text(tester, 'unpackedSize'), '1.6 GB');
              expect(text(tester, 'freeSpace'), '23.4 GB');
              expect(text(tester, 'edition'), '25 May 2026');
              expect(text(tester, 'licence'), 'CC BY-SA 2.0 · ODbL');
              expect(text(tester, 'savedTo'), 'Charts / OpenSeaMap Baltic');
              expect(
                find.text('Uninstalling Dhruva deletes downloaded charts.'),
                findsOneWidget,
              );
              expect(
                find.text('On this device after unpacking'),
                findsOneWidget,
              );
              expect(enabled(tester, 'downloadButton'), isTrue);
              expect(find.byKey(const Key('cancelButton')), findsOneWidget);
            });
          }

          testWidgets('open_pack_checks_size_once_$where', (tester) async {
            await pump(tester, density: density, linux: linux);
            expect(checks(), ['checkPack osm-kap baltic-kap']);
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
            api.nextCheck = check(
              download: 1830,
              unpacked: 1830,
              dest: 'OpenSeaMap Baltic',
              replaces: null,
            );
            await tester.tap(find.byKey(const Key('form1')));
            await tester.pump();
            await tester.pump();
            expect(checks(), [
              'checkPack osm-kap baltic-kap',
              'checkPack osm-mbtiles baltic-mbtiles',
            ]);
            expect(text(tester, 'downloadSize'), '1.8 GB');
            expect(text(tester, 'unpackedSize'), '1.8 GB');
            expect(find.text('On this device'), findsOneWidget);
            expect(find.text('On this device after unpacking'), findsNothing);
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
              find.textContaining('Needs 1.6 GB more space.'),
              findsOneWidget,
            );
            expect(find.textContaining('plus a safety margin'), findsOneWidget);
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
          });

          testWidgets('metered_warning_and_choice_$where', (tester) async {
            network = FakeNetworkState(true);
            await pump(tester, density: density, linux: linux);
            expect(
              find.text('You are on mobile data. This uses 815 MB of data.'),
              findsOneWidget,
            );
            expect(find.byKey(const Key('downloadButton')), findsNothing);
            expect(find.text('Wait for Wi-Fi'), findsOneWidget);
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
            expect(find.textContaining('more space.'), findsOneWidget);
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
            expect(find.text('No internet.'), findsOneWidget);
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
            expect(find.text('No internet.'), findsNothing);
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
            expect(find.text('No internet.'), findsNothing);
            expect(find.byKey(const Key('tryAgainButton')), findsOneWidget);
          });

          testWidgets('server_error_is_shown_as_it_is_$where', (tester) async {
            api.downloadErrors['checkPack'] = const BridgeError(
              kind: BridgeErrorKind.serverError,
              message: 'The server answered 503.',
            );
            await pump(tester, density: density, linux: linux);
            expect(find.text('The server answered 503.'), findsOneWidget);
            expect(enabled(tester, 'downloadButton'), isFalse);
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
            expect(find.byType(DownloadScreen), findsNothing);
          });

          testWidgets('one_form_has_no_choice_$where', (tester) async {
            final noaa = regionsOf(fixtureSources()).regions
                .firstWhere((r) => r.title == 'California');
            api.nextCheck = check(
              download: 50,
              unpacked: 120,
              dest: 'NOAA California',
            );
            await pump(tester, density: density, linux: linux, region: noaa);
            expect(find.byKey(const Key('form0')), findsNothing);
            expect(find.text('Official'), findsOneWidget);
            expect(find.text('Planning only'), findsNothing);
            expect(find.byKey(const Key('sourceWarning')), findsNothing);
          });

          testWidgets('tap_targets_min_size_$where', (tester) async {
            api.nextCheck = check(fits: false, need: 99999, free: 5100);
            network = FakeNetworkState(true);
            await pump(tester, density: density, linux: linux);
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
