// SPDX-License-Identifier: GPL-3.0-or-later

// Messages are one slim line with the button beside the words. On a phone
// they stop short of the map buttons; on a laptop they are only as wide as
// their words, up to a limit. They sit above what lies along the chart's
// foot and never over a safety strip. Both sizes, Linux density too.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';
import 'plugins/weather_support.dart' show stepsFrom;

const _credit = '© OpenStreetMap contributors, © OpenSeaMap';
const _sat = ChartFolderDto(path: '/c/sat', name: 'Satellite');

void main() {
  late FakeEngineApi api;

  setUp(() {
    api = FakeEngineApi();
    api.groups.add(
      const ChartGroupDto(
        id: 'g1',
        name: 'West coast',
        elements: [GroupElementDto(path: '/c/sat', excluded: [])],
      ),
    );
    api.chartList = const [
      ChartInfoDto(
        path: '/c/sat/a.kap',
        name: 'a',
        kind: ChartKindDto.bsb,
        south: 18,
        west: 72,
        north: 20,
        east: 74,
        scale: 50000,
      ),
    ];
  });
  tearDown(() {
    debugDefaultTargetPlatformOverride = null;
    api.close();
  });

  /// A plugin's button and time bar, and a chart credit: everything that can
  /// lie along the chart's foot.
  void crowd() {
    api.installed = [
      const InstalledPackDto(
        folder: '/c/sat',
        sourceId: 'osm-kap',
        packId: 'p',
        attribution: _credit,
        licence: 'CC BY-SA 2.0',
      ),
    ];
    api.chartButtonList = const [
      ChartButtonDto(
        plugin: 'org.example.harbours',
        id: 'b',
        label: [UiCellDto(kind: UiCellKind.text, text: 'Wind', fieldIds: [])],
        level: PluginLevelDto.info,
        outsideOnly: false,
      ),
    ];
    api.fieldLayerList = [
      FieldLayerDto(
        id: 'f',
        plugin: 'org.example.harbours',
        quantity: FieldQuantityDto.wind,
        source: 'Made up',
        runMs: api.pluginNowMs,
        validTimes: stepsFrom(api.pluginNowMs, 24),
        on_: true,
        look: FieldLookDto.barbs,
        looks: const [FieldLookDto.barbs],
        wash: false,
        marks: true,
        inRangeAtChartTime: true,
        stopped: false,
        generation: 1,
      ),
    ];
  }

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(milliseconds: 200));
    }
  }

  Future<void> start(
    WidgetTester tester,
    UiSize size,
    Size view, {
    ColourModeDto mode = ColourModeDto.day,
    ValueListenable<GpsOff?>? gpsOff,
  }) async {
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        initialSize: size,
        initialMode: mode,
        gpsOff: gpsOff,
      ),
    );
    await settle(tester);
  }

  /// Add mark, from the menu of a place: a message with Undo.
  Future<void> dropMark(WidgetTester tester) async {
    final map = tester.widget<FlutterMap>(find.byType(FlutterMap));
    map.options.onLongPress!(
      TapPosition(Offset.zero, Offset.zero),
      const LatLng(18.92, 72.83),
    );
    await settle(tester);
    await tester.tap(find.byKey(const Key('placeAddMark')));
    await settle(tester);
  }

  final bar = find
      .descendant(of: find.byType(SnackBar), matching: find.byType(Material))
      .first;
  final action = find.byKey(const Key('messageAction'));
  final words = find.textContaining('dropped');

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      for (final (name, view) in [
        ('phone', const Size(412, 915)),
        ('laptop', const Size(1366, 768)),
      ]) {
        final where = '${name}_${ui.name}_${linux ? 'linux' : 'default'}';

        testWidgets('one_slim_line_with_undo_beside_$where', (tester) async {
          if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          crowd();
          await start(tester, ui, view);
          await dropMark(tester);
          final sizes = DhruvaSizes.of(tester.element(action));
          final line = tester.getRect(bar);
          final button = tester.getRect(action);
          expect(button.height, greaterThanOrEqualTo(sizes.button));
          expect(button.height, greaterThanOrEqualTo(sizes.tapFloor));
          // As low as the button, or two lines of words on a narrow phone.
          expect(line.height, closeTo(sizes.button, 16));
          expect(
            tester.getCenter(words).dy,
            closeTo(button.center.dy, 2),
            reason: 'the button is beside the words',
          );
          expect(
            button.left,
            greaterThanOrEqualTo(tester.getRect(words).right),
          );

          // Clear of everything that was on the chart.
          for (final key in [
            'menuButton',
            'centreButton',
            'groupButton',
            'mobButton',
            'timeBar',
            'chartButton_org.example.harbours_b',
          ]) {
            final other = find.byKey(Key(key));
            if (name == 'laptop' &&
                const [
                  'menuButton',
                  'centreButton',
                  'groupButton',
                  'mobButton',
                ].contains(key)) {
              continue; // In the sidebar, outside the chart.
            }
            expect(other, findsOneWidget, reason: key);
            expect(
              line.overlaps(tester.getRect(other)),
              isFalse,
              reason: '$key ${tester.getRect(other)} under $line',
            );
          }
          if (name == 'phone') {
            expect(find.text(_credit), findsOneWidget);
            expect(line.overlaps(tester.getRect(find.text(_credit))), isFalse);
          } else {
            final map = tester.getRect(find.byType(FlutterMap));
            expect(line.left, closeTo(map.left + sizes.gap, 1));
            expect(line.width, lessThanOrEqualTo(sizes.messageMaxWidth));
            expect(line.width, lessThan(400), reason: 'only as wide as needed');
          }
          expect(tester.takeException(), isNull);
          debugDefaultTargetPlatformOverride = null;
        });
      }

      final where = '${ui.name}_${linux ? 'linux' : 'default'}';
      testWidgets('message_without_button_is_as_slim_$where', (tester) async {
        if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        await start(tester, ui, const Size(412, 915));
        await tester.sendKeyEvent(LogicalKeyboardKey.digit1);
        await settle(tester);
        final text = find.text('Group: West coast');
        final sizes = DhruvaSizes.of(tester.element(text));
        expect(action, findsNothing);
        expect(tester.getRect(bar).height, closeTo(sizes.button, 1));
        expect(tester.getCenter(text).dy, closeTo(tester.getCenter(bar).dy, 1));
        expect(tester.takeException(), isNull);
        debugDefaultTargetPlatformOverride = null;
      });

      testWidgets('a_long_message_wraps_up_to_the_limit_$where', (
        tester,
      ) async {
        if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        api.groups[0] = ChartGroupDto(
          id: 'g1',
          name: 'A very long name for a group of charts ' * 3,
          elements: const [GroupElementDto(path: '/c/sat', excluded: [])],
        );
        await start(tester, ui, const Size(1366, 768));
        await tester.sendKeyEvent(LogicalKeyboardKey.digit1);
        await settle(tester);
        final text = find.textContaining('Group: ');
        final sizes = DhruvaSizes.of(tester.element(text));
        expect(tester.getRect(bar).width, sizes.messageMaxWidth);
        expect(tester.widget<Text>(text).overflow, isNull);
        expect(tester.widget<Text>(text).maxLines, isNull);
        expect(tester.takeException(), isNull);
        debugDefaultTargetPlatformOverride = null;
      });

      testWidgets('huge_text_on_a_narrow_phone_$where', (tester) async {
        if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        tester.platformDispatcher.textScaleFactorTestValue = 2;
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        api.coverage = coverageOf(
          ViewCoverageKind.off,
          offFolders: const [_sat],
        );
        await start(tester, ui, const Size(320, 700));
        tester.takeException(); // Only the message is looked at here.
        await tester.sendKeyEvent(LogicalKeyboardKey.digit1);
        await settle(tester);
        expect(tester.takeException(), isNull);
        final text = find.textContaining('switched off');
        expect(text, findsOneWidget);
        final line = tester.getRect(bar);
        final button = tester.getRect(action);
        expect(line.top, greaterThanOrEqualTo(0));
        expect(line.bottom, lessThanOrEqualTo(700));
        expect(line.right, lessThanOrEqualTo(320));
        expect(button.bottom, lessThanOrEqualTo(line.bottom + 0.1));
        expect(button.right, lessThanOrEqualTo(line.right + 0.1));
        // No room beside it: the button is under the words.
        expect(button.top, greaterThan(line.top + 8));
        for (final key in ['menuButton', 'centreButton', 'mobButton']) {
          expect(
            line.overlaps(tester.getRect(find.byKey(Key(key)))),
            isFalse,
            reason: key,
          );
        }
        debugDefaultTargetPlatformOverride = null;
      });

      for (final view in const [Size(412, 915), Size(700, 360)]) {
        testWidgets('safety_strip_stays_in_view_${view.width.toInt()}_$where', (
          tester,
        ) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          crowd();
          await start(
            tester,
            ui,
            view,
            gpsOff: ValueNotifier(GpsOff.locationOff),
          );
          await dropMark(tester);
          final strip = find.byKey(const Key('gpsOffBanner'));
          expect(strip, findsOneWidget);
          expect(tester.getRect(bar).overlaps(tester.getRect(strip)), isFalse);
          expect(tester.getRect(bar).top, greaterThanOrEqualTo(0));
          expect(action.hitTestable(), findsOneWidget);
          expect(tester.takeException(), isNull);
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }
  }
}
