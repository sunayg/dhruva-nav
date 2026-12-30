// SPDX-License-Identifier: GPL-3.0-or-later

// #124: every safety strip stays in view, and can be tapped, above every
// page, not only the MOB strip: in both sizes, on Android and on Linux,
// upright, sideways and on a wide window with the sidebar. A strip that
// comes up while a page is open shows at once, and no strip is ever shown
// twice.

import 'dart:async';

import 'package:dhruva/anchor/anchor_sheet.dart' show AnchorSheet;
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/places.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/widgets/dhruva_page.dart';
import 'package:dhruva/widgets/simulator_banner.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import 'helpers/strips_beside.dart';

const _boat = LatLonDto(lat: 18.9, lon: 72.8);

const _watching = AnchorStateDto(
  kind: AnchorStateKind.watching,
  isAlarm: false,
  distanceM: 5,
  bearingDeg: 0,
);

const _dragging = AnchorStateDto(
  kind: AnchorStateKind.dragging,
  isAlarm: true,
  distanceM: 60,
  bearingDeg: 0,
);

final _anchorStrip = find.byKey(const Key('anchorStrip'));
final _gpsOff = find.byKey(const Key('gpsOffBanner'));
final _restore = find.byKey(const Key('restoreErrorBanner'));
final _monitorLost = find.byKey(const Key('monitorLost'));
final _soundPlayer = find.byKey(const Key('soundPlayerStrip'));
final _mob = find.byKey(const Key('mobButton'));
final _pageBody = find.byKey(const Key('body_A page'));

/// A phone, a phone held sideways and a wide laptop window (sidebar).
const _sizes = [Size(360, 640), Size(640, 360), Size(1280, 800)];

Future<void> settleSome(WidgetTester tester) async {
  await tester.pump();
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

void main() {
  late FakeEngineApi api;
  late FakeAlarmService service;
  late FakeAlarmPlayer player;
  late ValueNotifier<String?> gpsOff;

  setUp(() {
    api = FakeEngineApi();
    service = FakeAlarmService();
    player = FakeAlarmPlayer();
    gpsOff = ValueNotifier<String?>(null);
  });
  tearDown(() => api.close());

  /// Sets [api] up with an armed anchor watch, read at start.
  void armedAtStart() {
    api.boat = true;
    api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
    api.anchor = _watching;
  }

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      for (final size in _sizes) {
        final where =
            '${ui.name}${linux ? '_linux' : ''}_${size.width.toInt()}x'
            '${size.height.toInt()}';

        Future<void> pump(WidgetTester tester) async {
          tester.view.devicePixelRatio = 1;
          tester.view.physicalSize = size;
          addTearDown(tester.view.reset);
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            addTearDown(() => debugDefaultTargetPlatformOverride = null);
          }
          await tester.pumpWidget(
            DhruvaApp(
              api: api,
              initialSize: ui,
              gpsOff: gpsOff,
              alarmService: service,
              alarmPlayer: player,
            ),
          );
          await settleSome(tester);
        }

        BuildContext chartContext(WidgetTester tester) =>
            tester.element(find.byType(Scaffold).first);

        /// Opens a plain page from the chart, as the menu's places do (in
        /// the sidebar on a wide window).
        Future<void> openPage(WidgetTester tester) async {
          unawaited(
            openPlace<void>(
              chartContext(tester),
              (c) => DhruvaPage(
                api: api,
                title: 'A page',
                child: const SizedBox(key: Key('body_A page')),
              ),
            ),
          );
          await settleSome(tester);
          expect(_pageBody, findsOneWidget);
        }

        /// [strip] shows once, can be tapped, and leaves the MOB button.
        void shownOnce(WidgetTester tester, Finder strip, String what) {
          expect(tester.takeException(), isNull, reason: what);
          expect(strip, findsOneWidget, reason: '$what: shown once');
          expect(strip.hitTestable(), findsOneWidget, reason: '$what: tap');
          expect(_mob.hitTestable(), findsOneWidget, reason: '$what: MOB');
        }

        testWidgets('anchor_strip_over_a_page_$where', (tester) async {
          armedAtStart();
          await pump(tester);
          shownOnce(tester, _anchorStrip, 'chart');
          await openPage(tester);
          shownOnce(tester, _anchorStrip, 'page');
          // A tap opens the anchor page, over the page.
          await tester.tap(_anchorStrip);
          await settleSome(tester);
          expect(find.byType(AnchorSheet), findsOneWidget);
          shownOnce(tester, _anchorStrip, 'anchor page');
          // On the Anchor page a tap does not open it again.
          await tester.tap(_anchorStrip);
          await settleSome(tester);
          expect(find.byType(AnchorSheet), findsOneWidget);
        });

        testWidgets('restore_error_once_on_the_anchor_page_$where', (
          tester,
        ) async {
          api.restoreError = 'settings unreadable';
          await pump(tester);
          shownOnce(tester, _restore, 'chart');
          await tester.tap(
            find.descendant(of: _restore, matching: find.text('Re-arm')),
          );
          await settleSome(tester);
          expect(find.byType(AnchorSheet), findsOneWidget);
          // Over the full Anchor page, which shows the banner itself: one,
          // not two. (In the sidebar the page sits beside the chart's own.)
          if (size.width < 1000) shownOnce(tester, _restore, 'anchor page');
        });

        testWidgets('data_file_strip_over_a_page_asks_and_starts_$where', (
          tester,
        ) async {
          await pump(tester);
          await openPage(tester);
          api.setDataStoreError(
            const DataStoreErrorDto(
              message: 'Marks, routes and tracks could not be opened.',
              canStartNew: true,
              cause: DataStoreCauseDto.damaged,
            ),
          );
          await settleSome(tester);
          final strip = find.byKey(const Key('dataStoreStrip'));
          expect(strip, findsOneWidget);
          final button = find.byKey(const Key('dataStoreStartNew'));
          await tester.ensureVisible(button);
          await settleSome(tester);
          await tester.tap(button);
          await settleSome(tester);
          expect(tester.takeException(), isNull);
          await tester.tap(find.byKey(const Key('dataStoreConfirm')));
          await settleSome(tester);
          expect(api.startNewDataFileCalls, 1);
        });

        testWidgets('gps_lost_with_a_page_open_$where', (tester) async {
          await pump(tester);
          await openPage(tester);
          expect(_gpsOff, findsNothing);
          gpsOff.value = 'Location is turned off on this device';
          await tester.pump();
          shownOnce(tester, _gpsOff, 'page');
          // Back on the chart: still one.
          await tester.tap(find.byKey(const Key('backButton')).last);
          await settleSome(tester);
          expect(_pageBody, findsNothing);
          shownOnce(tester, _gpsOff, 'chart');
        });

        testWidgets('restore_error_with_a_page_open_$where', (tester) async {
          await pump(tester);
          await openPage(tester);
          api.restoreError = 'the safety state was lost';
          api.emitAnchor(
            const AnchorStateDto(
              kind: AnchorStateKind.disarmed,
              isAlarm: false,
            ),
          );
          await settleSome(tester);
          shownOnce(tester, _restore, 'page');
        });

        // (With a watch armed, lost events sound the alarm, whose screen
        // then covers all: see the alarm test below.)
        testWidgets('monitor_lost_with_a_page_open_$where', (tester) async {
          await pump(tester);
          await openPage(tester);
          unawaited(api.close());
          await settleSome(tester);
          shownOnce(tester, _monitorLost, 'page');
        });

        testWidgets('sound_player_warning_over_a_page_$where', (tester) async {
          player.soundWarning = 'No sound player: the alarm may be silent';
          armedAtStart();
          await pump(tester);
          await openPage(tester);
          shownOnce(tester, _soundPlayer, 'page');
        });

        testWidgets('every_strip_over_a_page_keeps_the_mob_$where', (
          tester,
        ) async {
          player.soundWarning = 'No sound player: the alarm may be silent';
          armedAtStart();
          api.restoreError = 'settings unreadable';
          api.setSimulator(
            const SimConfigDto(start: _boat, sogKn: 6, cogDeg: 250),
          );
          gpsOff.value = 'Location is turned off on this device';
          await pump(tester);
          await openPage(tester);
          expect(tester.takeException(), isNull);
          for (final f in [_anchorStrip, _gpsOff, _restore, _soundPlayer]) {
            expect(f, findsOneWidget, reason: '$f once');
          }
          // The page's own SIMULATOR banner, once.
          expect(find.text(SimulatorBanner.text), findsOneWidget);
          expect(_mob.hitTestable(), findsOneWidget);
          // The page keeps its header (back button) in view.
          expect(
            find.byKey(const Key('backButton')).hitTestable(),
            findsWidgets,
          );
        });

        // CI #150: on a phone on its side the MOB strip came second to the
        // lifted strips (half the column each) and overflowed.
        testWidgets('mob_and_strips_over_a_page_$where', (tester) async {
          await stripsBesideUp(
            tester,
            api,
            monitorLost: false,
            pump: () => pump(tester),
          );
          await openPage(tester);
          expect(tester.takeException(), isNull);
          expect(
            find.byKey(const Key('mobStrip')).hitTestable(),
            findsOneWidget,
          );
          expect(_anchorStrip, findsOneWidget);
          expect(_mob.hitTestable(), findsOneWidget);
          // The lifted strips keep some room: at least the first in view.
          if (size.width < 1000) {
            expect(
              find.byKey(const Key('pageStrips')).hitTestable(),
              findsOneWidget,
            );
          }
        });

        testWidgets('alarm_over_a_page_stays_full_size_$where', (tester) async {
          armedAtStart();
          gpsOff.value = 'Location is turned off on this device';
          await pump(tester);
          await openPage(tester);
          api.emitAnchor(_dragging);
          await settleSome(tester);
          final stop = find.byKey(const Key('stopAlarmButton'));
          expect(stop.hitTestable(), findsOneWidget);
          expect(
            tester.getSize(stop).height,
            greaterThanOrEqualTo(56),
            reason: 'Stop stays full size',
          );
          // The alarm screen covers the whole window: the strips do not
          // push it down.
          expect(tester.getTopLeft(find.byKey(const Key('alarmScreen'))).dy, 0);
        });
      }
    }
  }

  // Night mode: the strips over a page have no white in them.
  testWidgets('strips_over_a_page_have_no_white_at_night', (tester) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(360, 640);
    addTearDown(tester.view.reset);
    armedAtStart();
    gpsOff.value = 'Location is turned off on this device';
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        gpsOff: gpsOff,
        alarmService: service,
        alarmPlayer: player,
        initialMode: ColourModeDto.night,
      ),
    );
    await settleSome(tester);
    unawaited(
      openPlace<void>(
        tester.element(find.byType(Scaffold).first),
        (c) => DhruvaPage(
          api: api,
          title: 'A page',
          child: const SizedBox(key: Key('body_A page')),
        ),
      ),
    );
    await settleSome(tester);
    for (final strip in [_anchorStrip, _gpsOff]) {
      expect(strip.hitTestable(), findsOneWidget);
      for (final t in tester.widgetList<Text>(
        find.descendant(of: strip, matching: find.byType(Text)),
      )) {
        final c = t.style?.color;
        if (c == null) continue;
        expect(
          c.r == 1 && c.g == 1 && c.b == 1,
          isFalse,
          reason: 'no white text in $strip',
        );
      }
    }
  });
}
