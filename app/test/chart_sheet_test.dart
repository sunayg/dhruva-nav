// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_sheet.dart';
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
import 'helpers/open_settings_row.dart';
import 'helpers/set_colour_mode.dart';
import 'plugin_ui_support.dart' show installInto, manifestOf, offerOf, ringsId;

/// "Charts here" from [base], with what was switched off, as the engine does.
class _Api extends FakeEngineApi {
  List<ChartHereDto> base = [];
  final onCalls = <(String, bool)>[];
  int reads = 0;

  /// When set, [chartsUnder] waits for these, one per call.
  List<Completer<Map<String, String>>>? gates;

  /// When set, a switch's save waits for it.
  Completer<void>? saveGate;

  @override
  Future<void> setFolderOn(String folder, bool on) async {
    await saveGate?.future;
    if (failFolder case final e?) {
      failFolder = null;
      throw e;
    }
    final paths = base.where((c) => c.folder == folder).map((c) => c.info.path);
    on ? switchedOff.removeAll(paths) : switchedOff.addAll(paths);
    await super.setFolderOn(folder, on);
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
          folderTotal: c.folderTotal,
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
  int total = 1,
}) => ChartHereDto(
  folderTotal: total,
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
          body: ChartsPanel(api: api, camera: camera, onGetCharts: onGetCharts),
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
    // The second chart is off the screen: the engine counts it.
    api.base = [here('/c/sea/s.kap', total: 2)];
    await pumpPanel(tester);
    expect(says(row('/c/sea'), '1 chart'), findsOneWidget);
    await tester.tap(row('/c/sea'));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('chartRow_/c/sea/s.kap')), findsOneWidget);
  });

  testWidgets('a hidden folder can be read at night', (tester) async {
    api.switchedOff.addAll(['/c/harbour/a.kap', '/c/harbour/b.kap']);
    await pumpPanel(tester, mode: ColourModeDto.night);
    expect(tester.widget<Switch>(sw('/c/harbour')).value, isFalse);
    final title = tester.widget<Text>(says(row('/c/harbour'), 'harbour'));
    expect(title.style?.color, nightRed);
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
      Theme.of(tester.element(row('/c/harbour'))).hintColor,
    );
    expect(
      tester.getTopLeft(row('/c/harbour')).dy,
      lessThan(tester.getTopLeft(row('/c/sea')).dy),
    );
  });

  for (final density in UiDensity.values) {
    testWidgets('a switch and its line move before the save ${density.name}', (
      tester,
    ) async {
      api.switchedOff.add('/c/harbour/a.kap');
      await pumpPanel(tester, density: density);
      bool value() => tester.widget<Switch>(sw('/c/harbour')).value;
      expect(says(row('/c/harbour'), '2 charts, 1 hidden'), findsOneWidget);
      api.saveGate = Completer();
      await tester.tap(sw('/c/harbour'));
      await tester.pump();
      expect(api.folderCalls, isEmpty, reason: 'not saved yet');
      expect(value(), isFalse);
      expect(says(row('/c/harbour'), '2 charts'), findsOneWidget);
      // A second tap before the save is done: the last one wins.
      await tester.tap(sw('/c/harbour'));
      await tester.pump();
      expect(value(), isTrue);
      api.saveGate!.complete();
      await tester.pumpAndSettle();
      expect(api.folderCalls, [('/c/harbour', false), ('/c/harbour', true)]);
      expect(value(), isTrue);
      expect(find.byKey(const Key('saveFailed')), findsNothing);
    });

    testWidgets('a failed save puts the switch back and says so '
        '${density.name}', (tester) async {
      await pumpPanel(tester, density: density);
      bool value() => tester.widget<Switch>(sw('/c/harbour')).value;
      api
        ..saveGate = Completer()
        ..failFolder = const BridgeError(
          kind: BridgeErrorKind.store,
          message: 'disk full',
        );
      await tester.tap(sw('/c/harbour'));
      await tester.pump();
      expect(value(), isFalse);
      api.saveGate!.complete();
      await tester.pumpAndSettle();
      expect(value(), isTrue);
      expect(find.text('Could not save. Nothing changed.'), findsOneWidget);
    });
  }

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
    expect(
      says(row('/c/harbour'), '2 charts · Covered by top'),
      findsOneWidget,
    );
    expect(says(row('/c/far'), 'Zoom in to see'), findsOneWidget);
    // One of them off: the drawn one still says what lies over it.
    await tester.tap(row('/c/harbour'));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('chartSwitch_/c/harbour/a.kap')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('folderBack')));
    await tester.pumpAndSettle();
    expect(
      says(row('/c/harbour'), '2 charts, 1 hidden · Covered by top'),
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

  testWidgets('single charts: code, place and scale, CM93', (tester) async {
    api.base = [
      here('/c/x/a.kap', name: 'Solent', place: 'Cowes', scale: 8530),
      here('/c/x/b.kap', name: 'Ocean', place: 'Ryde', scale: 10000000),
      here('/c/x/c.kap', name: 'Ocean', place: 'Ryde'),
      here('/c/x/CM93', name: 'CM93', kind: ChartKindDto.cm93),
    ];
    await pumpPanel(tester);
    await tester.tap(row('/c/x'));
    await tester.pumpAndSettle();
    expect(find.text('a · Cowes · 1:8,530'), findsOneWidget);
    expect(find.text('b · Ryde · 1:10,000,000'), findsOneWidget);
    expect(find.text('c · Ryde · 1:50,000'), findsOneWidget);
    expect(find.text('CM93 (not official)'), findsOneWidget);
    await tester.tap(find.byKey(const Key('chartSwitch_/c/x/a.kap')));
    await tester.pumpAndSettle();
    expect(api.onCalls, [('/c/x/a.kap', false)]);
  });

  testWidgets('a chart known by its code is titled by its place', (
    tester,
  ) async {
    api.base = [
      here('/c/x/US5PVDCB.000', name: 'US5PVDCB', place: 'Wakefield'),
      here(
        '/c/x/US5PVDBB.000',
        name: 'US5PVDBB',
        state: ChartHereStateDto.zoomIn,
      ),
    ];
    await pumpPanel(tester);
    await tester.tap(row('/c/x'));
    await tester.pumpAndSettle();
    final a = find.byKey(const Key('chartRow_/c/x/US5PVDCB.000'));
    expect(says(a, 'Wakefield'), findsOneWidget);
    expect(says(a, 'US5PVDCB · 1:50,000'), findsOneWidget);
    // No place near: the code is the title, and is not said twice.
    final b = find.byKey(const Key('chartRow_/c/x/US5PVDBB.000'));
    expect(says(b, 'US5PVDBB'), findsOneWidget);
    expect(says(b, '1:50,000 · Zoom in to see'), findsOneWidget);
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
        findsNothing,
      );
      // The panel says it instead while it is open.
      await tester.tap(button);
      await tester.pumpAndSettle();
      expect(card, findsNothing);
      expect(find.text('All charts here are hidden'), findsOneWidget);
      await tester.tap(find.byKey(const Key('chartPanelClose')));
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
      // The rows keep the margin of every other page, on both sides.
      final page = tester.getRect(find.byKey(const Key('sidebar')));
      final pad = DhruvaSizes.of(tester.element(row('/c/harbour'))).pagePad;
      final words = find.descendant(
        of: row('/c/harbour'),
        matching: find.byType(Text),
      );
      expect(tester.getRect(words.first).left - page.left, closeTo(pad, 1.5));
      final toggle = find.descendant(
        of: row('/c/harbour'),
        matching: find.byType(Switch),
      );
      expect(page.right - tester.getRect(toggle).right, closeTo(pad, 1.5));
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

  for (final density in UiDensity.values) {
    testWidgets('it holds only the folders: nothing else ${density.name}', (
      tester,
    ) async {
      await installInto(api, offerOf(manifest: manifestOf()));
      api
        ..pluginLayerList = [rangeRings(stopped: true)]
        ..installed = [
          const InstalledPackDto(
            folder: '/c/harbour',
            sourceId: 'osm-kap',
            packId: 'p',
            attribution: '© OpenStreetMap contributors',
            licence: 'CC BY-SA 2.0',
          ),
        ];
      await pumpPanel(tester, density: density, size: const Size(400, 2000));
      expect(row('/c/harbour'), findsOneWidget);
      expect(find.byType(Switch), findsNWidgets(2));
      expect(find.byType(Slider), findsNothing);
      for (final words in [
        'Tides',
        'Layers',
        'More',
        'Range rings',
        'Chart settings',
        'Chart credits',
        'OpenStreetMap',
      ]) {
        expect(find.textContaining(words), findsNothing, reason: words);
      }
    });
  }

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final (name, size) in [
      ('phone', const Size(400, 900)),
      ('wide', const Size(1280, 800)),
    ]) {
      testWidgets('My charts, Show: the chart with the panel open '
          '$name ${ui.name}', (tester) async {
        api.dirs = ['/c/sea'];
        api.chartList = [here('/c/sea/s.kap').info];
        await pumpApp(tester, ui, size: size);
        await tester.pumpAndSettle();
        // Wide, the menu is already there beside the chart.
        if (name == 'phone') {
          await tester.tap(find.byKey(const Key('menuButton')));
          await tester.pumpAndSettle();
        }
        await tester.tap(find.byKey(const Key('menuPlace_settings')));
        await tester.pumpAndSettle();
        await openSettingsRow(tester, 'charts');
        await tester.tap(find.byKey(const Key('setRow0')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('showSet')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('chartFolderPage')), findsNothing);
        expect(find.byKey(const Key('myChartsPage')), findsNothing);
        expect(find.text('Charts on screen'), findsOneWidget);
        expect(find.byKey(const Key('groupSheet')), findsOneWidget);
      });
    }
  }

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    testWidgets('the sheet does not dim the chart ${ui.name}', (tester) async {
      await pumpApp(tester, ui);
      await tester.pumpAndSettle();
      await tester.tap(button);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('groupSheet')), findsOneWidget);
      for (final b in tester.widgetList<ModalBarrier>(
        find.byType(ModalBarrier),
      )) {
        expect(b.color?.a ?? 0, 0);
      }
      expect(
        find.byType(AnimatedModalBarrier),
        findsNothing,
        reason: 'a colour would fade in',
      );
    });

    testWidgets('wide: an opened folder has one back arrow ${ui.name}', (
      tester,
    ) async {
      await pumpApp(tester, ui, size: const Size(1280, 800));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('menuPlace_charts')));
      await tester.pumpAndSettle();
      // Rows start where the header's arrow does.
      final back = find.byKey(const Key('backButton'));
      final arrow = tester.getTopLeft(
        find.descendant(of: back, matching: find.byType(Icon)),
      );
      final words = tester.getTopLeft(says(row('/c/harbour'), '2 charts'));
      expect(words.dx, moreOrLessEquals(arrow.dx, epsilon: 4));
      await tester.tap(row('/c/harbour'));
      await tester.pumpAndSettle();
      expect(find.byIcon(Icons.arrow_back), findsNothing);
      expect(find.byKey(const Key('folderName')), findsOneWidget);
      await tester.tap(back);
      await tester.pumpAndSettle();
      expect(row('/c/harbour'), findsOneWidget);
      expect(find.text('Charts on screen'), findsOneWidget);
      // Once more: back to the menu.
      await tester.tap(back);
      await tester.pumpAndSettle();
      expect(find.text('Charts on screen'), findsNothing);
    });
  }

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
