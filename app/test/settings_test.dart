// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/anchor/anchor_sheet.dart'
    show anchorNotHereText, boatGpsQuestion;
import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/downloads/pack_credit.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/settings_platform.dart';
import 'package:dhruva/settings/settings_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/simulator_banner.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'helpers/folder_menu.dart';
import 'helpers/open_settings_row.dart';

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
    String? page = 'charts',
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
    if (page != null) await openSettingsRow(tester, page);
  }

  Future<void> armAnchor(WidgetTester tester) async {
    api.emitAnchor(watching0);
    await tester.pump(const Duration(milliseconds: 100));
    expect(watch.armed, isTrue);
  }

  testWidgets('size_section_sets_size', (tester) async {
    await pumpSettings(tester, page: 'display');
    final compact = find.byKey(const Key('size_compact'));
    await tester.ensureVisible(compact);
    await tester.tap(compact);
    await tester.pump();
    expect(sizesSet, [UiSize.compact]);
    expect(
      tester.widget<Material>(find.byKey(const Key('size_compact'))).color,
      Theme.of(tester.element(compact)).colorScheme.primary,
    );
  });

  testWidgets('auto_label_shows_resolution', (tester) async {
    await pumpSettings(tester, page: 'display');
    expect(find.text('Auto picks Comfortable here.'), findsOneWidget);
    expect(find.text('Auto'), findsOneWidget);
    expect(find.text('Comfortable'), findsOneWidget);
    expect(find.text('Compact'), findsOneWidget);
  });

  testWidgets('auto_label_on_linux_says_compact', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    await pumpSettings(tester, page: 'display');
    expect(find.text('Auto picks Compact here.'), findsOneWidget);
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
    expect(find.byKey(const Key('folderRow0')), findsOneWidget);
    expect(find.byKey(const Key('folderRow1')), findsNothing);

    await tapAddFolder(tester);
    await tester.pump(const Duration(milliseconds: 100));

    expect(api.setChartDirsCalls, [
      ['/home/a/Charts', '/home/a/More'],
    ]);
    expect(
      find.descendant(
        of: find.byKey(const Key('folderRow1')),
        matching: find.text('More'),
      ),
      findsOneWidget,
    );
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
      const ChartErrorDto(
        path: '/c/bad.kap',
        message: 'bad header',
        noAccess: false,
        kind: ChartProblemDto.unreadable,
      ),
    ];
    api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
    await tester.pump(const Duration(milliseconds: 100));

    expect(find.text('1 chart loaded'), findsOneWidget);
    expect(find.text('/c/bad.kap'), findsOneWidget);
  });

  testWidgets('chart_errors_are_listed_by_file', (tester) async {
    api.chartList = [chart('one', ChartKindDto.bsb)];
    api.chartErrorList = [
      const ChartErrorDto(
        path: '/c/bad.kap',
        message: 'bad header',
        noAccess: false,
        kind: ChartProblemDto.unreadable,
      ),
      const ChartErrorDto(
        path: '/c/odd.mbtiles',
        message: 'not a database',
        noAccess: false,
        kind: ChartProblemDto.unreadable,
      ),
    ];
    platform.picked = '/c';
    await pumpSettings(tester);
    await tapAddFolder(tester);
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
        const ChartErrorDto(
          path: '/a/bad.kap',
          message: 'bad header',
          noAccess: false,
          kind: ChartProblemDto.unreadable,
        ),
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
    await tapFolderMenu(tester, 'folderMenu0', 'removeFolder0');
    await tester.pumpAndSettle();
    expect(find.text('Remove chart folder?'), findsOneWidget);
    await tester.tap(find.byKey(const Key('cancelButton')));
    await tester.pumpAndSettle();
    expect(api.setChartDirsCalls, isEmpty, reason: 'cancelled');

    await tapFolderMenu(tester, 'folderMenu0', 'removeFolder0');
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
    await tapAddFolder(tester);
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.setChartDirsCalls, isEmpty);
  });

  testWidgets('missing_picker_offers_a_typed_path', (tester) async {
    platform.pickerMissing = true;
    await pumpSettings(tester);
    await tapAddFolder(tester);
    await tester.pump(const Duration(milliseconds: 100));

    await tester.pumpAndSettle();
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
    await tester.pumpAndSettle();
    expect(api.setChartDirsCalls, [
      ['/home/a/Typed'],
    ]);
  });

  testWidgets('engine_error_on_scan_is_shown', (tester) async {
    api.failSetChartDirs = const BridgeError(
      kind: BridgeErrorKind.chart,
      message: 'cannot read folder',
    );
    platform.picked = '/x';
    await pumpSettings(tester);
    await tapAddFolder(tester);
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('cannot read folder'), findsOneWidget);
  });

  testWidgets('boat_gps_switch_updates_engine', (tester) async {
    await pumpSettings(tester, page: 'gps');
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
    await pumpSettings(tester, page: 'gps');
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
  testWidgets('gps_page_hides_boat_gps_on_android', (tester) async {
    api.anchorAllowedHere = false;
    await pumpSettings(tester, page: 'gps');
    expect(find.byKey(const Key('boatGpsSwitch')), findsNothing);
    expect(find.text(anchorNotHereText), findsOneWidget);
    expect(api.boatGpsSet, isEmpty);
  });

  testWidgets('boat_gps_on_while_armed_needs_no_question', (tester) async {
    api.boat = false;
    await pumpSettings(tester, page: 'gps');
    await armAnchor(tester);
    await tester.tap(find.byKey(const Key('boatGpsSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.boatGpsSet, [true]);
    expect(find.byType(AlertDialog), findsNothing);
  });

  testWidgets('simulator_fields_only_when_on', (tester) async {
    await pumpSettings(tester, page: 'gps');
    expect(
      find.text(
        "A pretend boat at the chart's centre. Off again after a restart.",
      ),
      findsOneWidget,
    );
    expect(find.byKey(const Key('simSpeedField')), findsNothing);
    expect(find.byKey(const Key('simCourseField')), findsNothing);
    expect(find.byKey(const Key('simulatorSet')), findsNothing);

    await tester.tap(find.byKey(const Key('simulatorSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(
      api.sim,
      const SimConfigDto(
        start: LatLonDto(lat: 10.5, lon: 70.25),
        sogKn: 5,
        cogDeg: 0,
      ),
    );
    expect(find.text(SimulatorBanner.text), findsOneWidget);
    expect(find.byKey(const Key('simSpeedField')), findsOneWidget);
    expect(find.byKey(const Key('simCourseField')), findsOneWidget);
    expect(find.text('Speed (kn)'), findsOneWidget);
    expect(find.text('Course (°T)'), findsOneWidget);

    await tester.tap(find.byKey(const Key('simulatorSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.sim, isNull);
    expect(find.text(SimulatorBanner.text), findsNothing);
    expect(find.byKey(const Key('simSpeedField')), findsNothing);
  });

  testWidgets('simulator_speed_saves_on_leave', (tester) async {
    await pumpSettings(tester, page: 'gps');
    await tester.tap(find.byKey(const Key('simulatorSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.enterText(find.byKey(const Key('simSpeedField')), '7.5');
    // Leave the box: tap the course box.
    await tester.tap(find.byKey(const Key('simCourseField')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.sim!.sogKn, 7.5);
    expect(api.sim!.cogDeg, 0);
    expect(api.sim!.start, const LatLonDto(lat: 10.5, lon: 70.25));
    expect(find.text('Saved'), findsOneWidget);

    await tester.enterText(find.byKey(const Key('simCourseField')), '90');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.sim!.sogKn, 7.5);
    expect(api.sim!.cogDeg, 90);
  });

  testWidgets('simulator_edit_carries_on_from_boat', (tester) async {
    await pumpSettings(tester, page: 'gps');
    await tester.tap(find.byKey(const Key('simulatorSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    api.fix = PositionFixDto(
      pos: const LatLonDto(lat: 10.6, lon: 70.3),
      timeMs: 0,
      source: FixSourceDto.simulator,
    );
    await tester.enterText(find.byKey(const Key('simSpeedField')), '8');
    await tester.tap(find.byKey(const Key('simCourseField')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.sim!.start, const LatLonDto(lat: 10.6, lon: 70.3));
    expect(api.sim!.sogKn, 8);
    expect(api.sim!.cogDeg, 0);
  });

  Future<void> editSpeedWithFix(
    WidgetTester tester,
    PositionFixDto? fix,
  ) async {
    await pumpSettings(tester, page: 'gps');
    await tester.tap(find.byKey(const Key('simulatorSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    api.fix = fix;
    await tester.enterText(find.byKey(const Key('simSpeedField')), '8');
    await tester.tap(find.byKey(const Key('simCourseField')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.sim!.start, const LatLonDto(lat: 10.5, lon: 70.25));
    expect(api.sim!.sogKn, 8);
  }

  testWidgets('simulator_edit_without_fix_keeps_start', (tester) async {
    await editSpeedWithFix(tester, null);
  });

  testWidgets('simulator_edit_with_device_fix_keeps_start', (tester) async {
    await editSpeedWithFix(
      tester,
      PositionFixDto(
        pos: const LatLonDto(lat: 11, lon: 71),
        timeMs: 0,
        source: FixSourceDto.device,
      ),
    );
  });

  testWidgets('simulator_bad_number_is_not_saved', (tester) async {
    await pumpSettings(tester, page: 'gps');
    await tester.tap(find.byKey(const Key('simulatorSwitch')));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.enterText(find.byKey(const Key('simCourseField')), '400');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.sim!.cogDeg, 0);
    expect(find.text('Course must be 0 to 360 degrees.'), findsOneWidget);
    await tester.enterText(find.byKey(const Key('simSpeedField')), '120');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.sim!.sogKn, 5);
    expect(find.text('Speed must be 0 to 99 knots.'), findsOneWidget);
  });

  for (final density in UiDensity.values) {
    for (final linux in [false, true]) {
      testWidgets(
        'simulator_boxes_fit_${density.name}${linux ? '_linux' : ''}',
        (tester) async {
          if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
          api.setSimulator(
            const SimConfigDto(
              start: LatLonDto(lat: 1, lon: 2),
              sogKn: 7.5,
              cogDeg: 250,
            ),
          );
          await pumpSettings(tester, page: 'gps', density: density);
          final min = density == UiDensity.comfortable ? 48.0 : 40.0;
          for (final k in ['simSpeedField', 'simCourseField']) {
            final r = tester.getRect(find.byKey(Key(k)));
            expect(r.height, greaterThanOrEqualTo(min), reason: k);
          }
          expect(tester.takeException(), isNull);
        },
      );
    }
  }

  const batteryLine =
      'To keep tracks going with the screen off, turn off battery '
      'optimisation for Dhruva in Android settings.';
  final testFix = PositionFixDto(
    pos: const LatLonDto(lat: 11, lon: 71),
    timeMs: 0,
    source: FixSourceDto.device,
  );

  for (final linux in [false, true]) {
    for (final d in UiDensity.values) {
      testWidgets('shows_measured_fix_interval_${d.name}_$linux', (
        tester,
      ) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        api.fixInterval = null;
        await pumpSettings(tester, page: 'gps', density: d);
        expect(find.text('No fixes yet'), findsOneWidget);
        api.fixInterval = 1.0;
        api.emitFix(testFix);
        await tester.pump(const Duration(milliseconds: 100));
        expect(find.text('A fix every 1.0 s'), findsOneWidget);
        expect(find.text('No fixes yet'), findsNothing);
      });

      testWidgets('shows_fix_interval_at_start_${d.name}_$linux', (
        tester,
      ) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        api.fixInterval = 5.0;
        await pumpSettings(tester, page: 'gps', density: d);
        expect(find.text('A fix every 5.0 s'), findsOneWidget);
      });
    }
  }

  testWidgets('fix_interval_night_has_no_white', (tester) async {
    api.fixInterval = 1.0;
    await pumpSettings(tester, page: 'gps', theme: ColourModeDto.night);
    expect(find.text('A fix every 1.0 s'), findsOneWidget);
    expect(find.text(batteryLine), findsOneWidget);
    const white = Color(0xFFFFFFFF);
    final page = find.byKey(const Key('gpsSettingsPage'));
    for (final t in tester.widgetList<RichText>(
      find.descendant(of: page, matching: find.byType(RichText)),
    )) {
      expect(t.text.style?.color, isNot(white), reason: '${t.text}');
    }
  });

  testWidgets('shows_battery_line_on_android_only', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.android;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    await pumpSettings(tester, page: 'gps');
    expect(find.text(batteryLine), findsOneWidget);
  });

  testWidgets('no_battery_line_on_linux', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    await pumpSettings(tester, page: 'gps');
    expect(find.text(batteryLine), findsNothing);
  });

  testWidgets('gps_page_night_has_no_white', (tester) async {
    api.setSimulator(
      const SimConfigDto(
        start: LatLonDto(lat: 1, lon: 2),
        sogKn: 7.5,
        cogDeg: 250,
      ),
    );
    await pumpSettings(tester, page: 'gps', theme: ColourModeDto.night);
    const white = Color(0xFFFFFFFF);
    final page = find.byKey(const Key('gpsSettingsPage'));
    for (final t in tester.widgetList<RichText>(
      find.descendant(of: page, matching: find.byType(RichText)),
    )) {
      expect(t.text.style?.color, isNot(white), reason: '${t.text}');
    }
  });

  testWidgets('simulator_while_armed_confirms_first', (tester) async {
    await pumpSettings(tester, page: 'gps');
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

  testWidgets('settings_has_no_colour_mode', (tester) async {
    await pumpSettings(tester, page: null);
    expect(find.text('Colour mode'), findsNothing);
    expect(find.byKey(const Key('mode_night')), findsNothing);
  });

  testWidgets('about_has_version_licence_and_not_for_navigation', (
    tester,
  ) async {
    await pumpSettings(tester, page: 'about');
    expect(find.text('Dhruva: Marine Navigator'), findsOneWidget);
    expect(find.text('Version 1.2.3'), findsOneWidget);
    expect(
      find.text('Open source, under the GNU GPL v3 or later.'),
      findsOneWidget,
    );
    expect(find.text('Not for primary navigation'), findsOneWidget);
    expect(find.byKey(const Key('aboutSection')), findsOneWidget);
    expect(find.text('About'), findsOneWidget, reason: 'one title only');
    expect(find.textContaining('Free software'), findsNothing);
    expect(
      find.textContaining(RegExp(r'\bfree\b', caseSensitive: false)),
      findsNothing,
    );
  });

  for (final density in UiDensity.values) {
    for (final linux in [false, true]) {
      testWidgets('about_night_no_white_${density.name}_$linux', (
        tester,
      ) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        await pumpSettings(
          tester,
          page: 'about',
          theme: ColourModeDto.night,
          density: density,
        );
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        expect(find.text('Not for primary navigation'), findsOneWidget);
        for (final t in tester.widgetList<RichText>(find.byType(RichText))) {
          final c = t.text.style?.color;
          if (c == null) continue;
          expect(c.g * 255 <= c.r * 255 * 0.2 + 1, isTrue, reason: '$c');
          expect(c.b * 255 <= c.r * 255 * 0.2 + 1, isTrue, reason: '$c');
        }
      });
    }
  }

  testWidgets('about_credits_default_without_packs', (tester) async {
    await pumpSettings(tester, page: 'about');
    expect(find.byKey(const Key('aboutCredits')), findsOneWidget);
    expect(find.text(defaultMapCredit), findsOneWidget);
  });

  testWidgets('about_credits_list_installed_packs_once', (tester) async {
    InstalledPackDto pack(String folder, String? credit) => InstalledPackDto(
      folder: folder,
      sourceId: 's',
      packId: folder,
      attribution: credit,
      licence: 'CC BY-SA',
    );
    api.installed = [
      pack('/p/a', '© Pack A'),
      pack('/p/b', '© Pack A'),
      pack('/p/c', '© Pack C'),
      pack('/p/d', null),
    ];
    await pumpSettings(tester, page: 'about');
    expect(find.text('© Pack A'), findsOneWidget);
    expect(find.text('© Pack C'), findsOneWidget);
    expect(find.text(defaultMapCredit), findsNothing);
  });

  testWidgets('about_credits_fall_back_when_packs_fail', (tester) async {
    api.downloadErrors['installedPacks'] = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'no',
    );
    await pumpSettings(tester, page: 'about');
    expect(find.text(defaultMapCredit), findsOneWidget);
  });

  testWidgets('duplicate_folder_is_not_added_or_rescanned', (tester) async {
    api.dirs = ['/a'];
    platform.picked = '/a';
    await pumpSettings(tester);
    await tapAddFolder(tester);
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
    await pumpSettings(tester, page: 'gps');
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
}
