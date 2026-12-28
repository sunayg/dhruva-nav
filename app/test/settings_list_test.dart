// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/settings_screen.dart';
import 'package:dhruva/settings/settings_summary.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'helpers/open_settings_row.dart';

void main() {
  test('chartsSummary', () {
    expect(chartsSummary(folders: 3, groups: 2), '3 folders · 2 groups');
    expect(chartsSummary(folders: 1, groups: 1), '1 folder · 1 group');
    expect(chartsSummary(folders: 0, groups: 0), 'No folders');
    expect(chartsSummary(folders: 2, groups: 0), '2 folders');
  });

  test('gpsSummary', () {
    expect(gpsSummary(simulating: true, boatGps: true), 'Simulator on');
    expect(gpsSummary(simulating: false, boatGps: true), 'Boat GPS');
    expect(gpsSummary(simulating: false, boatGps: false), 'Device GPS');
  });

  test('displaySummary', () {
    expect(
      displaySummary(
        density: UiDensity.compact,
        bearings: BearingMode.trueOnly,
      ),
      'Compact · True bearings',
    );
    expect(
      displaySummary(
        density: UiDensity.comfortable,
        bearings: BearingMode.magnetic,
      ),
      'Comfortable · Magnetic bearings',
    );
    expect(
      displaySummary(density: UiDensity.compact, bearings: BearingMode.both),
      'Compact · True and magnetic',
    );
  });

  test('tidesSummary', () {
    expect(tidesSummary(files: 2, feet: false), '2 tide files · metres');
    expect(tidesSummary(files: 1, feet: true), '1 tide file · feet');
    expect(tidesSummary(files: 0, feet: false), 'No tide files · metres');
  });

  late FakeEngineApi api;
  late AnchorWatch watch;

  setUp(() {
    api = FakeEngineApi();
    watch = AnchorWatch(
      api: api,
      hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
    )..start();
  });
  tearDown(() {
    watch.dispose();
    api.close();
  });

  Future<void> pumpList(
    WidgetTester tester, {
    ColourModeDto mode = ColourModeDto.day,
    UiDensity density = UiDensity.comfortable,
    Size view = const Size(800, 1200),
  }) async {
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: SettingsScreen(
          api: api,
          watch: watch,
          mode: ValueNotifier(mode),
          size: ValueNotifier(
            density == UiDensity.compact ? UiSize.compact : UiSize.comfortable,
          ),
          onSizeChanged: (_) {},
          mapCentre: () => const LatLng(10.5, 70.25),
          platform: FakeSettingsPlatform(),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  const rows = ['charts', 'gps', 'display', 'tides', 'plugins', 'about'];
  const titles = ['Charts', 'GPS', 'Display', 'Tides', 'Plugins', 'About'];

  testWidgets('settings_list_has_six_rows', (tester) async {
    await pumpList(tester);
    final tops = <double>[];
    for (var i = 0; i < rows.length; i++) {
      final row = find.byKey(Key('settingsRow_${rows[i]}'));
      expect(row, findsOneWidget, reason: rows[i]);
      expect(
        find.descendant(of: row, matching: find.text(titles[i])),
        findsOneWidget,
      );
      tops.add(tester.getTopLeft(row).dy);
    }
    expect(tops, [...tops]..sort());
    expect(find.text('Settings'), findsOneWidget);
    // Nothing of the old long page is left on the list.
    expect(find.byKey(const Key('chartGroupsButton')), findsNothing);
    expect(find.byKey(const Key('simulatorSwitch')), findsNothing);
  });

  testWidgets('each_row_opens_its_page', (tester) async {
    await pumpList(tester);
    for (final row in rows) {
      await openSettingsRow(tester, row);
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      expect(find.byKey(Key('settingsRow_$row')), findsOneWidget);
    }
  });

  testWidgets('charts_line_counts_library_sets_as_folders', (tester) async {
    api.dirs = [];
    api.sets = [
      LibrarySetDto(path: '/lib/one', name: 'one', bytes: BigInt.from(10)),
    ];
    await pumpList(tester);
    await tester.pump(const Duration(milliseconds: 100));
    final line = tester.widget<Text>(
      find.byKey(const Key('settingsRowLine_charts')),
    );
    expect(line.data, '1 folder');
  });

  testWidgets('rows_show_a_grey_line_of_what_is_set', (tester) async {
    api.dirs = ['/a', '/b'];
    api.boat = true;
    await pumpList(tester, density: UiDensity.compact);
    String line(String row) =>
        tester.widget<Text>(find.byKey(Key('settingsRowLine_$row'))).data!;
    expect(line('charts'), startsWith('2 folders'));
    expect(line('gps'), 'Boat GPS');
    expect(line('display'), 'Compact · True bearings');
    expect(line('tides'), contains('metres'));
    expect(line('plugins'), 'No plugins');
    expect(line('about'), startsWith('Version'));
  });

  for (final density in UiDensity.values) {
    for (final linux in [false, true]) {
      testWidgets(
        'rows_are_at_least_the_tap_floor_${density.name}${linux ? '_linux' : ''}',
        (tester) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            addTearDown(() => debugDefaultTargetPlatformOverride = null);
          }
          await pumpList(tester, density: density);
          final floor = density == UiDensity.comfortable ? 48.0 : 40.0;
          for (final row in rows) {
            final size = tester.getSize(find.byKey(Key('settingsRow_$row')));
            expect(size.height, greaterThanOrEqualTo(floor), reason: row);
            expect(size.width, greaterThanOrEqualTo(floor), reason: row);
          }
        },
      );
    }

    testWidgets('night_list_has_no_white_${density.name}', (tester) async {
      const white = Color(0xFFFFFFFF);
      await pumpList(tester, mode: ColourModeDto.night, density: density);
      final page = find.byType(Scaffold).last;
      for (final t in tester.widgetList<RichText>(
        find.descendant(of: page, matching: find.byType(RichText)),
      )) {
        expect(t.text.style?.color, isNot(white), reason: '${t.text}');
      }
      for (final e
          in find
              .descendant(of: page, matching: find.byType(Icon))
              .evaluate()) {
        final icon = e.widget as Icon;
        expect(icon.color ?? IconTheme.of(e).color, isNot(white));
      }
      expect(tester.widget<Scaffold>(page).backgroundColor, isNot(white));
    });
  }
}
