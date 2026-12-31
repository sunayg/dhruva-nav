// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/map/chart_screen.dart' show AnchorStrip;
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/data_store_strip.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

const _broken = DataStoreErrorDto(
  message:
      'Marks, routes and tracks could not be opened: file is not a database. '
      'The file has not been changed.',
  canStartNew: true,
  cause: DataStoreCauseDto.damaged,
);
const _locked = DataStoreErrorDto(
  message:
      'Marks, routes and tracks could not be opened: database is locked. '
      'The file has not been changed.',
  canStartNew: false,
  cause: DataStoreCauseDto.inUse,
);

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> pumpStrip(
    WidgetTester tester,
    DataStoreErrorDto error,
    VoidCallback onStartNew, {
    UiDensity density = UiDensity.comfortable,
    ColourModeDto mode = ColourModeDto.day,
    Size size = const Size(800, 1600),
    bool scrolls = false,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: Scaffold(
          body: scrolls
              // As the app's strips do on a screen too low for them.
              ? SingleChildScrollView(
                  child: DataStoreStrip(error: error, onStartNew: onStartNew),
                )
              : Column(
                  children: [
                    DataStoreStrip(error: error, onStartNew: onStartNew),
                  ],
                ),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  const headline = "Your marks, routes and tracks can't be opened";
  const words = {
    DataStoreCauseDto.damaged: 'Their file is damaged.',
    DataStoreCauseDto.inUse:
        'Another program is using them. They come back once it is done.',
    DataStoreCauseDto.other: 'Dhruva may need a restart or an update.',
  };

  for (final MapEntry(key: cause, value: second) in words.entries) {
    testWidgets('words_for_${cause.name}_not_the_message', (tester) async {
      final damaged = cause == DataStoreCauseDto.damaged;
      await pumpStrip(
        tester,
        DataStoreErrorDto(
          message: 'technical reason',
          canStartNew: damaged,
          cause: cause,
        ),
        () {},
      );
      expect(find.text(headline), findsOneWidget);
      expect(find.text(second), findsOneWidget);
      expect(find.textContaining('technical reason'), findsNothing);
      expect(find.text('Start new'), damaged ? findsOneWidget : findsNothing);
    });
  }

  testWidgets('while_opening_it_says_only_that', (tester) async {
    await pumpStrip(
      tester,
      const DataStoreErrorDto(
        message: 'still opening',
        canStartNew: false,
        cause: DataStoreCauseDto.opening,
      ),
      () {},
    );
    expect(find.text('Opening your marks, routes and tracks'), findsOneWidget);
    expect(find.text(headline), findsNothing);
    expect(find.byType(OutlinedButton), findsNothing);
    // Nothing to read yet: a tap opens nothing.
    await tester.tap(find.byType(DataStoreStrip));
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsNothing);
  });

  testWidgets('no_button_only_when_the_engine_says_so', (tester) async {
    await pumpStrip(
      tester,
      const DataStoreErrorDto(
        message: 'x',
        canStartNew: false,
        cause: DataStoreCauseDto.damaged,
      ),
      () {},
    );
    expect(find.text('Start new'), findsNothing);
  });

  for (final density in UiDensity.values) {
    testWidgets('a_tap_shows_the_reason_when_there_is_no_question_'
        '${density.name}', (tester) async {
      await pumpStrip(tester, _locked, () {}, density: density);
      final floor = density == UiDensity.comfortable ? 48.0 : 40.0;
      expect(
        tester.getSize(find.byType(DataStoreStrip)).height,
        greaterThanOrEqualTo(floor),
      );
      await tester.tap(find.byType(DataStoreStrip));
      await tester.pumpAndSettle();
      expect(find.text(_locked.message), findsOneWidget);
      expect(
        tester.getSize(find.byKey(const Key('dataStoreDetailsClose'))).height,
        greaterThanOrEqualTo(floor),
      );
      await tester.tap(find.text('Close'));
      await tester.pumpAndSettle();
      expect(find.byType(AlertDialog), findsNothing);
      // The strip stays.
      expect(find.byType(DataStoreStrip), findsOneWidget);
    });
  }

  testWidgets('button_asks_before_starting', (tester) async {
    var calls = 0;
    await pumpStrip(tester, _broken, () => calls++);
    await tester.tap(find.byKey(const Key('dataStoreStartNew')));
    await tester.pumpAndSettle();
    for (final line in [
      'Start a new file?',
      "Your old marks, routes and tracks won't come back.",
      'The damaged file is kept.',
      'Reset',
      'Marks, routes, tracks, added chart folders and depth settings',
      'Stays',
      'Your charts, anchor watch and man overboard',
      'If you exported your marks before, you can import that file next.',
    ]) {
      expect(find.text(line), findsOneWidget, reason: line);
    }
    // The technical reason is folded away.
    expect(find.text(_broken.message), findsNothing);
    await tester.tap(find.text('Details'));
    await tester.pumpAndSettle();
    expect(find.text(_broken.message), findsOneWidget);
    await tester.tap(find.text('Not now'));
    await tester.pumpAndSettle();
    expect(calls, 0);

    await tester.tap(find.byKey(const Key('dataStoreStartNew')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('dataStoreConfirm')));
    await tester.pumpAndSettle();
    expect(calls, 1);
  });

  for (final density in UiDensity.values) {
    testWidgets('the_question_scrolls_on_a_small_screen_${density.name}', (
      tester,
    ) async {
      var calls = 0;
      await pumpStrip(
        tester,
        _broken,
        () => calls++,
        density: density,
        size: const Size(320, 360),
        scrolls: true,
      );
      await tester.tap(find.byKey(const Key('dataStoreStartNew')));
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.text('Details'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Details'));
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.text(_broken.message));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('dataStoreConfirm')));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(calls, 1);
    });
  }

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      testWidgets('strip_in_${density.name}${linux ? '_as_linux' : ''}', (
        tester,
      ) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        // A narrow, short screen with a long message: no overflow.
        await pumpStrip(
          tester,
          _broken,
          () {},
          density: density,
          size: const Size(360, 640),
        );
        expect(tester.takeException(), isNull);
        final size = tester.getSize(find.byKey(const Key('dataStoreStartNew')));
        final floor = density == UiDensity.comfortable ? 48.0 : 40.0;
        expect(size.height, greaterThanOrEqualTo(floor));
        expect(size.width, greaterThanOrEqualTo(floor));
        expect(tester.getSize(find.byType(DataStoreStrip)).width, 360);
      });
    }
  }

  for (final density in UiDensity.values) {
    testWidgets('confirm_dialog_buttons_meet_the_tap_floor_${density.name}', (
      tester,
    ) async {
      await pumpStrip(tester, _broken, () {}, density: density);
      await tester.tap(find.byKey(const Key('dataStoreStartNew')));
      await tester.pumpAndSettle();
      final floor = density == UiDensity.comfortable ? 48.0 : 40.0;
      for (final k in ['dataStoreCancel', 'dataStoreConfirm']) {
        final size = tester.getSize(find.byKey(Key(k)));
        expect(size.height, greaterThanOrEqualTo(floor), reason: k);
        expect(size.width, greaterThanOrEqualTo(floor), reason: k);
      }
    });
  }

  testWidgets('night_mode_has_no_white', (tester) async {
    await pumpStrip(tester, _broken, () {}, mode: ColourModeDto.night);
    bool white(Color c) => c.a > 0 && c.r > 0.5 && c.g > 0.5 && c.b > 0.5;
    final strip = find.byType(DataStoreStrip);
    for (final w in tester.widgetList<Material>(
      find.descendant(of: strip, matching: find.byType(Material)),
    )) {
      expect(white(w.color ?? const Color(0xFF000000)), isFalse);
    }
    for (final t in tester.widgetList<Text>(
      find.descendant(of: strip, matching: find.byType(Text)),
    )) {
      final c = DefaultTextStyle.of(tester.element(find.byWidget(t))).style
          .merge(t.style)
          .color;
      expect(white(c ?? const Color(0xFF000000)), isFalse);
    }
    await tester.tap(find.byKey(const Key('dataStoreStartNew')));
    await tester.pumpAndSettle();
    final dialog = tester.widget<Material>(
      find
          .descendant(
            of: find.byType(AlertDialog),
            matching: find.byType(Material),
          )
          .first,
    );
    expect(white(dialog.color ?? const Color(0xFF000000)), isFalse);
  });

  group('on the chart screen', () {
    Future<void> pumpApp(WidgetTester tester) async {
      await tester.pumpWidget(DhruvaApp(api: api));
      await tester.pump(const Duration(milliseconds: 100));
    }

    testWidgets('strip_follows_the_engine_and_start_new_clears_it', (
      tester,
    ) async {
      api.dataStoreErrorValue = _broken;
      await pumpApp(tester);
      expect(find.byType(DataStoreStrip), findsOneWidget);

      await tester.tap(find.byKey(const Key('dataStoreStartNew')));
      await tester.pumpAndSettle();
      expect(api.startNewDataFileCalls, 0);
      await tester.tap(find.byKey(const Key('dataStoreConfirm')));
      await tester.pumpAndSettle();
      expect(api.startNewDataFileCalls, 1);
      expect(find.byType(DataStoreStrip), findsNothing);

      // A later failure shows again, from the event alone.
      api.setDataStoreError(_locked);
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.text(words[DataStoreCauseDto.inUse]!), findsOneWidget);
    });

    testWidgets('depth_strip_is_read_again_on_a_data_store_event', (
      tester,
    ) async {
      await pumpApp(tester);
      final depths = find.byKey(const Key('s52RestoreStrip'));
      expect(depths, findsNothing);

      // The data file fails after the screen was built.
      api.s52RestoreErrorText = 'Saved depths could not be read.';
      api.setDataStoreError(_locked);
      await tester.pump(const Duration(milliseconds: 100));
      expect(depths, findsOneWidget);

      // It opens later, with the saved depths.
      api.s52RestoreErrorText = null;
      api.setDataStoreError(null);
      await tester.pump(const Duration(milliseconds: 100));
      expect(depths, findsNothing);
    });

    testWidgets('a_failed_start_new_is_told', (tester) async {
      api.dataStoreErrorValue = _broken;
      api.startNewDataFileError = const BridgeError(
        kind: BridgeErrorKind.store,
        message: 'disk full',
      );
      await pumpApp(tester);
      await tester.tap(find.byKey(const Key('dataStoreStartNew')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('dataStoreConfirm')));
      await tester.pumpAndSettle();
      expect(find.text('disk full'), findsOneWidget);
      expect(find.byType(DataStoreStrip), findsOneWidget);
    });

    testWidgets('a_failed_start_new_with_no_words', (tester) async {
      api.dataStoreErrorValue = _broken;
      api.startNewDataFileError = const BridgeError(
        kind: BridgeErrorKind.store,
        message: '',
      );
      await pumpApp(tester);
      await tester.tap(find.byKey(const Key('dataStoreStartNew')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('dataStoreConfirm')));
      await tester.pumpAndSettle();
      expect(find.text('Something went wrong. Try again.'), findsOneWidget);
      expect(find.textContaining('Engine error'), findsNothing);
    });

    testWidgets('follow_note_shown_once', (tester) async {
      api.followNoteText = 'Following Harbour run (restored)';
      api.dataNoticeText =
          'Marks, routes and tracks file was missing; a new one was started.';
      await pumpApp(tester);
      expect(
        find.textContaining('Following Harbour run (restored)'),
        findsOneWidget,
      );
      expect(
        find.textContaining(
          'Marks, routes and tracks file was missing; a new one was started.',
        ),
        findsOneWidget,
      );
      // Gone after it times out, and not shown again by later events.
      await tester.pump(const Duration(seconds: 1));
      await tester.pump(const Duration(seconds: 10));
      await tester.pumpAndSettle();
      api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
      await tester.pump(const Duration(milliseconds: 100));
      expect(
        find.textContaining('Following Harbour run (restored)'),
        findsNothing,
      );
    });

    testWidgets('a_changed_follow_note_is_shown_once_after_an_event', (
      tester,
    ) async {
      api.followNoteText = 'Following Harbour run (restored)';
      await pumpApp(tester);
      await tester.pump(const Duration(seconds: 1));
      await tester.pump(const Duration(seconds: 10));
      await tester.pumpAndSettle();
      expect(find.textContaining('Route deleted'), findsNothing);

      // The same note again: nothing.
      api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.textContaining('Following Harbour run'), findsNothing);

      // The engine changes the note: shown once.
      api.followNoteText = 'Route deleted; following the saved copy';
      api.setDataStoreError(null);
      await tester.pump(const Duration(milliseconds: 100));
      expect(
        find.text('Route deleted; following the saved copy'),
        findsOneWidget,
      );
      await tester.pump(const Duration(seconds: 1));
      await tester.pump(const Duration(seconds: 10));
      await tester.pumpAndSettle();
      api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.textContaining('Route deleted'), findsNothing);
    });

    testWidgets('a_data_notice_that_comes_after_the_first_frame_is_shown', (
      tester,
    ) async {
      await pumpApp(tester);
      const text =
          'Marks, routes and tracks file was missing; a new one was started.';
      expect(find.textContaining(text), findsNothing);

      // Main opened late and found its file gone: the engine sends
      // `DataStore` (and `DataChanged`); the notice is read once.
      api.dataNoticeText = text;
      api.setDataStoreError(null);
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.textContaining(text), findsOneWidget);

      await tester.pump(const Duration(seconds: 1));
      await tester.pump(const Duration(seconds: 10));
      await tester.pumpAndSettle();
      api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.textContaining(text), findsNothing);

      // And one that arrives with a DataChanged event alone.
      api.dataNoticeText = 'Another notice.';
      api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.textContaining('Another notice.'), findsOneWidget);
    });

    testWidgets('a_failing_follow_note_keeps_the_data_notice', (tester) async {
      api.dataNoticeText = 'Marks, routes and tracks file was missing.';
      api.followNoteError = StateError('boom');
      await pumpApp(tester);
      expect(
        find.textContaining('Marks, routes and tracks file was missing.'),
        findsOneWidget,
      );
    });

    for (final density in UiDensity.values) {
      for (final linux in [false, true]) {
        for (final folded in [true, false]) {
          for (final view in const [Size(640, 360), Size(900, 360)]) {
            // An active MOB (a strip beside the page too) in some cases.
            for (final withMob in [false, if (!folded) true]) {
              testWidgets('data_strip_with_all_safety_strips_${density.name}'
                  '${linux ? '_as_linux' : ''}'
                  '${folded ? '_instruments_folded' : '_instruments_open'}'
                  '${withMob ? '_with_mob' : ''}_${view.width.toInt()}x'
                  '${view.height.toInt()}', (tester) async {
                if (linux) {
                  debugDefaultTargetPlatformOverride = TargetPlatform.linux;
                  addTearDown(() => debugDefaultTargetPlatformOverride = null);
                }
                final gps = ValueNotifier<GpsOff?>(null);
                addTearDown(gps.dispose);
                final player = FakeAlarmPlayer();
                api.boat = true;
                api.fix = const PositionFixDto(
                  pos: LatLonDto(lat: 15, lon: 73.8),
                  sogKn: 0,
                  accuracyM: 5,
                  timeMs: 1766000000000,
                  source: FixSourceDto.device,
                );
                tester.view.physicalSize = const Size(800, 1200);
                tester.view.devicePixelRatio = 1;
                addTearDown(tester.view.reset);
                await tester.pumpWidget(
                  DhruvaApp(
                    api: api,
                    gpsOff: gps,
                    alarmService: FakeAlarmService(),
                    alarmPlayer: player,
                    initialInstrumentsFolded: folded,
                    initialSize: density == UiDensity.compact
                        ? UiSize.compact
                        : UiSize.comfortable,
                  ),
                );
                await tester.pump(const Duration(milliseconds: 100));
                // Arm, drag, fail the stop three times, close anyway.
                api.boat = true;
                await tester.tap(find.byKey(const Key('menuButton')));
                await tester.pumpAndSettle();
                await tester.tap(find.byKey(const Key('menuPlace_anchor')));
                await tester.pumpAndSettle();
                await tester.tap(find.byKey(const Key('dropAnchorButton')));
                await tester.pumpAndSettle();
                api.emitAnchor(
                  const AnchorStateDto(
                    kind: AnchorStateKind.dragging,
                    isAlarm: true,
                    distanceM: 87,
                  ),
                );
                await tester.pump(const Duration(milliseconds: 100));
                player.failStop = StateError('player hung');
                for (var i = 0; i < 3; i++) {
                  await tester.tap(find.byKey(const Key('stopAlarmButton')));
                  await tester.pumpAndSettle();
                }
                await tester.tap(find.byKey(const Key('closeAlarmButton')));
                await tester.pumpAndSettle();
                await tester.tap(find.byKey(const Key('backButton')));
                await tester.pumpAndSettle();

                // Armed again (the Stop disarmed it).
                api.emitAnchor(
                  const AnchorStateDto(
                    kind: AnchorStateKind.watching,
                    isAlarm: false,
                    distanceM: 0,
                    bearingDeg: 0,
                  ),
                );
                // The MOB's own stop works: only the anchor's sound may be on.
                player.failStop = null;
                gps.value = GpsOff.locationOff;
                api.setDataStoreError(_broken);
                if (withMob) {
                  api.emitMob(_activeMob);
                  await tester.pump(const Duration(milliseconds: 100));
                  // The alarm sounds: Silence first, then Chart.
                  await tester.tap(find.byKey(const Key('mobSilenceButton')));
                  await tester.pump(const Duration(milliseconds: 100));
                  await tester.tap(find.byKey(const Key('mobChartButton')));
                }
                tester.view.physicalSize = view;
                await tester.pumpAndSettle();
                await tester.pump();

                expect(tester.takeException(), isNull);
                final sound = find.byKey(const Key('soundMayBeOnStrip'));
                final gpsOff = find.byKey(const Key('gpsOffBanner'));
                final data = find.byKey(const Key('dataStoreStrip'));
                final anchorStrip = find.byType(AnchorStrip);
                for (final f in [sound, gpsOff, data, anchorStrip]) {
                  expect(f, findsOneWidget);
                }
                if (withMob) {
                  expect(find.byKey(const Key('mobStrip')), findsOneWidget);
                }
                // The safety strips come first; the data strip is last.
                final dataTop = tester.getTopLeft(data).dy;
                for (final f in [sound, gpsOff, anchorStrip]) {
                  expect(
                    dataTop,
                    greaterThanOrEqualTo(tester.getBottomLeft(f).dy),
                  );
                }
                // The strips are in the scrolling side column.
                final column = find.byKey(const Key('sideStrips'));
                expect(column, findsOneWidget);
                final port = tester.getRect(column);
                // Below the fold: the cue says so.
                final button = find.byKey(const Key('dataStoreStartNew'));
                if (tester.getRect(button).bottom > port.bottom + 0.5) {
                  expect(
                    find.descendant(
                      of: column,
                      matching: find.byKey(const Key('moreBelowCue')),
                    ),
                    findsOneWidget,
                  );
                }
                // It is reached by scrolling, and keeps its full size.
                await tester.ensureVisible(button);
                await tester.pumpAndSettle();
                final floor = density == UiDensity.comfortable ? 48.0 : 40.0;
                final b = tester.getRect(button);
                expect(b.height, greaterThanOrEqualTo(floor));
                expect(b.width, greaterThanOrEqualTo(floor));
                expect(b.top, greaterThanOrEqualTo(port.top - 0.5));
                expect(b.bottom, lessThanOrEqualTo(port.bottom + 0.5));
                expect(b.bottom, lessThanOrEqualTo(view.height + 0.5));
                await tester.tap(button);
                await tester.pumpAndSettle();
                expect(find.text(DataStoreStrip.questionTitle), findsOneWidget);
                expect(tester.takeException(), isNull);
              });
            }
          }
        }
      }
    }
  });
}

const _activeMob = MobStateDto(
  active: true,
  marks: [
    MobMarkDto(
      id: 'a',
      number: 1,
      pressedAtMs: 1,
      pos: LatLonDto(lat: 15, lon: 73.8),
      placedByHand: false,
      movedByHand: false,
      simulated: false,
    ),
  ],
  targetId: 'a',
  guidance: MobGuidanceDto(
    distanceNm: 0.3,
    bearingDeg: 200,
    bearingMagDeg: 204,
    boat: LatLonDto(lat: 15.1, lon: 73.8),
  ),
  causes: [MobCauseDto(kind: MobCauseKind.press, acknowledged: false)],
  sounding: true,
  elapsedS: 65,
  tickSeq: 1,
  restored: false,
  simulatorNote: false,
);
