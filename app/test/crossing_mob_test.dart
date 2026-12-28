// SPDX-License-Identifier: GPL-3.0-or-later

// Part 3 (#116), whole-branch review C1 and I2: when the window crosses the
// wide/narrow cut-off with a page, a sheet or a dialog open, there is exactly
// one hit-testable MOB button in every frame, and no dialog is left hidden.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/cm93_offset_sheet.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';

final _mob = find.byKey(const Key('mobButton'));

const _wide = Size(1280, 800);
const _narrow = Size(700, 900);

Future<void> settleSome(WidgetTester tester) async {
  await tester.pump();
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

/// Pumps frame by frame; every frame has exactly one MOB to press.
Future<void> expectOneMobEveryFrame(
  WidgetTester tester, {
  int frames = 45,
}) async {
  for (var i = 0; i < frames; i++) {
    await tester.pump(const Duration(milliseconds: 16));
    expect(tester.takeException(), isNull, reason: 'frame $i');
    expect(_mob.hitTestable(), findsOneWidget, reason: 'frame $i');
  }
}

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      final where = '${ui.name}${linux ? '_linux' : ''}';

      Future<void> pump(WidgetTester tester, Size size) async {
        tester.view.devicePixelRatio = 1;
        tester.view.physicalSize = size;
        addTearDown(tester.view.reset);
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        await tester.pumpWidget(
          DhruvaApp(api: api, initialSize: ui, initialChartView: testView),
        );
        await tester.pump(const Duration(milliseconds: 100));
      }

      Future<void> tapKey(WidgetTester tester, String key) async {
        final f = find.byKey(Key(key));
        await tester.ensureVisible(f);
        await settleSome(tester);
        await tester.tap(f);
        await settleSome(tester);
      }

      /// Opens [place] from the menu: in the sidebar when wide, a page when
      /// narrow. `settingsCharts` is Settings › Charts.
      Future<void> open(WidgetTester tester, bool wide, String place) async {
        if (!wide) {
          await tester.tap(find.byKey(const Key('menuButton')));
          await settleSome(tester);
        }
        await tapKey(
          tester,
          'menuPlace_${place == 'routes' ? 'routes' : 'settings'}',
        );
        if (place == 'settingsCharts') {
          await tapKey(tester, 'settingsRow_charts');
        }
      }

      const cm93Area = Cm93AreaDto(
        key: 'set|D 1',
        label: 'D 1',
        scale: 100000,
        year: 2015,
        eastM: 0,
        northM: 0,
        wgsEastM: 0,
        wgsNorthM: 0,
      );

      Future<void> openCm93(WidgetTester tester) async {
        final ctx = tester.element(find.byType(FlutterMap));
        unawaited(
          showCm93OffsetSheet(
            ctx,
            api,
            cm93Area,
            ValueNotifier<List<LatLng>?>(null),
          ),
        );
        await settleSome(tester);
        expect(find.byKey(const ValueKey('cm93Sheet')), findsOneWidget);
      }

      for (final place in ['routes', 'settingsCharts', 'cm93']) {
        for (final toNarrow in [true, false]) {
          final dir = toNarrow ? 'wide_to_narrow' : 'narrow_to_wide';
          testWidgets('one_mob_every_frame_${dir}_with_${place}_$where', (
            tester,
          ) async {
            await pump(tester, toNarrow ? _wide : _narrow);
            if (place == 'cm93') {
              await openCm93(tester);
            } else {
              await open(tester, toNarrow, place);
            }
            expect(_mob.hitTestable(), findsOneWidget);
            tester.view.physicalSize = toNarrow ? _narrow : _wide;
            await expectOneMobEveryFrame(tester);
            expect(_mob.hitTestable(), findsOneWidget);
            if (place == 'routes') {
              expect(find.byKey(const Key('newRouteButton')), findsOneWidget);
            } else if (place == 'settingsCharts') {
              expect(find.byKey(const Key('getChartsButton')), findsWidgets);
            }
          });
        }
      }

      testWidgets('dialog_open_at_a_crossing_does_not_hide_under_the_page_'
          '$where', (tester) async {
        api.routes['r1'] = const RouteDto(
          id: 'r1',
          name: 'Harbour run',
          points: [],
        );
        await pump(tester, _wide);
        await open(tester, true, 'routes');
        await tapKey(tester, 'routeRow_r1');
        await tester.tap(
          find.descendant(
            of: find.byKey(const Key('routeRow_r1')),
            matching: find.byTooltip('More'),
          ),
        );
        await settleSome(tester);
        await tapKey(tester, 'delete_r1');
        expect(find.text('Delete route?'), findsOneWidget);
        expect(_mob.hitTestable(), findsOneWidget);
        tester.view.physicalSize = const Size(800, 1280);
        await expectOneMobEveryFrame(tester);
        // The dialog is gone, not hidden under the page (offstage counted).
        expect(find.text('Delete route?', skipOffstage: false), findsNothing);
        expect(find.byType(AlertDialog, skipOffstage: false), findsNothing);
        expect(find.byKey(const Key('newRouteButton')), findsOneWidget);
        expect(find.byKey(const Key('routeRow_r1')), findsOneWidget);
        // The one MOB works: the nothing over it takes the hold.
        final g = await tester.startGesture(
          tester.getCenter(_mob.hitTestable()),
        );
        await tester.pump(mobHoldDuration);
        await g.up();
        await tester.pump();
        expect(api.mobCalls, ['markMob']);
      });
    }
  }
}
