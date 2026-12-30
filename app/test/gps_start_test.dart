// SPDX-License-Identifier: GPL-3.0-or-later

// First start: Android is asked for location only after "Turn on". Until
// then the strip says the GPS is off, with one button; Settings › GPS says
// the same; and nothing that needs a position can be pressed.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/device_gps.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:geolocator/geolocator.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_gps_access.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

final _strip = find.byKey(const Key('gpsOffBanner'));
final _button = find.byKey(const Key('gpsFixButton'));
final _page = find.byKey(const Key('gpsSettingsPage'));

final _fix = PositionFixDto(
  pos: const LatLonDto(lat: 18.9, lon: 72.8),
  sogKn: 5,
  cogDeg: 45,
  accuracyM: 4,
  timeMs: DateTime(2026, 12, 30, 14, 32).millisecondsSinceEpoch,
  source: FixSourceDto.device,
);

Future<void> _settle(WidgetTester tester) async {
  await tester.pump();
  for (var i = 0; i < 8; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

void main() {
  late FakeEngineApi api;
  late FakeGpsAccess access;
  late FakeAlarmService service;
  late FakeAlarmPlayer player;
  late FakeSettingsPlatform platform;
  late DeviceGps gps;
  late List<StreamController<Position>> feeds;

  setUp(() {
    api = FakeEngineApi();
    access = FakeGpsAccess(permission: GpsPermission.denied);
    service = FakeAlarmService();
    player = FakeAlarmPlayer();
    platform = FakeSettingsPlatform()..isAndroid = true;
    feeds = [];
    gps = DeviceGps(
      api,
      access: access,
      positions: (_) {
        final c = StreamController<Position>();
        feeds.add(c);
        return c.stream;
      },
    );
  });

  Future<void> pump(
    WidgetTester tester, {
    UiSize size = UiSize.auto,
    Size view = const Size(412, 820),
    ColourModeDto mode = ColourModeDto.day,
  }) async {
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await gps.start();
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        gpsOff: gps.off,
        deviceGps: gps,
        alarmService: service,
        alarmPlayer: player,
        settingsPlatform: platform,
        initialSize: size,
        initialMode: mode,
      ),
    );
    await _settle(tester);
    addTearDown(() async {
      await gps.stop();
      await tester.pumpWidget(const SizedBox());
    });
  }

  void linux() => debugDefaultTargetPlatformOverride = TargetPlatform.linux;

  Future<void> holdMob(WidgetTester tester) async {
    final g = await tester.startGesture(
      tester.getCenter(find.byKey(const Key('mobButton')).first),
    );
    for (var i = 0; i < 12; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    await g.up();
  }

  Finder inStrip(String text) =>
      find.descendant(of: _strip, matching: find.text(text));

  Future<void> resume(WidgetTester tester) async {
    for (final s in [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
      AppLifecycleState.paused,
      AppLifecycleState.hidden,
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(s);
    }
    await _settle(tester);
  }

  Future<void> openMenu(WidgetTester tester) async {
    await tester.tap(find.byKey(const Key('menuButton')));
    await _settle(tester);
  }

  Future<void> openGpsPage(WidgetTester tester) async {
    await openMenu(tester);
    await tester.tap(find.byKey(const Key('menuPlace_settings')));
    await _settle(tester);
    await tester.tap(find.byKey(const Key('settingsRow_gps')));
    await _settle(tester);
  }

  bool enabled(WidgetTester tester, String key) => tester
      .widget<ButtonStyleButton>(
        find.descendant(
          of: find.byKey(Key(key)),
          matching: find.bySubtype<ButtonStyleButton>(),
          matchRoot: true,
        ),
      )
      .enabled;

  for (final size in [UiSize.compact, UiSize.comfortable]) {
    final n = size.name;

    testWidgets('never_asked_strip_from_the_start_then_turn_on_$n', (
      tester,
    ) async {
      await pump(tester, size: size);
      expect(access.calls, isEmpty, reason: 'not asked at launch');
      expect(inStrip('GPS is off'), findsOneWidget);
      expect(inStrip('Turn on'), findsOneWidget);
      expect(
        tester.getSize(_button).height,
        greaterThanOrEqualTo(size == UiSize.compact ? 40 : 48),
      );
      await tester.tap(_button);
      await _settle(tester);
      expect(access.calls, ['request']);
      expect(_strip, findsNothing);
      expect(feeds, hasLength(1));
    });

    testWidgets('refused_for_good_says_settings_and_comes_back_$n', (
      tester,
    ) async {
      access.answer = GpsPermission.deniedForever;
      await pump(tester, size: size);
      await tester.tap(_button);
      await _settle(tester);
      expect(inStrip('Settings'), findsOneWidget);
      expect(inStrip('Android does not let Dhruva use it'), findsOneWidget);
      await tester.tap(_button);
      await _settle(tester);
      expect(access.calls, ['request', 'app']);
      // Back without a change: still off.
      await resume(tester);
      expect(inStrip('Settings'), findsOneWidget);
      // Back with it allowed: the GPS starts by itself.
      access.permission = GpsPermission.granted;
      await resume(tester);
      expect(_strip, findsNothing);
      expect(feeds, hasLength(1));
    });
  }

  testWidgets('refused_once_keeps_turn_on', (tester) async {
    access.answer = GpsPermission.denied;
    await pump(tester);
    await tester.tap(_button);
    await _settle(tester);
    expect(inStrip('Turn on'), findsOneWidget);
  });

  testWidgets('location_off_turn_on_opens_location_settings', (tester) async {
    access.isLocationOn = false;
    await pump(tester);
    expect(inStrip('Turn on'), findsOneWidget);
    await tester.tap(_button);
    await _settle(tester);
    expect(access.calls, ['location']);
  });

  testWidgets('already_allowed_no_strip', (tester) async {
    access.permission = GpsPermission.granted;
    await pump(tester);
    expect(_strip, findsNothing);
    expect(access.calls, isEmpty);
    expect(feeds, hasLength(1));
  });

  testWidgets('old_position_has_no_button', (tester) async {
    access.permission = GpsPermission.granted;
    await pump(tester);
    api.emitFix(_fix);
    await _settle(tester);
    api.emitPositionOld();
    await _settle(tester);
    expect(inStrip('NO GPS POSITION — last one at 14:32'), findsOneWidget);
    expect(_button, findsNothing);
  });

  testWidgets('linux_set_up_opens_settings_gps_once', (tester) async {
    linux();
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    platform.isAndroid = false;
    await pump(tester, view: const Size(1280, 800));
    expect(inStrip('No GPS found'), findsOneWidget);
    expect(inStrip('Set up'), findsOneWidget);
    expect(tester.getSize(_button).height, greaterThanOrEqualTo(40));
    await tester.tap(_button);
    await _settle(tester);
    expect(_page, findsOneWidget);
    expect(access.calls, isEmpty);
    await tester.tap(_button.first);
    await _settle(tester);
    expect(_page, findsOneWidget);
    // The page has no button of its own on Linux.
    expect(find.byKey(const Key('gpsStateButton')), findsNothing);
    expect(find.byKey(const Key('batteryRow')), findsNothing);
    debugDefaultTargetPlatformOverride = null;
  });

  for (final size in [UiSize.compact, UiSize.comfortable]) {
    testWidgets('settings_gps_opens_with_the_state_${size.name}', (
      tester,
    ) async {
      await pump(tester, size: size);
      await openGpsPage(tester);
      final state = find.byKey(const Key('gpsState'));
      String title() => tester.widget<Text>(state).data!;
      expect(title(), 'GPS is off');
      final button = find.byKey(const Key('gpsStateButton'));
      expect(
        find.descendant(of: button, matching: find.text('Turn on')),
        findsOneWidget,
      );
      await tester.tap(button);
      await _settle(tester);
      expect(title(), 'Looking for GPS');
      expect(button, findsNothing);
      api.emitFix(_fix);
      await _settle(tester);
      expect(title(), 'GPS is working');
      expect(find.text('Position is good to 4 m.'), findsOneWidget);
      api.emitPositionOld();
      await _settle(tester);
      expect(title(), 'Looking for GPS');

      await tester.tap(find.byKey(const Key('batteryRow')));
      await _settle(tester);
      expect(platform.calls, contains('battery'));
    });

    testWidgets('no_position_nothing_to_mark_or_follow_${size.name}', (
      tester,
    ) async {
      access.permission = GpsPermission.granted;
      await pump(tester, size: size);
      final centre = find.byKey(const Key('centreButton'));
      expect(find.byTooltip('No position'), findsOneWidget);
      await tester.tap(centre);

      /// A finger held on the middle of the chart, where the boat is.
      Future<void> holdBoat({bool boat = false, bool old = false}) async {
        final g = await tester.startGesture(
          tester.getCenter(find.byType(FlutterMap)),
        );
        await tester.pump(const Duration(milliseconds: 700));
        await g.up();
        await _settle(tester);
        expect(find.byKey(const Key('placeMenu')), findsOneWidget);
        expect(find.text('Your boat'), boat ? findsOneWidget : findsNothing);
        expect(
          find.text('GPS is old: a mark goes where you held.'),
          old ? findsOneWidget : findsNothing,
        );
        await tester.binding.handlePopRoute();
        await _settle(tester);
      }

      Future<void> onTracks(void Function() check) async {
        await openMenu(tester);
        await tester.tap(find.byKey(const Key('menuPlace_tracks')));
        await _settle(tester);
        check();
        await tester.tap(find.byKey(const Key('backButton')));
        await _settle(tester);
        // The menu stays up beside the chart, or closed with the sheet.
      }

      await holdBoat();
      await onTracks(() {
        expect(enabled(tester, 'trackToggleButton'), isFalse);
        expect(find.text('Start track needs GPS.'), findsOneWidget);
      });

      api.emitFix(_fix);
      await _settle(tester);
      expect(find.byTooltip('No position'), findsNothing);
      await holdBoat(boat: true);
      await onTracks(() {
        expect(enabled(tester, 'trackToggleButton'), isTrue);
        expect(find.text('Start track needs GPS.'), findsNothing);
      });

      // A recording can always be stopped.
      api.recording = 'rec';
      api.emitPositionOld();
      await _settle(tester);
      await holdBoat(old: true);
      await onTracks(() {
        expect(enabled(tester, 'trackToggleButton'), isTrue);
      });
    });
  }

  testWidgets('tracks_page_start_is_off_without_a_position', (tester) async {
    access.permission = GpsPermission.granted;
    await pump(tester);
    await openMenu(tester);
    await tester.tap(find.byKey(const Key('menuPlace_tracks')));
    await _settle(tester);
    expect(enabled(tester, 'trackToggleButton'), isFalse);
    expect(find.text('Start track needs GPS.'), findsOneWidget);
    api.emitFix(_fix);
    await _settle(tester);
    expect(enabled(tester, 'trackToggleButton'), isTrue);
    expect(find.text('Start track needs GPS.'), findsNothing);
  });

  testWidgets('wide_sidebar_centre_says_no_position', (tester) async {
    linux();
    access.permission = GpsPermission.granted;
    await pump(tester, view: const Size(1280, 800));
    expect(find.text('No position'), findsOneWidget);
    expect(enabled(tester, 'centreButton'), isFalse);
    api.emitFix(_fix);
    await _settle(tester);
    expect(find.text('No position'), findsNothing);
    expect(enabled(tester, 'centreButton'), isTrue);
    debugDefaultTargetPlatformOverride = null;
  });

  // An armed watch never loses GPS in silence because nothing was asked.
  testWidgets('armed_watch_without_permission_alarms_and_says_off', (
    tester,
  ) async {
    api.anchor = const AnchorStateDto(
      kind: AnchorStateKind.watching,
      isAlarm: false,
    );
    service.startError = 'no location permission';
    await pump(tester);
    expect(inStrip('GPS is off'), findsOneWidget);
    expect(feeds, isEmpty);
    final starts = service.starts;

    // The engine's own GPS lost alarm: it sounds with no GPS at all.
    api.emitAnchor(
      const AnchorStateDto(kind: AnchorStateKind.gpsLost, isAlarm: true),
    );
    await _settle(tester);
    expect(player.playing, isTrue);
    expect(find.textContaining('GPS LOST'), findsWidgets);

    // Permission given: back in the app the feed starts, and the
    // background service is tried again.
    service.startError = null;
    access.permission = GpsPermission.granted;
    await resume(tester);
    expect(feeds, hasLength(1));
    expect(service.starts, greaterThan(starts));
  });

  testWidgets('mob_without_permission_marks_first_and_then_asks', (
    tester,
  ) async {
    access.permission = GpsPermission.denied;
    await pump(tester);
    expect(access.calls, isEmpty);
    await holdMob(tester);
    expect(api.mob.active, isTrue, reason: 'marked before anything is asked');
    await _settle(tester);
    expect(access.calls, ['request']);
    expect(feeds, hasLength(1));
  });

  testWidgets('mob_never_leaves_the_app_for_a_settings_page', (tester) async {
    access.permission = GpsPermission.denied;
    await pump(tester);
    access.isLocationOn = false; // turned off since the start
    await holdMob(tester);
    await _settle(tester);
    expect(access.calls, isEmpty);
    expect(find.textContaining('Location is off'), findsWidgets);
  });

  testWidgets('strip_shows_on_a_short_screen_at_night', (tester) async {
    access.answer = GpsPermission.deniedForever;
    await pump(tester, view: const Size(740, 360), mode: ColourModeDto.night);
    await tester.tap(_button);
    await _settle(tester);
    expect(_button.hitTestable(), findsOneWidget);
    const white = Color(0xFFFFFFFF);
    for (final t in tester.widgetList<RichText>(
      find.descendant(of: _strip, matching: find.byType(RichText)),
    )) {
      expect(t.text.style?.color, isNot(white), reason: '${t.text}');
    }
  });
}
