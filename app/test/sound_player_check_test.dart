// SPDX-License-Identifier: GPL-3.0-or-later

// Issue #54: a Linux desktop with no sound player must be told when the
// anchor watch is armed, not when the alarm goes off. A failing check
// warns; it never stays silent.

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/alarm_service.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

void main() {
  group('DesktopAlarmPlayer.soundProblem', () {
    test('none_found_warns', () async {
      final looked = <String>[];
      final p = DesktopAlarmPlayer(
        onPath: (name) async {
          looked.add(name);
          return false;
        },
      );
      expect(await p.soundProblem(), noSoundPlayerText);
      expect(looked, ['pw-play', 'paplay', 'gst-launch-1.0']);
    });

    test('one_found_is_fine', () async {
      for (final only in DesktopAlarmPlayer.players) {
        final p = DesktopAlarmPlayer(onPath: (name) async => name == only);
        expect(await p.soundProblem(), isNull, reason: only);
      }
    });

    test('a_failing_check_warns', () async {
      final p = DesktopAlarmPlayer(
        onPath: (_) async => throw const FormatException('bad PATH'),
      );
      expect(await p.soundProblem(), soundCheckFailedText);
    });

    test('a_throw_after_a_miss_still_warns', () async {
      final p = DesktopAlarmPlayer(
        onPath: (name) async =>
            name == 'pw-play' ? false : throw StateError('gone'),
      );
      expect(await p.soundProblem(), soundCheckFailedText);
    });
  });

  group('AlarmHub sound check', () {
    late FakeAlarmService service;
    late FakeAlarmPlayer player;
    late AlarmHub hub;

    setUp(() {
      service = FakeAlarmService();
      player = FakeAlarmPlayer();
      hub = AlarmHub(service: service, player: player);
    });
    tearDown(() => hub.dispose());

    test('nothing_armed_no_check_no_warning', () async {
      player.soundWarning = noSoundPlayerText;
      await pumpEventQueue();
      expect(player.checks, 0);
      expect(hub.soundPlayerWarning, isNull);
    });

    test('player_found_no_warning', () async {
      hub.setActive(AlarmKind.anchor, true);
      await pumpEventQueue();
      expect(player.checks, 1);
      expect(hub.soundPlayerWarning, isNull);
    });

    test('none_found_warns_until_disarmed', () async {
      player.soundWarning = noSoundPlayerText;
      var told = 0;
      hub.addListener(() => told++);
      hub.setActive(AlarmKind.anchor, true);
      await pumpEventQueue();
      expect(hub.soundPlayerWarning, noSoundPlayerText);
      expect(told, greaterThan(0));
      hub.setActive(AlarmKind.anchor, false);
      await pumpEventQueue();
      expect(hub.soundPlayerWarning, isNull);
    });

    test('check_that_throws_warns', () async {
      player.failCheck = StateError('no PATH');
      hub.setActive(AlarmKind.anchor, true);
      await pumpEventQueue();
      expect(hub.soundPlayerWarning, soundCheckFailedText);
    });

    test('checked_again_at_the_next_arm', () async {
      player.soundWarning = noSoundPlayerText;
      hub.setActive(AlarmKind.anchor, true);
      await pumpEventQueue();
      hub.setActive(AlarmKind.anchor, false);
      await pumpEventQueue();
      player.soundWarning = null; // installed meanwhile
      hub.setActive(AlarmKind.anchor, true);
      await pumpEventQueue();
      expect(player.checks, 2);
      expect(hub.soundPlayerWarning, isNull);
    });
  });

  group('strip', () {
    late FakeEngineApi api;
    late FakeAlarmService service;
    late FakeAlarmPlayer player;

    setUp(() {
      api = FakeEngineApi();
      service = FakeAlarmService();
      player = FakeAlarmPlayer();
    });
    tearDown(() => api.close());

    Future<void> pumpApp(WidgetTester tester, UiDensity density) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
      tester.view.physicalSize = const Size(800, 1200);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        DhruvaApp(
          api: api,
          alarmService: service,
          alarmPlayer: player,
          initialInstrumentsFolded: false,
          initialSize: density == UiDensity.compact
              ? UiSize.compact
              : UiSize.comfortable,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
    }

    Future<void> openAnchor(WidgetTester tester) async {
      api.boat = true;
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('menuPlace_anchor')));
      await tester.pumpAndSettle();
    }

    for (final density in UiDensity.values) {
      testWidgets('none_found_shows_on_anchor_page_and_chart_'
          '${density.name}', (tester) async {
        api.boat = true;
        api.fix = const PositionFixDto(
          pos: LatLonDto(lat: 15, lon: 73.8),
          sogKn: 0,
          accuracyM: 5,
          timeMs: 1766000000000,
          source: FixSourceDto.device,
        );
        player.soundWarning = noSoundPlayerText;
        await pumpApp(tester, density);
        expect(find.byKey(const Key('soundPlayerStrip')), findsNothing);

        await openAnchor(tester);
        await tester.tap(find.byKey(const Key('dropAnchorButton')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('soundPlayerNotice')), findsOneWidget);
        expect(find.text(noSoundPlayerText), findsOneWidget);

        await tester.tap(find.byKey(const Key('backButton')));
        await tester.pumpAndSettle();
        final strip = find.byKey(const Key('soundPlayerStrip'));
        expect(strip, findsOneWidget);
        expect(find.text(noSoundPlayerText), findsOneWidget);
        expect(tester.takeException(), isNull);
        // A full-size strip, not a hint.
        expect(tester.getSize(strip).height, greaterThanOrEqualTo(40));
      });

      testWidgets('failed_check_shows_warning_${density.name}', (tester) async {
        api.boat = true;
        api.fix = const PositionFixDto(
          pos: LatLonDto(lat: 15, lon: 73.8),
          sogKn: 0,
          accuracyM: 5,
          timeMs: 1766000000000,
          source: FixSourceDto.device,
        );
        player.failCheck = StateError('no PATH');
        await pumpApp(tester, density);
        await openAnchor(tester);
        await tester.tap(find.byKey(const Key('dropAnchorButton')));
        await tester.pumpAndSettle();
        expect(find.text(soundCheckFailedText), findsOneWidget);
      });

      testWidgets('player_found_shows_nothing_${density.name}', (tester) async {
        api.boat = true;
        api.fix = const PositionFixDto(
          pos: LatLonDto(lat: 15, lon: 73.8),
          sogKn: 0,
          accuracyM: 5,
          timeMs: 1766000000000,
          source: FixSourceDto.device,
        );
        await pumpApp(tester, density);
        await openAnchor(tester);
        await tester.tap(find.byKey(const Key('dropAnchorButton')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('soundPlayerNotice')), findsNothing);
        await tester.tap(find.byKey(const Key('backButton')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('soundPlayerStrip')), findsNothing);
      });
    }

    testWidgets('armed_at_start_up_is_checked', (tester) async {
      api.boat = true;
      api.anchor = const AnchorStateDto(
        kind: AnchorStateKind.watching,
        isAlarm: false,
        distanceM: 3,
        bearingDeg: 10,
      );
      api.config = const AnchorConfigDto(
        anchor: LatLonDto(lat: 15, lon: 73.8),
        radiusM: 40,
      );
      player.soundWarning = noSoundPlayerText;
      await pumpApp(tester, UiDensity.comfortable);
      expect(player.checks, 1);
      expect(find.byKey(const Key('soundPlayerStrip')), findsOneWidget);
    });
  });
}
