// SPDX-License-Identifier: GPL-3.0-or-later

// The panel over the chart with safety strips up, in both UI sizes: beside
// the chart the strips are above what is left of it, and upright the handle
// can be dragged to every height.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/layout/chart_panel.dart';
import 'package:dhruva/layout/chart_panel_size.dart';
import 'package:dhruva/layout/places.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/widgets/instrument_strip.dart';
import 'package:dhruva/widgets/simulator_banner.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';
import 'plugin_ui_support.dart' show installInto, offerOf;
import 'plugins/weather_support.dart' as w;
import 'sheet_fixes_test.dart' show loadRoboto;

const _plugin = 'org.example.rings';

final _panel = find.byKey(const Key('chartPanel'));
final _handle = find.byKey(const Key('chartPanelHandle'));
final _gps = find.byKey(const Key('gpsOffBanner'));
final _mobStrip = find.byKey(const Key('mobStrip'));
final _banner = find.byType(SimulatorBanner);
final _bar = find.byKey(const Key('timeBar'));
final _close = find.byKey(const Key('pluginPanelClose'));
final _map = find.byType(FlutterMap);

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
  String? text,
  List<UiHintDto> hints = const [],
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  text: text,
  facts: const [],
  columns: const [],
  rows: const [],
  options: const [],
  cells: const [],
  hints: hints,
  pickRows: const [],
);

/// A long list and a pinned button.
final _answer = _node(
  'root',
  UiKindDto.column,
  children: [
    for (var i = 0; i < 30; i++) _node('l$i', UiKindDto.text, text: 'Line $i'),
    _node(
      'go',
      UiKindDto.button,
      label: 'Follow',
      hints: const [UiHintDto(name: 'pin', value: 'bottom')],
    ),
  ],
);

/// A man overboard, silenced, the target's position old.
MobStateDto _mob(int elapsedS) => MobStateDto(
  active: true,
  marks: const [
    MobMarkDto(
      id: 'a',
      number: 1,
      pressedAtMs: 1,
      pos: LatLonDto(lat: 18.92, lon: 72.83),
      placedByHand: false,
      movedByHand: false,
      simulated: false,
    ),
  ],
  targetId: 'a',
  guidance: const MobGuidanceDto(
    distanceNm: 0.3,
    bearingDeg: 200,
    bearingMagDeg: 204,
    boat: LatLonDto(lat: 18.93, lon: 72.83),
  ),
  causes: const [MobCauseDto(kind: MobCauseKind.press, acknowledged: true)],
  sounding: false,
  elapsedS: elapsedS,
  tickSeq: elapsedS,
  restored: false,
  simulatorNote: false,
);

void main() {
  late FakeEngineApi api;
  late MapController map;
  late ValueNotifier<GpsOff?> gps;
  var ticks = 0;

  setUpAll(loadRoboto);
  setUp(() {
    api = FakeEngineApi();
    map = MapController();
    gps = ValueNotifier(null);
  });
  tearDown(() {
    map.dispose();
    gps.dispose();
    api.close();
  });

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  ChartPanelController panel(WidgetTester tester) =>
      tester.widget<ChartPanelHost>(find.byType(ChartPanelHost)).controller;

  Future<void> start(
    WidgetTester tester,
    UiSize size, {
    required Size view,
    double scale = 1,
    bool forecast = false,
    bool hintSeen = true,
    EdgeInsets safe = const EdgeInsets.only(top: 24, bottom: 24),
  }) async {
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    tester.view.padding = FakeViewPadding(
      left: safe.left,
      top: safe.top,
      right: safe.right,
      bottom: safe.bottom,
    );
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = scale;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await installInto(api, offerOf());
    api.pluginPanelList = [
      const PluginPanelInfoDto(
        menu: true,
        plugin: _plugin,
        panel: 'main',
        title: 'Rings panel',
      ),
    ];
    api.panels[(_plugin, 'main')] = _answer;
    if (forecast) {
      api.pluginNowMs = w.nowMs;
      api.fieldLayerList = [w.windLayer()];
    }
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        mapController: map,
        initialChartView: testView,
        initialSize: size,
        initialHoldHintSeen: hintSeen,
        gpsOff: gps,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
      ),
    );
    await settle(tester);
  }

  Future<void> openPlugin(WidgetTester tester) async {
    final row = find.byKey(const Key('menuExtra_$_plugin/main'));
    await tester.tap(find.byKey(const Key('menuButton')).hitTestable());
    await settle(tester);
    await tester.ensureVisible(row);
    await settle(tester);
    await tester.tap(row);
    await settle(tester);
    expect(_panel, findsOneWidget);
  }

  Future<void> mobStrip(WidgetTester tester) async {
    api.emitMob(_mob(60 + ticks++));
    await settle(tester);
    final chart = find.byKey(const Key('mobChartButton'));
    if (chart.evaluate().isNotEmpty) {
      await tester.tap(chart);
      await settle(tester);
    }
    expect(_mobStrip, findsOneWidget);
  }

  for (final size in [UiSize.comfortable, UiSize.compact]) {
    final n = size.name;

    for (final strip in ['none', 'gps', 'simulator', 'mob_and_gps']) {
      for (final forecast in [false, true]) {
        testWidgets('dragged_to_full_${strip}_${forecast}_$n', (tester) async {
          if (strip == 'simulator') api.simulating.value = true;
          await start(
            tester,
            size,
            view: const Size(411, 914),
            forecast: forecast,
          );
          if (strip.contains('gps')) gps.value = GpsOff.locationOff;
          if (strip.contains('mob')) await mobStrip(tester);
          await settle(tester);
          await openPlugin(tester);
          for (final ms in [150, 400, 1200]) {
            for (final from in [PanelHeight.half, PanelHeight.full]) {
              panel(tester).height = from;
              await settle(tester);
              final at = tester.getCenter(_handle);
              // Nowhere to go from there: that would be a tap.
              if (at.dy < 30 + 2 * kTouchSlop) continue;
              final g = await tester.startGesture(at);
              // As a finger: every 10 ms, up to the status bar.
              final steps = ms ~/ 10;
              for (var i = 1; i <= steps; i++) {
                await tester.pump(const Duration(milliseconds: 10));
                await g.moveTo(
                  Offset(at.dx, at.dy + (30 - at.dy) * i / steps),
                  timeStamp: Duration(milliseconds: 10 * i),
                );
                if (i % 5 == 0) {
                  // What the strips show changes under the finger.
                  if (strip.contains('mob')) api.emitMob(_mob(60 + ticks++));
                  if (strip == 'simulator') {
                    api.emitFix(
                      const PositionFixDto(
                        pos: LatLonDto(lat: 18.92, lon: 72.83),
                        timeMs: 0,
                        source: FixSourceDto.simulator,
                      ),
                    );
                  }
                }
              }
              await g.up(timeStamp: Duration(milliseconds: ms + 5));
              await settle(tester);
              expect(
                panel(tester).height,
                PanelHeight.full,
                reason: '$ms ms from $from',
              );
            }
          }
          expect(tester.takeException(), isNull);
        });
      }
    }

    for (final (view, scale) in [
      (const Size(914, 411), 1.0),
      (const Size(731, 411), 1.0),
      (const Size(640, 360), 1.0),
      (const Size(914, 411), 2.0),
      (const Size(731, 411), 2.0),
      (const Size(640, 360), 2.0),
    ]) {
      for (final strip in ['gps', 'simulator', 'mob', 'mob_and_gps']) {
        testWidgets('chart_beside_${strip}_${view.width.toInt()}_${scale}_$n', (
          tester,
        ) async {
          // With no panel a small page has no room for the time bar, under
          // two strips or at large text: not what is looked at here.
          final forecast = view.width > 640
              ? strip != 'mob_and_gps' && strip != 'mob' || scale == 1
              : scale == 1 && strip != 'mob_and_gps';
          if (strip == 'simulator') api.simulating.value = true;
          await start(
            tester,
            size,
            view: view,
            scale: scale,
            forecast: forecast,
            safe: const EdgeInsets.only(left: 24, top: 24, bottom: 24),
          );
          await openPlugin(tester);
          final alone = tester.getRect(_panel);
          final state = tester.state(_map);
          // They come up while the panel is open.
          if (strip == 'mob_and_gps') gps.value = GpsOff.locationOff;
          if (strip.contains('mob')) {
            await mobStrip(tester);
            // The man overboard closed it. Opened again upright, then turned.
            tester.view.physicalSize = const Size(411, 914);
            await settle(tester);
            await openPlugin(tester);
            tester.view.physicalSize = view;
            await settle(tester);
          } else if (strip == 'gps') {
            gps.value = GpsOff.locationOff;
          }
          await settle(tester);
          expect(tester.takeException(), isNull);

          final zoom = map.camera.zoom;
          final box = tester.getRect(_panel);
          expect(box.right, view.width);
          expect(box.top, 0);
          expect(box.bottom, view.height);
          expect(box.width, lessThanOrEqualTo(alone.width + 0.5));
          final shown = [
            if (strip.contains('mob')) _mobStrip,
            if (strip.contains('gps')) _gps,
            if (strip == 'simulator') _banner,
          ];
          var foot = 0.0;
          for (final f in shown) {
            expect(f, findsOneWidget);
            final at = tester.getRect(f);
            expect(at.right, lessThanOrEqualTo(box.left + 0.5));
            expect(at.left, lessThan(30));
            foot = at.bottom;
          }
          final strips = tester.getRect(find.byKey(const Key('topStrips')));
          final chart = tester.getRect(_map);
          expect(chart.top, moreOrLessEquals(strips.bottom, epsilon: 0.5));
          expect(strips.right, lessThanOrEqualTo(box.left + 0.5));
          debugPrint(
            'CHART $strip $view $scale $n: '
            '${chart.height.toStringAsFixed(0)} x '
            '${box.left.toStringAsFixed(0)}, strips '
            '${strips.height.toStringAsFixed(0)} of '
            '${foot.toStringAsFixed(0)}, bar '
            '${_bar.hitTestable().evaluate().length}',
          );
          if (scale == 1) {
            expect(
              chart.height,
              greaterThanOrEqualTo(view.height > 400 ? 96 : 60),
            );
            if (view.height > 400) {
              expect(foot, lessThanOrEqualTo(strips.bottom + 0.5));
            }
          }
          // What is over the chart keeps clear of the panel.
          final figures = tester.getRect(find.byType(InstrumentStrip));
          expect(figures.right, lessThanOrEqualTo(box.left + 0.5));
          if (_bar.evaluate().isNotEmpty) {
            expect(
              tester.getRect(_bar).right,
              lessThanOrEqualTo(box.left + 0.5),
            );
            expect(
              tester.getRect(_bar).top,
              greaterThanOrEqualTo(chart.bottom - 0.5),
            );
          }
          for (final key in ['menuButton', 'centreButton', 'groupButton']) {
            for (final e in find.byKey(Key(key)).hitTestable().evaluate()) {
              final b = e.renderObject! as RenderBox;
              final r = b.localToGlobal(Offset.zero) & b.size;
              expect(r.right, lessThanOrEqualTo(box.left));
              expect(r.top, greaterThanOrEqualTo(strips.bottom - 0.5));
            }
          }
          // Each strip can be brought into view, whole.
          for (final f in shown) {
            await tester.ensureVisible(f);
            await settle(tester);
            final at = tester.getRect(f);
            expect(
              at.top,
              greaterThanOrEqualTo(strips.top - 0.5),
              reason: '$at in $strips',
            );
          }
          expect(
            find.descendant(
              of: _panel,
              matching: find.byKey(const Key('mobButton')).hitTestable(),
            ),
            findsOneWidget,
          );
          // Low and up again: the same place, and never over a strip.
          panel(tester).height = PanelHeight.low;
          await settle(tester);
          expect(
            tester.getRect(_panel).left,
            greaterThanOrEqualTo(strips.right - 0.5),
          );
          panel(tester).height = PanelHeight.half;
          await settle(tester);
          expect(tester.getRect(_panel), box);

          // The strips go: the panel stays as it was alone.
          expect(tester.takeException(), isNull);
          expect(tester.state(_map), same(state));
          expect(map.camera.zoom, zoom);
          await tester.tap(_close);
          await settle(tester);
          expect(_panel, findsNothing);
          if (strip.contains('mob')) {
            expect(tester.getRect(_mobStrip).height, greaterThan(40));
            expect(tester.getRect(_map).left, greaterThan(200));
          }
          expect(find.byKey(const Key('topStrips')), findsNothing);
          if (forecast) expect(_bar.hitTestable(), findsOneWidget);
          expect(tester.takeException(), isNull);
        });
      }
    }

    testWidgets('strips_come_and_go_and_it_turns_$n', (tester) async {
      await start(tester, size, view: const Size(731, 411));
      await openPlugin(tester);
      final body = find.text('Line 3');
      final page = tester.element(body);
      final centre = map.camera.center;
      final alone = tester.getRect(_panel);
      void kept(String when) {
        expect(tester.element(body), same(page), reason: when);
        expect(tester.takeException(), isNull, reason: when);
        expect(
          (map.camera.center.latitude - centre.latitude).abs(),
          lessThan(1e-6),
          reason: when,
        );
      }

      gps.value = GpsOff.locationOff;
      await settle(tester);
      expect(tester.getRect(_panel).left, alone.left);
      kept('a strip came');
      tester.view.physicalSize = const Size(411, 731);
      await settle(tester);
      expect(
        tester.getRect(_panel).top,
        greaterThanOrEqualTo(tester.getRect(_gps).bottom - 0.5),
      );
      kept('upright');
      tester.view.physicalSize = const Size(731, 411);
      await settle(tester);
      expect(tester.getRect(_panel).left, alone.left);
      kept('on its side');
      gps.value = null;
      await settle(tester);
      expect(tester.getRect(_panel), alone);
      kept('the strip went');
    });

    testWidgets('mob_strip_is_never_under_a_dialog_$n', (tester) async {
      await start(tester, size, view: const Size(731, 411));
      gps.value = GpsOff.locationOff;
      await mobStrip(tester);
      await openPlugin(tester);
      final page = tester.element(find.text('Line 3'));
      final navigator = tester.state<NavigatorState>(
        find.byType(Navigator).first,
      );
      unawaited(
        showDialog<void>(
          context: navigator.context,
          builder: (_) => const AlertDialog(content: Text('Sure?')),
        ),
      );
      await settle(tester);
      expect(_mobStrip.hitTestable(), findsOneWidget);
      expect(
        tester.getRect(find.text('Sure?')).left,
        greaterThanOrEqualTo(tester.getRect(_mobStrip).right),
      );
      navigator.pop();
      await settle(tester);
      expect(_mobStrip.hitTestable(), findsOneWidget);
      expect(tester.getRect(_mobStrip).left, lessThan(1));
      expect(tester.getRect(_panel).top, 0);
      expect(tester.element(find.text('Line 3')), same(page));
      expect(tester.takeException(), isNull);
    });

    testWidgets('a_sheet_and_a_message_are_clear_of_the_strips_$n', (
      tester,
    ) async {
      await start(tester, size, view: const Size(914, 411), hintSeen: false);
      api.objectsAtResult = const ObjectsAtDto(
        objects: [],
        depthMinM: 12,
        depthMaxM: 12,
      );
      gps.value = GpsOff.locationOff;
      await openPlugin(tester);
      final box = tester.getRect(_panel);
      // The first tap on the chart says "Hold for more".
      final chart = tester.getRect(_map);
      await tester.tapAt(chart.topLeft + const Offset(150, 20));
      await settle(tester);
      final words = find.text('Hold for more');
      expect(words, findsWidgets);
      expect(tester.getRect(words.last).right, lessThan(box.left));
      expect(tester.getRect(words.last).top, greaterThan(chart.top - 0.5));
      await mobStrip(tester);
      await openPlugin(tester);
      await tester.tap(find.byKey(const Key('menuButton')).hitTestable());
      await settle(tester);
      final sheet = tester.getRect(find.byKey(const Key('sheetBesideStrips')));
      for (final f in [_mobStrip, _gps]) {
        expect(f, findsOneWidget);
        expect(tester.getRect(f).right, lessThanOrEqualTo(sheet.left + 0.5));
      }
      expect(_mobStrip.hitTestable(), findsOneWidget);
      expect(sheet.width, greaterThan(300));
      expect(tester.takeException(), isNull);
    });

    testWidgets('a_long_mark_name_has_two_lines_on_its_side_$n', (
      tester,
    ) async {
      await start(tester, size, view: const Size(914, 411));
      final at = map.camera.center;
      api.waypoints.add(
        WaypointDto(
          id: 'm1',
          name: 'Anchorage off Rose Island',
          pos: LatLonDto(lat: at.latitude, lon: at.longitude),
        ),
      );
      api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
      await settle(tester);
      await tester.tap(
        find.descendant(
          of: find.byKey(const Key('mark_m1')),
          matching: find.byType(Icon),
        ),
      );
      await settle(tester);
      final words = tester.renderObject<RenderParagraph>(
        find.descendant(
          of: find.byKey(const Key('sheetTitle')),
          matching: find.byType(RichText),
        ),
      );
      expect(words.didExceedMaxLines, isFalse);
      expect(tester.takeException(), isNull);
    });
  }
}
