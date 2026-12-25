// SPDX-License-Identifier: GPL-3.0-or-later

// The Settings list and each page on a phone on its side, with the safety
// strips in columns beside the chart: the page's last item can be reached
// and pressed, and the strips and the one MOB button are not covered.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/widgets/simulator_banner.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_alarm.dart';
import 'fakes/fake_engine_api.dart';
import 'fakes/fake_gpx_files.dart';
import 'fakes/test_view.dart';
import 'helpers/open_settings_row.dart';
import 'helpers/strips_beside.dart';

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> up(WidgetTester tester, Size view, {bool linux = false}) async {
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
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
      },
    );
    await tester.tap(find.byKey(const Key('menuButton')));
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
    // A press on the last item reaches this page's own scroll area: no
    // strip, banner or button is over it. (A label inside a text field is
    // not itself pressable, so the scroll area is what is looked for.)
    final viewport = tester.renderObject(
      find.descendant(of: scroll.first, matching: find.byType(Viewport)),
    );
    final hit = tester.hitTestOnBinding(r.center);
    expect(
      hit.path.any((h) => identical(h.target, viewport)),
      isTrue,
      reason: '$what: the last item is covered',
    );
    // The strips are still there, whole, and the one MOB button works.
    expect(find.byKey(const Key('mobStrip')).hitTestable(), findsOneWidget);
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

      testWidgets('settings_charts_vector_page_reaches_its_end_$at', (
        tester,
      ) async {
        await up(tester, view, linux: linux);
        await openSettingsRow(tester, 'charts');
        final vector = find.byKey(const Key('vectorChartsButton'));
        await tester.scrollUntilVisible(
          vector,
          100,
          scrollable: find
              .descendant(
                of: find.byType(Scaffold).last,
                matching: find.byType(Scrollable),
              )
              .first,
        );
        await tester.pumpAndSettle();
        await tester.tap(vector);
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('vectorChartsPage')), findsOneWidget);
        await check(tester, view, 'vector charts');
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
        expect(find.byKey(const Key('tideMenu_/t/b.tcd')), findsOneWidget);
        await check(tester, view, 'tides with files');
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
