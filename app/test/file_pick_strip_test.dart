// SPDX-License-Identifier: GPL-3.0-or-later

// A plugin's request for a file (plan stage 4, Task 18): a strip in the
// drafts strip's place; the picker opens only when a person taps Choose,
// never while a Dhruva alarm sounds, never two at once.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/panel_rows.dart';
import 'package:dhruva/plugins/plugin_file_pick.dart';
import 'package:dhruva/settings/settings_platform.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_notice_sound.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'plugin_ui_support.dart';

void main() {
  late FakeEngineApi api;
  late FakeAlarmService service;
  late FakeAlarmPlayer player;
  late FakeSettingsPlatform files;

  setUp(() async {
    api = FakeEngineApi();
    service = FakeAlarmService();
    player = FakeAlarmPlayer();
    files = FakeSettingsPlatform();
    await installInto(api, offerOf());
    api.pluginPanelList = const [
      PluginPanelInfoDto(
        menu: true,
        plugin: ringsId,
        panel: 'main',
        title: 'Rings',
      ),
    ];
    api.panels[(ringsId, 'main')] = const UiNodeDto(
      id: 'open',
      kind: UiKindDto.button,
      label: 'Open file',
      buttonStyle: ButtonStyleDto.normal,
      children: [],
      facts: [],
      columns: [],
      rows: [],
      options: [],
      cells: [],
      hints: [],
      pickRows: [],
    );
  });
  tearDown(() => api.close());

  Future<void> pumpApp(
    WidgetTester tester,
    Variant v, {
    Size view = const Size(800, 1200),
  }) async {
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        alarmService: service,
        alarmPlayer: player,
        noticeSound: FakeNoticeSound(),
        settingsPlatform: files,
        initialMode: v.mode,
        initialInstrumentsFolded: false,
        initialSize: v.density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  const day = Variant(UiDensity.compact, true, ColourModeDto.day);

  Future<void> request(WidgetTester tester, int req) async {
    api.emitPluginEvent(
      PluginEventDto(
        kind: PluginEventKind.pickFile,
        plugin: ringsId,
        req: req,
        title: 'Wind file',
        extensions: const ['grb2', 'grib'],
        names: const [],
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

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

  eachVariant('a request shows a strip and does not open the picker', (
    tester,
    v,
  ) async {
    await pumpApp(tester, v);
    expect(find.byKey(const Key('filePickStrip')), findsNothing);
    await request(tester, 5);
    expect(find.text('Choose a file for Range rings'), findsOneWidget);
    expect(files.dataFileTitles, isEmpty);
    expect(api.pickedFiles, isEmpty);
    final strip = tester.getRect(find.byKey(const Key('filePickStrip')));
    expect(strip.height, greaterThanOrEqualTo(v.floor));
    for (final k in ['filePickChoose', 'filePickDismiss']) {
      final r = tester.getRect(find.byKey(Key(k)));
      expect(r.height, greaterThanOrEqualTo(v.floor), reason: k);
    }
  });

  testWidgets('Choose opens the picker with the plugin name; path goes back', (
    tester,
  ) async {
    await pumpApp(tester, day);
    files.pickedDataFile = '/home/x/wind.grb2';
    await request(tester, 5);
    await tester.tap(find.byKey(const Key('filePickChoose')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(files.dataFileTitles, ['Range rings: Wind file']);
    expect(files.dataFileExtensions, [
      ['grb2', 'grib'],
    ]);
    expect(api.pickedFiles, [(5, '/home/x/wind.grb2')]);
    expect(find.byKey(const Key('filePickStrip')), findsNothing);
  });

  Future<void> pressInPanel(WidgetTester tester) async {
    final menu = find.byKey(const Key('menuButton')).hitTestable();
    if (menu.evaluate().isNotEmpty) {
      await tester.tap(menu);
      await tester.pumpAndSettle();
    }
    await tester.tap(find.byKey(const Key('menuExtra_$ringsId/main')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Open file'));
    await tester.pump(const Duration(milliseconds: 100));
  }

  eachVariant('a press in the panel opens the picker at once, the panel '
      'stays', (tester, v) async {
    await pumpApp(tester, v);
    files.pickedDataFile = '/home/x/boat.pol';
    await pressInPanel(tester);
    await request(tester, 5);
    expect(files.dataFileTitles, ['Range rings: Wind file']);
    expect(api.pickedFiles, [(5, '/home/x/boat.pol')]);
    expect(find.byKey(const Key('filePickStrip')), findsNothing);
    expect(find.text('Open file'), findsOneWidget);
    // one press opens one picker: the plugin can't go on by itself
    await request(tester, 6);
    expect(files.dataFileTitles, hasLength(1));
    expect(find.byKey(const Key('filePickStrip')), findsOneWidget);
  });

  testWidgets('a press some time ago opens no picker', (tester) async {
    var now = DateTime(2026);
    LiveValues.now = () => now;
    addTearDown(() => LiveValues.now = DateTime.now);
    await pumpApp(tester, day);
    await pressInPanel(tester);
    now = now.add(const Duration(seconds: 4));
    await request(tester, 5);
    expect(files.dataFileTitles, isEmpty);
    expect(find.byKey(const Key('filePickStrip')), findsOneWidget);
  });

  testWidgets('a press while an alarm sounds opens no picker', (tester) async {
    final asked = <String>[];
    final watch = ChangeNotifier();
    addTearDown(watch.dispose);
    final picks = PluginFilePicks(
      api: api,
      platform: files,
      alarmSounding: () => true,
      alarmChanges: watch,
      say: (_) {},
      takePress: (p) {
        asked.add(p);
        return true;
      },
    );
    addTearDown(picks.dispose);
    await picks.handle(
      const PluginEventDto(
        kind: PluginEventKind.pickFile,
        plugin: ringsId,
        req: 5,
        extensions: [],
        names: [],
      ),
    );
    // used up, so it opens none after the alarm either
    expect(asked, [ringsId]);
    expect(files.dataFileTitles, isEmpty);
    expect(api.pickedFiles, [(5, null)]);
  });

  testWidgets('a cancelled pick answers null', (tester) async {
    await pumpApp(tester, day);
    files.pickedDataFile = null;
    await request(tester, 6);
    await tester.tap(find.byKey(const Key('filePickChoose')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.pickedFiles, [(6, null)]);
  });

  testWidgets('no picker here answers null', (tester) async {
    await pumpApp(tester, day);
    files.pickerMissing = true;
    await request(tester, 7);
    await tester.tap(find.byKey(const Key('filePickChoose')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.pickedFiles, [(7, null)]);
  });

  testWidgets('a wrong file type says so and answers null', (tester) async {
    await pumpApp(tester, day);
    files.failDataFile = const PickerWrongType(['grb2', 'grib']);
    await request(tester, 8);
    await tester.tap(find.byKey(const Key('filePickChoose')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.pickedFiles, [(8, null)]);
    expect(find.text('Choose a .grb2 or .grib file.'), findsOneWidget);
  });

  testWidgets('dismiss answers null and opens no picker', (tester) async {
    await pumpApp(tester, day);
    await request(tester, 9);
    await tester.tap(find.byKey(const Key('filePickDismiss')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.pickedFiles, [(9, null)]);
    expect(files.dataFileTitles, isEmpty);
    expect(find.byKey(const Key('filePickStrip')), findsNothing);
  });

  testWidgets('a request while an alarm sounds is answered null', (
    tester,
  ) async {
    await pumpApp(tester, day);
    await startAlarm(tester);
    await request(tester, 10);
    expect(api.pickedFiles, [(10, null)]);
    expect(files.dataFileTitles, isEmpty);
    expect(find.byKey(const Key('filePickStrip')), findsNothing);
  });

  testWidgets('an alarm that starts answers a waiting request null', (
    tester,
  ) async {
    await pumpApp(tester, day);
    await request(tester, 11);
    expect(find.byKey(const Key('filePickStrip')), findsOneWidget);
    await startAlarm(tester);
    expect(api.pickedFiles, [(11, null)]);
    expect(find.byKey(const Key('filePickChoose')), findsNothing);
    expect(files.dataFileTitles, isEmpty);
  });

  testWidgets('a new request replaces the earlier one of the plugin', (
    tester,
  ) async {
    await pumpApp(tester, day);
    await request(tester, 1);
    await request(tester, 2);
    expect(api.pickedFiles, [(1, null)]);
    expect(find.byKey(const Key('filePickStrip')), findsOneWidget);
    expect(files.dataFileTitles, isEmpty);
  });

  testWidgets('repeated requests never stack pickers', (tester) async {
    await pumpApp(tester, day);
    files.pickedDataFile = '/home/x/a.grb2';
    files.holdDataFile = Completer<void>();
    await request(tester, 1);
    await tester.tap(find.byKey(const Key('filePickChoose')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(files.dataFileTitles, hasLength(1));
    // Asks again while the picker is open: the new request waits, and
    // Choose cannot open a second picker.
    await request(tester, 2);
    final choose = find.byKey(const Key('filePickChoose'));
    if (choose.evaluate().isNotEmpty) {
      await tester.tap(choose, warnIfMissed: false);
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(files.dataFileTitles, hasLength(1));
    files.holdDataFile!.complete();
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.pickedFiles, contains((1, '/home/x/a.grb2')));
    expect(files.dataFileTitles, hasLength(1));
  });

  eachVariant('the strip in Night has no white', (tester, v) async {
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: FilePickStrip(
          request: const PluginFileRequest(
            plugin: ringsId,
            pluginName: 'Range rings',
            req: 1,
            title: 'Wind file',
            extensions: ['grb2'],
          ),
          more: 1,
          busy: false,
          onChoose: () {},
          onDismiss: () {},
        ),
      ),
    );
    expectFloor(tester, v.floor, 'file pick ${v.name}');
    await expectNoWhite(tester, v);
  });
}
