// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/alarm/alarm_hub.dart' show AlarmKind;
import 'package:dhruva/anchor/alarm_service.dart' show notificationsOffText;
import 'package:dhruva/anchor/anchor_sheet.dart' show anchorNotHereText;
import 'package:dhruva/anchor/anchor_watch.dart'
    show alarmReason, notOnThisDeviceText, serviceStartTimeoutText;
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart' show UiSize;
import 'package:dhruva/widgets/simulator_banner.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart'
    show PanicException;
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import 'helpers/set_colour_mode.dart';

PositionFixDto fixAt(double lat, double lon, {double accuracy = 5}) =>
    PositionFixDto(
      pos: LatLonDto(lat: lat, lon: lon),
      sogKn: 0,
      accuracyM: accuracy,
      timeMs: 1766000000000,
      source: FixSourceDto.device,
    );

const watching0 = AnchorStateDto(
  kind: AnchorStateKind.watching,
  isAlarm: false,
  distanceM: 0,
  bearingDeg: 0,
);

/// Armed with no good fix since: the engine sends no distance.
const waiting = AnchorStateDto(kind: AnchorStateKind.watching, isAlarm: false);

AnchorStateDto watchingAt(double m, double deg) => AnchorStateDto(
  kind: AnchorStateKind.watching,
  isAlarm: false,
  distanceM: m,
  bearingDeg: deg,
);

const dragging = AnchorStateDto(
  kind: AnchorStateKind.dragging,
  isAlarm: true,
  distanceM: 87,
);

const gpsLost = AnchorStateDto(
  kind: AnchorStateKind.gpsLost,
  isAlarm: true,
  sinceMs: 1766000000000,
);

const poorAccuracy = AnchorStateDto(
  kind: AnchorStateKind.poorAccuracy,
  isAlarm: true,
  accuracyM: 45,
);

const notOnThisDevice = AnchorStateDto(
  kind: AnchorStateKind.notOnThisDevice,
  isAlarm: true,
);

void main() {
  late FakeEngineApi api;
  late FakeAlarmService service;
  late FakeAlarmPlayer player;

  setUp(() {
    api = FakeEngineApi();
    service = FakeAlarmService();
    player = FakeAlarmPlayer();
  });
  tearDown(() => api.close());

  Future<void> pumpApp(WidgetTester tester) async {
    tester.view.physicalSize = const Size(800, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(api: api, alarmService: service, alarmPlayer: player),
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

  Future<void> dropAnchor(WidgetTester tester) async {
    await tester.tap(find.byKey(const Key('dropAnchorButton')));
    await tester.pumpAndSettle();
  }

  /// The app open on the anchor sheet, armed with a fix behind it.
  Future<void> armed(WidgetTester tester) async {
    api.boat = true;
    api.fix = fixAt(15, 73.8);
    await pumpApp(tester);
    await openAnchor(tester);
    await dropAnchor(tester);
  }

  // The row is never off: the page itself asks for the Boat GPS.
  for (final boatGps in [null, false]) {
    testWidgets('without_a_boat_gps_the_page_opens_and_arms_$boatGps', (
      tester,
    ) async {
      api.fix = fixAt(15, 73.8);
      api.boat = boatGps;
      await pumpApp(tester);
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
      expect(find.text('Watch on'), findsNothing);
      await tester.tap(find.byKey(const Key('menuPlace_anchor')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('radiusSlider')), findsOneWidget);
      await dropAnchor(tester);
      expect(api.arms, isEmpty);
      await tester.tap(find.byKey(const Key('boatGpsYes')));
      await tester.pumpAndSettle();
      expect(api.boatGpsSet, [true]);
      expect(api.arms, hasLength(1));
      // The menu says the watch is on.
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
      expect(find.text('Watch on'), findsOneWidget);
    });
  }

  testWidgets('asks_boat_gps_question_before_first_arm', (tester) async {
    api.fix = fixAt(15, 73.8);
    await pumpApp(tester);
    await openAnchor(tester);
    // The menu let us in; the answer is gone by the time we arm.
    api.boat = null;
    await dropAnchor(tester);

    expect(find.text('Is this device fixed on the boat?'), findsOneWidget);
    expect(
      find.text('The anchor alarm needs a device that stays aboard.'),
      findsOneWidget,
    );
    expect(find.widgetWithText(TextButton, 'Carried'), findsOneWidget);
    expect(find.widgetWithText(TextButton, 'Fixed'), findsOneWidget);
    expect(api.arms, isEmpty);

    await tester.tap(find.byKey(const Key('boatGpsYes')));
    await tester.pumpAndSettle();
    expect(api.boatGpsSet, [true]);
    expect(api.arms, hasLength(1));
    expect(api.arms.single.$1, isNull, reason: 'armed at the boat');
    expect(api.arms.single.$2, 40, reason: 'default radius');
  });

  testWidgets('no_answer_does_not_arm', (tester) async {
    api.fix = fixAt(15, 73.8);
    await pumpApp(tester);
    await openAnchor(tester);
    // The menu let us in; the answer is gone by the time we arm.
    api.boat = null;
    await dropAnchor(tester);
    await tester.tap(find.byKey(const Key('boatGpsNo')));
    await tester.pumpAndSettle();

    expect(api.arms, isEmpty);
    expect(api.boatGpsSet, isNot(contains(true)));
    expect(service.starts, 0);
    expect(
      find.text(
        'No anchor alarm on a carried device: it moves without the boat. Use '
        'one that stays aboard.',
      ),
      findsWidgets,
    );
  });

  // #86: a phone or tablet never runs the anchor watch.
  testWidgets('phone_or_tablet_is_not_offered_the_anchor_watch', (
    tester,
  ) async {
    api.anchorAllowedHere = false;
    api.fix = fixAt(15, 73.8);
    await pumpApp(tester);
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('menuPlace_anchor')), findsNothing);
    expect(api.arms, isEmpty);
    expect(api.boatGpsSet, isEmpty);
  });

  // #86, upgrade from v0.1.0: never disarmed silently.
  testWidgets('watch_restored_on_a_phone_alarms_and_says_why', (tester) async {
    api.anchorAllowedHere = false;
    api.boat = false;
    api.anchor = notOnThisDevice;
    await pumpApp(tester);
    expect(player.plays, 1);
    expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
    expect(find.text(notOnThisDeviceText), findsWidgets);

    await tester.tap(find.byKey(const Key('stopAlarmButton')));
    await tester.pumpAndSettle();
    expect(player.playing, isFalse);
    expect(api.disarms, 1);
    // No re-arm here: this device can't run the watch.
    expect(find.byKey(const Key('rearmHereButton')), findsNothing);
    expect(find.byKey(const Key('rearmSameButton')), findsNothing);
    expect(find.text(anchorNotHereText), findsOneWidget);
  });

  // #312: the chart's circle follows the watch with no GPS fix to redraw it.
  group('chart circle', () {
    final circle = find.byKey(const Key('anchorCircle'));
    final marker = find.byKey(const Key('anchorMarker'));

    double border(WidgetTester tester) =>
        tester.widget<CircleLayer>(circle).circles.single.borderStrokeWidth;

    Future<void> change(WidgetTester tester, void Function() act) async {
      act();
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 100));
    }

    /// The app started on a watch already armed: the circle is drawn from
    /// the first build, so what follows shows whether it is redrawn.
    Future<void> restored(WidgetTester tester) async {
      api.config = const AnchorConfigDto(
        anchor: LatLonDto(lat: 15, lon: 73.8),
        radiusM: 40,
      );
      api.anchor = watching0;
      await pumpApp(tester);
      expect(circle, findsOneWidget);
      expect(marker, findsOneWidget);
    }

    testWidgets('arming_with_no_later_fix_shows_it', (tester) async {
      await armed(tester);
      // The Anchor page covers the chart on this window.
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      expect(circle, findsOneWidget);
      expect(marker, findsOneWidget);
    });

    testWidgets('disarm_with_no_fix_removes_it', (tester) async {
      await restored(tester);
      await change(tester, api.disarmAnchor);
      expect(circle, findsNothing);
      expect(marker, findsNothing);
    });

    testWidgets('alarm_thickens_it_at_once', (tester) async {
      await restored(tester);
      expect(border(tester), 3);
      await change(tester, () => api.emitAnchor(gpsLost));
      expect(border(tester), 6);
    });

    testWidgets('gps_lost_stop_alarm_leave_off_removes_it', (tester) async {
      await restored(tester);
      await change(tester, () => api.emitAnchor(gpsLost));
      await tester.tap(find.byKey(const Key('stopAlarmButton')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Leave off'));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('alarmScreen')), findsNothing);
      expect(api.config, isNull);
      expect(circle, findsNothing);
      expect(marker, findsNothing);
    });
  });

  testWidgets('arming_starts_foreground_service', (tester) async {
    await armed(tester);
    expect(api.arms, hasLength(1));
    expect(service.starts, 1);
    expect(player.plays, 0);
  });

  testWidgets('dragging_event_starts_alarm_sound', (tester) async {
    await armed(tester);
    api.emitAnchor(dragging);
    await tester.pump(const Duration(milliseconds: 100));

    expect(player.plays, 1);
    expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
    expect(find.textContaining('DRAGGING'), findsWidgets);
    expect(service.alarms, isNotEmpty);
  });

  testWidgets('restored_armed_anchor_restarts_service', (tester) async {
    api.boat = true;
    api.anchor = watchingAt(12, 90);
    api.config = const AnchorConfigDto(
      anchor: LatLonDto(lat: 15, lon: 73.8),
      radiusM: 40,
    );
    await pumpApp(tester);

    expect(service.starts, 1);
    final ev = api.calls.indexOf('events');
    expect(ev, isNonNegative);
    expect(api.calls.indexOf('anchorState'), greaterThan(ev));
  });

  testWidgets('disarmed_at_start_does_not_start_service', (tester) async {
    await pumpApp(tester);
    expect(service.starts, 0);
    expect(player.plays, 0);
  });

  // Amendment 1: each arm error is told clearly.
  testWidgets('arm_errors_are_shown', (tester) async {
    api.boat = true;
    await pumpApp(tester); // no fix
    await openAnchor(tester);
    await dropAnchor(tester);
    expect(find.textContaining('No GPS position yet'), findsOneWidget);
    expect(service.starts, 0);

    api.fix = fixAt(15, 73.8);
    api.failArm = const BridgeError(
      kind: BridgeErrorKind.notBoatGps,
      message: '',
    );
    await dropAnchor(tester);
    expect(
      find.text('This device is not the Boat GPS. Set it in Settings, GPS.'),
      findsOne,
    );

    api.failArm = const BridgeError(
      kind: BridgeErrorKind.invalidInput,
      message: 'anchor radius must be a finite number above 0, got 0',
    );
    await dropAnchor(tester);
    expect(find.textContaining('radius'), findsWidgets);
    expect(service.starts, 0);
  });

  // Amendment 2: no "0 m" before the first fix since arming.
  testWidgets('waiting_for_gps_until_fix_after_arming', (tester) async {
    await armed(tester);
    // The strip says so; the page has no distance to give yet.
    final status = find.byKey(const Key('anchorStatus'));
    expect(
      find.descendant(
        of: find.byKey(const Key('anchorStrip')),
        matching: find.text('Waiting for GPS…'),
      ),
      findsOneWidget,
    );
    expect(
      find.descendant(of: status, matching: find.text('—')),
      findsOneWidget,
    );
    expect(find.textContaining('0 m from'), findsNothing);

    api.emitAnchor(watchingAt(23, 45));
    api.emitFix(fixAt(15.0001, 73.8001));
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.textContaining('23 m'), findsWidgets);
    expect(find.text('Waiting for GPS…'), findsNothing);
  });

  // The strip on top says the state: the page shows its figures instead.
  testWidgets('watching_page_shows_figures_not_the_strip_sentence', (
    tester,
  ) async {
    await armed(tester);
    api.emitAnchor(watchingAt(12, 90));
    await tester.pump(const Duration(milliseconds: 100));
    const sentence = 'Watching — boat 12 m from anchor, bearing 090°';
    expect(
      find.descendant(
        of: find.byKey(const Key('anchorStrip')),
        matching: find.text(sentence),
      ),
      findsOneWidget,
    );
    expect(find.text(sentence), findsOneWidget);
    final status = find.byKey(const Key('anchorStatus'));
    for (final words in ['Distance', '12 m', 'Radius', '40 m']) {
      expect(
        find.descendant(of: status, matching: find.text(words)),
        findsOneWidget,
        reason: words,
      );
    }
    // No box: a box is for a fault.
    expect(
      find.descendant(of: status, matching: find.byType(Container)),
      findsNothing,
    );
  });

  testWidgets('no_bearing_when_the_boat_is_on_the_anchor', (tester) async {
    await armed(tester);
    api.emitAnchor(watching0);
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('Watching — boat 0 m from anchor'), findsOneWidget);
    expect(find.textContaining('bearing 000'), findsNothing);
  });

  testWidgets('gps_lost_with_the_page_open_shows_the_fault', (tester) async {
    await armed(tester);
    api.emitAnchor(watchingAt(12, 90));
    await tester.pump(const Duration(milliseconds: 100));
    api.emitAnchor(gpsLost);
    await tester.pump(const Duration(milliseconds: 100));
    final status = find.byKey(const Key('anchorStatus'), skipOffstage: false);
    expect(status, findsOneWidget);
    final box = tester.widget<Container>(
      find.descendant(
        of: status,
        matching: find.byType(Container, skipOffstage: false),
        matchRoot: true,
        skipOffstage: false,
      ),
    );
    final scheme = Theme.of(tester.element(status)).colorScheme;
    expect((box.decoration! as BoxDecoration).color, scheme.primary);
    expect(
      find.descendant(
        of: status,
        matching: find.textContaining('GPS', skipOffstage: false),
        skipOffstage: false,
      ),
      findsOneWidget,
    );
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('radius_slider_starts_on_the_margin', (tester) async {
    api.fix = fixAt(15, 73.8);
    await pumpApp(tester);
    await openAnchor(tester);
    final slider = tester.widget<Slider>(find.byKey(const Key('radiusSlider')));
    final sizes = DhruvaSizes.of(
      tester.element(find.byKey(const Key('radiusSlider'))),
    );
    expect(
      slider.padding,
      EdgeInsets.symmetric(horizontal: sizes.sliderThumbRadius),
    );
  });

  testWidgets('restored_watch_waits_for_gps', (tester) async {
    api.boat = true;
    api.fix = fixAt(15, 73.8); // from before the restart
    api.anchor = waiting;
    api.config = const AnchorConfigDto(
      anchor: LatLonDto(lat: 15, lon: 73.8),
      radiusM: 40,
    );
    await pumpApp(tester);
    await openAnchor(tester);
    expect(find.text('Waiting for GPS…'), findsWidgets);
  });

  // The engine says whether there is a fix: a distance, also 0 m.
  testWidgets('simulator_at_rest_on_the_anchor_is_watching', (tester) async {
    await armed(tester);
    api.emitFix(
      const PositionFixDto(
        pos: LatLonDto(lat: 15, lon: 73.8),
        sogKn: 0,
        accuracyM: 5,
        timeMs: 1766000000000,
        source: FixSourceDto.simulator,
      ),
    );
    api.emitAnchor(watching0);
    await tester.pump(const Duration(milliseconds: 100));
    expect(
      find.textContaining('Watching — boat 0 m from anchor'),
      findsWidgets,
    );
    expect(find.text('Waiting for GPS…'), findsNothing);
  });

  testWidgets('a_fix_the_engine_did_not_take_is_not_a_position', (
    tester,
  ) async {
    await armed(tester);
    api.emitFix(fixAt(15, 73.8));
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('Waiting for GPS…'), findsWidgets);
    expect(find.textContaining('from anchor'), findsNothing);
  });

  testWidgets('gps_lost_before_any_fix_still_alarms', (tester) async {
    await armed(tester);
    api.emitAnchor(gpsLost);
    await tester.pump(const Duration(milliseconds: 100));
    expect(player.plays, 1);
    expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
    expect(find.text('Waiting for GPS…'), findsNothing);
  });

  // Amendment 3: a restore failure is unmissable and stays.
  testWidgets('restore_error_shows_persistent_warning', (tester) async {
    api.restoreError = 'settings unreadable';
    await pumpApp(tester);
    final banner = find.byKey(const Key('restoreErrorBanner'));
    expect(banner, findsOneWidget);
    expect(
      find.textContaining('Anchor alarm could not be restored — re-arm it'),
      findsOneWidget,
    );
    await tester.pump(const Duration(seconds: 30));
    expect(banner, findsOneWidget, reason: 'not a transient snackbar');

    await tester.tap(find.byKey(const Key('dismissRestoreError')));
    await tester.pumpAndSettle();
    expect(banner, findsNothing);
  });

  testWidgets('a_restore_error_that_appears_late_is_shown_and_clears_late', (
    tester,
  ) async {
    await pumpApp(tester);
    final banner = find.byKey(const Key('restoreErrorBanner'));
    expect(banner, findsNothing);

    // The engine found the safety state lost after start-up: it sets the
    // error and sends an Anchor event (the watch itself stays disarmed).
    api.restoreError = 'the safety state was lost';
    api.emitAnchor(
      const AnchorStateDto(kind: AnchorStateKind.disarmed, isAlarm: false),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(banner, findsOneWidget);

    // Dismissed by the crew: the same error on a later event stays gone.
    await tester.tap(find.byKey(const Key('dismissRestoreError')));
    await tester.pumpAndSettle();
    api.emitAnchor(
      const AnchorStateDto(kind: AnchorStateKind.disarmed, isAlarm: false),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(banner, findsNothing);

    // A new error shows again.
    api.restoreError = 'another';
    api.emitAnchor(
      const AnchorStateDto(kind: AnchorStateKind.disarmed, isAlarm: false),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(banner, findsOneWidget);

    // A late merge clears it.
    api.restoreError = null;
    api.emitAnchor(
      const AnchorStateDto(kind: AnchorStateKind.disarmed, isAlarm: false),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(banner, findsNothing);
  });

  testWidgets('arming_clears_restore_warning', (tester) async {
    api.restoreError = 'settings unreadable';
    api.boat = true;
    api.fix = fixAt(15, 73.8);
    await pumpApp(tester);
    await openAnchor(tester);
    await dropAnchor(tester);
    await tester.tap(find.byKey(const Key('backButton')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('restoreErrorBanner')), findsNothing);
  });

  test('poor_accuracy_without_a_figure_says_unknown', () {
    const unknown = AnchorStateDto(
      kind: AnchorStateKind.poorAccuracy,
      isAlarm: true,
    );
    expect(alarmReason(unknown), contains('accuracy unknown'));
    expect(alarmReason(poorAccuracy), contains('±45 m'));
  });

  // Amendment 5: every alarm state sounds and none looks OK.
  for (final (name, state, reason) in [
    ('gps_lost_starts_alarm_sound', gpsLost, 'GPS LOST'),
    ('poor_accuracy_starts_alarm_sound', poorAccuracy, 'POOR GPS ACCURACY'),
  ]) {
    testWidgets(name, (tester) async {
      await armed(tester);
      api.emitAnchor(state);
      await tester.pump(const Duration(milliseconds: 100));

      expect(player.plays, 1);
      expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
      expect(find.textContaining(reason), findsWidgets);
      expect(find.textContaining('Watching'), findsNothing);
    });
  }

  testWidgets('sound_keeps_on_after_alarm_clears_until_stopped', (
    tester,
  ) async {
    await armed(tester);
    api.emitAnchor(gpsLost);
    await tester.pump(const Duration(milliseconds: 100));
    api.emitAnchor(watchingAt(10, 0));
    await tester.pump(const Duration(milliseconds: 100));

    expect(player.playing, isTrue);
    expect(player.stops, 0);
    expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
  });

  testWidgets('alarm_at_start_sounds', (tester) async {
    api.boat = true;
    api.anchor = gpsLost;
    await pumpApp(tester);
    expect(player.plays, 1);
    expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
  });

  // Amendment 8: a deliberate, large Stop that disarms, then re-arm.
  testWidgets('stop_alarm_disarms_and_offers_rearm', (tester) async {
    await armed(tester);
    api.emitAnchor(dragging);
    await tester.pump(const Duration(milliseconds: 100));

    final stop = find.byKey(const Key('stopAlarmButton'));
    expect(tester.getSize(stop).height, greaterThanOrEqualTo(72));

    // A swipe does not dismiss it.
    await tester.drag(
      find.byKey(const Key('alarmScreen')),
      const Offset(600, 0),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
    expect(player.playing, isTrue);

    await tester.tap(stop);
    await tester.pumpAndSettle();
    expect(player.playing, isFalse);
    expect(api.disarms, 1);
    expect(service.clears, greaterThanOrEqualTo(1));
    expect(find.byKey(const Key('rearmHereButton')), findsOneWidget);

    api.emitFix(fixAt(15.001, 73.8));
    await tester.tap(find.byKey(const Key('rearmHereButton')));
    await tester.pumpAndSettle();
    expect(api.arms, hasLength(2));
    expect(api.arms.last.$1, isNull, reason: 'here = the boat');
    expect(api.arms.last.$2, 40, reason: 'same radius');
    expect(find.byKey(const Key('rearmHereButton')), findsNothing);
  });

  testWidgets('rearm_at_same_spot_uses_old_anchor', (tester) async {
    await armed(tester);
    api.emitAnchor(gpsLost);
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('stopAlarmButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('rearmSameButton')));
    await tester.pumpAndSettle();
    expect(api.arms.last.$1, const LatLonDto(lat: 15, lon: 73.8));
    expect(api.arms.last.$2, 40);
  });

  testWidgets('failed_disarm_keeps_watch_and_says_so', (tester) async {
    await armed(tester);
    api.emitAnchor(dragging);
    await tester.pump(const Duration(milliseconds: 100));
    api.failDisarm = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'disk full',
    );
    await tester.tap(find.byKey(const Key('stopAlarmButton')));
    await tester.pumpAndSettle();
    expect(find.textContaining('disk full'), findsWidgets);
    expect(service.stops, 0, reason: 'still armed: keep the service');
  });

  testWidgets('failed_disarm_with_no_words_says_the_watch_is_on', (
    tester,
  ) async {
    await armed(tester);
    api.emitAnchor(dragging);
    await tester.pump(const Duration(milliseconds: 100));
    api.failDisarm = const BridgeError(
      kind: BridgeErrorKind.store,
      message: '',
    );
    await tester.tap(find.byKey(const Key('stopAlarmButton')));
    await tester.pumpAndSettle();
    expect(
      find.text(
        'Could not turn the anchor watch off. It is still on. '
        'Something went wrong. Try again.',
      ),
      findsWidgets,
    );
    expect(find.textContaining('engine error'), findsNothing);
    expect(service.stops, 0, reason: 'still armed: keep the service');
  });

  testWidgets('service_start_failure_is_shown', (tester) async {
    service.startError = 'Location permission refused';
    await armed(tester);
    expect(find.textContaining('Location permission refused'), findsWidgets);
  });

  testWidgets('lift_anchor_disarms_and_stops_service', (tester) async {
    await armed(tester);
    await tester.tap(find.byKey(const Key('liftAnchorButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await tester.pumpAndSettle();
    expect(api.disarms, 1);
    expect(service.stops, 1);
  });

  testWidgets('simulator_banner_on_sheet_and_alarm', (tester) async {
    api.setSimulator(
      const SimConfigDto(
        start: LatLonDto(lat: 15, lon: 73.8),
        sogKn: 0,
        cogDeg: 0,
      ),
    );
    await armed(tester);
    expect(find.byType(SimulatorBanner), findsWidgets);
    api.emitAnchor(dragging);
    await tester.pump(const Duration(milliseconds: 100));
    expect(
      find.descendant(
        of: find.byKey(const Key('alarmScreen')),
        matching: find.byType(SimulatorBanner),
      ),
      findsOneWidget,
    );
  });

  testWidgets('radius_slider_sets_arm_radius', (tester) async {
    api.boat = true;
    api.fix = fixAt(15, 73.8);
    await pumpApp(tester);
    await openAnchor(tester);
    final slider = tester.widget<Slider>(find.byKey(const Key('radiusSlider')));
    expect(slider.min, 10);
    expect(slider.max, 300);
    slider.onChanged!(100);
    await tester.pump();
    expect(find.textContaining('100 m'), findsWidgets);
    await dropAnchor(tester);
    expect(api.arms.single.$2, 100);
  });

  // Amendment 11: red on black at night, nothing white.
  testWidgets('night_alarm_screen_is_red_on_black', (tester) async {
    await armed(tester);
    await tester.tap(find.byKey(const Key('backButton')));
    await tester.pumpAndSettle();
    await setColourMode(tester, ColourModeDto.night);
    api.emitAnchor(dragging);
    await tester.pump(const Duration(milliseconds: 100));

    final screen = find.byKey(const Key('alarmScreen'));
    expect(tester.widget<Material>(screen).color, const Color(0xFF000000));
    const white = Color(0xFFFFFFFF);
    final texts = tester.widgetList<Text>(
      find.descendant(of: screen, matching: find.byType(Text)),
    );
    expect(texts, isNotEmpty);
    for (final t in texts) {
      final c = DefaultTextStyle.of(tester.element(find.byWidget(t))).style
          .merge(t.style)
          .color;
      expect(c, isNot(white), reason: '"${t.data}" is white');
      expect(c?.r, greaterThan(c?.g ?? 1), reason: '"${t.data}" not red');
    }
  });

  // Back on the chart must not end the app (and its watch) while armed.
  group('system back', () {
    late List<String> platformCalls;

    Future<void> back(WidgetTester tester) async {
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
    }

    setUp(() => platformCalls = []);

    Future<void> mockPlatform(WidgetTester tester) async {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          platformCalls.add(call.method);
          return null;
        },
      );
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          null,
        ),
      );
    }

    testWidgets('back_while_armed_moves_to_background', (tester) async {
      await armed(tester);
      await mockPlatform(tester);
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      await back(tester);
      expect(service.backgrounds, 0, reason: 'the first only asks');
      await back(tester);

      expect(platformCalls, isNot(contains('SystemNavigator.pop')));
      expect(service.backgrounds, 1);
      expect(api.disarms, 0);
    });

    testWidgets('back_while_alarming_does_nothing', (tester) async {
      await armed(tester);
      await mockPlatform(tester);
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      api.emitAnchor(dragging);
      await tester.pump(const Duration(milliseconds: 100));
      await back(tester);

      expect(platformCalls, isNot(contains('SystemNavigator.pop')));
      expect(service.backgrounds, 0);
      expect(player.playing, isTrue);
      expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
    });

    testWidgets('back_when_disarmed_leaves_app', (tester) async {
      await pumpApp(tester);
      await mockPlatform(tester);
      await back(tester);
      expect(platformCalls, isNot(contains('SystemNavigator.pop')));
      await back(tester);
      expect(platformCalls, contains('SystemNavigator.pop'));
      expect(service.backgrounds, 0);
    });
  });

  // Fix round 1.
  testWidgets('player_interrupted_mid_alarm_plays_again', (tester) async {
    await armed(tester);
    api.emitAnchor(dragging);
    await tester.pump(const Duration(milliseconds: 100));
    expect(player.plays, 1);

    player.interrupt(); // e.g. another app took audio focus
    await tester.pump(const Duration(milliseconds: 100));
    expect(player.plays, 2);
    expect(player.playing, isTrue);
  });

  testWidgets('player_restart_failure_shows_sound_failed', (tester) async {
    await armed(tester);
    api.emitAnchor(gpsLost);
    await tester.pump(const Duration(milliseconds: 100));
    player.failPlay = StateError('no audio');
    player.interrupt();
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('NO ALARM SOUND. Stay on watch.'), findsOneWidget);
    expect(find.byKey(const Key('stopAlarmButton')), findsOneWidget);
  });

  testWidgets('player_interrupt_when_silent_does_not_play', (tester) async {
    await armed(tester);
    player.interrupt();
    await tester.pump(const Duration(milliseconds: 100));
    expect(player.plays, 0);
  });

  testWidgets('shows_over_lock_screen_only_while_alarm_is_up', (tester) async {
    await armed(tester);
    expect(service.lockScreen, isEmpty);
    api.emitAnchor(dragging);
    await tester.pump(const Duration(milliseconds: 100));
    expect(service.lockScreen, [true]);
    await tester.tap(find.byKey(const Key('stopAlarmButton')));
    await tester.pumpAndSettle();
    expect(service.lockScreen, [true, false]);
  });

  testWidgets('failed_disarm_resounds_after_2_minutes', (tester) async {
    await armed(tester);
    api.emitAnchor(dragging);
    await tester.pump(const Duration(milliseconds: 100));
    api.failDisarm = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'disk full',
    );
    await tester.tap(find.byKey(const Key('stopAlarmButton')));
    await tester.pumpAndSettle();
    expect(player.playing, isFalse);

    await tester.pump(const Duration(seconds: 100));
    expect(player.plays, 1, reason: 'quiet for 2 minutes');
    await tester.pump(const Duration(seconds: 21));
    expect(player.plays, 2);
    expect(player.playing, isTrue);
    expect(find.byKey(const Key('stopAlarmButton')), findsOneWidget);
  });

  testWidgets('failed_disarm_resounds_when_alarm_kind_changes', (tester) async {
    await armed(tester);
    api.emitAnchor(gpsLost);
    await tester.pump(const Duration(milliseconds: 100));
    api.failDisarm = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'disk full',
    );
    await tester.tap(find.byKey(const Key('stopAlarmButton')));
    await tester.pumpAndSettle();
    expect(player.playing, isFalse);

    api.emitAnchor(poorAccuracy);
    await tester.pump(const Duration(milliseconds: 100));
    expect(player.plays, 2);
    expect(find.textContaining('POOR GPS ACCURACY'), findsWidgets);
  });

  testWidgets('notifications_off_warning_on_anchor_page', (tester) async {
    service.notificationWarning = notificationsOffText;
    await armed(tester);
    expect(
      find.text(
        "Notifications are off — the alarm can't show on the lock screen",
      ),
      findsOneWidget,
    );
  });

  testWidgets('notification_warning_goes_after_resume_once_allowed', (
    tester,
  ) async {
    service.notificationWarning = notificationsOffText;
    await armed(tester);
    expect(find.text(notificationsOffText), findsOneWidget);
    service.notificationWarning = null; // turned on in the system settings
    for (final state in [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
      AppLifecycleState.paused,
      AppLifecycleState.hidden,
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
    await tester.pumpAndSettle();
    expect(find.text(notificationsOffText), findsNothing);
  });

  testWidgets('notification_stop_tap_stops_the_anchor_alarm', (tester) async {
    await armed(tester);
    api.emitAnchor(dragging);
    await tester.pump(const Duration(milliseconds: 100));
    expect(player.playing, isTrue);
    service.tapStop(AlarmKind.anchor);
    await tester.pumpAndSettle();
    expect(player.playing, isFalse);
    expect(api.disarms, 1, reason: 'the same path as the Stop button');
  });

  testWidgets('notification_stop_tap_when_quiet_does_nothing', (tester) async {
    await armed(tester);
    service.tapStop(AlarmKind.anchor);
    await tester.pumpAndSettle();
    expect(api.disarms, 0);
  });

  testWidgets('engine_events_ending_shows_warning', (tester) async {
    await armed(tester);
    // Not awaited: its future waits on the fake clock.
    unawaited(api.close());
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.textContaining('NOT MONITORED'), findsWidgets);
  });

  // Fix round 2.
  testWidgets('monitor_lost_while_armed_sounds_alarm', (tester) async {
    await armed(tester);
    unawaited(api.close());
    await tester.pump(const Duration(milliseconds: 100));
    expect(player.plays, 1);
    expect(
      find.descendant(
        of: find.byKey(const Key('alarmScreen')),
        matching: find.textContaining('NOT MONITORED'),
      ),
      findsWidgets,
    );
  });

  testWidgets('monitor_lost_while_disarmed_does_not_sound', (tester) async {
    await pumpApp(tester);
    unawaited(api.close());
    await tester.pump(const Duration(milliseconds: 100));
    expect(player.plays, 0);
    expect(find.textContaining('NOT MONITORED'), findsWidgets);
  });

  testWidgets('sound_error_clears_after_successful_play', (tester) async {
    await armed(tester);
    api.emitAnchor(dragging);
    await tester.pump(const Duration(milliseconds: 100));
    player.failPlay = StateError('stuck');
    player.interrupt();
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('NO ALARM SOUND. Stay on watch.'), findsOneWidget);

    player.failPlay = null;
    player.interrupt();
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('NO ALARM SOUND. Stay on watch.'), findsNothing);
  });

  testWidgets('sound_error_clears_when_player_recovers', (tester) async {
    await armed(tester);
    api.emitAnchor(dragging);
    await tester.pump(const Duration(milliseconds: 100));
    player.failPlay = StateError('stuck');
    player.interrupt();
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('NO ALARM SOUND. Stay on watch.'), findsOneWidget);
    player.recover();
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('NO ALARM SOUND. Stay on watch.'), findsNothing);
  });

  // Fix round 3.
  testWidgets('stop_that_never_returns_still_disarms', (tester) async {
    await armed(tester);
    api.emitAnchor(dragging);
    await tester.pump(const Duration(milliseconds: 100));
    player.holdStop = Completer<void>(); // never completes
    await tester.tap(find.byKey(const Key('stopAlarmButton')));
    await tester.pump(const Duration(seconds: 11));
    expect(api.disarms, 1);
    expect(
      find.text('Sound may still be on — tap Stop again.'),
      findsOneWidget,
    );
  });

  // Fix round 4.
  testWidgets('stop_failure_keeps_alarm_screen_and_retries_stop', (
    tester,
  ) async {
    await armed(tester);
    api.emitAnchor(dragging);
    await tester.pump(const Duration(milliseconds: 100));
    player.failStop = StateError('player hung');
    await tester.tap(find.byKey(const Key('stopAlarmButton')));
    await tester.pumpAndSettle();
    expect(api.disarms, 1, reason: 'disarm still goes ahead');
    expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
    expect(
      find.textContaining('Sound may still be on — tap Stop again'),
      findsOneWidget,
    );
    final again = find.byKey(const Key('stopAlarmButton'));
    expect(again, findsOneWidget);
    expect(tester.getSize(again).height, greaterThanOrEqualTo(72));
    expect(
      find.byKey(const Key('closeAlarmButton')),
      findsNothing,
      reason: 'the screen cannot be closed while the sound may be on',
    );
    expect(
      find.text('Anchor watch is off'),
      findsNothing,
      reason: 'must not look stopped while it may still be playing',
    );
    expect(
      find.byKey(const Key('rearmHereButton')),
      findsOneWidget,
      reason: 'disarmed: re-arming must stay possible',
    );

    player.failStop = null;
    await tester.tap(again);
    await tester.pumpAndSettle();
    expect(player.stops, 2, reason: 'the tap retried the stop');
    expect(api.disarms, 1, reason: 'not disarmed twice');
    expect(find.textContaining('Sound may still be on'), findsNothing);
    expect(find.byKey(const Key('stopAlarmButton')), findsNothing);
    expect(find.byKey(const Key('rearmHereButton')), findsOneWidget);
  });

  testWidgets('stop_that_hangs_says_sound_may_still_be_on', (tester) async {
    await armed(tester);
    api.emitAnchor(dragging);
    await tester.pump(const Duration(milliseconds: 100));
    player.holdStop = Completer<void>(); // never completes
    await tester.tap(find.byKey(const Key('stopAlarmButton')));
    await tester.pump(const Duration(seconds: 13));
    expect(api.disarms, 1);
    expect(find.textContaining('Sound may still be on'), findsOneWidget);
    expect(find.byKey(const Key('stopAlarmButton')), findsOneWidget);
  });

  // Final review.
  group('final review', () {
    testWidgets('three_failed_stops_offer_close', (tester) async {
      await armed(tester);
      api.emitAnchor(dragging);
      await tester.pump(const Duration(milliseconds: 100));
      player.failStop = StateError('player hung');
      final stop = find.byKey(const Key('stopAlarmButton'));
      final close = find.byKey(const Key('closeAlarmButton'));
      for (var i = 1; i <= 2; i++) {
        await tester.tap(stop);
        await tester.pumpAndSettle();
        expect(close, findsNothing, reason: 'after $i failed stops');
      }
      await tester.tap(stop);
      await tester.pumpAndSettle();
      expect(close, findsOneWidget, reason: 'never trapped on the screen');
      expect(tester.getSize(close).height, greaterThanOrEqualTo(56));

      await tester.tap(close);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('alarmScreen')), findsNothing);
      expect(service.lockScreen.last, isFalse);
    });

    // A landscape phone: after three failed stops the user must still
    // reach Close and get out, banner or not.
    for (final view in const [Size(900, 360), Size(640, 360)]) {
      for (final sim in [false, true]) {
        final name =
            'close_after_three_failed_stops_at_'
            '${view.width.toInt()}x${view.height.toInt()}'
            '${sim ? '_simulating' : ''}';
        testWidgets(name, (tester) async {
          if (sim) {
            api.setSimulator(
              const SimConfigDto(
                start: LatLonDto(lat: 15, lon: 73.8),
                sogKn: 0,
                cogDeg: 0,
              ),
            );
          }
          await armed(tester);
          tester.view.physicalSize = view;
          await tester.pumpAndSettle();
          api.emitAnchor(dragging);
          await tester.pump(const Duration(milliseconds: 100));
          player.failStop = StateError('player hung');
          final stop = find.byKey(const Key('stopAlarmButton'));
          for (var i = 1; i <= 3; i++) {
            await tester.tap(stop);
            await tester.pumpAndSettle();
          }
          final screen = find.byKey(const Key('alarmScreen'));
          final close = find.byKey(const Key('closeAlarmButton'));
          // Close sits below the fold here: a cue must say so, and
          // tapping it scrolls on until Close shows whole.
          final cue = find.descendant(
            of: screen,
            matching: find.byKey(const Key('moreBelowCue')),
          );
          expect(cue, findsOneWidget, reason: 'Close is below: say so');
          for (var i = 0; i < 10 && cue.evaluate().isNotEmpty; i++) {
            await tester.tap(cue);
            await tester.pumpAndSettle();
          }
          expect(cue, findsNothing, reason: 'all of it shows now');
          expect(close, findsOneWidget);
          final r = tester.getRect(close);
          final s = tester.getRect(screen);
          expect(r.top, greaterThanOrEqualTo(s.top), reason: 'Close on screen');
          expect(
            r.bottom,
            lessThanOrEqualTo(s.bottom),
            reason: 'Close on screen',
          );
          expect(r.height, greaterThanOrEqualTo(56));
          // Not hidden behind Stop or the MOB row.
          final hit = tester.hitTestOnBinding(r.center);
          final closeBox = tester.renderObject(close);
          expect(
            hit.path.any((e) => e.target == closeBox),
            isTrue,
            reason: 'Close is not covered',
          );
          await tester.tap(close);
          await tester.pumpAndSettle();
          expect(screen, findsNothing);
        });
      }
    }

    testWidgets('alarm_screen_says_stopping_while_stop_is_in_flight', (
      tester,
    ) async {
      await armed(tester);
      api.emitAnchor(dragging);
      await tester.pump(const Duration(milliseconds: 100));
      player.holdStop = Completer<void>();
      await tester.tap(find.byKey(const Key('stopAlarmButton')));
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
      expect(find.text('Stopping…'), findsOneWidget);

      player.holdStop!.complete();
      await tester.pumpAndSettle();
      expect(api.disarms, 1);
      expect(find.byKey(const Key('rearmHereButton')), findsOneWidget);
    });

    testWidgets('new_alarm_during_stop_stays_over_lock_screen', (tester) async {
      await armed(tester);
      api.emitAnchor(gpsLost);
      await tester.pump(const Duration(milliseconds: 100));
      player.holdStop = Completer<void>();
      await tester.tap(find.byKey(const Key('stopAlarmButton')));
      await tester.pump(const Duration(milliseconds: 100));
      api.emitAnchor(dragging); // a new alarm while the stop is in flight
      await tester.pump(const Duration(milliseconds: 100));
      player.holdStop!.complete();
      await tester.pumpAndSettle();

      expect(service.lockScreen.last, isTrue);
      expect(player.playing, isTrue);
      expect(find.byKey(const Key('stopAlarmButton')), findsOneWidget);
      expect(find.textContaining('DRAGGING'), findsWidgets);
      expect(api.disarms, 0, reason: 'the new alarm is not disarmed unseen');
    });

    testWidgets('stop_tapped_for_a_new_alarm_during_a_stop_still_works', (
      tester,
    ) async {
      await armed(tester);
      api.emitAnchor(gpsLost);
      await tester.pump(const Duration(milliseconds: 100));
      player.holdStop = Completer<void>();
      await tester.tap(find.byKey(const Key('stopAlarmButton')));
      await tester.pump(const Duration(milliseconds: 100));
      api.emitAnchor(dragging);
      await tester.pump(const Duration(milliseconds: 100));
      // The new alarm shows Stop; a tap now must not be lost.
      await tester.tap(find.byKey(const Key('stopAlarmButton')));
      await tester.pump(const Duration(milliseconds: 100));
      final hold = player.holdStop!;
      player.holdStop = null;
      hold.complete();
      await tester.pumpAndSettle();

      expect(player.playing, isFalse);
      expect(api.disarms, 1);
      expect(find.byKey(const Key('rearmHereButton')), findsOneWidget);
    });

    testWidgets('quick_rearm_after_stop_keeps_the_service', (tester) async {
      await armed(tester);
      api.emitAnchor(dragging);
      await tester.pump(const Duration(milliseconds: 100));
      service.holdStop = Completer<void>(); // the service stop is slow
      await tester.tap(find.byKey(const Key('stopAlarmButton')));
      await tester.pumpAndSettle();
      api.emitFix(fixAt(15.001, 73.8));
      await tester.tap(find.byKey(const Key('rearmHereButton')));
      await tester.pumpAndSettle();
      service.holdStop!.complete();
      await tester.pumpAndSettle();

      expect(api.arms, hasLength(2));
      expect(service.running, isTrue, reason: 'armed: service must run');
    });

    testWidgets('panic_in_disarm_keeps_watch_and_resounds', (tester) async {
      await armed(tester);
      api.emitAnchor(dragging);
      await tester.pump(const Duration(milliseconds: 100));
      api.failDisarm = PanicException('engine panicked');
      await tester.tap(find.byKey(const Key('stopAlarmButton')));
      await tester.pumpAndSettle();
      expect(
        find.text('Could not turn the anchor watch off. It is still on.'),
        findsOneWidget,
      );
      expect(find.textContaining('engine panicked'), findsNothing);
      expect(service.stops, 0);
      await tester.pump(const Duration(seconds: 121));
      expect(player.plays, 2, reason: 'sounds again after 2 minutes');
    });

    testWidgets('panic_reading_the_watch_at_start_is_shown', (tester) async {
      api.failRestoreError = PanicException('restore panicked');
      api.failAnchorState = PanicException('state panicked');
      await pumpApp(tester);
      expect(tester.takeException(), isNull);
      expect(find.byKey(const Key('restoreErrorBanner')), findsOneWidget);
      expect(find.textContaining('panicked'), findsNothing);
      expect(
        find.textContaining('Could not read the anchor watch'),
        findsWidgets,
      );
    });

    testWidgets('a_wordless_error_reading_the_watch_is_a_plain_sentence', (
      tester,
    ) async {
      const silent = BridgeError(kind: BridgeErrorKind.store, message: '');
      api.failRestoreError = silent;
      api.failAnchorState = silent;
      await pumpApp(tester);
      expect(find.byKey(const Key('restoreErrorBanner')), findsOneWidget);
      expect(find.textContaining('engine error'), findsNothing);
      expect(
        find.textContaining(
          'Could not read the anchor watch. Something went wrong. Try again.',
        ),
        findsWidgets,
      );
    });

    testWidgets('a_panic_on_drop_anchor_shows_no_raw_text', (tester) async {
      api.failArm = PanicException('arm panicked');
      await pumpApp(tester);
      await openAnchor(tester);
      await dropAnchor(tester);
      expect(find.text('Could not set the anchor alarm.'), findsOneWidget);
      expect(find.textContaining('arm panicked'), findsNothing);
    });

    testWidgets('events_that_end_at_once_sound_when_armed', (tester) async {
      api.endEventsAtOnce = true;
      api.boat = true;
      api.anchor = watchingAt(12, 90);
      api.config = const AnchorConfigDto(
        anchor: LatLonDto(lat: 15, lon: 73.8),
        radiusM: 40,
      );
      await pumpApp(tester);
      expect(player.plays, 1);
      expect(
        find.descendant(
          of: find.byKey(const Key('alarmScreen')),
          matching: find.textContaining('NOT MONITORED'),
        ),
        findsWidgets,
      );
    });

    testWidgets('held_gps_lost_with_fixes_outside_says_outside_circle', (
      tester,
    ) async {
      await armed(tester);
      api.emitAnchor(gpsLost);
      await tester.pump(const Duration(milliseconds: 100));
      // Fixes come back, outside the circle: the engine holds GpsLost.
      api.emitFix(fixAt(15.001, 73.8));
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.text('OUTSIDE ANCHOR CIRCLE'), findsOneWidget);
      expect(find.text('GPS was lost'), findsOneWidget);
      expect(find.textContaining('111 m'), findsWidgets);
      expect(find.text('No position for 30 seconds'), findsNothing);
    });

    testWidgets('a_held_alarm_with_a_new_distance_still_says_outside', (
      tester,
    ) async {
      await armed(tester);
      api.emitAnchor(gpsLost);
      await tester.pump(const Duration(milliseconds: 100));
      api.emitFix(fixAt(15.001, 73.8));
      await tester.pump(const Duration(milliseconds: 100));
      final told = service.alarms.length;
      // The engine holds the same alarm, now with the newest distance.
      for (final (lat, m) in [(15.0012, 133.0), (15.0014, 155.0)]) {
        api.emitFix(fixAt(lat, 73.8));
        api.emitAnchor(
          AnchorStateDto(
            kind: AnchorStateKind.gpsLost,
            isAlarm: true,
            sinceMs: gpsLost.sinceMs,
            distanceM: m,
            bearingDeg: 0,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        expect(
          find.textContaining('OUTSIDE ANCHOR CIRCLE — GPS was lost'),
          findsWidgets,
        );
        expect(find.textContaining('no position for 30 seconds'), findsNothing);
      }
      // The notification alerted once, not again for every distance.
      expect(service.alarms.length, told);
    });

    testWidgets('fix_inside_circle_does_not_say_outside', (tester) async {
      await armed(tester);
      api.emitAnchor(gpsLost);
      await tester.pump(const Duration(milliseconds: 100));
      api.emitFix(fixAt(15.0001, 73.8)); // about 11 m
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.textContaining('OUTSIDE ANCHOR CIRCLE'), findsNothing);
    });
  });

  // Final review: nothing under the status bar when there is no banner.
  group('safe area', () {
    Future<void> withStatusBar(WidgetTester tester) async {
      tester.view.padding = const FakeViewPadding(top: 50);
      addTearDown(tester.view.resetPadding);
    }

    testWidgets('alarm_text_clears_the_status_bar', (tester) async {
      await armed(tester);
      await withStatusBar(tester);
      api.emitAnchor(dragging);
      await tester.pump(const Duration(milliseconds: 100));
      final text = find.descendant(
        of: find.byKey(const Key('alarmScreen')),
        matching: find.textContaining('DRAGGING'),
      );
      expect(tester.getTopLeft(text).dy, greaterThanOrEqualTo(50));
    });

    testWidgets('chart_strips_clear_the_status_bar', (tester) async {
      api.restoreError = 'settings unreadable';
      await pumpApp(tester);
      await withStatusBar(tester);
      await tester.pump();
      final banner = find.byKey(const Key('restoreErrorBanner'));
      expect(tester.getTopLeft(banner).dy, greaterThanOrEqualTo(50));
    });

    testWidgets('chart_strips_sit_right_under_the_simulator_banner', (
      tester,
    ) async {
      api.restoreError = 'settings unreadable';
      api.setSimulator(
        const SimConfigDto(
          start: LatLonDto(lat: 15, lon: 73.8),
          sogKn: 0,
          cogDeg: 0,
        ),
      );
      await pumpApp(tester);
      await withStatusBar(tester);
      await tester.pump();
      final sim = find.byType(SimulatorBanner);
      final banner = find.byKey(const Key('restoreErrorBanner'));
      expect(tester.getTopLeft(banner).dy, tester.getBottomLeft(sim).dy);
    });
  });

  // Parked fix 1: Stop stays reachable after "Close anyway".
  group('sound may be on after close', () {
    /// Three failed stops, then Close anyway (back on the anchor page).
    Future<void> closedAnywayOnAnchorPage(WidgetTester tester) async {
      await armed(tester);
      api.emitAnchor(dragging);
      await tester.pump(const Duration(milliseconds: 100));
      player.failStop = StateError('player hung');
      for (var i = 0; i < 3; i++) {
        await tester.tap(find.byKey(const Key('stopAlarmButton')));
        await tester.pumpAndSettle();
      }
      await tester.tap(find.byKey(const Key('closeAlarmButton')));
      await tester.pumpAndSettle();
    }

    /// Three failed stops, Close anyway, then back to the chart.
    Future<void> closedAnyway(WidgetTester tester) async {
      await closedAnywayOnAnchorPage(tester);
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
    }

    final strip = find.byKey(const Key('soundMayBeOnStrip'));
    final stripStop = find.byKey(const Key('soundMayBeOnStopButton'));

    testWidgets('close_anyway_shows_sound_may_be_on_strip', (tester) async {
      await closedAnyway(tester);
      expect(find.byKey(const Key('alarmScreen')), findsNothing);
      expect(strip, findsOneWidget);
      expect(
        find.descendant(
          of: strip,
          matching: find.textContaining('SOUND MAY STILL BE ON'),
        ),
        findsOneWidget,
      );
      expect(stripStop, findsOneWidget);
      expect(tester.getSize(stripStop).height, greaterThanOrEqualTo(56));
    });

    testWidgets('anchor_page_shows_strip_and_its_stop_works', (tester) async {
      await closedAnywayOnAnchorPage(tester);
      expect(find.byKey(const Key('anchorStatus')), findsOneWidget);
      expect(strip, findsOneWidget);
      expect(tester.getSize(stripStop).height, greaterThanOrEqualTo(56));
      final stopsBefore = player.stops;
      player.failStop = null;
      await tester.tap(stripStop);
      await tester.pumpAndSettle();
      expect(player.stops, stopsBefore + 1);
      expect(api.disarms, 1);
      expect(strip, findsNothing);
    });

    testWidgets('strip_stop_silences_without_disarm_and_clears', (
      tester,
    ) async {
      await closedAnyway(tester);
      final stopsBefore = player.stops;
      player.failStop = null;
      await tester.tap(stripStop);
      await tester.pumpAndSettle();
      expect(player.stops, stopsBefore + 1);
      expect(api.disarms, 1, reason: 'silence only: never disarm again');
      expect(strip, findsNothing);
      expect(find.byKey(const Key('alarmScreen')), findsNothing);
    });

    testWidgets('strip_stays_when_stop_fails_again', (tester) async {
      await closedAnyway(tester);
      final stopsBefore = player.stops;
      await tester.tap(stripStop);
      await tester.pumpAndSettle();
      expect(player.stops, stopsBefore + 1);
      expect(api.disarms, 1);
      expect(strip, findsOneWidget);
      expect(
        find.byKey(const Key('alarmScreen')),
        findsNothing,
        reason: 'the strip stays; the full screen does not come back',
      );
    });

    testWidgets('strip_stop_that_hangs_keeps_strip', (tester) async {
      await closedAnyway(tester);
      player.failStop = null;
      player.holdStop = Completer<void>(); // never completes
      await tester.tap(stripStop);
      await tester.pump(const Duration(seconds: 11));
      expect(strip, findsOneWidget);
    });

    testWidgets('night_strip_is_red_on_black', (tester) async {
      await closedAnyway(tester);
      await setColourMode(tester, ColourModeDto.night);
      const white = Color(0xFFFFFFFF);
      final texts = tester.widgetList<Text>(
        find.descendant(of: strip, matching: find.byType(Text)),
      );
      expect(texts, isNotEmpty);
      for (final t in texts) {
        final c = DefaultTextStyle.of(tester.element(find.byWidget(t))).style
            .merge(t.style)
            .color;
        expect(c, isNot(white), reason: '"${t.data}" is white');
        expect(
          c == const Color(0xFFB00000) || c == const Color(0xFF000000),
          isTrue,
          reason: '"${t.data}" is $c, not night red or black',
        );
      }
    });
  });

  // Parked fix 2: every service start/stop step is time-bounded.
  group('service chain is time-bounded', () {
    testWidgets('hung_service_stop_then_rearm_still_starts_within_bound', (
      tester,
    ) async {
      await armed(tester);
      api.emitAnchor(dragging);
      await tester.pump(const Duration(milliseconds: 100));
      service.holdStop = Completer<void>(); // never answers
      await tester.tap(find.byKey(const Key('stopAlarmButton')));
      await tester.pumpAndSettle();
      api.emitFix(fixAt(15.001, 73.8));
      await tester.tap(find.byKey(const Key('rearmHereButton')));
      await tester.pumpAndSettle();
      expect(service.starts, 1, reason: 'waits behind the stop for now');
      await tester.pump(const Duration(seconds: 11));
      expect(service.starts, 2, reason: 'the hung stop must not block it');
    });

    testWidgets('late_service_stop_while_armed_starts_service_again', (
      tester,
    ) async {
      await armed(tester);
      api.emitAnchor(dragging);
      await tester.pump(const Duration(milliseconds: 100));
      final hold = service.holdStop = Completer<void>();
      await tester.tap(find.byKey(const Key('stopAlarmButton')));
      await tester.pumpAndSettle();
      api.emitFix(fixAt(15.001, 73.8));
      await tester.tap(find.byKey(const Key('rearmHereButton')));
      await tester.pumpAndSettle();
      await tester.pump(const Duration(seconds: 11));
      expect(service.starts, 2);
      // The timed-out stop lands after all and stops the service.
      hold.complete();
      await tester.pumpAndSettle();
      expect(service.running, isTrue, reason: 'armed: service must run');
      expect(service.starts, 3);
    });

    testWidgets('service_start_timeout_sets_service_error', (tester) async {
      service.holdStart = Completer<void>(); // never answers
      await armed(tester);
      await tester.pump(const Duration(seconds: 11));
      expect(find.textContaining(serviceStartTimeoutText), findsWidgets);
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      expect(
        find.descendant(
          of: find.byKey(const Key('anchorStrip')),
          matching: find.textContaining(serviceStartTimeoutText),
        ),
        findsOneWidget,
      );
    });

    testWidgets('service_start_that_throws_sets_service_error', (tester) async {
      service.failStart = StateError('platform gone');
      await armed(tester);
      expect(
        find.textContaining(
          'The alarm service could not start. '
          'Keep Dhruva open with the screen on.',
        ),
        findsWidgets,
      );
      expect(find.textContaining('platform gone'), findsNothing);
    });

    testWidgets('unanswered_permission_request_does_not_block_start', (
      tester,
    ) async {
      service.holdPermission = Completer<void>(); // dialog never answered
      await armed(tester);
      expect(service.permissionRequests, 1);
      expect(service.starts, 1);
      expect(service.running, isTrue);
    });

    testWidgets('notification_warning_rechecked_after_permission_answer', (
      tester,
    ) async {
      service.notificationWarning = notificationsOffText;
      final answer = service.holdPermission = Completer<void>();
      await armed(tester);
      expect(find.text(notificationsOffText), findsOneWidget);
      service.notificationWarning = null; // the user allowed them
      answer.complete();
      await tester.pumpAndSettle();
      expect(find.text(notificationsOffText), findsNothing);
    });

    testWidgets('late_start_after_disarm_stops_the_service_again', (
      tester,
    ) async {
      final hold = service.holdStart = Completer<void>();
      await armed(tester);
      await tester.pump(const Duration(seconds: 11));
      api.emitAnchor(
        const AnchorStateDto(kind: AnchorStateKind.disarmed, isAlarm: false),
      );
      await tester.pumpAndSettle();
      expect(service.stops, 1);
      // The timed-out start lands after the disarm.
      service.holdStart = null;
      hold.complete();
      await tester.pumpAndSettle();
      expect(service.running, isFalse, reason: 'disarmed: no service');
      expect(service.stops, 2);
    });

    testWidgets('late_start_while_armed_clears_the_timeout_error', (
      tester,
    ) async {
      final hold = service.holdStart = Completer<void>();
      await armed(tester);
      await tester.pump(const Duration(seconds: 11));
      expect(find.textContaining(serviceStartTimeoutText), findsWidgets);
      hold.complete();
      await tester.pumpAndSettle();
      expect(service.running, isTrue);
      expect(find.textContaining(serviceStartTimeoutText), findsNothing);
    });
  });

  // Part 3 (#116), task 3.5: the radius shows on the chart while it is set.
  group('radius preview', () {
    final preview = find.byKey(const Key('anchorPreview'));
    const wide = Size(1280, 800);
    const narrow = Size(700, 900);

    Future<void> pumpAt(
      WidgetTester tester, {
      required Size size,
      required UiSize ui,
      required bool linux,
      ColourModeDto mode = ColourModeDto.day,
    }) async {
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
          alarmService: service,
          alarmPlayer: player,
          initialSize: ui,
          initialMode: mode,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
    }

    Future<void> open(WidgetTester tester) async {
      final row = find.byKey(const Key('menuPlace_anchor'));
      if (tester.any(row)) {
        // A short menu scrolls.
        final pos = Scrollable.of(tester.element(row)).position;
        pos.jumpTo(pos.maxScrollExtent);
      } else {
        await tester.tap(find.byKey(const Key('menuButton')));
      }
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('menuPlace_anchor')));
      await tester.pumpAndSettle();
    }

    /// The preview's radius in metres, from its first point to the boat.
    double radiusOf(WidgetTester tester) {
      final layer = tester.widget<PolylineLayer>(preview);
      final pts = layer.polylines.single.points;
      final boat = LatLng(api.fix!.pos.lat, api.fix!.pos.lon);
      return const Distance().as(LengthUnit.Meter, boat, pts.first);
    }

    /// The sheet's list may be taller than the sidebar: scroll [key] fully
    /// into view (a built-but-clipped widget is not enough).
    Future<void> reveal(WidgetTester tester, Key key) async {
      await tester.scrollUntilVisible(
        find.byKey(key),
        100,
        scrollable: find
            .ancestor(
              of: find.byKey(const Key('anchorStatus')),
              matching: find.byType(Scrollable),
            )
            .first,
      );
      await tester.ensureVisible(find.byKey(key));
      await tester.pumpAndSettle();
    }

    Future<void> slide(WidgetTester tester, double v) async {
      await reveal(tester, const Key('radiusSlider'));
      tester.widget<Slider>(find.byKey(const Key('radiusSlider'))).onChanged!(
        v,
      );
    }

    Future<void> drop(WidgetTester tester) async {
      await reveal(tester, const Key('dropAnchorButton'));
      // A real tap: it must be hit-testable, not under the sidebar footer.
      await tester.tap(find.byKey(const Key('dropAnchorButton')));
      await tester.pumpAndSettle();
    }

    for (final ui in UiSize.values.where((u) => u != UiSize.auto)) {
      for (final linux in [false, true]) {
        final where = '${ui.name}${linux ? '_linux' : ''}';
        for (final size in [wide, narrow]) {
          final at = '${size == wide ? 'wide' : 'narrow'}_$where';

          testWidgets('preview_follows_slider_$at', (tester) async {
            api.boat = true;
            api.fix = fixAt(15, 73.8);
            await pumpAt(tester, size: size, ui: ui, linux: linux);
            await open(tester);
            if (size == narrow) {
              // A full page covers the chart: nothing to draw.
              expect(preview, findsNothing);
              return;
            }
            expect(preview, findsOneWidget);
            expect(radiusOf(tester), closeTo(40, 1.5));
            await slide(tester, 120);
            await tester.pump();
            expect(radiusOf(tester), closeTo(120, 3));
            expect(api.arms, isEmpty, reason: 'display only');
            expect(api.config, isNull);
          });

          testWidgets('preview_gone_after_arming_$at', (tester) async {
            api.boat = true;
            api.fix = fixAt(15, 73.8);
            await pumpAt(tester, size: size, ui: ui, linux: linux);
            await open(tester);
            await drop(tester);
            expect(preview, findsNothing);
            if (size == wide) {
              // The next fix redraws the chart with the armed circle.
              api.emitFix(fixAt(15, 73.8));
              await tester.pump(const Duration(milliseconds: 100));
              expect(find.byKey(const Key('anchorCircle')), findsOneWidget);
              expect(preview, findsNothing);
            }
          });

          testWidgets('preview_gone_after_closing_$at', (tester) async {
            api.boat = true;
            api.fix = fixAt(15, 73.8);
            await pumpAt(tester, size: size, ui: ui, linux: linux);
            await open(tester);
            await tester.tap(find.byKey(const Key('backButton')));
            await tester.pumpAndSettle();
            expect(preview, findsNothing);
            expect(api.arms, isEmpty);
            if (size == wide) {
              await open(tester);
              expect(preview, findsOneWidget);
              await tester.sendKeyEvent(LogicalKeyboardKey.escape);
              await tester.pumpAndSettle();
              expect(preview, findsNothing, reason: 'Esc closes it too');
            }
          });

          testWidgets('arming_refused_shows_error_and_keeps_preview_off_$at', (
            tester,
          ) async {
            api.boat = true;
            api.fix = fixAt(15, 73.8);
            await pumpAt(tester, size: size, ui: ui, linux: linux);
            await open(tester);
            api.failArm = const BridgeError(
              kind: BridgeErrorKind.notBoatGps,
              message: '',
            );
            await drop(tester);
            expect(find.byKey(const Key('anchorError')), findsOneWidget);
            // A fix redraws the chart: still no armed circle, no preview.
            api.emitFix(fixAt(15, 73.8));
            await tester.pump(const Duration(milliseconds: 100));
            expect(find.byKey(const Key('anchorCircle')), findsNothing);
            expect(preview, findsNothing);
            expect(api.arms, isEmpty);
            if (size == wide) {
              // Moving the slider again brings the preview back.
              await slide(tester, 90);
              await tester.pump();
              expect(preview, findsOneWidget);
              expect(radiusOf(tester), closeTo(90, 3));
              expect(api.arms, isEmpty);
            }
            await tester.tap(find.byKey(const Key('backButton')));
            await tester.pumpAndSettle();
            expect(preview, findsNothing, reason: 'nothing left behind');
            expect(find.byKey(const Key('anchorCircle')), findsNothing);
          });
        }
      }
    }

    testWidgets('no_fix_no_preview', (tester) async {
      api.boat = true;
      await pumpAt(tester, size: wide, ui: UiSize.comfortable, linux: false);
      await open(tester);
      await reveal(tester, const Key('radiusSlider'));
      expect(find.byKey(const Key('radiusSlider')), findsOneWidget);
      expect(preview, findsNothing);
    });

    testWidgets('preview_cleared_when_window_crosses_cut_off', (tester) async {
      api.boat = true;
      api.fix = fixAt(15, 73.8);
      await pumpAt(tester, size: wide, ui: UiSize.comfortable, linux: false);
      await open(tester);
      await slide(tester, 150);
      await tester.pump();
      expect(radiusOf(tester), closeTo(150, 3));
      tester.view.physicalSize = narrow;
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(preview, findsNothing, reason: 'full page: no chart showing');
      tester.view.physicalSize = wide;
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      // The reopened sheet starts at 40 m again; the preview follows it.
      await reveal(tester, const Key('radiusSlider'));
      expect(
        tester.widget<Slider>(find.byKey(const Key('radiusSlider'))).value,
        40,
      );
      expect(preview, findsOneWidget);
      expect(radiusOf(tester), closeTo(40, 1.5));
      // And it is gone for good once the sheet is.
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      expect(preview, findsNothing);
    });

    testWidgets('night_preview_has_no_white', (tester) async {
      api.boat = true;
      api.fix = fixAt(15, 73.8);
      await pumpAt(
        tester,
        size: wide,
        ui: UiSize.comfortable,
        linux: false,
        mode: ColourModeDto.night,
      );
      await open(tester);
      final line = tester.widget<PolylineLayer>(preview).polylines.single;
      final c = line.color;
      expect(c, isNot(const Color(0xFFFFFFFF)));
      expect(c.r, greaterThan(c.g));
      expect(c.r, greaterThan(c.b));
      expect(line.pattern.segments, isNotNull, reason: 'dashed');
    });
  });
}
