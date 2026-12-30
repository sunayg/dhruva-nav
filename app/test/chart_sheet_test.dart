// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_sheet.dart';
import 'package:dhruva/settings/chart_settings_page.dart';
import 'package:dhruva/settings/settings_summary.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugin_ui_support.dart' show installInto, manifestOf, offerOf, ringsId;

import 'helpers/set_colour_mode.dart';
import 'fakes/test_view.dart';
import 'plugins/weather_support.dart' as w;

/// Records group and chart switches, and works out the "Charts here" states
/// from what was switched off, as the engine does.
class _Api extends FakeEngineApi {
  final setCalls = <String?>[];
  final onCalls = <(String, bool, double, double)>[];
  final hereArgs = <List<num>>[];
  List<ChartHereDto> base = [];
  bool failOrder = false;

  @override
  Future<void> setChartFolderOrder(List<String> folders) async {
    if (failOrder) {
      throw const BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'unknown folder',
      );
    }
    await super.setChartFolderOrder(folders);
    int rank(ChartHereDto c) {
      final i = folders.indexOf(c.folder);
      return i < 0 ? folders.length : i;
    }

    base = [...base]..sort((a, b) => rank(a).compareTo(rank(b)));
  }

  @override
  Future<void> setActiveChartGroup(String? id) {
    setCalls.add(id);
    return super.setActiveChartGroup(id);
  }

  @override
  Future<void> setChartOn(String path, bool on, double lat, double lon) {
    onCalls.add((path, on, lat, lon));
    return super.setChartOn(path, on, lat, lon);
  }

  @override
  Future<void> setFolderOn(String folder, bool on, double lat, double lon) {
    // The sheet's charts are in [base], not in the fake's lists.
    final paths = base.where((c) => c.folder == folder).map((c) => c.info.path);
    if (on) {
      switchedOff.removeAll(paths);
    } else {
      switchedOff.addAll(paths);
    }
    return super.setFolderOn(folder, on, lat, lon);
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
    hereArgs.add([lat, lon, south, west, north, east, z]);
    super.chartsHere(lat, lon, south, west, north, east, z);
    return [
      for (final c in base)
        switchedOff.contains(c.info.path)
            ? ChartHereDto(
                info: c.info,
                state: ChartHereStateDto.off,
                folder: c.folder,
                folderName: folderNames[c.folder] ?? c.folderName,
                onTop: c.onTop,
                folderHoldsLast: c.folderHoldsLast,
              )
            : ChartHereDto(
                info: c.info,
                state: c.state,
                folder: c.folder,
                folderName: folderNames[c.folder] ?? c.folderName,
                onTop: c.onTop,
                folderHoldsLast: c.folderHoldsLast,
              ),
    ];
  }
}

ChartGroupDto group(String id, String name) =>
    ChartGroupDto(id: id, name: name, elements: const []);

ChartHereDto here(
  String path,
  ChartHereStateDto state, {
  ChartKindDto kind = ChartKindDto.bsb,
  int scale = 50000,
  bool onTop = false,
  bool holdsLast = false,
}) => ChartHereDto(
  folder: path.substring(0, path.lastIndexOf('/')),
  folderName: path.split('/')[path.split('/').length - 2],
  onTop: onTop,
  folderHoldsLast: holdsLast,
  info: ChartInfoDto(
    path: path,
    name: path.split('/').last,
    kind: kind,
    south: 18,
    west: 72,
    north: 19,
    east: 73,
    scale: scale,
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
    api.groups.addAll([
      group('g1', 'West coast'),
      group('g2', 'Islands'),
      group('g3', 'Gulf'),
    ]);
    api.autoGroups = [
      group('auto:/c/west', 'west'),
      group('auto:/c/isl', 'isl'),
    ];
    api.base = [
      here('/c/a.kap', ChartHereStateDto.on_),
      here('/c/b.kap', ChartHereStateDto.onlyChartHere),
      here(
        '/c/c.mbtiles',
        ChartHereStateDto.hiddenInSettings,
        kind: ChartKindDto.mbTiles,
        scale: 250000,
      ),
      here(
        '/c/d.000',
        ChartHereStateDto.notDrawnAtThisZoom,
        kind: ChartKindDto.enc,
        scale: 22000,
      ),
    ];
  });
  tearDown(() => api.close());

  final button = find.byKey(const Key('groupButton'));
  final sheet = find.byKey(const Key('groupSheet'));

  Future<void> pumpApp(
    WidgetTester tester,
    UiSize ui, {
    bool linux = false,
    Size? size,
  }) async {
    if (linux) {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
    }
    if (size != null) {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
    }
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

  Future<void> openSheet(WidgetTester tester) async {
    await tester.tap(button);
    await tester.pumpAndSettle();
  }

  Future<void> openChoice(WidgetTester tester) async {
    await tester.tap(find.byKey(const Key('showingRow')));
    await tester.pumpAndSettle();
  }

  const sizes = [UiSize.comfortable, UiSize.compact];
  double floor(UiSize ui) => ui == UiSize.compact ? 44 : 48;

  // The Charts place in the sidebar: the same panel, fed by the chart's
  // camera, with its choices handed to the host.
  {
    MapCamera cam(double lat, double lon) => MapCamera(
      crs: const Epsg3857(),
      center: LatLng(lat, lon),
      zoom: 10,
      rotation: 0,
      nonRotatedSize: const Size(800, 600),
      size: const Size(800, 600),
    );

    Future<ValueNotifier<MapCamera>> pumpPanel(
      WidgetTester tester, {
      ValueChanged<String?>? onGroup,
      VoidCallback? onGetCharts,
      Future<void> Function()? onChartSettings,
      String? active,
      UiSize ui = UiSize.comfortable,
    }) async {
      tester.view.physicalSize = const Size(400, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final camera = ValueNotifier(cam(18.9, 72.8));
      addTearDown(camera.dispose);
      await tester.pumpWidget(
        MaterialApp(
          theme: DhruvaTheme.of(
            ColourModeDto.day,
            density: ui == UiSize.compact
                ? UiDensity.compact
                : UiDensity.comfortable,
          ),
          home: Scaffold(
            body: ChartsPanel(
              api: api,
              active: active,
              camera: camera,
              tidePrefs: prefs,
              onGroup: onGroup ?? (_) {},
              onGetCharts: onGetCharts,
              onChartSettings: onChartSettings ?? () async {},
            ),
          ),
        ),
      );
      await tester.pump(const Duration(milliseconds: 50));
      return camera;
    }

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
            await pumpPanel(tester, ui: ui);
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
          await pumpPanel(tester, ui: ui);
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
          await pumpPanel(tester, ui: ui);
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('pluginShown_$ringsId')), findsNothing);
          await tester.tap(find.byKey(more));
          await tester.pumpAndSettle();
          expect(find.byKey(rings), findsOneWidget);
          debugDefaultTargetPlatformOverride = null;
        });
      }

      testWidgets('charts_place_refreshes_after_pan_${ui.name}', (
        tester,
      ) async {
        final camera = await pumpPanel(tester, ui: ui);
        expect(api.hereArgs, hasLength(1));
        expect(api.hereArgs.single.first, closeTo(18.9, 1e-9));

        camera.value = cam(19.5, 73.1);
        await tester.pump(const Duration(milliseconds: 299));
        expect(api.hereArgs, hasLength(1), reason: 'still moving');

        // Moving again starts the 300 ms over.
        camera.value = cam(19.6, 73.2);
        await tester.pump(const Duration(milliseconds: 299));
        expect(api.hereArgs, hasLength(1));

        await tester.pump(const Duration(milliseconds: 2));
        expect(api.hereArgs, hasLength(2));
        expect(api.hereArgs.last.first, closeTo(19.6, 1e-9));
        expect(api.hereArgs.last[1], closeTo(73.2, 1e-9));
        // Nothing more once it is still.
        await tester.pump(const Duration(seconds: 1));
        expect(api.hereArgs, hasLength(2));
      });

      testWidgets('charts_place_switches_group_${ui.name}', (tester) async {
        final chosen = <String?>[];
        await pumpPanel(tester, onGroup: chosen.add, active: 'g1', ui: ui);
        await openChoice(tester);
        expect(find.byKey(const Key('groupCurrent_g1')), findsOneWidget);
        await tester.tap(find.byKey(const Key('groupChoice_g2')));
        await tester.pumpAndSettle();
        // One tap switches and returns; the place stays open.
        expect(find.byKey(const Key('groupChoice_g2')), findsNothing);
        expect(
          find.descendant(
            of: find.byKey(const Key('showingRow')),
            matching: find.text('Islands'),
          ),
          findsOneWidget,
        );
        await openChoice(tester);
        expect(find.byKey(const Key('groupCurrent_g2')), findsOneWidget);
        await tester.tap(find.byKey(const Key('groupChoice_all')));
        await tester.pumpAndSettle();
        expect(chosen, ['g2', null]);
      });

      testWidgets('no_charts_here_offers_get_charts_${ui.name}', (
        tester,
      ) async {
        api.base = [];
        var asked = 0;
        await pumpPanel(tester, onGetCharts: () => asked++, ui: ui);
        await tester.pump(const Duration(milliseconds: 50));
        expect(find.byKey(const Key('noChartsHere')), findsOneWidget);
        expect(find.text('No charts here'), findsOneWidget);
        expect(find.text('You see only a rough world map.'), findsOneWidget);
        expect(find.byKey(const Key('showingRow')), findsNothing);
        expect(find.text('Charts here'), findsNothing);
        final get = find.byKey(const Key('getCharts_all'));
        expect(tester.widget(get), isA<FilledButton>());
        expect(tester.getSize(get).height, greaterThanOrEqualTo(48));
        await tester.tap(get);
        await tester.pump();
        expect(asked, 1);
      });

      testWidgets('no_get_charts_without_a_handler_${ui.name}', (tester) async {
        api.base = [];
        await pumpPanel(tester, ui: ui);
        await tester.pump(const Duration(milliseconds: 50));
        expect(find.byKey(const Key('noChartsHere')), findsOneWidget);
        expect(find.byKey(const Key('getCharts_all')), findsNothing);
      });

      testWidgets('group_with_no_charts_here_keeps_showing_${ui.name}', (
        tester,
      ) async {
        api.base = [];
        final chosen = <String?>[];
        await pumpPanel(
          tester,
          active: 'g2',
          onGroup: chosen.add,
          onGetCharts: () {},
          ui: ui,
        );
        await tester.pump(const Duration(milliseconds: 50));
        expect(find.text('No charts in Islands here'), findsOneWidget);
        expect(find.byKey(const Key('getCharts_all')), findsNothing);
        await openChoice(tester);
        await tester.tap(find.byKey(const Key('groupChoice_all')));
        await tester.pumpAndSettle();
        expect(chosen, [null]);
      });

      testWidgets('charts_in_view_are_not_no_charts_${ui.name}', (
        tester,
      ) async {
        // None covers the centre, yet some are in view.
        await pumpPanel(tester, onGetCharts: () {}, ui: ui);
        await tester.pump(const Duration(milliseconds: 50));
        expect(find.byKey(const Key('noChartsHere')), findsNothing);
        expect(find.byKey(const Key('showingRow')), findsOneWidget);
      });

      testWidgets('back_from_the_choice_changes_nothing_${ui.name}', (
        tester,
      ) async {
        final chosen = <String?>[];
        await pumpPanel(tester, onGroup: chosen.add, ui: ui);
        await openChoice(tester);
        expect(find.byKey(const Key('tidesLayerSwitch')), findsNothing);
        expect(find.byKey(const Key('chartSettingsRow')), findsNothing);
        await tester.tap(find.byKey(const Key('showingBack')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('tidesLayerSwitch')), findsOneWidget);
        expect(chosen, isEmpty);
      });

      testWidgets('chart_settings_row_says_the_depth_${ui.name}', (
        tester,
      ) async {
        var opened = 0;
        await pumpPanel(
          tester,
          ui: ui,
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

      for (final linux in const [false, true]) {
        testWidgets('panel_fits_large_text_${ui.name}'
            '${linux ? '_on_linux' : ''}', (tester) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          tester.platformDispatcher.textScaleFactorTestValue = 2;
          addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
          for (final here in [api.base, <ChartHereDto>[]]) {
            api.base = here;
            await pumpPanel(tester, ui: ui, onGetCharts: () {}, active: 'g1');
            tester.view.physicalSize = const Size(360, 640);
            await tester.pumpAndSettle();
            expect(tester.takeException(), isNull);
            await openChoice(tester);
            expect(tester.takeException(), isNull);
            await tester.pumpWidget(const SizedBox());
          }
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }

    for (final ui in sizes) {
      for (final linux in [false, true]) {
        final at = '${ui.name}${linux ? '_linux' : ''}';
        testWidgets('phone_sheet_has_one_title_$at', (tester) async {
          await pumpApp(tester, ui, linux: linux, size: const Size(400, 900));
          await openSheet(tester);
          Finder inSheet(Finder f) =>
              find.descendant(of: find.byType(BottomSheet), matching: f);
          final title = inSheet(find.text('Charts'));
          expect(title, findsOneWidget);
          expect(inSheet(find.text('On the chart')), findsNothing);
          final mob = inSheet(find.byKey(const Key('mobButton')));
          expect(tester.getRect(title).overlaps(tester.getRect(mob)), isFalse);
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }

    testWidgets('chart_settings_opens_from_the_sheet', (tester) async {
      await pumpApp(tester, UiSize.comfortable, size: const Size(400, 900));
      await openSheet(tester);
      await tester.ensureVisible(find.byKey(const Key('chartSettingsRow')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('chartSettingsRow')));
      await tester.pumpAndSettle();
      expect(sheet, findsNothing);
      expect(find.byType(ChartSettingsPage), findsOneWidget);
    });

    testWidgets('wide_window_opens_charts_as_a_sidebar_place', (tester) async {
      tester.view.physicalSize = const Size(1280, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        DhruvaApp(initialChartView: testView, api: api, tidePrefs: prefs),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await tester.tap(find.byKey(const Key('menuPlace_charts')));
      await tester.pumpAndSettle();
      final side = find.byKey(const Key('sidebar'));
      expect(
        find.descendant(
          of: side,
          matching: find.byKey(const Key('groupSheet')),
        ),
        findsOneWidget,
      );
      expect(find.byType(BottomSheet), findsNothing);
      // The page's header names it; the panel does not say it twice.
      expect(
        find.descendant(of: side, matching: find.text('On the chart')),
        findsOneWidget,
      );
      // Picking a group switches it and keeps the place open.
      await openChoice(tester);
      await tester.tap(find.byKey(const Key('groupChoice_g2')));
      await tester.pumpAndSettle();
      expect(api.setCalls, ['g2']);
      expect(find.byKey(const Key('groupSheet')), findsOneWidget);
      await openChoice(tester);
      expect(find.byKey(const Key('groupCurrent_g2')), findsOneWidget);
      await tester.tap(find.byKey(const Key('showingBack')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('chartSettingsRow')));
      await tester.pumpAndSettle();
      expect(
        find.descendant(of: side, matching: find.byType(ChartSettingsPage)),
        findsOneWidget,
      );
    });
  }

  for (final ui in sizes) {
    testWidgets('sections_in_order_${ui.name}', (tester) async {
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      expect(sheet, findsOneWidget);
      double y(Finder f) => tester.getTopLeft(f).dy;
      final order = [
        y(find.byKey(const Key('showingRow'))),
        y(find.text('Layers')),
        y(find.byKey(const Key('tidesLayerSwitch'))),
        y(find.text('Charts here')),
        y(find.byKey(const Key('folderRow_/c'))),
        y(find.byKey(const Key('chartSettingsRow'))),
      ];
      expect(order, [...order]..sort());
      // The groups are one tap down.
      expect(find.byKey(const Key('groupChoice_all')), findsNothing);
      await openChoice(tester);
      expect(
        y(find.text('All charts')),
        lessThan(y(find.text('From chart folders'))),
      );
    });

    testWidgets(
      'auto_groups_after_heading_and_greyed_when_not_here_${ui.name}',
      (tester) async {
        // Home (Mumbai) is covered by west but not by isl.
        api.chartList = [
          ChartInfoDto(
            path: '/c/west/a.kap',
            name: 'a',
            kind: ChartKindDto.bsb,
            south: 17,
            west: 71,
            north: 20,
            east: 74,
            scale: 50000,
          ),
          ChartInfoDto(
            path: '/c/isl/b.kap',
            name: 'b',
            kind: ChartKindDto.bsb,
            south: -5,
            west: 54,
            north: -3,
            east: 56,
            scale: 50000,
          ),
        ];
        api.groups[0] = ChartGroupDto(
          id: 'g1',
          name: 'West coast',
          elements: [GroupElementDto(path: '/c/west', excluded: const [])],
        );
        api.groups[1] = ChartGroupDto(
          id: 'g2',
          name: 'Islands',
          elements: [GroupElementDto(path: '/c/isl', excluded: const [])],
        );
        api.autoGroups = [
          ChartGroupDto(
            id: 'auto:/c/west',
            name: 'west',
            elements: [GroupElementDto(path: '/c/west', excluded: const [])],
          ),
          ChartGroupDto(
            id: 'auto:/c/isl',
            name: 'isl',
            elements: [GroupElementDto(path: '/c/isl', excluded: const [])],
          ),
        ];
        await pumpApp(tester, ui, size: const Size(800, 2400));
        await openSheet(tester);
        await openChoice(tester);
        final islands = find.byKey(const Key('groupChoice_g2'));
        expect(
          find.descendant(of: islands, matching: find.text('No charts here')),
          findsOneWidget,
        );
        final westCoast = find.byKey(const Key('groupChoice_g1'));
        expect(
          find.descendant(of: westCoast, matching: find.text('No charts here')),
          findsNothing,
        );
        final isl = find.byKey(const Key('groupChoice_auto:/c/isl'));
        expect(isl, findsOneWidget);
        expect(
          find.descendant(of: isl, matching: find.text('No charts here')),
          findsOneWidget,
        );
        final title = tester.widget<Text>(
          find.descendant(of: isl, matching: find.text('isl')),
        );
        final ctx = tester.element(isl);
        expect(
          title.style?.color ?? DefaultTextStyle.of(ctx).style.color,
          Theme.of(ctx).disabledColor,
        );
        expect(
          tester.getTopLeft(find.text('From chart folders')).dy,
          lessThan(tester.getTopLeft(isl).dy),
        );
        // Still tappable: it pops its id.
        await tester.tap(isl);
        await tester.pumpAndSettle();
        expect(sheet, findsNothing);
        expect(api.setCalls, ['auto:/c/isl']);
      },
    );

    for (final linux in const [false, true]) {
      testWidgets('keys_follow_combined_list_and_ignore_pan_${ui.name}'
          '${linux ? '_on_linux' : ''}', (tester) async {
        await pumpApp(tester, ui, linux: linux);
        await tester.sendKeyEvent(LogicalKeyboardKey.digit4);
        await tester.pump(const Duration(milliseconds: 100));
        expect(api.setCalls, ['auto:/c/west']);
        // Pan the view; the key still means the same group.
        await tester.drag(find.byType(FlutterMap), const Offset(-150, 60));
        await tester.pump(const Duration(milliseconds: 400));
        await tester.sendKeyEvent(LogicalKeyboardKey.digit0);
        await tester.pump(const Duration(milliseconds: 100));
        await tester.sendKeyEvent(LogicalKeyboardKey.digit4);
        await tester.pump(const Duration(milliseconds: 100));
        expect(api.setCalls, ['auto:/c/west', null, 'auto:/c/west']);
        // 5 is the second auto group; 6 is past the end.
        await tester.sendKeyEvent(LogicalKeyboardKey.digit5);
        await tester.pump(const Duration(milliseconds: 100));
        expect(api.setCalls.last, 'auto:/c/isl');
        api.setCalls.clear();
        await tester.sendKeyEvent(LogicalKeyboardKey.digit6);
        await tester.pump(const Duration(milliseconds: 100));
        expect(api.setCalls, isEmpty);
      });
    }

    testWidgets('key_hints_stable_after_scroll_${ui.name}', (tester) async {
      for (var i = 4; i <= 11; i++) {
        api.groups.add(group('g$i', 'Group $i'));
      }
      api.base = [
        for (var i = 0; i < 30; i++) here('/c/x$i.kap', ChartHereStateDto.on_),
      ];
      await pumpApp(tester, ui, linux: true, size: const Size(800, 600));
      await openSheet(tester);
      await openChoice(tester);
      final list = find
          .descendant(of: sheet, matching: find.byType(Scrollable))
          .first;
      Finder hint(String id, int n) => find.descendant(
        of: find.byKey(Key('groupChoice_$id')),
        matching: find.byKey(Key('groupKeyHint_$n')),
      );
      for (var round = 0; round < 2; round++) {
        await tester.drag(list, const Offset(0, -3000));
        await tester.pumpAndSettle();
        await tester.drag(list, const Offset(0, 3000));
        await tester.pumpAndSettle();
        expect(hint('all', 0), findsOneWidget, reason: 'round $round');
        expect(hint('g1', 1), findsOneWidget, reason: 'round $round');
        // The sheet is low here: the third row may be a scroll away.
        await tester.scrollUntilVisible(hint('g2', 2), 50, scrollable: list);
        expect(hint('g2', 2), findsOneWidget, reason: 'round $round');
      }
    });

    testWidgets('key_hints_on_linux_only_${ui.name}', (tester) async {
      for (var i = 4; i <= 11; i++) {
        api.groups.add(group('g$i', 'Group $i'));
      }
      await pumpApp(tester, ui);
      await openSheet(tester);
      await openChoice(tester);
      expect(find.byKey(const Key('groupKeyHint_0')), findsNothing);
      expect(find.byKey(const Key('groupKeyHint_1')), findsNothing);

      await tester.tapAt(const Offset(5, 5));
      await tester.pumpAndSettle();
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
      await tester.pumpWidget(
        DhruvaApp(
          initialChartView: testView,
          api: api,
          tidePrefs: prefs,
          initialSize: ui,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await openSheet(tester);
      await openChoice(tester);
      expect(
        find.descendant(
          of: find.byKey(const Key('groupChoice_all')),
          matching: find.byKey(const Key('groupKeyHint_0')),
        ),
        findsOneWidget,
      );
      expect(
        find.descendant(
          of: find.byKey(const Key('groupChoice_g1')),
          matching: find.text('1'),
        ),
        findsOneWidget,
      );
      // Only the first ten rows have one: the 11th group has none.
      final list = find.descendant(
        of: sheet,
        matching: find.byType(Scrollable),
      );
      await tester.scrollUntilVisible(
        find.byKey(const Key('groupChoice_g11')),
        100,
        scrollable: list.first,
      );
      expect(
        find.descendant(
          of: find.byKey(const Key('groupChoice_g11')),
          matching: find.byKey(const Key('groupKeyHint_10')),
        ),
        findsNothing,
      );
      expect(find.byKey(const Key('groupKeyHint_11')), findsNothing);
    });

    testWidgets('tides_switch_in_sheet_not_in_menu_${ui.name}', (tester) async {
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('tidesLayerSwitch')), findsNothing);
      await tester.tapAt(const Offset(5, 5));
      await tester.pumpAndSettle();

      await openSheet(tester);
      final sw = find.byKey(const Key('tidesLayerSwitch'));
      expect(sw, findsOneWidget);
      expect(prefs.value.layerOn, isTrue);
      await tester.tap(sw);
      await tester.pumpAndSettle();
      expect(prefs.value.layerOn, isFalse);
    });

    testWidgets('one_row_per_folder_${ui.name}', (tester) async {
      api.base = [
        ...api.base,
        here(
          '/sat/x.mbtiles',
          ChartHereStateDto.on_,
          kind: ChartKindDto.mbTiles,
          scale: 8000,
          onTop: true,
        ),
        here(
          '/sat/y.mbtiles',
          ChartHereStateDto.on_,
          kind: ChartKindDto.mbTiles,
          scale: 9000,
          onTop: true,
        ),
      ];
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      // Folders, not files: names, counts, the finest scale, on top.
      expect(find.byKey(const Key('folderRow_/c')), findsOneWidget);
      // b.kap is the only chart on here: the folder cannot go off.
      expect(
        find.text('The only charts here, so they stay on'),
        findsOneWidget,
      );
      expect(find.byKey(const Key('folderRow_/sat')), findsOneWidget);
      expect(find.text('2 charts · 1:8000'), findsOneWidget);
      expect(find.text('x.mbtiles'), findsNothing);
      expect(find.byKey(const Key('chartRow_/c/a.kap')), findsNothing);
      // The folder holding the only chart here cannot go off.
      final c = tester.widget<IconButton>(
        find.byKey(const Key('folderEye_/c')),
      );
      expect(c.onPressed, isNull);
      final sat = tester.widget<IconButton>(
        find.byKey(const Key('folderEye_/sat')),
      );
      expect(sat.onPressed, isNotNull);
    });

    testWidgets('folder_row_has_eye_and_handle_at_tap_floor_${ui.name}', (
      tester,
    ) async {
      api.base = [
        here('/c/a.kap', ChartHereStateDto.on_),
        here('/sat/x.mbtiles', ChartHereStateDto.on_),
      ];
      for (final linux in [false, true]) {
        await pumpApp(tester, ui, linux: linux, size: const Size(800, 2400));
        await openSheet(tester);
        for (final f in ['/c', '/sat']) {
          for (final k in ['folderEye_$f', 'folderHandle_$f']) {
            final size = tester.getSize(find.byKey(Key(k)));
            expect(size.width, greaterThanOrEqualTo(floor(ui)), reason: k);
            expect(size.height, greaterThanOrEqualTo(floor(ui)), reason: k);
          }
        }
        // The row opens its folder without an arrow taking room.
        expect(
          find.descendant(
            of: find.byKey(const Key('folderRow_/c')),
            matching: find.byIcon(Icons.chevron_right),
          ),
          findsNothing,
        );
        debugDefaultTargetPlatformOverride = null;
        await tester.pumpWidget(const SizedBox());
      }
    });

    testWidgets('eye_hides_and_row_says_hidden_${ui.name}', (tester) async {
      api.base = [
        here('/c/a.kap', ChartHereStateDto.on_),
        here('/sat/x.mbtiles', ChartHereStateDto.on_),
      ];
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      final eye = find.byKey(const Key('folderEye_/sat'));
      expect(
        find.descendant(of: eye, matching: find.byIcon(Icons.visibility)),
        findsOneWidget,
      );
      expect(tester.widget<IconButton>(eye).tooltip, 'Hide');
      expect(find.text('1 chart · 1:50000'), findsNWidgets(2));
      await tester.tap(eye);
      await tester.pumpAndSettle();
      expect(api.folderCalls, [('/sat', false)]);
      expect(find.text('1 chart · 1:50000 · hidden'), findsOneWidget);
      expect(tester.widget<IconButton>(eye).tooltip, 'Show');
    });

    testWidgets('locked_eye_disabled_with_only_chart_here_${ui.name}', (
      tester,
    ) async {
      api.base = [here('/c/a.kap', ChartHereStateDto.onlyChartHere)];
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      final eye = find.byKey(const Key('folderEye_/c'));
      expect(tester.widget<IconButton>(eye).onPressed, isNull);
      expect(
        find.descendant(of: eye, matching: find.byIcon(Icons.visibility)),
        findsOneWidget,
      );
      expect(
        find.text('The only charts here, so they stay on'),
        findsOneWidget,
      );
    });

    testWidgets('drag_sends_new_order_${ui.name}', (tester) async {
      api.base = [
        here('/a/a.kap', ChartHereStateDto.on_),
        here('/b/b.kap', ChartHereStateDto.on_),
        here('/c/c.kap', ChartHereStateDto.on_),
      ];
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      final handle = find.byKey(const Key('folderHandle_/c'));
      final g = await tester.startGesture(tester.getCenter(handle));
      await tester.pump(const Duration(milliseconds: 100));
      await g.moveBy(const Offset(0, -20));
      await tester.pump();
      await g.moveBy(const Offset(0, -400));
      await tester.pump();
      await g.up();
      await tester.pumpAndSettle();
      expect(api.folderOrderCalls, [
        ['/c', '/a', '/b'],
      ]);
      // The rows follow, top first.
      final ys = [
        for (final f in ['/c', '/a', '/b'])
          tester.getTopLeft(find.byKey(Key('folderRow_$f'))).dy,
      ];
      expect(ys[0], lessThan(ys[1]));
      expect(ys[1], lessThan(ys[2]));
    });

    testWidgets('drag_error_keeps_old_order_${ui.name}', (tester) async {
      api.base = [
        here('/a/a.kap', ChartHereStateDto.on_),
        here('/b/b.kap', ChartHereStateDto.on_),
      ];
      api.failOrder = true;
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      final g = await tester.startGesture(
        tester.getCenter(find.byKey(const Key('folderHandle_/b'))),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await g.moveBy(const Offset(0, -20));
      await tester.pump();
      await g.moveBy(const Offset(0, -400));
      await tester.pump();
      await g.up();
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(
        tester.getTopLeft(find.byKey(const Key('folderRow_/a'))).dy,
        lessThan(tester.getTopLeft(find.byKey(const Key('folderRow_/b'))).dy),
      );
    });

    testWidgets('heading_says_charts_here_${ui.name}', (tester) async {
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      expect(find.text('Charts here'), findsOneWidget);
      expect(find.textContaining('top draws over bottom'), findsNothing);
    });

    testWidgets('night_folder_rows_have_no_white_${ui.name}', (tester) async {
      api.base = [
        here('/a/a.kap', ChartHereStateDto.on_),
        here('/b/b.kap', ChartHereStateDto.off),
        here('/c/c.kap', ChartHereStateDto.onlyChartHere),
      ];
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await setColourMode(tester, ColourModeDto.night);
      await openSheet(tester);
      const white = Color(0xFFFFFFFF);
      for (final k in ['a', 'b', 'c']) {
        for (final prefix in ['folderEye_/', 'folderHandle_/']) {
          final within = find.byKey(Key('$prefix$k'));
          expect(within, findsOneWidget);
          for (final e
              in find
                  .descendant(of: within, matching: find.byType(Icon))
                  .evaluate()) {
            final icon = e.widget as Icon;
            final c = icon.color ?? IconTheme.of(e).color;
            expect(c, isNot(white), reason: '$prefix$k ${icon.icon}');
          }
        }
      }
      for (final t in tester.widgetList<RichText>(
        find.descendant(of: sheet, matching: find.byType(RichText)),
      )) {
        expect(t.text.style?.color, isNot(white), reason: t.text.toPlainText());
      }
    });

    testWidgets('row_tap_still_opens_folder_${ui.name}', (tester) async {
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      await tester.tap(find.text('The only charts here, so they stay on'));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('folderBack')), findsOneWidget);
    });

    testWidgets('folder_switch_turns_the_folder_off_${ui.name}', (
      tester,
    ) async {
      api.base = [
        here('/c/a.kap', ChartHereStateDto.on_),
        here('/sat/x.mbtiles', ChartHereStateDto.on_, onTop: true),
      ];
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      final sw = find.byKey(const Key('folderEye_/sat'));
      await tester.tap(sw);
      await tester.pumpAndSettle();
      expect(api.folderCalls, [('/sat', false)]);
      expect(
        find.descendant(of: sw, matching: find.byIcon(Icons.visibility_off)),
        findsOneWidget,
      );
      // The group button's mark says charts are off.
      await tester.tapAt(const Offset(5, 5));
      await tester.pumpAndSettle();
      expect(
        find.descendant(of: button, matching: find.byType(Badge)),
        findsOneWidget,
      );
    });

    testWidgets('folder_holding_every_chart_here_is_locked_${ui.name}', (
      tester,
    ) async {
      // Two charts of one folder are all that is on here: the folder
      // cannot go off, though each chart in it may.
      api.base = [
        here('/c/a.kap', ChartHereStateDto.on_, holdsLast: true),
        here('/c/b.kap', ChartHereStateDto.on_, holdsLast: true),
        here('/sat/x.mbtiles', ChartHereStateDto.off),
      ];
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      final sw = find.byKey(const Key('folderEye_/c'));
      expect(tester.widget<IconButton>(sw).onPressed, isNull);
      expect(
        find.descendant(of: sw, matching: find.byIcon(Icons.visibility)),
        findsOneWidget,
      );
      expect(
        find.text('The only charts here, so they stay on'),
        findsOneWidget,
      );
      // Another folder is not locked.
      expect(
        tester
            .widget<IconButton>(find.byKey(const Key('folderEye_/sat')))
            .onPressed,
        isNotNull,
      );
      await tester.tap(find.byKey(const Key('folderRow_/c')));
      await tester.pumpAndSettle();
      final one = find.descendant(
        of: find.byKey(const Key('chartRow_/c/a.kap')),
        matching: find.byType(Switch),
      );
      expect(tester.widget<Switch>(one).onChanged, isNotNull);
    });

    testWidgets('open_folder_lists_its_charts_with_states_${ui.name}', (
      tester,
    ) async {
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      await tester.tap(find.byKey(const Key('folderRow_/c')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('folderBack')), findsOneWidget);
      // File names show here.
      expect(find.text('a.kap'), findsOneWidget);
      expect(find.text('KAP · 1:50000'), findsOneWidget);
      expect(find.text('KAP · 1:50000 · Only chart here'), findsOneWidget);
      expect(find.text('pack · 1:250000 · Hidden in Settings'), findsOneWidget);
      expect(
        find.text('vector · 1:22000 · Not drawn at this zoom'),
        findsOneWidget,
      );
      Finder row(String path) => find.byKey(Key('chartRow_$path'));
      expect(
        find.descendant(of: row('/c/c.mbtiles'), matching: find.byType(Switch)),
        findsNothing,
      );
      final only = tester.widget<SwitchListTile>(row('/c/b.kap'));
      expect(only.onChanged, isNull);
      final on = tester.widget<SwitchListTile>(row('/c/a.kap'));
      expect(on.onChanged, isNotNull);
      expect(on.value, isTrue);
      // Back to the folders.
      await tester.tap(find.byKey(const Key('folderBack')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('folderRow_/c')), findsOneWidget);
    });

    testWidgets('on_top_pack_shows_tag_and_switches_${ui.name}', (
      tester,
    ) async {
      api.base = [
        here(
          '/sat/o.mbtiles',
          ChartHereStateDto.off,
          kind: ChartKindDto.mbTiles,
          scale: 100000,
          onTop: true,
        ),
      ];
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      await tester.tap(find.byKey(const Key('folderRow_/sat')));
      await tester.pumpAndSettle();
      final row = find.byKey(const Key('chartRow_/sat/o.mbtiles'));
      expect(tester.widget<SwitchListTile>(row).value, isFalse);
      expect(
        find.text('pack · 1:100000 · on top · Switched off'),
        findsOneWidget,
      );
      await tester.tap(row);
      await tester.pumpAndSettle();
      expect(api.onCalls.single.$1, '/sat/o.mbtiles');
      expect(api.onCalls.single.$2, isTrue);
    });

    testWidgets('toggle_refreshes_rows_${ui.name}', (tester) async {
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      await tester.tap(find.byKey(const Key('folderRow_/c')));
      await tester.pumpAndSettle();
      final row = find.byKey(const Key('chartRow_/c/a.kap'));
      expect(tester.widget<SwitchListTile>(row).value, isTrue);
      final before = api.hereArgs.length;
      await tester.tap(row);
      await tester.pumpAndSettle();
      expect(api.onCalls.single.$1, '/c/a.kap');
      expect(api.onCalls.single.$2, isFalse);
      expect(api.hereArgs.length, greaterThan(before));
      expect(tester.widget<SwitchListTile>(row).value, isFalse);
      expect(find.text('KAP · 1:50000 · Switched off'), findsOneWidget);
      expect(find.text('Switch all back on'), findsNothing);
    });

    testWidgets('rename_folder_${ui.name}', (tester) async {
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      await tester.tap(find.byKey(const Key('folderRow_/c')));
      await tester.pumpAndSettle();
      final rename = find.byKey(const Key('folderRename'));
      expect(
        tester.getSize(rename).height,
        greaterThanOrEqualTo(ui == UiSize.compact ? 40 : 48),
      );
      await tester.tap(rename);
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const Key('folderNameField')),
        'Harbour',
      );
      await tester.tap(find.byKey(const Key('folderNameSave')));
      await tester.pumpAndSettle();
      expect(api.folderNames, {'/c': 'Harbour'});
      // The open folder shows its new name.
      expect(
        find.descendant(
          of: find.byKey(const Key('folderBack')),
          matching: find.text('Harbour'),
        ),
        findsOneWidget,
      );
      expect(tester.takeException(), isNull);
    });

    testWidgets('charts_changed_rereads_with_same_view_${ui.name}', (
      tester,
    ) async {
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      final first = api.hereArgs.last;
      // The map moves behind the sheet; the sheet keeps its own view.
      api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.hereArgs.length, greaterThan(1));
      expect(api.hereArgs.last, first);
    });

    testWidgets('mark_tooltip_${ui.name}', (tester) async {
      api.anySwitched = true;
      await pumpApp(tester, ui);
      final tips = tester
          .widgetList<Tooltip>(find.byType(Tooltip))
          .map((t) => t.message)
          .where((m) => m != null && m.startsWith('Charts'));
      expect(tips.single, endsWith('. Some charts switched off'));
    });

    for (final size in const [Size(400, 800), Size(800, 400)]) {
      testWidgets('sheet_height_at_most_half_${size.width.toInt()}x'
          '${size.height.toInt()}_${ui.name}', (tester) async {
        api.base = [
          for (var i = 0; i < 30; i++)
            here('/c/x$i.kap', ChartHereStateDto.on_),
        ];
        await pumpApp(tester, ui, size: size);
        await openSheet(tester);
        expect(tester.takeException(), isNull);
        final h = tester.getSize(find.byType(BottomSheet)).height;
        expect(h, lessThanOrEqualTo(size.height * 0.5 + 0.01));
      });
    }

    testWidgets('row_heights_meet_floors_${ui.name}', (tester) async {
      api.anySwitched = true;
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await openSheet(tester);
      final tiles = find.descendant(of: sheet, matching: find.byType(ListTile));
      expect(tiles, findsWidgets);
      for (final e in tiles.evaluate()) {
        expect(
          tester.getSize(find.byWidget(e.widget)).height,
          greaterThanOrEqualTo(floor(ui)),
          reason: '${(e.widget as ListTile).key}',
        );
      }
      expect(
        tester.getSize(find.byKey(const Key('tidesLayerSwitch'))).height,
        greaterThanOrEqualTo(floor(ui)),
      );
      await openChoice(tester);
      for (final e
          in find
              .descendant(of: sheet, matching: find.byType(ListTile))
              .evaluate()) {
        expect(
          tester.getSize(find.byWidget(e.widget)).height,
          greaterThanOrEqualTo(floor(ui)),
          reason: '${(e.widget as ListTile).key}',
        );
      }
      await tester.tap(find.byKey(const Key('showingBack')));
      await tester.pumpAndSettle();
      final folderRow = find.byKey(const Key('folderRow_/c'));
      expect(tester.getSize(folderRow).height, greaterThanOrEqualTo(floor(ui)));
      final sw = tester.getSize(find.byKey(const Key('folderEye_/c')));
      expect(sw.height, greaterThanOrEqualTo(ui == UiSize.compact ? 40 : 48));
      // The rows of an open folder too.
      await tester.tap(folderRow);
      await tester.pumpAndSettle();
      for (final e
          in find
              .descendant(of: sheet, matching: find.byType(ListTile))
              .evaluate()) {
        expect(
          tester.getSize(find.byWidget(e.widget)).height,
          greaterThanOrEqualTo(floor(ui)),
          reason: '${(e.widget as ListTile).key}',
        );
      }
    });

    testWidgets('night_has_no_white_${ui.name}', (tester) async {
      const white = Color(0xFFFFFFFF);
      api.anySwitched = true;
      api.activeGroup = 'g1';
      await pumpApp(tester, ui, size: const Size(800, 2400));
      await setColourMode(tester, ColourModeDto.night);
      await openSheet(tester);
      expect(sheet, findsOneWidget);
      void check(Color? c, String what) {
        if (c == null) return;
        expect(c, isNot(white), reason: what);
        expect(c.r, greaterThanOrEqualTo(c.g), reason: what);
        expect(c.r, greaterThanOrEqualTo(c.b), reason: what);
      }

      final texts = tester.widgetList<RichText>(
        find.descendant(of: sheet, matching: find.byType(RichText)),
      );
      expect(texts, isNotEmpty);
      for (final t in texts) {
        check(t.text.style?.color, '"${t.text.toPlainText()}"');
      }
      for (final e
          in find
              .descendant(of: sheet, matching: find.byType(Icon))
              .evaluate()) {
        final icon = e.widget as Icon;
        check(icon.color ?? IconTheme.of(e).color, 'icon ${icon.icon}');
      }
    });

    // The open folder and the rename dialog, at Linux density, at night:
    // floors hold and nothing is white.
    testWidgets('open_folder_and_rename_night_linux_${ui.name}', (
      tester,
    ) async {
      const white = Color(0xFFFFFFFF);
      await pumpApp(tester, ui, linux: true, size: const Size(800, 2400));
      await setColourMode(tester, ColourModeDto.night);
      await openSheet(tester);
      await tester.tap(find.byKey(const Key('folderRow_/c')));
      await tester.pumpAndSettle();
      void check(Color? c, String what) {
        if (c == null) return;
        expect(c, isNot(white), reason: what);
        expect(c.r, greaterThanOrEqualTo(c.g), reason: what);
        expect(c.r, greaterThanOrEqualTo(c.b), reason: what);
      }

      void checkColours(Finder within) {
        final texts = tester.widgetList<RichText>(
          find.descendant(of: within, matching: find.byType(RichText)),
        );
        expect(texts, isNotEmpty);
        for (final t in texts) {
          check(t.text.style?.color, '"${t.text.toPlainText()}"');
        }
        for (final e
            in find
                .descendant(of: within, matching: find.byType(Icon))
                .evaluate()) {
          final icon = e.widget as Icon;
          check(icon.color ?? IconTheme.of(e).color, 'icon ${icon.icon}');
        }
      }

      for (final e
          in find
              .descendant(of: sheet, matching: find.byType(ListTile))
              .evaluate()) {
        expect(
          tester.getSize(find.byWidget(e.widget)).height,
          greaterThanOrEqualTo(floor(ui)),
          reason: '${(e.widget as ListTile).key}',
        );
      }
      final rename = find.byKey(const Key('folderRename'));
      // A tap target: 40 px in Compact, 48 in Comfortable.
      final target = ui == UiSize.compact ? 40.0 : 48.0;
      expect(tester.getSize(rename).height, greaterThanOrEqualTo(target));
      expect(tester.getSize(rename).width, greaterThanOrEqualTo(target));
      checkColours(sheet);
      await tester.tap(rename);
      await tester.pumpAndSettle();
      final dialog = find.byType(AlertDialog);
      expect(dialog, findsOneWidget);
      expect(tester.takeException(), isNull);
      expect(
        tester.getSize(find.byKey(const Key('folderNameSave'))).height,
        greaterThanOrEqualTo(target),
      );
      expect(
        tester.getSize(find.byKey(const Key('folderNameField'))).height,
        greaterThanOrEqualTo(40),
      );
      checkColours(dialog);
      final bg = tester.widget<Material>(
        find.descendant(of: dialog, matching: find.byType(Material)).first,
      );
      check(bg.color, 'dialog background');
    });

    for (final kind in GroupNoticeKind.values) {
      testWidgets('group_notices_shown_${kind.name}_${ui.name}', (
        tester,
      ) async {
        await pumpApp(tester, ui);
        api.notice = GroupNoticeDto(kind: kind, name: 'Gulf');
        api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 500));
        final text = kind == GroupNoticeKind.gone
            ? 'Group Gulf is gone: showing all charts'
            : "Group Gulf can't be read: showing all charts";
        expect(find.text(text), findsOneWidget);
        // Once per notice.
        expect(api.notice, isNull);
        api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 500));
        expect(find.text(text), findsOneWidget);
      });
    }

    // The sheet sets its own row height; the theme's row text stays.
    testWidgets('sheet_rows_have_row_title_size_${ui.name}', (tester) async {
      await pumpApp(tester, ui);
      await openSheet(tester);
      final size = ui == UiSize.compact ? 16.0 : 22.0;
      for (final label in ['Tides', 'Showing', 'Chart settings']) {
        final text = tester.renderObject<RenderParagraph>(find.text(label));
        expect(text.text.style!.fontSize, size, reason: label);
      }
    });
  }
}
