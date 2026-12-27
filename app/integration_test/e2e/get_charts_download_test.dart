// SPDX-License-Identifier: GPL-3.0-or-later

// e2e: get-charts-download
// Get charts downloads the test pack while the first chart scan still runs
// (held for 150 s, as on a phone with many charts). The job must reach
// Downloading within 30 s (#102), finish, and the pack must show on the
// map. Zoomed out below the pack's levels, land must show (#108).
// Run: app/tool/e2e.sh get-charts-download

import 'helpers.dart';

/// The first chart scan is held this long. Only the pack's move into the
/// Charts folder may wait for it, not the download (#102).
const _holdS = 150;

void main() {
  e2eTest('get-charts-download', firstScanHoldS: _holdS, (s) async {
    final t = s.tester;
    await s.step('open Get charts', () async {
      // The list is of the packs over the chart's view: look at the pack.
      await s.moveMap(packCentre, 8);
      await s.openSettingsPage('charts');
      await s.scrollSettingsTo(find.byKey(const Key('getChartsButton')));
      await s.tapKey('getChartsButton');
      await s.tapKey(packDownloadKey);
    });
    late DateTime tapped;
    await s.step('start the download', () async {
      // Download, or Use mobile data when the emulator's network is
      // metered. Enabled once the size check (a HEAD) is done.
      final start = find.byWidgetPredicate(
        (w) =>
            w.key == const Key('downloadButton') ||
            w.key == const Key('useMobileDataButton'),
      );
      await s.until('the Download button', start);
      await s.waitFor('the size check', () async => s.enabled(start));
      await t.tap(start.first);
      tapped = DateTime.now();
      await t.pump();
    });
    await s.step('reaches Downloading within 30 s (#102)', () async {
      await s.waitFor('the job to leave the queue', () async {
        final p = s.job()?.phase;
        return p != null && p != JobPhaseDto.queued;
      }, timeout: const Duration(seconds: 30));
      // ignore: avoid_print
      print('E2E left the queue after ${DateTime.now().difference(tapped)}');
    });
    await s.step('finishes', () async {
      await s.waitFor(
        'the download to finish',
        () async {
          final j = s.job();
          if (j?.phase == JobPhaseDto.failed) {
            fail('The download failed: ${j?.failedWhy}');
          }
          return j?.phase == JobPhaseDto.done;
        },
        // The move into the Charts folder waits for the held scan.
        timeout: const Duration(seconds: _holdS + 120),
      );
      await s.waitFor(
        'the pack in the chart list',
        () async => s.api.charts().any((c) => c.kind == ChartKindDto.mbTiles),
      );
    });
    await s.step('Show on chart', () async {
      await s.tapKey('details${s.job()!.id}');
      await s.tapKey('showOnChartButton');
      await s.waitForShare('the pack on the chart', packMagenta, 0.05);
    });
    await s.step('the pack draws at its own zoom', () async {
      await s.moveMap(packCentre, 11);
      await s.waitForShare('the pack at zoom 11', packMagenta, 0.5);
    });
    // #108: below the pack's lowest zoom (10, drawn down to 6) the pack
    // does not draw, and the base map's land must show in its place.
    for (final z in [5.0, 4.0]) {
      await s.step('land under the pack at zoom $z (#108)', () async {
        await s.moveMap(packCentre, z);
        await s.waitForShare('land at zoom $z', dayLand, 0.05);
      });
    }
  });
}
