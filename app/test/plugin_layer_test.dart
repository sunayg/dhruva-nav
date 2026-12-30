// SPDX-License-Identifier: GPL-3.0-or-later

// The plugin chart layer and its rows under Layers: order in the tree, tiles
// asked per layer, "busy" retried and never kept as empty, colour mode and
// the foreground told to the engine.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/overlays.dart';
import 'package:dhruva/map/vector/vector_layer.dart';
import 'package:dhruva/plugins/field_layer.dart';
import 'package:dhruva/plugins/plugin_layer.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugin_ui_support.dart';

PluginLayerInfoDto layerInfo({
  String layer = 'ring',
  String name = 'Range rings',
  bool on = true,
  double opacity = 1,
  bool stopped = false,
  bool timed = false,
  int timeState = 0,
}) => PluginLayerInfoDto(
  plugin: ringsId,
  layer: layer,
  name: name,
  on_: on,
  opacity: opacity,
  stopped: stopped,
  timed: timed,
  timeState: timeState,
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
    PluginLayers.now = DateTime.now;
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

  testWidgets('forecast layers lie under the plugin layers', (tester) async {
    // Plugin layers are marks and routes: they stay above the weather, as
    // the headless renderer paints them.
    await pumpApp(tester);
    final widgets = tester
        .widgetList(find.byWidgetPredicate((_) => true))
        .toList(growable: false);
    int at(bool Function(Widget) f) => widgets.indexWhere(f);
    final vector = at((w) => w is VectorChartLayer);
    final fields = at((w) => w is FieldLayers);
    final plugin = at((w) => w is PluginLayers);
    expect(fields, greaterThan(vector));
    expect(plugin, greaterThan(fields));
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
    // The colour mode is chosen in the menu.
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('colourChoice_night')));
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

  group('time-based layers', () {
    const ring = (ringsId, 'ring');
    // Three features: over, holding the time now, and not yet.
    const over = FakeTimedFeature('over', 0, 9999);
    const current = FakeTimedFeature('current', 10000, 20000);
    const coming = FakeTimedFeature('coming', 20001, 30000);

    Future<void> pumpVariant(WidgetTester tester, Variant v) async {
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
      await tester.pump(const Duration(milliseconds: 100));
    }

    eachVariant('a timed layer draws only the features that hold now', (
      tester,
      v,
    ) async {
      api.pluginNowMs = 15000;
      api.pluginTimed[ring] = [over, current, coming];
      // The wall clock of the app is half way into a minute.
      PluginLayers.now = () => DateTime.fromMillisecondsSinceEpoch(30000);
      await pumpVariant(tester, v);
      // The same widget path as a plain layer: tiles of this layer, and the
      // engine draws only what holds now.
      expect(api.pluginTileRequests, isNotEmpty);
      expect(api.pluginTileShown, isNotEmpty);
      for (final shown in api.pluginTileShown) {
        expect(shown.$2, ['current']);
      }
      expect(
        find.descendant(
          of: find.byType(PluginLayers),
          matching: find.byType(VectorChartLayer),
        ),
        findsOneWidget,
      );
      // The minute turns and the engine's now has moved: the layer is read
      // again, and its tiles are asked again for what holds now.
      api.pluginNowMs = 25000;
      final before = api.pluginTileShown.length;
      await tester.pump(const Duration(seconds: 31));
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 100));
      final later = api.pluginTileShown.skip(before).toList();
      expect(later, isNotEmpty);
      for (final shown in later) {
        expect(shown.$2, ['coming']);
      }
    });

    eachVariant('a minute that changes nothing asks for no new tiles', (
      tester,
      v,
    ) async {
      api.pluginNowMs = 15000;
      api.pluginTimed[ring] = [over, current, coming];
      PluginLayers.now = () => DateTime.fromMillisecondsSinceEpoch(30000);
      await pumpVariant(tester, v);
      final tiles = api.pluginTileRequests.length;
      final reads = api.pluginLayersCalls;
      // Another minute, still between the same edges.
      api.pluginNowMs = 16000;
      await tester.pump(const Duration(seconds: 31));
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.pluginLayersCalls, greaterThan(reads), reason: 'it looked');
      expect(api.pluginTileRequests.length, tiles, reason: 'nothing changed');
    });

    testWidgets('a plain layer starts no minute timer', (tester) async {
      await pumpApp(tester);
      final reads = api.pluginLayersCalls;
      for (var i = 0; i < 3; i++) {
        await tester.pump(const Duration(minutes: 1));
      }
      expect(api.pluginLayersCalls, reads, reason: 'nothing is read again');
    });

    testWidgets('a failed read does not stop the minute timer', (tester) async {
      api.pluginNowMs = 15000;
      api.pluginTimed[ring] = [over, current, coming];
      PluginLayers.now = () => DateTime.fromMillisecondsSinceEpoch(30000);
      await pumpApp(tester);
      var reads = api.pluginLayersCalls;
      // The minute turns and the read fails: the layer stays as it was.
      api.pluginLayersError = StateError('the engine is busy');
      await tester.pump(const Duration(seconds: 31));
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.pluginLayersCalls, greaterThan(reads), reason: 'it tried');
      // The next minute it tries again, and the layer follows the time.
      api.pluginLayersError = null;
      api.pluginNowMs = 25000;
      reads = api.pluginLayersCalls;
      final before = api.pluginTileShown.length;
      await tester.pump(const Duration(minutes: 1));
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.pluginLayersCalls, greaterThan(reads), reason: 'timer kept');
      final later = api.pluginTileShown.skip(before).toList();
      expect(later, isNotEmpty);
      for (final shown in later) {
        expect(shown.$2, ['coming']);
      }
    });

    testWidgets('the minute timer stops with the last timed layer on', (
      tester,
    ) async {
      api.pluginNowMs = 15000;
      api.pluginTimed[ring] = [over, current, coming];
      PluginLayers.now = () => DateTime.fromMillisecondsSinceEpoch(30000);
      await pumpApp(tester);
      var reads = api.pluginLayersCalls;
      await tester.pump(const Duration(seconds: 31));
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.pluginLayersCalls, greaterThan(reads), reason: 'it ticks');
      // The person switches the layer off: the next read finds none that is
      // on, and the timer is let go.
      api.pluginLayerList = [layerInfo(on: false)];
      await tester.pump(const Duration(minutes: 1));
      await tester.pump(const Duration(milliseconds: 100));
      reads = api.pluginLayersCalls;
      for (var i = 0; i < 3; i++) {
        await tester.pump(const Duration(minutes: 1));
      }
      expect(api.pluginLayersCalls, reads);
    });
  });

  group('Layers rows', () {
    Future<void> openSheet(WidgetTester tester) async {
      await tester.tap(find.byKey(const Key('groupButton')));
      await tester.pumpAndSettle();
    }

    Future<void> openMore(WidgetTester tester) async {
      await tester.tap(find.byKey(const Key('pluginLayersMore')));
      await tester.pumpAndSettle();
    }

    eachVariant(
      'a plugin layer row sits under Layers, toggles and shows opacity',
      (tester, v) async {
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
        await openMore(tester);
        final row = find.byKey(const Key('pluginLayer_${ringsId}_ring'));
        expect(row, findsOneWidget);
        expect(find.text('Range rings'), findsWidgets);
        // The row sits under Layers, with tides, above the last row; there
        // is no heading of its own.
        final rowTop = tester.getTopLeft(row).dy;
        expect(rowTop, greaterThan(tester.getTopLeft(find.text('Layers')).dy));
        expect(
          rowTop,
          lessThan(
            tester.getTopLeft(find.byKey(const Key('chartSettingsRow'))).dy,
          ),
        );
        expect(find.text('Overlays'), findsNothing);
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
      },
    );

    testWidgets('stopped layer row says (stopped)', (tester) async {
      api.pluginLayerList = [layerInfo(stopped: true)];
      await pumpApp(tester);
      await openSheet(tester);
      // The plugin and its layer share a name here. Closed, the plugin's
      // own switch says it.
      final stopped = find.text('Range rings (stopped)');
      expect(stopped, findsOneWidget);
      await openMore(tester);
      expect(
        find.descendant(
          of: find.byKey(const Key('pluginLayerRow_${ringsId}_ring')),
          matching: stopped,
        ),
        findsOneWidget,
      );
      expect(stopped, findsNWidgets(2));
    });
  });
}
