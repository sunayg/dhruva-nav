// SPDX-License-Identifier: GPL-3.0-or-later

// The Settings list and each page on a phone on its side, with the safety
// strips in columns beside the chart: the page's last item can be reached
// and pressed, and the strips and the one MOB button are not covered.

import 'dart:async';
import 'dart:typed_data';

import 'package:dhruva/mob/mob_button.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/chart_import_controller.dart';
import 'package:dhruva/settings/chart_import_platform.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/widgets/simulator_banner.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_chart_import_platform.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_gpx_files.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'fakes/test_view.dart';
import 'helpers/open_settings_row.dart';
import 'helpers/strips_beside.dart';

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> up(
    WidgetTester tester,
    Size view, {
    bool linux = false,
    FakeSettingsPlatform? platform,
    ChartImportController? chartImport,
  }) async {
    if (linux) {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
    }
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await stripsBesideUp(
      tester,
      api,
      monitorLost: false,
      pump: () async {
        await tester.pumpWidget(
          DhruvaApp(
            initialChartView: testView,
            api: api,
            gpxFiles: FakeGpxFiles(),
            alarmService: FakeAlarmService(),
            alarmPlayer: FakeAlarmPlayer(),
            initialSize: UiSize.comfortable,
            settingsPlatform: platform,
            chartImport: chartImport,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
      },
    );
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.text('Settings'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
  }

  /// Scroll the page to its end; its last text is whole in view and
  /// pressable, the strips and the one MOB button are not covered.
  Future<void> check(WidgetTester tester, Size view, String what) async {
    expect(tester.takeException(), isNull, reason: what);
    final page = find.byType(Scaffold).last;
    final scroll = find.descendant(of: page, matching: find.byType(Scrollable));
    final pos = tester.state<ScrollableState>(scroll.first).position;
    // A list learns its length as it builds: jump until it stops growing.
    for (var i = 0; i < 6; i++) {
      pos.jumpTo(pos.maxScrollExtent);
      await tester.pump();
    }
    expect(pos.extentAfter, 0, reason: '$what: the end is reached');
    final last = find
        .descendant(of: scroll.first, matching: find.byType(Text))
        .evaluate()
        .last;
    final r = tester.getRect(find.byElementPredicate((e) => e == last));
    final port = tester.getRect(scroll.first);
    expect(r.bottom, lessThanOrEqualTo(port.bottom + 0.5), reason: what);
    expect(r.top, greaterThanOrEqualTo(port.top - 0.5), reason: what);
    expect(r.bottom, lessThanOrEqualTo(view.height + 0.01), reason: what);
    // "Hit-testable" below proves a tap reaches the page's own viewport: the
    // strips, banner and buttons are beside it, not over it.
    // A press on the last item reaches this page's own scroll area: no
    // strip, banner or button is over it. (A label inside a text field is
    // not itself pressable, so the scroll area is what is looked for.)
    final viewport = tester.renderObject(scroll.first);
    final hit = tester.hitTestOnBinding(r.center);
    expect(
      hit.path.any((h) => identical(h.target, viewport)),
      isTrue,
      reason: '$what: the last item is covered',
    );
    // The strips are still there, whole, and the one MOB button works.
    expect(find.byKey(const Key('mobStrip')).hitTestable(), findsOneWidget);
    // The anchor strip belongs to the chart screen, which Settings covers:
    // it is not hit-testable here, so only the global MOB strip is checked.
    expect(find.byType(SimulatorBanner).hitTestable(), findsWidgets);
    expect(
      tester.getRect(find.byKey(const Key('mobStrip'))).right,
      lessThanOrEqualTo(tester.getRect(page).left + tester.getRect(page).width),
    );
    expect(find.byKey(const Key('mobButton')).hitTestable(), findsOneWidget);
    final mob = tester.getRect(find.byKey(const Key('mobButton')));
    expect(mob.left, greaterThanOrEqualTo(0));
    expect(mob.right, lessThanOrEqualTo(view.width + 0.01));
    expect(mob.top, greaterThanOrEqualTo(0));
    expect(mob.bottom, lessThanOrEqualTo(view.height + 0.01));
  }

  for (final linux in [false, true]) {
    for (final view in const [Size(640, 360), Size(900, 360)]) {
      final at =
          '${view.width.toInt()}x${view.height.toInt()}'
          '${linux ? '_linux' : ''}';
      testWidgets('settings_list_reaches_its_end_$at', (tester) async {
        await up(tester, view, linux: linux);
        await check(tester, view, 'list');
      });

      testWidgets('chart_settings_reaches_its_end_$at', (tester) async {
        await up(tester, view, linux: linux);
        final row = find.byKey(const Key('settingsRow_chartLook'));
        await tester.ensureVisible(row);
        await tester.pumpAndSettle();
        await tester.tap(row);
        await tester.pumpAndSettle();
        final panel = find.byKey(const Key('chartLookPanel'));
        expect(panel, findsOneWidget);
        expect(tester.takeException(), isNull);
        final end = find.text('As you zoom in.');
        await tester.scrollUntilVisible(
          end,
          100,
          scrollable: find
              .descendant(of: panel, matching: find.byType(Scrollable))
              .first,
        );
        await tester.pumpAndSettle();
        expect(end.hitTestable(), findsOneWidget);
        expect(tester.takeException(), isNull);
        // Behind the sheet, but not under it.
        expect(
          tester.getRect(find.byType(SimulatorBanner).first).bottom,
          lessThanOrEqualTo(tester.getRect(panel).top),
        );
        expect(find.byType(MobButton).hitTestable(), findsOneWidget);
      });

      testWidgets('settings_gps_page_with_simulator_reaches_its_end_$at', (
        tester,
      ) async {
        await up(tester, view, linux: linux);
        await openSettingsRow(tester, 'gps');
        final sw = find.byKey(const Key('simulatorSwitch'));
        await tester.scrollUntilVisible(
          sw,
          100,
          scrollable: find
              .descendant(
                of: find.byType(Scaffold).last,
                matching: find.byType(Scrollable),
              )
              .first,
        );
        if (!tester.widget<Switch>(sw).value) {
          await tester.tap(sw);
          await tester.pumpAndSettle();
        }
        expect(find.byKey(const Key('simSpeedField')), findsOneWidget);
        await check(tester, view, 'gps with simulator');
      });

      testWidgets('settings_display_page_with_variation_reaches_its_end_$at', (
        tester,
      ) async {
        await up(tester, view, linux: linux);
        await openSettingsRow(tester, 'display');
        final page = find
            .descendant(
              of: find.byType(Scaffold).last,
              matching: find.byType(Scrollable),
            )
            .first;
        final magnetic = find.byKey(const Key('bearings_magnetic'));
        await tester.scrollUntilVisible(magnetic, 100, scrollable: page);
        await tester.ensureVisible(magnetic);
        await tester.pumpAndSettle();
        await tester.tap(magnetic);
        await tester.pumpAndSettle();
        final manual = find.byKey(const Key('variation_manual'));
        // The list learns its length as it builds: jump until it stops.
        final pos = tester.state<ScrollableState>(page).position;
        for (var i = 0; i < 6; i++) {
          pos.jumpTo(pos.maxScrollExtent);
          await tester.pump();
        }
        await tester.ensureVisible(manual);
        await tester.pumpAndSettle();
        await tester.tap(manual);
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('manualVarField')), findsOneWidget);
        await check(tester, view, 'display with variation');
      });

      testWidgets('settings_tides_page_with_files_reaches_its_end_$at', (
        tester,
      ) async {
        api.tideSourceList = [
          TideSourceDto(
            key: 'builtin:xtide',
            name: 'XTide',
            builtin: true,
            enabled: true,
            loading: false,
            stations: 3000,
            warnings: const [],
          ),
          for (final n in ['a.tcd', 'b.tcd'])
            TideSourceDto(
              key: '/t/$n',
              name: n,
              builtin: false,
              enabled: true,
              loading: false,
              stations: 12,
              warnings: const [],
            ),
        ];
        await up(tester, view, linux: linux);
        await openSettingsRow(tester, 'tides');
        // Below "Tides on the chart" the files may start under the fold.
        await tester.scrollUntilVisible(
          find.byKey(const Key('tideMenu_/t/b.tcd')),
          100,
          scrollable: find
              .descendant(
                of: find.byType(Scaffold).last,
                matching: find.byType(Scrollable),
              )
              .first,
        );
        await check(tester, view, 'tides with files');
      });

      testWidgets(
        'settings_charts_page_with_many_folders_reaches_its_end_$at',
        (tester) async {
          api.dirs = ['/c/a', '/c/b', '/c/c'];
          api.sets = [
            LibrarySetDto(path: '/l/one', name: 'one', bytes: BigInt.from(8)),
            LibrarySetDto(
              path: '/l/two',
              name: 'two',
              bytes: BigInt.from(8),
              source: 'download:noaa/two',
            ),
          ];
          await up(tester, view, linux: linux);
          await openSettingsRow(tester, 'charts');
          await check(tester, view, 'charts with folders and sets');
        },
      );

      testWidgets('settings_charts_page_on_android_reaches_its_end_$at', (
        tester,
      ) async {
        final importPlatform = FakeChartImportPlatform()
          ..listing = const [
            PickedFile(
              relPath: 'a.kap',
              docUri: 'doc://a',
              size: 1,
              modifiedMs: 1,
            ),
          ];
        final controller = ChartImportController(
          api: api,
          platform: importPlatform,
        );
        addTearDown(controller.dispose);
        api.sets = [
          LibrarySetDto(path: '/l/one', name: 'one', bytes: BigInt.from(8)),
          LibrarySetDto(
            path: '/l/two',
            name: 'two',
            bytes: BigInt.from(8),
            source: 'download:noaa/two',
          ),
        ];
        api.nextPlan = ImportPlanDto(
          id: 'imp1',
          dest: '/data/Charts/Maps',
          files: const [
            SourceEntryDto(
              relPath: 'a.kap',
              size: 1,
              modifiedMs: 1,
              docUri: 'doc://x',
            ),
          ],
          sources: Uint32List.fromList([0]),
          skipped: 0,
          bytes: BigInt.from(1400000000),
          totalBytes: BigInt.from(1400000000),
          doneFiles: 0,
          freeBytes: BigInt.from(5000000000),
          needsBytes: BigInt.zero,
          fits: true,
          update: false,
        );
        // An import running, so its progress line shows too.
        await controller.prepare(const ImportFolder());
        unawaited(controller.begin());
        await up(
          tester,
          view,
          linux: linux,
          platform: FakeSettingsPlatform()..isAndroid = true,
          chartImport: controller,
        );
        await openSettingsRow(tester, 'charts');
        expect(find.byKey(const Key('importProgressLine')), findsOneWidget);
        // Every part of the page is there (the list builds as it scrolls).
        final scrollable = find
            .descendant(
              of: find.byType(Scaffold).last,
              matching: find.byType(Scrollable),
            )
            .first;
        for (final k in ['addFilesButton', 'setRow0']) {
          await tester.scrollUntilVisible(
            find.byKey(Key(k)),
            100,
            scrollable: scrollable,
          );
          expect(find.byKey(Key(k)), findsOneWidget, reason: k);
        }
        await check(tester, view, 'android charts');
      });

      for (final row in settingsPageKeys.keys) {
        testWidgets('settings_${row}_page_reaches_its_end_$at', (tester) async {
          await up(tester, view, linux: linux);
          await openSettingsRow(tester, row);
          await check(tester, view, row);
        });
      }
    }
  }
}
