// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/colours.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import 'helpers/colour_answer.dart';
import 'helpers/open_settings_row.dart';

const day = ColourModeDto.day;
const night = ColourModeDto.night;

class MemoryStore implements ColoursStore {
  MemoryStore([this.state = const ColoursState()]);

  @override
  ColoursState state;

  @override
  Future<void> save(ColoursState s) async => state = s;
}

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Color? background(WidgetTester tester) =>
      tester.widget<Scaffold>(find.byType(Scaffold).first).backgroundColor;

  Color expected(ColourModeDto mode) =>
      DhruvaTheme.of(mode).scaffoldBackgroundColor;

  Future<void> pumpApp(WidgetTester tester, ColoursStore store) async {
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        colours: store,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  testWidgets('the_first_frame_is_not_day_when_it_is_night', (tester) async {
    api.coloursAnswer = answering(night);
    await tester.pumpWidget(DhruvaApp(api: api, colours: MemoryStore()));
    expect(
      Theme.of(tester.element(find.byType(Scaffold).first)).brightness,
      Brightness.dark,
    );
  });

  testWidgets('the_theme_follows_the_engines_answer', (tester) async {
    api.coloursAnswer = answering(day, checkInMs: 5000);
    await pumpApp(tester, MemoryStore());
    expect(background(tester), expected(day));
    api.coloursAnswer = answering(night, checkInMs: 5000);
    await tester.pump(const Duration(seconds: 5));
    await tester.pumpAndSettle();
    expect(background(tester), expected(night));
  });

  testWidgets('a_restored_alarm_is_known_at_the_first_question', (
    tester,
  ) async {
    api.anchor = const AnchorStateDto(
      kind: AnchorStateKind.dragging,
      isAlarm: true,
    );
    await pumpApp(tester, MemoryStore());
    expect(api.coloursAsks.first.alarmUp, isTrue);
  });

  testWidgets('the_app_coming_back_asks_again', (tester) async {
    await pumpApp(tester, MemoryStore());
    api.coloursAnswer = answering(night);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await tester.pumpAndSettle();
    expect(background(tester), expected(night));
  });

  testWidgets('menu_auto_line_and_a_pick', (tester) async {
    api.coloursAnswer = answering(
      day,
      nextMs: DateTime(2026, 3, 1, 18, 5).millisecondsSinceEpoch,
      next: SunEventDto.sunset,
    );
    final store = MemoryStore();
    await pumpApp(tester, store);
    Future<void> openMenu() async {
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
    }

    await openMenu();
    expect(find.text('Day until sunset, 18:05'), findsOneWidget);
    await tester.tap(find.byKey(const Key('colourChoice_night')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('colourChoice_night')), findsNothing);
    expect(background(tester), expected(night));
    await openMenu();
    expect(find.text('Night until sunset, 18:05'), findsOneWidget);
    await tester.tap(find.byKey(const Key('colourChoice_auto')));
    await tester.pumpAndSettle();
    expect(background(tester), expected(day));
    expect(store.state.hand, isNull);
  });

  testWidgets('the_update_message_is_said_once', (tester) async {
    api.coloursAnswer = answering(night, checkInMs: 5000);
    final store = MemoryStore(const ColoursState(message: true));
    api.coloursAnswer = answering(day, checkInMs: 5000);
    await pumpApp(tester, store);
    expect(find.text(coloursFollowSunText), findsNothing);
    api.coloursAnswer = answering(night, checkInMs: 5000);
    await tester.pump(const Duration(seconds: 5));
    await tester.pumpAndSettle();
    expect(find.text(coloursFollowSunText), findsOneWidget);
    expect(store.state.message, isFalse);
    await tester.pump(const Duration(seconds: 9));
    await tester.pumpAndSettle();
    api.coloursAnswer = answering(day, checkInMs: 5000);
    await tester.pump(const Duration(seconds: 5));
    await tester.pumpAndSettle();
    expect(find.text(coloursFollowSunText), findsNothing);
  });

  testWidgets('the_message_waits_for_the_chart_and_for_no_alarm', (
    tester,
  ) async {
    api.coloursAnswer = answering(day, checkInMs: 5000);
    final store = MemoryStore(const ColoursState(message: true));
    await pumpApp(tester, store);
    // Behind the menu sheet the chart is not in view.
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    api.coloursAnswer = answering(night, checkInMs: 5000);
    await tester.pump(const Duration(seconds: 5));
    await tester.pumpAndSettle();
    expect(store.state.message, isTrue);
    // An alarm before the sheet closes.
    api.emitAnchor(
      const AnchorStateDto(kind: AnchorStateKind.dragging, isAlarm: true),
    );
    await tester.pump();
    tester.state<NavigatorState>(find.byType(Navigator).first).pop();
    await tester.pump(const Duration(seconds: 1));
    expect(store.state.message, isTrue);
    expect(find.text(coloursFollowSunText), findsNothing);
    await tester.tap(find.byKey(const Key('stopAlarmButton')));
    await tester.pump(const Duration(seconds: 1));
    await tester.tap(find.byKey(const Key('closeAlarmButton')));
    await tester.pumpAndSettle();
    expect(find.text(coloursFollowSunText), findsOneWidget);
    expect(store.state.message, isFalse);
  });

  for (final density in UiSize.values.skip(1)) {
    for (final linux in [false, true]) {
      testWidgets('auto_colours_switch_in_display_${density.name}_$linux', (
        tester,
      ) async {
        if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        addTearDown(() => debugDefaultTargetPlatformOverride = null);
        tester.view.physicalSize = const Size(360, 640);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        api.coloursAnswer = answering(night);
        final store = MemoryStore();
        await tester.pumpWidget(
          DhruvaApp(api: api, colours: store, initialSize: density),
        );
        await tester.pump(const Duration(milliseconds: 100));
        await tester.tap(find.byKey(const Key('menuButton')));
        await tester.pumpAndSettle();
        await tester.ensureVisible(find.byKey(const Key('menuPlace_settings')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('menuPlace_settings')));
        await tester.pumpAndSettle();
        await openSettingsRow(tester, 'display');
        final sw = find.byKey(const Key('autoColoursSwitch'));
        expect(find.text('Auto colours'), findsOneWidget);
        expect(find.text('Day, Dusk and Night by the sun'), findsOneWidget);
        expect(
          tester.getTopLeft(sw).dy,
          lessThan(tester.getTopLeft(find.text('Size')).dy),
        );
        expect(tester.widget<Switch>(sw).value, isTrue);
        await tester.tap(sw);
        await tester.pumpAndSettle();
        expect(tester.widget<Switch>(sw).value, isFalse);
        expect((store.state.auto, store.state.mode), (false, night));
        expect(tester.takeException(), isNull);
        debugDefaultTargetPlatformOverride = null;
      });
    }
  }
}
