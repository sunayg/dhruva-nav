// SPDX-License-Identifier: GPL-3.0-or-later

// Plugin notices (plan stage 4, Task 18): a banner that always names the
// plugin, a quiet sound that is never the alarm and never plays while an
// alarm sounds.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/notice_banner.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_notice_sound.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'plugin_ui_support.dart';

PluginNoticeDto noticeOf({
  int id = 1,
  String name = 'Weather watch',
  String title = 'Wind rising',
  String text = 'Over 25 kn expected at 14:00.',
  PluginLevelDto level = PluginLevelDto.info,
  bool sound = false,
  int folded = 0,
}) => PluginNoticeDto(
  id: id,
  plugin: ringsId,
  pluginName: name,
  title: title,
  text: text,
  level: level,
  sound: sound,
  folded: folded,
);

void main() {
  late FakeEngineApi api;
  late FakeAlarmService service;
  late FakeAlarmPlayer player;
  late FakeNoticeSound sound;

  setUp(() async {
    api = FakeEngineApi();
    service = FakeAlarmService();
    player = FakeAlarmPlayer();
    sound = FakeNoticeSound();
    await installInto(api, offerOf());
  });
  tearDown(() => api.close());

  Future<void> pumpApp(WidgetTester tester, Variant v) async {
    tester.view.physicalSize = const Size(800, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        alarmService: service,
        alarmPlayer: player,
        noticeSound: sound,
        settingsPlatform: FakeSettingsPlatform(),
        initialMode: v.mode,
        initialInstrumentsFolded: false,
        initialSize: v.density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> raise(WidgetTester tester, PluginNoticeDto n) async {
    api.emitPluginEvent(
      PluginEventDto(
        kind: PluginEventKind.notice,
        notice: n,
        extensions: const [],
        names: const [],
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  /// Arm the anchor and let it drag: an alarm sounds.
  Future<void> startAlarm(WidgetTester tester) async {
    api.boat = true;
    api.fix = const PositionFixDto(
      pos: LatLonDto(lat: 15, lon: 73.8),
      sogKn: 0,
      accuracyM: 5,
      timeMs: 1766000000000,
      source: FixSourceDto.device,
    );
    await tester.pump(const Duration(milliseconds: 100));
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
  }

  group('the banner', () {
    /// Dhruva's own notices come with no plugin.
    const full = 'Plugins stopped: the disk is nearly full';
    const disk = PluginNoticeDto(
      id: 9,
      plugin: '',
      pluginName: 'Plugins',
      title: 'Plugins',
      text: full,
      level: PluginLevelDto.warning,
      sound: false,
      folded: 0,
    );

    Future<void> over(WidgetTester tester, int id) async {
      api.emitPluginEvent(
        PluginEventDto(
          kind: PluginEventKind.noticeOver,
          req: id,
          extensions: const [],
          names: const [],
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
    }

    eachVariant('a notice from Dhruva is not headed twice', (tester, v) async {
      await pumpApp(tester, v);
      await raise(tester, disk);
      expect(find.text(full), findsOneWidget);
      expect(find.textContaining('Plugins:'), findsNothing);
    });

    eachVariant('the full-disk notice goes when there is room again', (
      tester,
      v,
    ) async {
      await pumpApp(tester, v);
      await raise(tester, disk);
      await over(tester, 9);
      expect(find.byKey(const Key('noticeBanner')), findsNothing);
      // A plugin's own, which took its place, stays.
      await raise(tester, disk);
      await raise(tester, noticeOf(id: 10));
      await over(tester, 9);
      expect(find.text('Weather watch: Wind rising'), findsOneWidget);
    });

    eachVariant('every notice banner shows the plugin name', (tester, v) async {
      await pumpApp(tester, v);
      expect(find.byKey(const Key('noticeBanner')), findsNothing);
      await raise(tester, noticeOf());
      expect(find.text('Weather watch: Wind rising'), findsOneWidget);
      expect(find.text('Over 25 kn expected at 14:00.'), findsOneWidget);
      expect(find.textContaining('more'), findsNothing);
      await raise(tester, noticeOf(id: 2, title: 'Gust', folded: 3));
      expect(find.text('Weather watch: Gust'), findsOneWidget);
      expect(find.text('and 3 more'), findsOneWidget);
      // Taller than the floor, and the close button is a full target.
      final banner = tester.getRect(find.byKey(const Key('noticeBanner')));
      expect(banner.height, greaterThanOrEqualTo(v.floor));
      final close = tester.getRect(find.byKey(const Key('noticeClose')));
      expect(close.width, greaterThanOrEqualTo(v.floor));
      expect(close.height, greaterThanOrEqualTo(v.floor));
      await tester.tap(find.byKey(const Key('noticeClose')));
      await tester.pump();
      expect(find.byKey(const Key('noticeBanner')), findsNothing);
    });

    testWidgets('a long text does not swell the strips', (tester) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      await raise(tester, noticeOf(text: 'x ' * 150));
      final h = tester.getRect(find.byKey(const Key('noticeBanner'))).height;
      expect(h, lessThan(200));
    });

    testWidgets('notice banner never uses the alarm screen', (tester) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      await raise(tester, noticeOf(level: PluginLevelDto.warning, sound: true));
      expect(find.byKey(const Key('noticeBanner')), findsOneWidget);
      expect(find.byKey(const Key('alarmScreen')), findsNothing);
      expect(service.shown, isEmpty);
      expect(player.plays, 0);
      // The sound is the notice sound, on its own player.
      expect(sound.plays, 1);
    });

    eachVariant('Night: no white', (tester, v) async {
      await pumpPage(
        tester,
        v,
        Scaffold(
          body: Column(
            children: [
              NoticeBanner(
                notice: noticeOf(level: PluginLevelDto.warning, folded: 2),
                onClose: () {},
              ),
              NoticeBanner(notice: noticeOf(), onClose: () {}),
            ],
          ),
        ),
      );
      expectFloor(tester, v.floor, 'notice ${v.name}');
      await expectNoWhite(tester, v);
    });
  });

  group('the sound', () {
    testWidgets('plays once for a notice that wants it', (tester) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      await raise(tester, noticeOf(sound: true));
      expect(sound.plays, 1);
      await raise(tester, noticeOf(id: 2, sound: false));
      expect(sound.plays, 1);
    });

    testWidgets('muted plugin plays no sound', (tester) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      await api.pluginMuteNotices(ringsId, true);
      await raise(tester, noticeOf(sound: true));
      expect(sound.plays, 0);
      // The banner still shows.
      expect(find.byKey(const Key('noticeBanner')), findsOneWidget);
      await api.pluginMuteNotices(ringsId, false);
      await raise(tester, noticeOf(id: 2, sound: true));
      expect(sound.plays, 1);
    });

    testWidgets('no notice sound while alarm sounds', (tester) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      await startAlarm(tester);
      expect(player.playing, isTrue);
      await raise(tester, noticeOf(sound: true));
      expect(sound.plays, 0);
      expect(sound.playing, isFalse);
    });

    testWidgets('alarm starting stops a notice sound that is playing', (
      tester,
    ) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      await raise(tester, noticeOf(sound: true));
      expect(sound.playing, isTrue);
      await startAlarm(tester);
      expect(player.playing, isTrue);
      expect(sound.playing, isFalse);
    });

    testWidgets('an alarm that starts while the sound is starting wins', (
      tester,
    ) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      final hold = sound.holdPlay = Completer<void>();
      await raise(tester, noticeOf(sound: true));
      expect(sound.plays, 1);
      expect(sound.playing, isFalse);
      await startAlarm(tester);
      hold.complete();
      await tester.pump(const Duration(milliseconds: 100));
      expect(sound.playing, isFalse);
    });
  });
}
