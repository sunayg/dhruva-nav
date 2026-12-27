// SPDX-License-Identifier: GPL-3.0-or-later

// e2e: land-at-zoom
// On a fresh install the world base map draws land at the first view and
// at several zoom levels, in and out again. Run: app/tool/e2e.sh land-at-zoom

import 'helpers.dart';

/// Inland southern Germany: land at every zoom.
const _inland = LatLng(48.0, 10.0);

void main() {
  e2eTest('land-at-zoom', (s) async {
    await s.step('land at the first view', () async {
      await s.waitForShare('land at the first view', dayLand, 0.01);
    });
    for (final z in [3.0, 6.0, 10.0, 13.0, 8.0, 4.0]) {
      await s.step('land at zoom $z', () async {
        await s.moveMap(_inland, z);
        await s.waitForShare('land at zoom $z', dayLand, 0.2);
        await s.screenshot('zoom-$z');
      });
    }
  });
}
