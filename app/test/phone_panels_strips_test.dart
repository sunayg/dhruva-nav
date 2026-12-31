// SPDX-License-Identifier: GPL-3.0-or-later

// The panel over the chart with safety strips up, in both UI sizes: upright
// the handle can be dragged to every height.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/layout/chart_panel.dart';
import 'package:dhruva/layout/chart_panel_size.dart';
import 'package:dhruva/layout/places.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/gestures.dart';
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
final _mobStrip = find.byKey(const Key('mobStrip'));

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
  }
}
