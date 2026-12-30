// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_sheet.dart';
import 'package:dhruva/settings/chart_settings_page.dart';
import 'package:dhruva/settings/settings_summary.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';
import 'helpers/set_colour_mode.dart';
import 'plugin_ui_support.dart' show installInto, manifestOf, offerOf, ringsId;
import 'plugins/weather_support.dart' as w;

/// "Charts here" from [base], with what was switched off, as the engine does.
class _Api extends FakeEngineApi {
  List<ChartHereDto> base = [];
  final onCalls = <(String, bool)>[];
  int reads = 0;

  /// When set, [chartsUnder] waits for these, one per call.
  List<Completer<Map<String, String>>>? gates;

  @override
  Future<void> setFolderOn(String folder, bool on) {
    final paths = base.where((c) => c.folder == folder).map((c) => c.info.path);
    on ? switchedOff.removeAll(paths) : switchedOff.addAll(paths);
    return super.setFolderOn(folder, on);
  }

  @override
  Future<void> setChartOn(String path, bool on) {
    onCalls.add((path, on));
    return super.setChartOn(path, on);
  }

  @override
  bool anyChartSwitched() => switchedOff.isNotEmpty;

  @override
  Future<Map<String, String>> chartsUnder(
    double lat,
    double lon,
    double south,
    double west,
    double north,
    double east,
    int z,
  ) {
    final g = gates;
    if (g == null) {
      return super.chartsUnder(lat, lon, south, west, north, east, z);
    }
    g.add(Completer());
    return g.last.future;
  }

  @override
  List<ChartHereDto> chartsHere(
    double lat,
    double lon,
    double south,
    double west,
    double north,
    double east,
    int z,
  ) {
    reads++;
    return [
      for (final c in base)
        ChartHereDto(
          info: c.info,
          state: switchedOff.contains(c.info.path)
              ? ChartHereStateDto.off
              : c.state,
          folder: c.folder,
          folderName: c.folderName,
          onTop: c.onTop,
          place: c.place,
        ),
    ];
  }
}

ChartHereDto here(
  String path, {
  ChartHereStateDto state = ChartHereStateDto.on_,
  ChartKindDto kind = ChartKindDto.bsb,
  int scale = 50000,
  String? name,
  String? place,
}) => ChartHereDto(
  folder: path.substring(0, path.lastIndexOf('/')),
  folderName: path.split('/')[path.split('/').length - 2],
  onTop: false,
  place: place,
  info: ChartInfoDto(
    path: path,
    name: name ?? path.split('/').last,
    kind: kind,
    south: 18,
    west: 72,
    north: 19,
    east: 73,
    scale: scale,
    adjustedAreas: 0,
  ),
  state: state,
);

PluginLayerInfoDto rangeRings({bool stopped = false}) => PluginLayerInfoDto(
  plugin: ringsId,
  layer: 'ring',
  name: 'Range rings',
  on_: true,
  opacity: 1,
  stopped: stopped,
  timed: false,
  timeState: 0,
);

class _MemStore implements TidePrefsStore {
  @override
  Future<void> save(TidePrefs prefs) async {}
}

void main() {
  late _Api api;
  late TidePrefsController prefs;

  setUp(() {
    api = _Api();
    prefs = TidePrefsController(store: _MemStore());
    api.base = [
      here('/c/harbour/a.kap', place: 'Cowes', scale: 8530),
      here('/c/harbour/b.kap', place: 'Ryde'),
      here('/c/sea/s.kap'),
    ];
  });
  tearDown(() => api.close());

  MapCamera cam(double lat) => MapCamera(
    crs: const Epsg3857(),
    center: LatLng(lat, 72.8),
    zoom: 10,
    rotation: 0,
    nonRotatedSize: const Size(800, 600),
    size: const Size(800, 600),
  );

  Future<ValueNotifier<MapCamera>> pumpPanel(
    WidgetTester tester, {
    UiDensity density = UiDensity.comfortable,
    ColourModeDto mode = ColourModeDto.day,
    Size size = const Size(400, 900),
    VoidCallback? onGetCharts,
    Future<void> Function()? onChartSettings,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final camera = ValueNotifier(cam(18.9));
    addTearDown(camera.dispose);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: Scaffold(
          body: ChartsPanel(
            api: api,
            camera: camera,
            tidePrefs: prefs,
            onGetCharts: onGetCharts,
            onChartSettings: onChartSettings ?? () async {},
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    return camera;
  }

  Finder row(String folder) => find.byKey(Key('folderRow_$folder'));
  Finder sw(String folder) => find.byKey(Key('folderSwitch_$folder'));
  Finder says(Finder row, String text) =>
      find.descendant(of: row, matching: find.text(text));

  testWidgets('one row a folder, its count, and a chevron for more than one', (
    tester,
  ) async {
    await pumpPanel(tester);
    expect(says(row('/c/harbour'), '2 charts'), findsOneWidget);
    expect(
      find.descendant(
        of: row('/c/harbour'),
        matching: find.byIcon(Icons.chevron_right),
      ),
      findsOneWidget,
    );
    expect(
      find.descendant(
        of: row('/c/sea'),
        matching: find.byIcon(Icons.chevron_right),
      ),
      findsNothing,
    );
    expect(says(row('/c/sea'), '1 chart'), findsNothing);
    // The group row and the drag handles are gone.
    expect(find.text('Showing'), findsNothing);
    expect(find.byIcon(Icons.drag_indicator), findsNothing);
  });

  testWidgets('a folder with one chart on screen of more can be opened', (
    tester,
  ) async {
    api.dirs = ['/c/sea'];
    api.chartList = [here('/c/sea/s.kap').info, here('/c/sea/far/t.kap').info];
    await pumpPanel(tester);
    expect(says(row('/c/sea'), '1 chart'), findsOneWidget);
    await tester.tap(row('/c/sea'));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('chartRow_/c/sea/s.kap')), findsOneWidget);
  });

  testWidgets('a partly hidden folder counts them, and a tap hides all', (
    tester,
  ) async {
    api.switchedOff.add('/c/harbour/a.kap');
    await pumpPanel(tester);
    expect(says(row('/c/harbour'), '2 charts, 1 hidden'), findsOneWidget);
    expect(tester.widget<Switch>(sw('/c/harbour')).value, isTrue);
    await tester.tap(sw('/c/harbour'));
    await tester.pumpAndSettle();
    expect(api.folderCalls, [('/c/harbour', false)]);
    expect(tester.widget<Switch>(sw('/c/harbour')).value, isFalse);
    // Hidden, it keeps its place, grey.
    final title = tester.widget<Text>(says(row('/c/harbour'), 'harbour'));
    expect(
      title.style?.color,
      Theme.of(tester.element(row('/c/harbour'))).disabledColor,
    );
    expect(
      tester.getTopLeft(row('/c/harbour')).dy,
      lessThan(tester.getTopLeft(row('/c/sea')).dy),
    );
  });

  testWidgets('zoom in and under, in order, for drawn charts only', (
    tester,
  ) async {
    api.base = [
      here('/c/top/t.kap'),
      here('/c/harbour/a.kap'),
      here('/c/harbour/b.kap'),
      here('/c/far/f.kap', state: ChartHereStateDto.zoomIn),
    ];
    api.chartsUnderMap = {
      '/c/harbour/a.kap': '/c/top',
      '/c/harbour/b.kap': '/c/top',
      '/c/far/f.kap': '/c/top',
    };
    await pumpPanel(tester);
    expect(says(row('/c/harbour'), '2 charts · Under top'), findsOneWidget);
    expect(says(row('/c/far'), 'Zoom in to see'), findsOneWidget);
    // One of them off: the drawn one still says what lies over it.
    await tester.tap(row('/c/harbour'));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('chartSwitch_/c/harbour/a.kap')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('folderBack')));
    await tester.pumpAndSettle();
    expect(
      says(row('/c/harbour'), '2 charts, 1 hidden · Under top'),
      findsOneWidget,
    );
    // All off: no "Under".
    await tester.tap(sw('/c/harbour'));
    await tester.pumpAndSettle();
    expect(says(row('/c/harbour'), '2 charts'), findsOneWidget);
  });

  testWidgets('a late answer about what covers what is dropped', (
    tester,
  ) async {
    api.gates = [];
    final camera = await pumpPanel(tester);
    camera.value = cam(19);
    await tester.pump(ChartsPanel.settle);
    expect(api.gates, hasLength(2));
    api.gates![1].complete({});
    api.gates![0].complete({'/c/sea/s.kap': '/c/harbour'});
    await tester.pumpAndSettle();
    expect(find.textContaining('Under'), findsNothing);
  });

  testWidgets('single charts: place and scale, twins by file, CM93', (
    tester,
  ) async {
    api.base = [
      here('/c/x/a.kap', name: 'Solent', place: 'Cowes', scale: 8530),
      here('/c/x/b.kap', name: 'Ocean', place: 'Ryde', scale: 10000000),
      here('/c/x/c.kap', name: 'Ocean', place: 'Ryde'),
      here('/c/x/CM93', name: 'CM93', kind: ChartKindDto.cm93),
    ];
    await pumpPanel(tester);
    await tester.tap(row('/c/x'));
    await tester.pumpAndSettle();
    expect(find.text('Cowes · 1:8,530'), findsOneWidget);
    expect(find.text('b.kap · 1:10,000,000'), findsOneWidget);
    expect(find.text('c.kap · 1:50,000'), findsOneWidget);
    expect(find.text('CM93 (not official)'), findsOneWidget);
    await tester.tap(find.byKey(const Key('chartSwitch_/c/x/a.kap')));
    await tester.pumpAndSettle();
    expect(api.onCalls, [('/c/x/a.kap', false)]);
  });

  testWidgets('world maps are never listed', (tester) async {
    api.base = [here('/w/gshhg', kind: ChartKindDto.basemap)];
    var asked = 0;
    await pumpPanel(tester, onGetCharts: () => asked++);
    expect(row('/w'), findsNothing);
    expect(find.text('No charts here'), findsOneWidget);
    expect(find.text('You see only the world map.'), findsOneWidget);
    await tester.tap(find.byKey(const Key('getCharts_all')));
    expect(asked, 1);
  });

  testWidgets('all hidden is said in the panel', (tester) async {
    api.switchedOff.addAll([for (final c in api.base) c.info.path]);
    await pumpPanel(tester);
    expect(find.text('All charts here are hidden'), findsOneWidget);
    await tester.tap(sw('/c/sea'));
    await tester.pumpAndSettle();
    expect(find.text('All charts here are hidden'), findsNothing);
  });

  testWidgets('follows the map after 300 ms; a folder that left closes', (
    tester,
  ) async {
    final camera = await pumpPanel(tester);
    await tester.tap(row('/c/harbour'));
    await tester.pumpAndSettle();
    final before = api.reads;
    api.base = [here('/c/sea/s.kap')];
    camera.value = cam(19);
    await tester.pump(const Duration(milliseconds: 299));
    expect(api.reads, before);
    await tester.pump(const Duration(milliseconds: 2));
    expect(api.reads, before + 1);
    expect(find.byKey(const Key('folderBack')), findsNothing);
    expect(row('/c/sea'), findsOneWidget);
  });

  testWidgets('a long list keeps its scroll and is lazy', (tester) async {
    api.base = [for (var i = 0; i < 2000; i++) here('/c/f$i/a.kap')];
    final camera = await pumpPanel(tester);
    expect(find.byType(Switch).evaluate().length, lessThan(60));
    await tester.drag(
      find.byKey(const Key('groupSheet')),
      const Offset(0, -600),
    );
    await tester.pumpAndSettle();
    double offset() => tester
        .state<ScrollableState>(find.byType(Scrollable).first)
        .position
        .pixels;
    final at = offset();
    camera.value = cam(19);
    await tester.pumpAndSettle(ChartsPanel.settle);
    expect(offset(), at);
  });

  testWidgets('the switches are read out as "Show <folder>"', (tester) async {
    final handle = tester.ensureSemantics();
    await pumpPanel(tester);
    expect(find.bySemanticsLabel('Show harbour'), findsOneWidget);
    handle.dispose();
  });

  for (final density in UiDensity.values) {
    for (final linux in [false, true]) {
      final at = '${density.name}${linux ? '_on_linux' : ''}';
      final min = density == UiDensity.compact ? 40.0 : 48.0;

      testWidgets('tap targets and large text on a small phone $at', (
        tester,
      ) async {
        if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        tester.platformDispatcher.textScaleFactorTestValue = 2;
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        api.switchedOff.addAll([for (final c in api.base) c.info.path]);
        for (final base in [api.base, <ChartHereDto>[]]) {
          api.base = base;
          await pumpPanel(
            tester,
            density: density,
            size: const Size(360, 640),
            onGetCharts: () {},
          );
          expect(tester.takeException(), isNull);
          if (base.isNotEmpty) {
            expect(
              tester.getSize(sw('/c/harbour')).height,
              greaterThanOrEqualTo(min),
            );
            expect(
              tester.getSize(row('/c/harbour')).height,
              greaterThanOrEqualTo(min),
            );
            await tester.tap(row('/c/harbour'));
            await tester.pumpAndSettle();
            expect(tester.takeException(), isNull);
          }
          await tester.pumpWidget(const SizedBox());
        }
        debugDefaultTargetPlatformOverride = null;
      });
    }

    testWidgets('no white at night ${density.name}', (tester) async {
      api.switchedOff.add('/c/sea/s.kap');
      await pumpPanel(tester, density: density, mode: ColourModeDto.night);
      final panel = find.byKey(const Key('groupSheet'));
      for (final t in tester.widgetList<RichText>(
        find.descendant(of: panel, matching: find.byType(RichText)),
      )) {
        final c = t.text.style?.color;
        if (c == null) continue;
        expect(c.r, greaterThanOrEqualTo(c.g), reason: t.text.toPlainText());
        expect(c.r, greaterThanOrEqualTo(c.b), reason: t.text.toPlainText());
      }
    });
  }

  group('the rows kept at the foot', () {
    const sizes = [UiSize.comfortable, UiSize.compact];
    double floor(UiSize ui) => ui == UiSize.compact ? 44 : 48;
    UiDensity densityOf(UiSize ui) =>
        ui == UiSize.compact ? UiDensity.compact : UiDensity.comfortable;
    setUp(() => api.base = []);

    for (final ui in sizes) {
      for (final ui in sizes) {
        testWidgets(
          'Charts has one switch per plugin with something to show ${ui.name}',
          (tester) async {
            const weather = 'org.example.buoys';
            await installInto(
              api,
              offerOf(
                manifest: manifestOf(id: weather, name: 'Buoys'),
              ),
            );
            await installInto(api, offerOf(manifest: manifestOf()));
            await pumpPanel(tester, density: densityOf(ui));
            await tester.pump();
            final theSwitch = find.byKey(const Key('pluginShown_$weather'));
            // Nothing to show yet, from either.
            expect(theSwitch, findsNothing);
            api.fieldLayerList = [w.windLayer()];
            api.emitFieldsChanged();
            await tester.pump();
            await tester.pump();
            await tester.scrollUntilVisible(
              theSwitch,
              100,
              scrollable: find.byType(Scrollable).first,
            );
            expect(tester.widget<Switch>(theSwitch).value, isTrue);
            expect(find.byKey(const Key('pluginShown_$ringsId')), findsNothing);

            await tester.tap(theSwitch);
            await tester.pump();
            await tester.pump();
            expect(api.pluginShown(weather), isFalse);
            expect(tester.widget<Switch>(theSwitch).value, isFalse);
            // Off, it keeps its row: that is how it comes back.
            await tester.tap(theSwitch);
            await tester.pump();
            await tester.pump();
            expect(api.pluginShown(weather), isTrue);
          },
        );
      }

      for (final linux in [false, true]) {
        final at = '${ui.name}${linux ? '_linux' : ''}';
        const more = Key('pluginLayersMore');
        const rings = Key('pluginLayer_${ringsId}_ring');

        Future<void> pumpLayers(
          WidgetTester tester,
          List<PluginLayerInfoDto> layers,
        ) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          await installInto(
            api,
            offerOf(manifest: manifestOf(name: 'Harbour tools')),
          );
          api.pluginLayerList = layers;
          await pumpPanel(tester, density: densityOf(ui));
          await tester.pumpAndSettle();
        }

        testWidgets('plugin_layers_are_under_More_$at', (tester) async {
          await pumpLayers(tester, [rangeRings()]);
          expect(find.byKey(const Key('pluginShown_$ringsId')), findsOneWidget);
          expect(find.byKey(more), findsOneWidget);
          expect(find.text('More'), findsOneWidget);
          expect(find.byIcon(Icons.expand_more), findsOneWidget);
          expect(find.byKey(rings), findsNothing);
          expect(
            tester.getSize(find.byKey(more)).height,
            greaterThanOrEqualTo(floor(ui)),
          );
          // At the end of Layers, under the plugin's one switch.
          expect(
            tester.getTopLeft(find.byKey(more)).dy,
            greaterThan(
              tester
                  .getTopLeft(find.byKey(const Key('pluginShown_$ringsId')))
                  .dy,
            ),
          );
          await tester.tap(find.byKey(more));
          await tester.pumpAndSettle();
          expect(find.byKey(rings), findsOneWidget);
          expect(find.byIcon(Icons.expand_less), findsOneWidget);
          expect(
            tester.getTopLeft(find.byKey(rings)).dy,
            greaterThan(tester.getTopLeft(find.byKey(more)).dy),
          );
          await tester.tap(find.byKey(more));
          await tester.pumpAndSettle();
          expect(find.byKey(rings), findsNothing);
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('no_More_without_layer_rows_$at', (tester) async {
          await pumpLayers(tester, const []);
          expect(find.byKey(more), findsNothing);
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('a_plugin_switched_off_has_no_layers_$at', (tester) async {
          await pumpLayers(tester, [rangeRings()]);
          await tester.tap(find.byKey(more));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('pluginShown_$ringsId')));
          await tester.pumpAndSettle();
          expect(find.byKey(rings), findsNothing);
          expect(find.byKey(more), findsNothing);
          // On again: they are back.
          await tester.tap(find.byKey(const Key('pluginShown_$ringsId')));
          await tester.pumpAndSettle();
          expect(find.byKey(rings), findsOneWidget);
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('a_stopped_plugin_says_so_at_its_switch_$at', (
          tester,
        ) async {
          await pumpLayers(tester, [rangeRings(stopped: true)]);
          expect(
            find.descendant(
              of: find.byKey(const Key('pluginShownRow_$ringsId')),
              matching: find.text('Harbour tools (stopped)'),
            ),
            findsOneWidget,
          );
          await tester.tap(find.byKey(more));
          await tester.pumpAndSettle();
          expect(find.text('Range rings (stopped)'), findsOneWidget);
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('a_layer_with_no_plugin_info_is_under_More_$at', (
          tester,
        ) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          api.pluginLayerList = [rangeRings()];
          await pumpPanel(tester, density: densityOf(ui));
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('pluginShown_$ringsId')), findsNothing);
          await tester.tap(find.byKey(more));
          await tester.pumpAndSettle();
          expect(find.byKey(rings), findsOneWidget);
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }
    for (final ui in sizes) {
      testWidgets('chart_settings_row_says_the_depth_${ui.name}', (
        tester,
      ) async {
        var opened = 0;
        await pumpPanel(
          tester,
          density: densityOf(ui),
          onChartSettings: () async {
            opened++;
            // Changed on the page: the row is read again on return.
            api.s52RestoreErrorText = 'bad';
          },
        );
        final row = find.byKey(const Key('chartSettingsRow'));
        final line = depthsLine(api.s52Settings());
        expect(
          find.descendant(of: row, matching: find.text(line)),
          findsOneWidget,
        );
        await tester.tap(row);
        await tester.pumpAndSettle();
        expect(opened, 1);
        final warning = find.descendant(
          of: row,
          matching: find.text('Back to the defaults. Check them.'),
        );
        expect(
          tester.widget<Text>(warning).style?.color,
          Theme.of(tester.element(row)).extension<DhruvaColors>()!.warning,
        );
      });
    }
  });

  // The app: the card on the map and the two notices.
  final button = find.byKey(const Key('groupButton'));
  final card = find.byKey(const Key('hiddenChartsCard'));

  Future<void> pumpApp(
    WidgetTester tester,
    UiSize ui, {
    Size size = const Size(400, 900),
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        tidePrefs: prefs,
        initialSize: ui,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    testWidgets('all hidden: a card on the map, and Show ${ui.name}', (
      tester,
    ) async {
      api.switchedOff.addAll([for (final c in api.base) c.info.path]);
      await pumpApp(tester, ui);
      await tester.pumpAndSettle();
      expect(card, findsOneWidget);
      expect(
        find.descendant(of: button, matching: find.byType(Badge)),
        findsOneWidget,
      );
      // The panel says it instead while it is open.
      await tester.tap(button);
      await tester.pumpAndSettle();
      expect(card, findsNothing);
      expect(find.text('All charts here are hidden'), findsOneWidget);
      await tester.tapAt(const Offset(5, 5));
      await tester.pumpAndSettle();
      expect(card, findsOneWidget);
      final show = find.byKey(const Key('hiddenChartsShow'));
      expect(
        tester.getSize(show).height,
        greaterThanOrEqualTo(ui == UiSize.compact ? 40 : 48),
      );
      await tester.tap(show);
      await tester.pumpAndSettle();
      expect(api.folderCalls, [('/c/harbour', true), ('/c/sea', true)]);
      expect(card, findsNothing);
    });

    testWidgets('wide: the sidebar panel hides the card ${ui.name}', (
      tester,
    ) async {
      api.switchedOff.addAll([for (final c in api.base) c.info.path]);
      await pumpApp(tester, ui, size: const Size(1280, 800));
      await tester.pumpAndSettle();
      expect(card, findsOneWidget);
      await tester.tap(find.byKey(const Key('menuPlace_charts')));
      await tester.pumpAndSettle();
      expect(find.text('Charts on screen'), findsOneWidget);
      expect(card, findsNothing);
    });

    testWidgets('the two notices show once; Charts opens ${ui.name}', (
      tester,
    ) async {
      api.chartNotices.addAll(ChartNoticeDto.values);
      await pumpApp(tester, ui);
      await tester.pumpAndSettle();
      final order = find.textContaining(
        'Dhruva now orders charts by itself, the most detailed on top.',
      );
      expect(order, findsOneWidget);
      expect(
        find.textContaining(
          'Chart groups are gone. The same charts still show.',
        ),
        findsOneWidget,
      );
      await tester.tap(find.text('Charts'));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('groupSheet')), findsOneWidget);
      await tester.tapAt(const Offset(5, 5));
      await tester.pumpAndSettle(const Duration(seconds: 10));
      api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
      await tester.pumpAndSettle();
      expect(order, findsNothing);
    });

    testWidgets('digit keys do nothing ${ui.name}', (tester) async {
      await pumpApp(tester, ui);
      await tester.sendKeyEvent(LogicalKeyboardKey.digit1);
      await tester.pumpAndSettle();
      expect(find.byType(SnackBar), findsNothing);
      expect(api.activeGroup, isNull);
    });
  }

  testWidgets('the foot keeps Tides and Chart settings', (tester) async {
    await installInto(api, offerOf(manifest: manifestOf()));
    api.pluginLayerList = [
      const PluginLayerInfoDto(
        plugin: ringsId,
        layer: 'ring',
        name: 'Range rings',
        on_: true,
        opacity: 1,
        stopped: false,
        timed: false,
        timeState: 0,
      ),
    ];
    await pumpApp(tester, UiSize.comfortable, size: const Size(400, 2000));
    await tester.tap(button);
    await tester.pumpAndSettle();
    expect(find.text('Charts on screen'), findsOneWidget);
    expect(find.byKey(const Key('tidesLayerSwitch')), findsOneWidget);
    expect(find.byKey(const Key('pluginShown_$ringsId')), findsOneWidget);
    await tester.tap(find.byKey(const Key('pluginLayersMore')));
    await tester.pumpAndSettle();
    expect(
      find.byKey(const Key('pluginLayer_${ringsId}_ring')),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('chartSettingsRow')));
    await tester.pumpAndSettle();
    expect(find.byType(ChartSettingsPage), findsOneWidget);
  });

  testWidgets('night: the card has no white', (tester) async {
    api.switchedOff.addAll([for (final c in api.base) c.info.path]);
    await pumpApp(tester, UiSize.comfortable);
    await setColourMode(tester, ColourModeDto.night);
    await tester.pumpAndSettle();
    for (final t in tester.widgetList<RichText>(
      find.descendant(of: card, matching: find.byType(RichText)),
    )) {
      expect(t.text.style?.color, isNot(const Color(0xFFFFFFFF)));
    }
  });
}
