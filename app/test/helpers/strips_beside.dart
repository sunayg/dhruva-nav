// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/engine/engine_api.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

const _boat = LatLonDto(lat: 18.9, lon: 72.8);
const _markPos = LatLonDto(lat: 18.92, lon: 72.83);

/// Phone on its side (640 x 360, 900 x 360): the safety strips go in
/// columns at the left of the chart. Brings up the anchor watch, a MOB with
/// a lost GPS (the strip's place-by-hand button too) and the simulator.
///
/// [pump] pumps the app (the caller's own set-up: size, colour mode, Linux)
/// after the anchor watch is set in [api]. With [monitorLost] the engine's
/// events end, which is the monitor-lost strip.
Future<void> stripsBesideUp(
  WidgetTester tester,
  FakeEngineApi api, {
  required Future<void> Function() pump,
  bool monitorLost = true,
}) async {
  api.boat = true;
  api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
  api.anchor = const AnchorStateDto(
    kind: AnchorStateKind.watching,
    isAlarm: false,
    distanceM: 5,
    bearingDeg: 0,
  );
  await pump();
  api.emitMob(
    const MobStateDto(
      active: true,
      marks: [
        MobMarkDto(
          id: 'm2',
          number: 2,
          pressedAtMs: 1766000000000,
          pos: null,
          filledLateS: null,
          placedByHand: false,
          movedByHand: false,
          simulated: false,
          lastKnown: _markPos,
          lastKnownAgeS: 60,
        ),
      ],
      targetId: 'm2',
      causes: [
        MobCauseDto(
          kind: MobCauseKind.gpsLost,
          acknowledged: false,
          sinceMs: 1,
        ),
      ],
      sounding: true,
      elapsedS: 125,
      tickSeq: 1,
      restored: false,
      simulatorNote: false,
    ),
  );
  await tester.pump(const Duration(milliseconds: 100));
  // From the MOB screen to the chart, the strips beside it.
  // The alarm sounds: Silence first, then Chart.
  await tester.tap(find.byKey(const Key('mobSilenceButton')));
  await tester.pump(const Duration(milliseconds: 100));
  await tester.tap(find.byKey(const Key('mobChartButton')));
  await tester.pump(const Duration(milliseconds: 100));
  api.setSimulator(const SimConfigDto(start: _boat, sogKn: 6, cogDeg: 250));
  await tester.pump(const Duration(milliseconds: 100));
  if (monitorLost) {
    unawaited(api.close());
    await tester.pump(const Duration(milliseconds: 100));
  }
  // The "More below" cue shows on the frame after layout.
  await tester.pump();
}
