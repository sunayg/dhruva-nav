// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/anchor/anchor_sheet.dart'
    show anchorNotHereText, boatGpsQuestion;
import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/settings_platform.dart';
import 'package:dhruva/settings/settings_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/simulator_banner.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';
import 'package:permission_handler/permission_handler.dart';

import 'fakes/fake_alarm.dart';
import 'fakes/fake_engine_api.dart';
import 'fakes/fake_settings_platform.dart';

const watching0 = AnchorStateDto(
  kind: AnchorStateKind.watching,
  isAlarm: false,
  distanceM: 0,
  bearingDeg: 0,
);

ChartInfoDto chart(String name, ChartKindDto kind) => ChartInfoDto(
  path: '/charts/$name',
  name: name,
  kind: kind,
  south: 0,
  west: 0,
  north: 1,
  east: 1,
  scale: 50000,
);

void main() {
  late FakeEngineApi api;
  late FakeSettingsPlatform platform;
  late AnchorWatch watch;
  late FakeAlarmService hubService;
  late ValueNotifier<ColourModeDto> mode;
  final modesSet = <ColourModeDto>[];
  late ValueNotifier<UiSize> size;
  final sizesSet = <UiSize>[];

  setUp(() {
    api = FakeEngineApi();
    platform = FakeSettingsPlatform();
    hubService = FakeAlarmService();
    watch = AnchorWatch(
      api: api,
      hub: AlarmHub(service: hubService, player: FakeAlarmPlayer()),
    )..start();
    mode = ValueNotifier(ColourModeDto.day);
    modesSet.clear();
    size = ValueNotifier(UiSize.auto);
    sizesSet.clear();
  });
  tearDown(() {
    watch.dispose();
    api.close();
  });

  Future<void> pumpSettings(
    WidgetTester tester, {
    ColourModeDto theme = ColourModeDto.day,
    UiDensity? density,
  }) async {
    tester.view.physicalSize = const Size(800, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: density == null
            ? DhruvaTheme.of(theme)
            : DhruvaTheme.of(theme, density: density),
        home: SettingsScreen(
          api: api,
          watch: watch,
          mode: mode,
          onModeChanged: (m) {
            modesSet.add(m);
            mode.value = m;
          },
          size: size,
          onSizeChanged: (s) {
            sizesSet.add(s);
            size.value = s;
          },
          mapCentre: () => const LatLng(10.5, 70.25),
          platform: platform,
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> armAnchor(WidgetTester tester) async {
    api.emitAnchor(watching0);
    await tester.pump(const Duration(milliseconds: 100));
    expect(watch.armed, isTrue);
  }

  testWidgets('size_section_sets_size', (tester) async {
    await pumpSettings(tester);
    final compact = find.byKey(const Key('size_compact'));
    await tester.ensureVisible(compact);
    await tester.tap(compact);
    await tester.pump();
    expect(sizesSet, [UiSize.compact]);
    expect(tester.widget(compact), isA<FilledButton>());
  });

  testWidgets('auto_label_shows_resolution', (tester) async {
    await pumpSettings(tester);
    expect(
      find.descendant(
        of: find.byKey(const Key('size_auto')),
        matching: find.text('Auto (Comfortable)'),
      ),
      findsOneWidget,
    );
  });

  testWidgets('adding_folder_calls_set_chart_dirs', (tester) async {
    api.dirs = ['/home/a/Charts'];
    api.chartList = [
      chart('base', ChartKindDto.basemap),
      chart('one', ChartKindDto.bsb),
      chart('two', ChartKindDto.mbTiles),
    ];
    platform.picked = '/home/a/More';
    await pumpSettings(tester);
    expect(find.text('/home/a/Charts'), findsOneWidget);

    await tester.tap(find.byKey(const Key('addFolderButton')));
    await tester.pump(const Duration(milliseconds: 100));

    expect(api.setChartDirsCalls, [
      ['/home/a/Charts', '/home/a/More'],
    ]);
    expect(find.text('/home/a/More'), findsOneWidget);
    // The base map is not one of the user's charts.
    expect(find.text('2 charts loaded'), findsOneWidget);
  });

  testWidgets('chart_count_follows_the_background_scan', (tester) async {
    // The engine opens with no charts and scans in the background.
    await pumpSettings(tester);
    expect(find.text('0 charts loaded'), findsOneWidget);

    api.chartList = [
      chart('base', ChartKindDto.basemap),
      chart('one', ChartKindDto.bsb),
    ];
    api.chartErrorList = [
      const ChartErrorDto(path: '/c/bad.kap', message: 'bad header'),
    ];
    api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
    await tester.pump(const Duration(milliseconds: 100));

    expect(find.text('1 chart loaded'), findsOneWidget);
    expect(find.text('/c/bad.kap'), findsOneWidget);
  });

  testWidgets('chart_errors_are_listed_by_file', (tester) async {
    api.chartList = [chart('one', ChartKindDto.bsb)];
    api.chartErrorList = [
      const ChartErrorDto(path: '/c/bad.kap', message: 'bad header'),
      const ChartErrorDto(path: '/c/odd.mbtiles', message: 'not a database'),
    ];
    platform.picked = '/c';
    await pumpSettings(tester);
    await tester.tap(find.byKey(const Key('addFolderButton')));
    await tester.pump(const Duration(milliseconds: 100));

    expect(find.text('1 chart loaded'), findsOneWidget);
    expect(find.text('2 files failed'), findsOneWidget);
    expect(find.text('/c/bad.kap'), findsOneWidget);
    expect(find.text('bad header'), findsOneWidget);
    expect(find.text('/c/odd.mbtiles'), findsOneWidget);
    expect(find.text('not a database'), findsOneWidget);
  });

  for (final density in [UiDensity.compact, UiDensity.comfortable]) {
    testWidgets('rebuild_chart_list_asks_then_rebuilds_${density.name}', (
      tester,
    ) async {
      api.dirs = ['/a'];
      api.chartErrorList = [
        const ChartErrorDto(path: '/a/bad.kap', message: 'bad header'),
      ];
      await pumpSettings(tester, density: density);
      final button = find.byKey(const Key('rebuildChartListButton'));
      await tester.ensureVisible(button);
      final floor = density == UiDensity.compact ? 40.0 : 48.0;
      expect(tester.getSize(button).height, greaterThanOrEqualTo(floor));

      await tester.tap(button);
      await tester.pumpAndSettle();
      expect(find.text('Rebuild chart list?'), findsOneWidget);
      await tester.tap(find.byKey(const Key('confirmCancel')));
      await tester.pumpAndSettle();
      expect(api.rebuildChartListCalls, 0, reason: 'cancelled');

      await tester.tap(button);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('rebuildChartListOk')));
      await tester.pumpAndSettle();
      expect(api.rebuildChartListCalls, 1);
      expect(api.setChartDirsCalls, isEmpty, reason: 'folders unchanged');
      expect(find.text('/a/bad.kap'), findsOneWidget);
    });
  }

  testWidgets('removing_folder_asks_then_calls_set_chart_dirs', (tester) async {
    api.dirs = ['/a', '/b'];
    await pumpSettings(tester);
    await tester.tap(find.byKey(const Key('removeFolder0')));
    await tester.pumpAndSettle();
    expect(find.text('Remove chart folder?'), findsOneWidget);
    await tester.tap(find.byKey(const Key('cancelButton')));
    await tester.pumpAndSettle();
    expect(api.setChartDirsCalls, isEmpty, reason: 'cancelled');

    await tester.tap(find.byKey(const Key('removeFolder0')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await tester.pumpAndSettle();
    expect(api.setChartDirsCalls, [
      ['/b'],
    ]);
  });

  testWidgets('cancelled_picker_changes_nothing', (tester) async {
    platform.picked = null;
    await pumpSettings(tester);
    await tester.tap(find.byKey(const Key('addFolderButton')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.setChartDirsCalls, isEmpty);
  });

  testWidgets('missing_picker_offers_a_typed_path', (tester) async {
    platform.pickerMissing = true;
    await pumpSettings(tester);
    await tester.tap(find.byKey(const Key('addFolderButton')));
    await tester.pump(const Duration(milliseconds: 100));

    expect(find.byKey(const Key('folderPathField')), findsOneWidget);
    expect(
      find.textContaining("The folder picker isn't available here"),
      findsOneWidget,
    );
    await tester.enterText(
      find.byKey(const Key('folderPathField')),
      '/home/a/Typed',
    );
    await tester.tap(find.byKey(const Key('folderPathAdd')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.setChartDirsCalls, [
      ['/home/a/Typed'],
    ]);
  });

  testWidgets('android_asks_all_files_access_before_picking', (tester) async {
    platform.needsAllFilesAccess = true;
    platform.picked = '/sdcard/Charts';
    await pumpSettings(tester);
    await tester.tap(find.byKey(const Key('addFolderButton')));
    await tester.pump(const Duration(milliseconds: 100));

    // Explained first; nothing asked yet.
    expect(find.textContaining('storage access'), findsWidgets);
    expect(platform.calls, isEmpty);
    await tester.tap(find.byKey(const Key('allFilesContinue')));
    await tester.pump(const Duration(milliseconds: 100));

    expect(platform.calls, ['request', 'pick']);
    expect(api.setChartDirsCalls, [
      ['/sdcard/Charts'],
    ]);
  });

  testWidgets('android_access_refused_does_not_pick', (tester) async {
    platform.needsAllFilesAccess = true;
    platform.grantOnRequest = false;
    await pumpSettings(tester);
    await tester.tap(find.byKey(const Key('addFolderButton')));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('allFilesContinue')));
    await tester.pump(const Duration(milliseconds: 100));

    expect(platform.calls, ['request']);
    expect(find.byKey(const Key('folderError')), findsOneWidget);
    expect(api.setChartDirsCalls, isEmpty);
  });

  testWidgets('engine_error_on_scan_is_shown', (tester) async {
    api.failSetChartDirs = const BridgeError(
      kind: BridgeErrorKind.chart,
      message: 'cannot read folder',
    );
    platform.picked = '/x';
    await pumpSettings(tester);
    await tester.tap(find.byKey(const Key('addFolderButton')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('cannot read folder'), findsOneWidget);
  });

  testWidgets('boat_gps_switch_updates_engine', (tester) async {
    await pumpSettings(tester);
    expect(find.text(boatGpsQuestion), findsOneWidget);
    expect(
      tester.widget<Switch>(find.byKey(const Key('boatGpsSwitch'))).value,
      isFalse,
    );

    await tester.tap(find.byKey(const Key('boatGpsSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.boatGpsSet, [true]);
    expect(
      tester.widget<Switch>(find.byKey(const Key('boatGpsSwitch'))).value,
      isTrue,
    );

    // Not armed: turning off needs no question.
    await tester.tap(find.byKey(const Key('boatGpsSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.boatGpsSet, [true, false]);
  });

  testWidgets('boat_gps_off_while_armed_asks_first', (tester) async {
    api.boat = true;
    await pumpSettings(tester);
    await armAnchor(tester);

    await tester.tap(find.byKey(const Key('boatGpsSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(
      find.text(
        'The anchor alarm is on. Turning this off will set off the GPS lost '
        'alarm. Turn off?',
      ),
      findsOneWidget,
    );
    expect(api.boatGpsSet, isEmpty);

    // No: nothing changes, the switch stays on.
    await tester.tap(find.byKey(const Key('confirmCancel')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.boatGpsSet, isEmpty);
    expect(
      tester.widget<Switch>(find.byKey(const Key('boatGpsSwitch'))).value,
      isTrue,
    );

    // Yes: it is turned off.
    await tester.tap(find.byKey(const Key('boatGpsSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('confirmOk')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.boatGpsSet, [false]);
  });

  // #86: a phone or tablet can't be the Boat GPS; one line says why.
  testWidgets('phone_or_tablet_has_no_boat_gps_switch', (tester) async {
    api.anchorAllowedHere = false;
    await pumpSettings(tester);
    expect(find.byKey(const Key('boatGpsSwitch')), findsNothing);
    expect(find.text(anchorNotHereText), findsOneWidget);
    expect(api.boatGpsSet, isEmpty);
  });

  testWidgets('boat_gps_on_while_armed_needs_no_question', (tester) async {
    api.boat = false;
    await pumpSettings(tester);
    await armAnchor(tester);
    await tester.tap(find.byKey(const Key('boatGpsSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.boatGpsSet, [true]);
    expect(find.byType(AlertDialog), findsNothing);
  });

  testWidgets('simulator_switch_starts_simulator_at_map_centre', (
    tester,
  ) async {
    await pumpSettings(tester);
    await tester.enterText(find.byKey(const Key('simSpeedField')), '7.5');
    await tester.enterText(find.byKey(const Key('simCourseField')), '90');
    await tester.tap(find.byKey(const Key('simulatorSwitch')));
    await tester.pump(const Duration(milliseconds: 100));

    expect(
      api.sim,
      const SimConfigDto(
        start: LatLonDto(lat: 10.5, lon: 70.25),
        sogKn: 7.5,
        cogDeg: 90,
      ),
    );
    expect(find.text(SimulatorBanner.text), findsOneWidget);

    await tester.tap(find.byKey(const Key('simulatorSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.sim, isNull);
    expect(find.text(SimulatorBanner.text), findsNothing);
  });

  testWidgets('simulator_rejects_bad_numbers', (tester) async {
    await pumpSettings(tester);
    await tester.enterText(find.byKey(const Key('simCourseField')), '400');
    await tester.tap(find.byKey(const Key('simulatorSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.sim, isNull);
    expect(find.byKey(const Key('simError')), findsOneWidget);
  });

  testWidgets('simulator_while_armed_confirms_first', (tester) async {
    await pumpSettings(tester);
    await armAnchor(tester);

    await tester.tap(find.byKey(const Key('simulatorSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(
      find.text(
        'The anchor alarm is on. It will keep using the real GPS once it '
        'has a fix.',
      ),
      findsOneWidget,
    );
    expect(api.sim, isNull);

    await tester.tap(find.byKey(const Key('confirmCancel')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.sim, isNull);

    await tester.tap(find.byKey(const Key('simulatorSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('confirmOk')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.sim, isNotNull);
  });

  testWidgets('colour_mode_buttons_set_the_mode', (tester) async {
    await pumpSettings(tester);
    await tester.tap(find.byKey(const Key('mode_night')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(modesSet, [ColourModeDto.night]);
  });

  testWidgets('about_shows_version_licence_and_warning', (tester) async {
    await pumpSettings(tester);
    await tester.dragUntilVisible(
      find.byKey(const Key('aboutSection')),
      find.byType(ListView),
      const Offset(0, -300),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('Dhruva: Marine Navigator'), findsOneWidget);
    expect(find.text('Version 1.2.3'), findsOneWidget);
    expect(
      find.text('Free software under the GNU GPL v3 or later'),
      findsOneWidget,
    );
    expect(find.text('Not for primary navigation'), findsOneWidget);
  });

  testWidgets('type_a_path_instead_is_always_offered', (tester) async {
    await pumpSettings(tester);
    await tester.tap(find.byKey(const Key('typePathButton')));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.enterText(find.byKey(const Key('folderPathField')), '/sd/C');
    await tester.tap(find.byKey(const Key('folderPathAdd')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.setChartDirsCalls, [
      ['/sd/C'],
    ]);
  });

  testWidgets('android_null_pick_shows_a_hint', (tester) async {
    platform.needsAllFilesAccess = true;
    platform.allFilesGranted = true;
    platform.picked = null;
    await pumpSettings(tester);
    await tester.tap(find.byKey(const Key('addFolderButton')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.textContaining('SD card'), findsOneWidget);
    expect(api.setChartDirsCalls, isEmpty);
  });

  testWidgets('duplicate_folder_is_not_added_or_rescanned', (tester) async {
    api.dirs = ['/a'];
    platform.picked = '/a';
    await pumpSettings(tester);
    await tester.tap(find.byKey(const Key('addFolderButton')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('Already in the list'), findsOneWidget);
    expect(api.setChartDirsCalls, isEmpty);
  });

  testWidgets('running_simulator_shows_its_speed_and_course', (tester) async {
    api.setSimulator(
      const SimConfigDto(
        start: LatLonDto(lat: 1, lon: 2),
        sogKn: 7.5,
        cogDeg: 250,
      ),
    );
    await pumpSettings(tester);
    expect(find.text('7.5'), findsOneWidget);
    expect(find.text('250'), findsOneWidget);
  });

  test('picker_failure_of_any_kind_becomes_picker_unavailable', () async {
    final p = DefaultSettingsPlatform(
      picker: () async => throw StateError('D-Bus: no portal'),
    );
    await expectLater(p.pickDirectory(), throwsA(isA<PickerUnavailable>()));
    final q = DefaultSettingsPlatform(picker: () => throw 'plain string');
    await expectLater(q.pickDirectory(), throwsA(isA<PickerUnavailable>()));
  });

  group('storage permission by Android version', () {
    Future<List<Permission>> askAt(int sdk) async {
      final used = <Permission>[];
      final p = DefaultSettingsPlatform(
        isAndroid: true,
        sdkInt: () async => sdk,
        isGranted: (perm) async {
          used.add(perm);
          return false;
        },
        request: (perm) async {
          used.add(perm);
          return true;
        },
      );
      await p.hasAllFilesAccess();
      await p.requestAllFilesAccess();
      return used;
    }

    test('api_29_uses_plain_storage', () async {
      expect(await askAt(29), [Permission.storage, Permission.storage]);
    });
    test('api_30_uses_all_files_access', () async {
      expect(await askAt(30), [
        Permission.manageExternalStorage,
        Permission.manageExternalStorage,
      ]);
    });
  });
}
