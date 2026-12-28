// SPDX-License-Identifier: GPL-3.0-or-later

// Issue #71: the chart's strip column can narrow to DhruvaSizes.sideStripMin
// (200 px) so the MOB button keeps its room. The "sound may still be on"
// strip's Stop button stays whole, tappable and at full size there, also
// while a stop is in flight ("Stopping…", the longest label).
//
// Out of scope: windows under about 560 px wide in landscape. Android's
// smallest common landscape width is 640 dp, so the MOB button only needs
// to fit from 640 px up.

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_sheet.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

void main() {
  for (final density in UiDensity.values) {
    for (final linux in [false, true]) {
      for (final scale in const [1.0, 1.3]) {
        for (final silencing in [false, true]) {
          testWidgets('sound_strip_stop_at_side_strip_min_${density.name}'
              '${linux ? '_as_linux' : ''}_x${scale}_'
              '${silencing ? 'stopping' : 'stop'}', (tester) async {
            tester.platformDispatcher.textScaleFactorTestValue = scale;
            addTearDown(tester.platformDispatcher.clearAllTestValues);
            if (linux) {
              debugDefaultTargetPlatformOverride = TargetPlatform.linux;
              addTearDown(() => debugDefaultTargetPlatformOverride = null);
            }
            final api = FakeEngineApi();
            addTearDown(api.close);
            final watch = AnchorWatch(
              api: api,
              hub: AlarmHub(
                service: FakeAlarmService(),
                player: FakeAlarmPlayer(),
              ),
            )..start();
            addTearDown(watch.dispose);
            watch.soundMayBeOn = true;
            watch.silencing = silencing;
            tester.view.physicalSize = const Size(800, 1200);
            tester.view.devicePixelRatio = 1;
            addTearDown(tester.view.reset);
            final theme = DhruvaTheme.of(ColourModeDto.day, density: density);
            await tester.pumpWidget(
              MaterialApp(
                theme: theme,
                home: Scaffold(
                  body: Align(
                    alignment: Alignment.topLeft,
                    child: SizedBox(
                      width: theme.extension<DhruvaSizes>()!.sideStripMin,
                      child: SoundMayBeOnStrip(watch: watch),
                    ),
                  ),
                ),
              ),
            );
            await tester.pump();
            expect(tester.takeException(), isNull);
            final strip = tester.getRect(
              find.byKey(const Key('soundMayBeOnStrip')),
            );
            final stop = find.byKey(const Key('soundMayBeOnStopButton'));
            final r = tester.getRect(stop);
            // Whole inside the strip's width, and at full size (56 px).
            expect(r.left, greaterThanOrEqualTo(strip.left - 0.5));
            expect(r.right, lessThanOrEqualTo(strip.right + 0.5));
            expect(r.bottom, lessThanOrEqualTo(strip.bottom + 0.5));
            expect(r.height, greaterThanOrEqualTo(56));
            expect(r.width, greaterThanOrEqualTo(48));
            expect(stop.hitTestable(), findsOneWidget);
          });
        }
      }
    }
  }
}
