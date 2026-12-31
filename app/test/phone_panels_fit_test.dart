// SPDX-License-Identifier: GPL-3.0-or-later

// A found route (the `fit` hint on a plugin panel's figures) is fitted into
// the part of the chart the panel leaves, once, in both UI sizes.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/chart_panel.dart';
import 'package:dhruva/layout/chart_panel_size.dart';
import 'package:dhruva/layout/places.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';
import 'plugin_ui_support.dart' show installInto, offerOf;
import 'plugins/weather_support.dart' as w;
import 'sheet_fixes_test.dart' show loadRoboto;

const _upright = Size(411, 731);
const _side = Size(731, 411);
const _plugin = 'org.example.rings';

final _panel = find.byKey(const Key('chartPanel'));

const _boat = PositionFixDto(
  pos: LatLonDto(lat: 18.92, lon: 72.83),
  timeMs: 0,
  source: FixSourceDto.device,
);

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
  String? text,
  List<UiHintDto> hints = const [],
  List<UiRowDto> pickRows = const [],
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
  pickRows: pickRows,
);

/// A panel with a button and, after a search, its answer [id].
UiNodeDto _tree([String? id, String look = 'big']) => _node(
  'root',
  UiKindDto.column,
  children: [
    _node('go', UiKindDto.button, label: 'Find'),
    if (id != null)
      _node(
        id,
        UiKindDto.rows,
        hints: [
          UiHintDto(name: 'look', value: look),
          if (look == 'board') const UiHintDto(name: 'columns', value: '3'),
          const UiHintDto(name: 'fit', value: 'route'),
        ],
        pickRows: const [
          UiRowDto(
            id: 'r',
            title: 'Takes',
            detail: [],
            value: UiCellDto(kind: UiCellKind.text, text: '2 h', fieldIds: []),
            level: PluginLevelDto.info,
          ),
        ],
      ),
    for (var i = 0; i < 30; i++) _node('l$i', UiKindDto.text, text: 'Line $i'),
  ],
);

/// A short form: one button, so the panel at half is only as tall as it
/// needs; the answer [id] makes it taller.
UiNodeDto _short([String? id]) {
  final long = _tree(id).children;
  return _node(
    'root',
    UiKindDto.column,
    children: long.take(id == null ? 1 : 12).toList(),
  );
}

const _route = BoundsDto(south: 19.5, west: 73, north: 20.5, east: 74);

PluginEventDto _event(PluginEventKind kind, {String? layer}) => PluginEventDto(
  kind: kind,
  plugin: _plugin,
  panel: 'main',
  layer: layer,
  extensions: const [],
  names: const [],
);

void main() {
  late FakeEngineApi api;
  late MapController map;

  setUpAll(loadRoboto);
  setUp(() {
    api = FakeEngineApi();
    map = MapController();
  });
  tearDown(() {
    map.dispose();
    api.close();
  });

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  /// Past every wait for the layer.
  Future<void> longAfter(WidgetTester tester) async {
    for (var i = 0; i < 50; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Future<void> open(WidgetTester tester) async {
    final row = find.byKey(const Key('menuExtra_$_plugin/main'));
    if (row.hitTestable().evaluate().isEmpty) {
      final menu = find.byKey(const Key('menuButton')).hitTestable();
      if (menu.evaluate().isNotEmpty) {
        await tester.tap(menu);
        await settle(tester);
      }
    }
    await tester.ensureVisible(row);
    await settle(tester);
    await tester.tap(row);
    await settle(tester);
  }

  Future<void> start(
    WidgetTester tester,
    UiSize size, {
    Size view = _upright,
    UiNodeDto? tree,
    bool opened = true,
  }) async {
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await installInto(api, offerOf());
    api.pluginPanelList = const [
      PluginPanelInfoDto(
        menu: true,
        plugin: _plugin,
        panel: 'main',
        title: 'Rings panel',
      ),
    ];
    api.panels[(_plugin, 'main')] = tree ?? _tree();
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        mapController: map,
        initialChartView: testView,
        initialSize: size,
        initialHoldHintSeen: true,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
      ),
    );
    await settle(tester);
    if (opened) await open(tester);
  }

  void layer(BoundsDto? b) {
    if (b == null) {
      api.pluginLayerBoundsMap.remove((_plugin, 'route'));
    } else {
      api.pluginLayerBoundsMap[(_plugin, 'route')] = b;
    }
    api.emitPluginEvent(_event(PluginEventKind.layerChanged, layer: 'route'));
  }

  void panelNow(String? id) {
    api.panels[(_plugin, 'main')] = _tree(id);
    api.emitPluginEvent(_event(PluginEventKind.panelChanged));
  }

  /// The layer is written and then the panel, as a plugin answers.
  Future<void> answer(
    WidgetTester tester,
    String id, [
    BoundsDto b = _route,
  ]) async {
    layer(b);
    panelNow(id);
    await longAfter(tester);
  }

  Future<void> press(WidgetTester tester) async {
    await tester.tap(find.byKey(const Key('panelButton_go')));
    await settle(tester);
  }

  (LatLng, double) view() => (map.camera.center, map.camera.zoom);

  Offset screen(WidgetTester tester, double lat, double lon) =>
      tester.getTopLeft(find.byType(FlutterMap)) +
      map.camera.latLngToScreenOffset(LatLng(lat, lon));

  Rect box(WidgetTester tester, BoundsDto b) => Rect.fromPoints(
    screen(tester, b.north, b.west),
    screen(tester, b.south, b.east),
  );

  /// The chart above the panel at half, and above what rides on it.
  Rect above(WidgetTester tester, {Finder? rider}) {
    final chart = tester.getRect(find.byType(FlutterMap));
    final top = tester.getRect(rider ?? _panel).top;
    return Rect.fromLTRB(chart.left, chart.top, chart.right, top);
  }

  /// [b] fills [free] less the margin, in one direction at least.
  void fills(Rect b, Rect free, double margin) {
    final inner = free.deflate(margin);
    expect(inner.inflate(0.6).contains(b.topLeft), isTrue, reason: '$b $free');
    expect(
      inner.inflate(0.6).contains(b.bottomRight),
      isTrue,
      reason: '$b $free',
    );
    expect(
      (b.width - inner.width).abs() < 2 || (b.height - inner.height).abs() < 2,
      isTrue,
      reason: '$b is not as large as $inner',
    );
  }

  ChartPanelController controller(WidgetTester tester) =>
      tester.widget<ChartPanelHost>(find.byType(ChartPanelHost)).controller;

  for (final size in [UiSize.comfortable, UiSize.compact]) {
    final n = size.name;
    final sizes = DhruvaSizes.forDensity(
      size == UiSize.compact ? UiDensity.compact : UiDensity.comfortable,
    );

    for (final platform in [TargetPlatform.android, TargetPlatform.linux]) {
      testWidgets('fits_once_${platform.name}_$n', (tester) async {
        debugDefaultTargetPlatformOverride = platform;
        try {
          api.fix = _boat;
          await start(tester, size);
          await press(tester);
          await answer(tester, 'a1');
          fills(box(tester, _route), above(tester), sizes.gapLarge);
          // Following is paused: the boat does not take the chart back.
          final fitted = view();
          api.emitFix(_boat);
          await settle(tester);
          expect(view(), fitted);
          // The layer drawn again is not a new answer.
          layer(const BoundsDto(south: 0, west: 0, north: 1, east: 1));
          await longAfter(tester);
          expect(view(), fitted);
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      });
    }

    // The answer grows the panel: the route is fitted above where it ends.
    for (final order in ['tree_first', 'layer_first', 'layer_long_before']) {
      testWidgets('a_short_form_that_grows_${order}_$n', (tester) async {
        await start(tester, size, tree: _short());
        final low = tester.getRect(_panel).top;
        await press(tester);
        void tree() {
          api.panels[(_plugin, 'main')] = _short('a1');
          api.emitPluginEvent(_event(PluginEventKind.panelChanged));
        }

        switch (order) {
          case 'tree_first':
            tree();
            await tester.pump(const Duration(milliseconds: 50));
            layer(_route);
          case 'layer_first':
            layer(_route);
            tree();
          case 'layer_long_before':
            layer(_route);
            await tester.pump(const Duration(milliseconds: 1500));
            tree();
        }
        await longAfter(tester);
        expect(tester.getRect(_panel).top, lessThan(low - 40));
        fills(box(tester, _route), above(tester), sizes.gapLarge);
      });
    }

    testWidgets('centre_pressed_before_the_answer_$n', (tester) async {
      api.fix = _boat;
      await start(tester, size);
      await press(tester);
      // Off, then on again: the chart is on the boat and follows it.
      final centre = find.byKey(const Key('centreButton')).hitTestable();
      await tester.tap(centre);
      await settle(tester);
      await tester.tap(centre);
      await settle(tester);
      final there = view();
      await answer(tester, 'a1');
      expect(view(), there);
      api.emitFix(
        const PositionFixDto(
          pos: LatLonDto(lat: 18.93, lon: 72.84),
          timeMs: 1000,
          source: FixSourceDto.device,
        ),
      );
      await settle(tester);
      expect(view().$1.latitude, closeTo(18.93, 0.02));
    });

    testWidgets('waits_for_the_new_layer_$n', (tester) async {
      await start(tester, size);
      // An old route is on the chart.
      layer(const BoundsDto(south: 0, west: 0, north: 1, east: 1));
      await longAfter(tester);
      await press(tester);
      final before = view();
      panelNow('a1');
      await tester.pump(const Duration(milliseconds: 800));
      expect(view(), before);
      layer(_route);
      await settle(tester);
      fills(box(tester, _route), above(tester), sizes.gapLarge);
    });

    testWidgets('a_held_layer_is_waited_for_$n', (tester) async {
      await start(tester, size);
      await press(tester);
      // The engine holds the second of two quick writes.
      layer(const BoundsDto(south: 0, west: 0, north: 1, east: 1));
      final before = view();
      panelNow('a1');
      await tester.pump(const Duration(milliseconds: 500));
      expect(view(), before);
      layer(_route);
      await settle(tester);
      fills(box(tester, _route), above(tester), sizes.gapLarge);
    });

    // Several routes compared are a board, not figures.
    testWidgets('a_board_of_answers_fits_once_$n', (tester) async {
      await start(tester, size);
      await press(tester);
      layer(_route);
      api.panels[(_plugin, 'main')] = _tree('a1', 'board');
      api.emitPluginEvent(_event(PluginEventKind.panelChanged));
      await longAfter(tester);
      fills(box(tester, _route), above(tester), sizes.gapLarge);
    });

    testWidgets('same_node_id_does_not_$n', (tester) async {
      await start(tester, size);
      await press(tester);
      await answer(tester, 'a1');
      map.move(const LatLng(10, 10), 5);
      await settle(tester);
      final there = view();
      await press(tester);
      await answer(tester, 'a1');
      expect(view(), there);
      // A new one does.
      await press(tester);
      await answer(tester, 'a2');
      fills(box(tester, _route), above(tester), sizes.gapLarge);
    });

    // The list, a route's details, and back to the list.
    testWidgets('back_to_an_answer_before_does_not_$n', (tester) async {
      await start(tester, size);
      await press(tester);
      await answer(tester, 'a1');
      await press(tester);
      await answer(tester, 'a2');
      map.move(const LatLng(10, 10), 5);
      await settle(tester);
      final there = view();
      await press(tester);
      await answer(tester, 'a1');
      expect(view(), there);
    });

    testWidgets('opened_again_with_a_seen_answer_does_not_$n', (tester) async {
      await start(tester, size);
      await press(tester);
      await answer(tester, 'a1');
      await tester.tap(find.byKey(const Key('pluginPanelClose')));
      await settle(tester);
      map.move(const LatLng(10, 10), 5);
      await settle(tester);
      final there = view();
      await open(tester);
      await longAfter(tester);
      expect(view(), there);
    });

    testWidgets('hand_moved_since_the_press_does_not_$n', (tester) async {
      await start(tester, size);
      await press(tester);
      await tester.dragFrom(const Offset(200, 120), const Offset(-60, 0));
      await settle(tester);
      final there = view();
      await answer(tester, 'a1');
      expect(view(), there);
      // Asked again, without touching the chart.
      await press(tester);
      await answer(tester, 'a2');
      fills(box(tester, _route), above(tester), sizes.gapLarge);
    });

    testWidgets('hand_moved_while_waiting_for_the_layer_$n', (tester) async {
      await start(tester, size);
      await press(tester);
      panelNow('a1');
      await tester.pump(const Duration(milliseconds: 300));
      await tester.dragFrom(const Offset(200, 120), const Offset(-60, 0));
      await tester.pump(const Duration(milliseconds: 300));
      final there = view();
      layer(_route);
      await longAfter(tester);
      expect(view(), there);
    });

    for (final how in ['closed', 'alarm', 'mob']) {
      testWidgets('${how}_before_the_layer_does_nothing_$n', (tester) async {
        api.fix = _boat;
        await start(tester, size);
        await press(tester);
        panelNow('a1');
        await tester.pump(const Duration(milliseconds: 300));
        switch (how) {
          case 'closed':
            await tester.tap(find.byKey(const Key('pluginPanelClose')));
          case 'alarm':
            api.emitAnchor(
              const AnchorStateDto(
                kind: AnchorStateKind.dragging,
                isAlarm: true,
                distanceM: 63,
                bearingDeg: 48,
              ),
            );
          case 'mob':
            final g = await tester.startGesture(
              tester.getCenter(
                find.byKey(const Key('mobButton')).hitTestable(),
              ),
            );
            await tester.pump(mobHoldDuration);
            await tester.pump(const Duration(milliseconds: 100));
            await g.up();
        }
        await settle(tester);
        final there = view();
        layer(_route);
        await longAfter(tester);
        expect(view(), there);
      });
    }

    testWidgets('not_on_a_laptop_$n', (tester) async {
      await start(tester, size, view: const Size(1400, 800));
      await press(tester);
      final before = view();
      await answer(tester, 'a1');
      expect(view(), before);
    });

    testWidgets('unknown_layer_does_nothing_$n', (tester) async {
      await start(tester, size);
      await press(tester);
      final before = view();
      panelNow('a1');
      await longAfter(tester);
      expect(view(), before);
      expect(tester.takeException(), isNull);
    });

    for (final h in [PanelHeight.low, PanelHeight.full]) {
      testWidgets('at_${h.name}_it_fits_for_half_$n', (tester) async {
        await start(tester, size);
        await press(tester);
        // An answer before, so the low panel has its line of figures.
        await answer(tester, 'a0');
        final half = above(tester);
        map.move(const LatLng(10, 10), 5);
        await press(tester);
        controller(tester).height = h;
        await settle(tester);
        await answer(tester, 'a1');
        expect(controller(tester).height, h);
        fills(box(tester, _route), half, sizes.gapLarge);
      });
    }

    testWidgets('on_its_side_it_fits_left_of_the_panel_$n', (tester) async {
      await start(tester, size, view: _side);
      await press(tester);
      await answer(tester, 'a1');
      final chart = tester.getRect(find.byType(FlutterMap));
      fills(
        box(tester, _route),
        Rect.fromLTRB(
          chart.left,
          chart.top,
          tester.getRect(_panel).left,
          chart.bottom,
        ),
        sizes.gapLarge,
      );
    });

    testWidgets('clear_of_the_time_bar_on_the_panel_$n', (tester) async {
      api.pluginNowMs = w.nowMs;
      api.fieldLayerList = [w.windLayer()];
      await start(tester, size);
      await press(tester);
      await answer(tester, 'a1');
      final bar = find.byKey(const Key('timeBar'));
      expect(bar, findsOneWidget);
      fills(box(tester, _route), above(tester, rider: bar), sizes.gapLarge);
    });

    testWidgets('across_180_degrees_$n', (tester) async {
      await start(tester, size);
      await press(tester);
      await answer(
        tester,
        'a1',
        const BoundsDto(south: -19, west: 179, north: -17, east: -179),
      );
      final chart = above(tester);
      for (final lon in [179.0, -179.0]) {
        // The copy of the world on screen.
        final at = screen(
          tester,
          -18,
          map.camera.center.longitude > 0
              ? (lon < 0 ? lon + 360 : lon)
              : (lon > 0 ? lon - 360 : lon),
        );
        expect(chart.contains(at), isTrue, reason: '$at $chart');
      }
      // The short way across, not round the world.
      expect(map.camera.zoom, greaterThan(5));
    });

    testWidgets('a_single_point_keeps_the_zoom_$n', (tester) async {
      await start(tester, size);
      await press(tester);
      final zoom = map.camera.zoom;
      const far = BoundsDto(south: 25, west: 80, north: 25, east: 80);
      await answer(tester, 'a1', far);
      expect(map.camera.zoom, zoom);
      expect(above(tester).contains(screen(tester, 25, 80)), isTrue);
      // In view already: nothing moves.
      final there = view();
      await press(tester);
      await answer(tester, 'a2', far);
      expect(view(), there);
    });
  }
}
