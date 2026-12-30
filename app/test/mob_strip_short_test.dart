// SPDX-License-Identifier: GPL-3.0-or-later

// The red MOB strip keeps to what is not already in view: one short line
// about keeping Dhruva open, and SIMULATED only where no SIMULATOR banner
// says so.

import 'dart:io';

import 'package:dhruva/anchor/alarm_service.dart' show alarmLimitation;
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart' show UiSize;
import 'package:dhruva/widgets/simulator_banner.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';

const _short = 'Keep Dhruva open and the computer awake.';

/// The real letters: the test font's are all square, far wider.
Future<void> loadRoboto() async {
  final root = Platform.environment['FLUTTER_ROOT'];
  if (root == null) return;
  final loader = FontLoader('Roboto');
  for (final w in ['Regular', 'Medium', 'Bold', 'Black']) {
    final f = File('$root/bin/cache/artifacts/material_fonts/Roboto-$w.ttf');
    if (f.existsSync()) {
      loader.addFont(Future.value(ByteData.sublistView(f.readAsBytesSync())));
    }
  }
  await loader.load();
}

/// A silenced MOB whose mark came from the simulator.
const _mob = MobStateDto(
  active: true,
  marks: [
    MobMarkDto(
      id: 'm1',
      number: 1,
      pressedAtMs: 1766000000000,
      pos: LatLonDto(lat: 18.92, lon: 72.83),
      placedByHand: false,
      movedByHand: false,
      simulated: true,
    ),
  ],
  targetId: 'm1',
  causes: [],
  sounding: false,
  guidance: MobGuidanceDto(
    distanceNm: 0.42,
    bearingDeg: 247,
    boat: LatLonDto(lat: 18.93, lon: 72.84),
  ),
  elapsedS: 90,
  tickSeq: 1,
  restored: false,
  simulatorNote: false,
);

void main() {
  setUpAll(loadRoboto);
  late FakeEngineApi api;
  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  final strip = find.byKey(const Key('mobStrip'));
  Finder inStrip(String text) =>
      find.descendant(of: strip, matching: find.text(text));

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      final where = '${ui.name}${linux ? '_linux' : ''}';
      testWidgets('strip_is_short_412x915_$where', (tester) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        tester.view.devicePixelRatio = 1;
        tester.view.physicalSize = const Size(412, 915);
        addTearDown(tester.view.reset);
        api.simulating.value = true;
        await tester.pumpWidget(
          DhruvaApp(
            api: api,
            alarmService: FakeAlarmService(),
            alarmPlayer: FakeAlarmPlayer(),
            initialSize: ui,
            initialChartView: testView,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        api.emitMob(_mob);
        await tester.pump(const Duration(milliseconds: 100));
        await tester.tap(find.byKey(const Key('mobChartButton')));
        await tester.pump(const Duration(milliseconds: 100));

        // The banner is up: the strip need not say it again.
        expect(find.byType(SimulatorBanner), findsOneWidget);
        expect(inStrip('SIMULATED'), findsNothing);
        // One line, in place of the long text.
        expect(inStrip(alarmLimitation!), findsNothing);
        expect(inStrip(_short), findsOneWidget);
        final note = tester.renderObject<RenderParagraph>(
          find.descendant(of: inStrip(_short), matching: find.byType(RichText)),
        );
        expect(
          note
              .getBoxesForSelection(
                const TextSelection(baseOffset: 0, extentOffset: _short.length),
              )
              .map((b) => b.top)
              .toSet(),
          hasLength(1),
        );
        // It was 150 (Comfortable) and 133 (Compact) with the long text and
        // SIMULATED.
        expect(
          tester.getSize(strip).height,
          lessThanOrEqualTo(ui == UiSize.compact ? 93 : 110),
        );

        // With the simulator off, and no other event, the mark still says
        // where it came from.
        api.simulating.value = false;
        await tester.pump(const Duration(milliseconds: 100));
        expect(find.byType(SimulatorBanner), findsNothing);
        expect(inStrip('SIMULATED'), findsOneWidget);
        expect(inStrip(_short), findsOneWidget);
        api.simulating.value = true;
        await tester.pump(const Duration(milliseconds: 100));
        expect(inStrip('SIMULATED'), findsNothing);
        debugDefaultTargetPlatformOverride = null;
      });
    }
  }
}
