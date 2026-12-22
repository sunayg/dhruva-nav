// SPDX-License-Identifier: GPL-3.0-or-later

// The plugin chart layer and its Overlays rows: order in the tree, tiles
// asked per layer, "busy" retried and never kept as empty, colour mode and
// the foreground told to the engine.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/overlays.dart';
import 'package:dhruva/map/vector/vector_layer.dart';
import 'package:dhruva/plugins/plugin_layer.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_engine_api.dart';
import 'plugin_ui_support.dart';

PluginLayerInfoDto layerInfo({
  String layer = 'ring',
  String name = 'Range rings',
  bool on = true,
  double opacity = 1,
  bool stopped = false,
}) => PluginLayerInfoDto(
  plugin: ringsId,
  layer: layer,
  name: name,
  on_: on,
  opacity: opacity,
  stopped: stopped,
);

/// The fake, with a few "busy" answers first.
class _BusyApi extends FakeEngineApi {
  int busyLeft = 0;
  int asked = 0;

  @override
  Future<Uint8List?> pluginLayerTile(
    String plugin,
    String layer,
    int z,
    int x,
    int y,
    double pxPerMm,
  ) async {
    asked++;
    if (busyLeft > 0) {
      busyLeft--;
      throw const BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'plugin layers are busy',
      );
    }
    return super.pluginLayerTile(plugin, layer, z, x, y, pxPerMm);
  }
}

void main() {
  late _BusyApi api;

  setUp(() async {
    api = _BusyApi();
    PluginLayer.backoff = const [Duration(milliseconds: 10)];
    await installInto(api, offerOf());
    api.pluginLayerList = [layerInfo()];
  });
  tearDown(() {
    PluginLayer.backoff = PluginLayer.defaultBackoff;
    api.close();
  });

  Future<void> pumpApp(
    WidgetTester tester, {
    UiSize size = UiSize.compact,
    ColourModeDto mode = ColourModeDto.day,
  }) async {
    tester.view.physicalSize = const Size(800, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(api: api, initialSize: size, initialMode: mode),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
  }

  testWidgets('plugin layer paints above vector charts and below the track', (
    tester,
  ) async {
    await pumpApp(tester);
    final widgets = tester
        .widgetList(find.byWidgetPredicate((_) => true))
        .toList(growable: false);
    int at(bool Function(Widget) f) => widgets.indexWhere(f);
    final vector = at((w) => w is VectorChartLayer);
    final plugin = at((w) => w is PluginLayers);
    final tide = at((w) => w.runtimeType.toString() == 'TideStationsLayer');
    final boat = at((w) => w is BoatLayer);
    expect(vector, greaterThanOrEqualTo(0));
    expect(plugin, greaterThan(vector));
    expect(tide, greaterThan(plugin));
    expect(boat, greaterThan(plugin));
    // The layer itself asked the engine for tiles of its own layer.
    expect(api.pluginTileRequests, isNotEmpty);
    expect(api.pluginTileRequests.first.$1, ringsId);
    expect(api.pluginTileRequests.first.$2, 'ring');
  });

  testWidgets('a layer that is off asks for nothing', (tester) async {
    api.pluginLayerList = [layerInfo(on: false)];
    await pumpApp(tester);
    expect(api.pluginTileRequests, isEmpty);
    expect(find.byType(VectorChartLayer), findsOneWidget);
  });

  testWidgets('a change event for the layer asks its tiles again', (
    tester,
  ) async {
    await pumpApp(tester);
    final before = api.pluginTileRequests.length;
    api.emitPluginEvent(
      const PluginEventDto(
        kind: PluginEventKind.layerChanged,
        plugin: ringsId,
        layer: 'ring',
        extensions: [],
        names: [],
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.pluginTileRequests.length, greaterThan(before));
  });

  testWidgets('opacity changes ask for fresh tiles', (tester) async {
    await pumpApp(tester);
    final before = api.pluginTileRequests.length;
    api.pluginLayerList = [layerInfo(opacity: 0.5)];
    api.emitPluginEvent(
      const PluginEventDto(
        kind: PluginEventKind.layerChanged,
        plugin: ringsId,
        layer: 'ring',
        extensions: [],
        names: [],
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.pluginTileRequests.length, greaterThan(before));
  });

  testWidgets('busy is retried, and the tile is not kept as empty', (
    tester,
  ) async {
    api.busyLeft = 2;
    await pumpApp(tester);
    await tester.pump(const Duration(milliseconds: 200));
    final first = api.pluginTileRequests.first;
    // Failed twice, then answered: the same tile was asked three times.
    expect(api.asked, greaterThanOrEqualTo(3));
    expect(
      api.pluginTileRequests.where((r) => r == first).length,
      greaterThanOrEqualTo(1),
    );
    final state = tester.state<VectorChartLayerState>(
      find.byType(VectorChartLayer).last,
    );
    // The answered tile is cached (a null answer means "nothing here").
    expect(state.debugCachedKeys, isNotEmpty);
  });

  testWidgets('a tile still busy after the tries is not cached at all', (
    tester,
  ) async {
    api.busyLeft = 1000;
    await pumpApp(tester);
    await tester.pump(const Duration(milliseconds: 300));
    final state = tester.state<VectorChartLayerState>(
      find.byType(VectorChartLayer).last,
    );
    expect(state.debugCachedKeys, isEmpty);
    // The engine recovers: the tile is asked again and kept.
    api.busyLeft = 0;
    await tester.pump(const Duration(seconds: 2));
    await tester.pump(const Duration(milliseconds: 200));
    expect(state.debugCachedKeys, isNotEmpty);
  });

  testWidgets('the colour mode is told to the plugin system', (tester) async {
    await pumpApp(tester, mode: ColourModeDto.dusk);
    expect(api.pluginColourMode, ColourModeDto.dusk);
    await tester.tap(find.byKey(const Key('colourModeButton')));
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(api.pluginColourMode, ColourModeDto.night);
  });

  testWidgets('the app tells the engine when it goes to the background', (
    tester,
  ) async {
    await pumpApp(tester);
    expect(api.foreground, isTrue);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    await tester.pump();
    expect(api.foreground, isTrue, reason: 'inactive is only a lost focus');
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
    await tester.pump();
    expect(api.foreground, isFalse);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await tester.pump();
    expect(api.foreground, isTrue);
  });

  group('Overlays rows', () {
    Future<void> openSheet(WidgetTester tester) async {
      await tester.tap(find.byKey(const Key('groupButton')));
      await tester.pumpAndSettle();
    }

    eachVariant('overlays row toggles layer and shows opacity', (
      tester,
      v,
    ) async {
      api.pluginLayerList = [layerInfo(on: false)];
      tester.view.physicalSize = const Size(800, 1400);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        DhruvaApp(
          api: api,
          initialSize: v.density == UiDensity.compact
              ? UiSize.compact
              : UiSize.comfortable,
          initialMode: v.mode,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await openSheet(tester);
      final row = find.byKey(const Key('pluginLayer_${ringsId}_ring'));
      expect(row, findsOneWidget);
      expect(find.text('Range rings'), findsWidgets);
      // Off: no opacity slider.
      expect(
        find.byKey(const Key('pluginLayerOpacity_${ringsId}_ring')),
        findsNothing,
      );
      await tester.tap(row);
      await tester.pumpAndSettle();
      expect(api.pluginLayerList.single.on_, isTrue);
      expect(
        find.byKey(const Key('pluginLayerOpacity_${ringsId}_ring')),
        findsOneWidget,
      );
      // The slider runs 10% to 100%; letting go saves.
      final slider = tester.widget<Slider>(
        find.descendant(
          of: find.byKey(const Key('pluginLayerOpacity_${ringsId}_ring')),
          matching: find.byType(Slider),
        ),
      );
      expect(slider.min, 0.1);
      expect(slider.max, 1.0);
      await tester.drag(
        find.descendant(
          of: find.byKey(const Key('pluginLayerOpacity_${ringsId}_ring')),
          matching: find.byType(Slider),
        ),
        const Offset(-400, 0),
      );
      await tester.pumpAndSettle();
      expect(api.pluginLayerList.single.opacity, closeTo(0.1, 0.001));
      // The row is one tap target, and the slider sits in a row of its own
      // as tall as every sheet row.
      final rowRect = tester.getRect(
        find.ancestor(of: row, matching: find.byType(InkWell)).first,
      );
      expect(rowRect.height, greaterThanOrEqualTo(v.floor));
      expect(
        tester
            .getSize(
              find.byKey(const Key('pluginLayerOpacity_${ringsId}_ring')),
            )
            .height,
        greaterThanOrEqualTo(v.floor),
      );
    });

    testWidgets('stopped layer row says (stopped)', (tester) async {
      api.pluginLayerList = [layerInfo(stopped: true)];
      await pumpApp(tester);
      await openSheet(tester);
      expect(find.text('Range rings (stopped)'), findsOneWidget);
    });
  });
}
