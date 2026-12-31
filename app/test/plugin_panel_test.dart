// SPDX-License-Identifier: GPL-3.0-or-later

// Plugin panels: every widget kind, in both sizes and Night; big trees stay
// lazy; actions go to the engine; the Menu rows; beside the chart or a sheet.

import 'dart:async';
import 'dart:ui' show GestureSettings, Tristate;

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/off_frame.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/plugins/panel_widgets.dart' show flattenPanel;
import 'package:dhruva/plugins/place_pick.dart';
import 'package:dhruva/plugins/plugin_settings_page.dart';
import 'package:dhruva/plugins/plugins_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:dhruva/theme.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugins/weather_support.dart' as w;
import 'plugin_ui_support.dart';
import 'helpers/menu_pages.dart';

const _panel = 'main';

UiNodeDto n(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
  String? text,
  TextStyleDto? textStyle,
  QuantityDto? quantity,
  double? number,
  double? min,
  double? max,
  double? step,
  bool? slider,
  List<UiFactDto> facts = const [],
  List<String> columns = const [],
  List<List<String>> rows = const [],
  UiChartDto? chart,
  int? job,
  double? fraction,
  PluginLevelDto? level,
  bool? on,
  List<String> options = const [],
  int? selected,
  int? maxLen,
  int? utcMs,
  LatLonDto? at,
  ButtonStyleDto? buttonStyle,
  GeoBoxDto? area,
  List<List<UiCellDto>> cells = const [],
  String? off,
  String? placeName,
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  text: text,
  textStyle: textStyle,
  quantity: quantity,
  number: number,
  min: min,
  max: max,
  step: step,
  slider: slider,
  facts: facts,
  columns: columns,
  rows: rows,
  chart: chart,
  job: job,
  fraction: fraction,
  level: level,
  on_: on,
  options: options,
  selected: selected,
  maxLen: maxLen,
  utcMs: utcMs,
  at: at,
  buttonStyle: buttonStyle,
  area: area,
  cells: cells,
  off: off,
  placeName: placeName,
  hints: const [],
  pickRows: const [],
);

/// One of every kind.
UiNodeDto everyKind() => n(
  'root',
  UiKindDto.column,
  children: [
    n(
      'sec',
      UiKindDto.section,
      label: 'Section title',
      children: [
        n(
          'txt',
          UiKindDto.text,
          text: 'Body words',
          textStyle: TextStyleDto.body,
        ),
        n(
          'cap',
          UiKindDto.text,
          text: 'Caption words',
          textStyle: TextStyleDto.caption,
        ),
        n(
          'head',
          UiKindDto.text,
          text: 'Heading words',
          textStyle: TextStyleDto.heading,
        ),
        n(
          'warn',
          UiKindDto.text,
          text: 'Warning words',
          textStyle: TextStyleDto.warning,
        ),
      ],
    ),
    n('div', UiKindDto.divider),
    n(
      'row',
      UiKindDto.row,
      children: [
        n('r1', UiKindDto.text, text: 'In a row'),
        n('r2', UiKindDto.button, label: 'Row button'),
      ],
    ),
    n(
      'val',
      UiKindDto.value,
      label: 'Distance',
      number: 12.34,
      quantity: QuantityDto.distanceNm,
    ),
    n(
      'facts',
      UiKindDto.facts,
      facts: const [UiFactDto(label: 'Fact label', value: 'Fact value')],
    ),
    n(
      'tab',
      UiKindDto.table,
      columns: const ['Col A', 'Col B'],
      rows: const [
        ['a1', 'b1'],
        ['a2', 'b2'],
      ],
    ),
    n(
      'chart',
      UiKindDto.chart,
      chart: const UiChartDto(
        kind: UiChartKindDto.line,
        x: UiAxisDto.time,
        series: [
          UiSeriesDto(
            name: 'Wind',
            points: [
              UiPointDto(x: 0, y: 1),
              UiPointDto(x: 1, y: 3),
              UiPointDto(x: 2, y: 2),
            ],
          ),
        ],
      ),
    ),
    n('prog', UiKindDto.progress, job: 7, fraction: 0.4, text: 'Working'),
    n(
      'stat',
      UiKindDto.status,
      level: PluginLevelDto.warning,
      text: 'Status words',
    ),
    n('tog', UiKindDto.toggle, label: 'Toggle label', on: true),
    n(
      'cho',
      UiKindDto.choice,
      label: 'Choice label',
      options: const ['One', 'Two'],
      selected: 1,
    ),
    n(
      'many',
      UiKindDto.choice,
      label: 'Long choice',
      options: const ['One', 'Two', 'Three', 'Four', 'Five', 'Six'],
      selected: 1,
    ),
    n(
      'numslide',
      UiKindDto.number,
      label: 'Slider label',
      number: 2,
      min: 0,
      max: 5,
      step: 1,
      quantity: QuantityDto.count,
      slider: true,
    ),
    n(
      'numbox',
      UiKindDto.number,
      label: 'Box label',
      number: 3,
      min: 0,
      max: 5,
      step: 1,
      quantity: QuantityDto.speedKn,
      slider: false,
    ),
    n(
      'tf',
      UiKindDto.textField,
      label: 'Text label',
      text: 'typed',
      maxLen: 20,
    ),
    n('dt', UiKindDto.dateTime, label: 'When label', utcMs: 1766000000000),
    n(
      'pos',
      UiKindDto.position,
      label: 'Where label',
      at: const LatLonDto(lat: 18.5, lon: 72.5),
    ),
    n('file', UiKindDto.file, label: 'File label', text: 'grib.grb2'),
    n(
      'go',
      UiKindDto.button,
      label: 'Go button',
      buttonStyle: ButtonStyleDto.primary,
    ),
    n(
      'stop',
      UiKindDto.button,
      label: 'Stop button',
      buttonStyle: ButtonStyleDto.danger,
    ),
  ],
);

/// The menu row of the rings panel.
const panelRowKey = Key('menuExtra_$ringsId/$_panel');

/// Taps [key] in the chart's menu: in the sheet the Menu button opens
/// (narrow windows) or in the sidebar, where the menu always is (wide).
Future<void> tapInMenu(WidgetTester tester, Key key) async {
  // A plugin's panel beside the chart folds the sidebar.
  final folded = find.byKey(const Key('sidebarOpen')).hitTestable();
  if (folded.evaluate().isNotEmpty) {
    await tester.tap(folded);
    await tester.pumpAndSettle();
  }
  final menu = find.byKey(const Key('menuButton')).hitTestable();
  if (menu.evaluate().isNotEmpty) {
    await tester.tap(menu);
    await tester.pumpAndSettle();
  }
  await tester.ensureVisible(find.byKey(key));
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(key));
}

/// The panel over the chart, with a plugin's panel in it.
final _pluginPanel = find.ancestor(
  of: find.byType(PluginPanelView),
  matching: find.byKey(const Key('chartPanel')),
);

void main() {
  late FakeEngineApi api;

  setUp(() async {
    api = FakeEngineApi();
    await installInto(api, offerOf());
  });
  tearDown(() => api.close());

  Widget view({
    BearingMode bearings = BearingMode.trueOnly,
    VoidCallback? onClose,
    PickPlace? pickPlace,
  }) => PluginPanelView(
    api: api,
    plugin: ringsId,
    pluginName: 'Range rings',
    panel: _panel,
    title: 'Rings panel',
    bearings: bearings,
    onClose: onClose,
    pickPlace: pickPlace,
  );

  eachVariant('every UiKind renders in both sizes and Night without white', (
    tester,
    v,
  ) async {
    api.panels[(ringsId, _panel)] = everyKind();
    await pumpPage(
      tester,
      v,
      Scaffold(body: view()),
      view: const Size(420, 4000),
    );
    for (final s in [
      'Section title',
      'Body words',
      'Caption words',
      'Heading words',
      'Warning words',
      'In a row',
      'Row button',
      'Distance',
      'Fact label',
      'Fact value',
      'Col A',
      'b2',
      'Wind',
      'Working',
      'Cancel',
      'Status words',
      'Toggle label',
      'Choice label',
      'Slider label',
      'Box label',
      'Text label',
      'When label',
      'Where label',
      'File label',
      'grib.grb2',
      'Go button',
      'Stop button',
    ]) {
      expect(find.textContaining(s), findsWidgets, reason: s);
    }
    expectFloor(tester, v.floor, 'panel ${v.name}');
    await expectNoWhite(tester, v);
  });

  testWidgets('values are shown by quantity in the right units', (
    tester,
  ) async {
    api.panels[(ringsId, _panel)] = n(
      'root',
      UiKindDto.column,
      children: [
        n(
          'd',
          UiKindDto.value,
          label: 'Dist',
          number: 12.34,
          quantity: QuantityDto.distanceNm,
        ),
        n(
          's',
          UiKindDto.value,
          label: 'Speed',
          number: 6.25,
          quantity: QuantityDto.speedKn,
        ),
        n(
          'dep',
          UiKindDto.value,
          label: 'Depth',
          number: 4.5,
          quantity: QuantityDto.depthM,
        ),
        n(
          'p',
          UiKindDto.value,
          label: 'Press',
          number: 1013.4,
          quantity: QuantityDto.pressureHpa,
        ),
        n(
          't',
          UiKindDto.value,
          label: 'Temp',
          number: 21.55,
          quantity: QuantityDto.temperatureC,
        ),
        n(
          'h',
          UiKindDto.value,
          label: 'Dur',
          number: 2.5,
          quantity: QuantityDto.durationH,
        ),
        n(
          'c',
          UiKindDto.value,
          label: 'Cnt',
          number: 3,
          quantity: QuantityDto.count,
        ),
        n(
          'b',
          UiKindDto.value,
          label: 'Brg',
          number: 45,
          quantity: QuantityDto.bearingDegTrue,
        ),
      ],
    );
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day),
        home: Scaffold(body: view()),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    for (final s in [
      '12.3 nm',
      '6.3 kn',
      '4.5 m',
      '1013 hPa',
      '21.6 °C',
      '2 h 30 min',
      '3',
      '045°T',
    ]) {
      expect(find.text(s), findsOneWidget, reason: s);
    }
  });

  testWidgets('bearings follow the Bearings setting', (tester) async {
    api.panels[(ringsId, _panel)] = n(
      'root',
      UiKindDto.column,
      children: [
        n(
          'b',
          UiKindDto.value,
          label: 'Brg',
          number: 45,
          quantity: QuantityDto.bearingDegTrue,
        ),
      ],
    );
    api.fix = const PositionFixDto(
      pos: LatLonDto(lat: 18.92, lon: 72.83),
      sogKn: 1,
      cogDeg: 1,
      accuracyM: 5,
      timeMs: 1766000000000,
      source: FixSourceDto.device,
    );
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day),
        home: Scaffold(body: view(bearings: BearingMode.both)),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.textContaining('°T / '), findsOneWidget);
    expect(find.textContaining('°M'), findsOneWidget);
    expect(api.magneticBearingCalls, isNotEmpty);
  });

  testWidgets(
    'deep or large trees never reach the app: 2,000 nodes build lazily',
    (tester) async {
      api.panels[(ringsId, _panel)] = n(
        'root',
        UiKindDto.column,
        children: [
          n(
            'sec',
            UiKindDto.section,
            label: 'Big',
            children: [
              for (var i = 0; i < 2000; i++)
                n('t$i', UiKindDto.text, text: 'Line number $i'),
            ],
          ),
        ],
      );
      PanelStats.built = 0;
      tester.view.physicalSize = const Size(420, 700);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        MaterialApp(
          theme: DhruvaTheme.of(ColourModeDto.day),
          home: Scaffold(body: view()),
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      expect(PanelStats.built, lessThan(100));
      expect(find.textContaining('Line number 0'), findsOneWidget);
      expect(find.text('Line number 1999'), findsNothing);
      // Scrolling to the end builds the end.
      await tester.dragUntilVisible(
        find.text('Line number 1999'),
        find.byType(ListView),
        const Offset(0, -2000),
        maxIteration: 400,
      );
      expect(find.text('Line number 1999'), findsOneWidget);
    },
  );

  testWidgets('panel text is plain: markup and links are shown as they are', (
    tester,
  ) async {
    const raw = '**bold** [link](http://example.org) <b>x</b>';
    api.panels[(ringsId, _panel)] = n(
      'root',
      UiKindDto.column,
      children: [n('t', UiKindDto.text, text: raw)],
    );
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day),
        home: Scaffold(body: view()),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text(raw), findsOneWidget);
    expect(find.byType(RichText), isNot(findsNothing));
  });

  testWidgets('button tap sends pluginUi, and so do the inputs', (
    tester,
  ) async {
    api.panels[(ringsId, _panel)] = everyKind();
    tester.view.physicalSize = const Size(420, 4000);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day),
        home: Scaffold(body: view()),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));

    await tester.tap(find.text('Go button'));
    await tester.pump();
    expect(api.uiActions.last.plugin, ringsId);
    expect(api.uiActions.last.panel, _panel);
    expect(api.uiActions.last.node, 'go');
    expect(api.uiActions.last.action.kind, UiActionKind.press);

    await tester.tap(find.byType(Switch).first);
    await tester.pump();
    expect(api.uiActions.last.node, 'tog');
    expect(api.uiActions.last.action.kind, UiActionKind.setBool);
    expect(api.uiActions.last.action.on_, false);

    await tester.enterText(find.widgetWithText(TextField, 'typed'), 'hello');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
    expect(api.uiActions.last.node, 'tf');
    expect(api.uiActions.last.action.kind, UiActionKind.setText);
    expect(api.uiActions.last.action.text, 'hello');

    await tester.tap(find.text('Choose file'));
    await tester.pump();
    expect(api.uiActions.last.node, 'file');
    expect(api.uiActions.last.action.kind, UiActionKind.press);
  });

  testWidgets('position is picked: the place and its name go to the plugin', (
    tester,
  ) async {
    api.panels[(ringsId, _panel)] = n(
      'root',
      UiKindDto.column,
      children: [n('pos', UiKindDto.position, label: 'Where')],
    );
    final asked = <String>[];
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day),
        home: Scaffold(
          body: view(
            pickPlace: (node) async {
              asked.add(node);
              return const (at: LatLonDto(lat: 10, lon: 20), name: 'Harbour');
            },
          ),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('Not set'), findsOneWidget);
    expect(find.text('Use chart centre'), findsNothing);
    await tester.tap(find.text('Pick'));
    await tester.pump();
    expect(asked, ['pos']);
    final a = api.uiActions.last;
    expect(a.node, 'pos');
    expect(a.action.kind, UiActionKind.setPosition);
    expect(a.action.at, const LatLonDto(lat: 10, lon: 20));
    expect(a.action.name, 'Harbour');
  });

  testWidgets('a set position shows its name, else degrees and minutes', (
    tester,
  ) async {
    const at = LatLonDto(lat: 18.5, lon: -72.25);
    api.panels[(ringsId, _panel)] = n(
      'root',
      UiKindDto.column,
      children: [
        n(
          'a',
          UiKindDto.position,
          label: 'From',
          at: at,
          placeName: 'Harbour Bay',
        ),
        n('b', UiKindDto.position, label: 'To', at: at),
      ],
    );
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day),
        home: Scaffold(body: view()),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('Harbour Bay'), findsOneWidget);
    // It may break only between the two, never before a letter.
    expect(find.text('18°30.00′\u00a0N 072°15.00′\u00a0W'), findsOneWidget);
  });

  eachVariant('no grey in a plugin panel at Night', (tester, v) async {
    api.panels[(ringsId, _panel)] = everyKind();
    await pumpPage(
      tester,
      v,
      Scaffold(body: view()),
      view: const Size(420, 4000),
    );
    await expectNoGrey(tester, v);
    // And off.
    api.panels[(ringsId, _panel)] = n(
      'root',
      UiKindDto.column,
      children: [
        n(
          'c',
          UiKindDto.choice,
          label: 'Model',
          options: const ['One', 'Two'],
          selected: 0,
          off: 'Not now',
        ),
        n(
          'm',
          UiKindDto.choice,
          label: 'Long',
          options: const ['One', 'Two', 'Three', 'Four', 'Five', 'Six'],
          selected: 0,
          off: 'Not now',
        ),
      ],
    );
    api.emitPluginEvent(
      const PluginEventDto(
        kind: PluginEventKind.panelChanged,
        plugin: ringsId,
        panel: _panel,
        extensions: [],
        names: [],
      ),
    );
    await tester.pumpAndSettle();
    await expectNoGrey(tester, v);
  });

  group('greyed-out controls', () {
    /// One of each input, all off; [why] on each.
    List<UiNodeDto> inputs(String? why) => [
      n('go', UiKindDto.button, label: 'Go button', off: why),
      n('tog', UiKindDto.toggle, label: 'Toggle', on: true, off: why),
      n(
        'cho',
        UiKindDto.choice,
        label: 'Choice',
        options: const ['One', 'Two', 'Three', 'Four', 'Five', 'Six'],
        selected: 0,
        off: why,
      ),
      n(
        'seg',
        UiKindDto.choice,
        label: 'Short',
        options: const ['One', 'Two'],
        selected: 0,
        off: why,
      ),
      n(
        'sl',
        UiKindDto.number,
        label: 'Slider',
        number: 2,
        min: 0,
        max: 5,
        slider: true,
        off: why,
      ),
      n(
        'num',
        UiKindDto.number,
        label: 'Box',
        number: 2,
        min: 0,
        max: 5,
        slider: false,
        off: why,
      ),
      n('tf', UiKindDto.textField, label: 'Text', text: 'typed', off: why),
      n('dt', UiKindDto.dateTime, label: 'When', off: why),
      n('pos', UiKindDto.position, label: 'Where', off: why),
      n('area', UiKindDto.area, label: 'Area', off: why),
      n('file', UiKindDto.file, label: 'File', off: why),
    ];

    const controls = {
      'go': Key('panelButton_go'),
      'tog': Key('panelSwitch_tog'),
      'cho': Key('choiceSegment_cho_0'),
      'seg': Key('choiceSegment_seg_1'),
      'sl': Key('panelSlider_sl'),
      'num': Key('panelNumber_num'),
      'tf': Key('panelText_tf'),
      'dt': Key('panelDate_dt'),
      'pos': Key('panelPosition_pos'),
      'area': Key('areaDraw_area'),
      'area2': Key('areaTypeButton_area'),
      'file': Key('panelFile_file'),
    };

    eachVariant('each input that is off does nothing and says why', (
      tester,
      v,
    ) async {
      final semantics = tester.ensureSemantics();
      api.panels[(ringsId, _panel)] = n(
        'root',
        UiKindDto.column,
        children: inputs('Set To first'),
      );
      var picks = 0;
      await pumpPage(
        tester,
        v,
        Scaffold(
          body: PluginPanelView(
            api: api,
            plugin: ringsId,
            pluginName: 'Range rings',
            panel: _panel,
            bearings: BearingMode.trueOnly,
            pickPlace: (_) async {
              picks++;
              return null;
            },
            pickArea: (_) async {
              picks++;
              return null;
            },
          ),
        ),
        view: const Size(420, 3000),
      );
      expect(find.text('Set To first'), findsNWidgets(11));
      for (final e in controls.entries) {
        final f = find.byKey(e.value);
        expect(f, findsOneWidget, reason: e.key);
        final button = e.key == 'go';
        expect(
          find.ancestor(of: f, matching: find.byType(OffFrame)),
          button ? findsNothing : findsOneWidget,
          reason: '${e.key} and its dashed border',
        );
        await tester.tap(f, warnIfMissed: false);
        await tester.pumpAndSettle();
        if (button) {
          expect(
            find.ancestor(
              of: f,
              matching: find.byWidgetPredicate(
                (w) =>
                    w is Semantics &&
                    w.properties.enabled == false &&
                    w.properties.label == 'Off: Set To first',
              ),
            ),
            findsOneWidget,
          );
          continue;
        }
        final node = tester.getSemantics(
          find.ancestor(of: f, matching: find.byType(OffFrame)),
        );
        expect(node.flagsCollection.isEnabled, Tristate.isFalse, reason: e.key);
        expect(node.label, contains('Off: Set To first'), reason: e.key);
      }
      await tester.drag(
        find.byKey(controls['sl']!),
        const Offset(100, 0),
        warnIfMissed: false,
      );
      await tester.pumpAndSettle();
      expect(api.uiActions, isEmpty);
      expect(picks, 0);
      expect(find.byType(DatePickerDialog), findsNothing);
      expect(find.byKey(const Key('areaSouth_area')), findsNothing);
      expectFloor(tester, v.floor, 'off ${v.name}');
      await expectNoWhite(tester, v);
      semantics.dispose();
    });

    testWidgets('an empty reason shows no line', (tester) async {
      api.panels[(ringsId, _panel)] = n(
        'root',
        UiKindDto.column,
        children: [n('go', UiKindDto.button, label: 'Go button', off: '')],
      );
      await tester.pumpWidget(
        MaterialApp(
          theme: DhruvaTheme.of(ColourModeDto.day),
          home: Scaffold(body: view()),
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await tester.tap(find.text('Go button'), warnIfMissed: false);
      expect(api.uiActions, isEmpty);
      expect(find.text(''), findsNothing);
    });

    for (final kind in [UiKindDto.section, UiKindDto.column, UiKindDto.row]) {
      testWidgets('off on a ${kind.name} covers all in it, reason once', (
        tester,
      ) async {
        final group = n(
          'grp',
          kind,
          label: kind == UiKindDto.section ? 'Group' : null,
          off: 'Not now',
          children: [
            // A reason of its own is not shown as well.
            n('one', UiKindDto.button, label: 'One', off: 'Own reason'),
            n(
              'in',
              UiKindDto.column,
              children: [n('two', UiKindDto.button, label: 'Two')],
            ),
            n('txt', UiKindDto.text, text: 'Just words'),
            n('run', UiKindDto.progress, job: 9, text: 'Working'),
          ],
        );
        api.panels[(ringsId, _panel)] = n(
          'root',
          UiKindDto.column,
          children: [
            group,
            n('three', UiKindDto.button, label: 'Three'),
          ],
        );
        tester.view.physicalSize = const Size(420, 1200);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          MaterialApp(
            theme: DhruvaTheme.of(ColourModeDto.day),
            home: Scaffold(body: view()),
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        expect(find.text('Not now'), findsOneWidget);
        expect(find.text('Own reason'), findsNothing);
        await tester.tap(find.text('One'), warnIfMissed: false);
        await tester.tap(find.text('Two'), warnIfMissed: false);
        await tester.pump();
        expect(api.uiActions, isEmpty);
        // Cancel is never taken away.
        await tester.tap(find.text('Cancel'));
        await tester.pump();
        expect(api.cancelledJobs, [(ringsId, 9)]);
        // What comes after the group is as before.
        await tester.tap(find.text('Three'));
        await tester.pump();
        expect(api.uiActions.single.node, 'three');
      });
    }

    test('flattenPanel carries off into the children', () {
      final items = flattenPanel(
        n(
          'root',
          UiKindDto.column,
          children: [
            n(
              's',
              UiKindDto.section,
              label: 'S',
              off: 'Why',
              children: [n('b', UiKindDto.button)],
            ),
            n('c', UiKindDto.button),
          ],
        ),
      );
      expect(
        [for (final i in items) (i.node?.id, i.off, i.reason)],
        [
          ('s', false, null),
          (null, false, 'Why'),
          ('b', true, null),
          ('c', false, null),
        ],
      );
    });
  });

  testWidgets('progress shows Cancel for a job and calls pluginCancelJob', (
    tester,
  ) async {
    api.panels[(ringsId, _panel)] = n(
      'root',
      UiKindDto.column,
      children: [
        n('a', UiKindDto.progress, job: 9, fraction: 0.5, text: 'Job nine'),
        n('b', UiKindDto.progress, text: 'No job here'),
      ],
    );
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day),
        home: Scaffold(body: view()),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('Cancel'), findsOneWidget);
    await tester.tap(find.text('Cancel'));
    await tester.pump();
    expect(api.cancelledJobs, [(ringsId, 9)]);
  });

  testWidgets(
    'a panel update from the plugin shows, and a stopped panel says so',
    (tester) async {
      api.panels[(ringsId, _panel)] = n(
        'root',
        UiKindDto.column,
        children: [n('t', UiKindDto.text, text: 'First')],
      );
      await tester.pumpWidget(
        MaterialApp(
          theme: DhruvaTheme.of(ColourModeDto.day),
          home: Scaffold(body: view()),
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.text('First'), findsOneWidget);
      api.panels[(ringsId, _panel)] = n(
        'root',
        UiKindDto.column,
        children: [n('t', UiKindDto.text, text: 'Second')],
      );
      api.emitPluginEvent(
        const PluginEventDto(
          kind: PluginEventKind.panelChanged,
          plugin: ringsId,
          panel: _panel,
          extensions: [],
          names: [],
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.text('Second'), findsOneWidget);
      api.panels.remove((ringsId, _panel));
      api.emitPluginEvent(
        const PluginEventDto(
          kind: PluginEventKind.panelChanged,
          plugin: ringsId,
          panel: _panel,
          extensions: [],
          names: [],
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      expect(
        find.text('Nothing to show. The plugin may be off.'),
        findsOneWidget,
      );
    },
  );

  eachVariant('the header shows the panel\'s title', (tester, v) async {
    api.panels[(ringsId, _panel)] = n(
      'root',
      UiKindDto.column,
      children: [n('t', UiKindDto.text, text: 'Hi')],
    );
    await pumpPage(tester, v, Scaffold(body: view(onClose: () {})));
    expect(find.text('Rings panel'), findsOneWidget);
    expect(find.text('Range rings'), findsNothing);
    expectFloor(tester, v.floor, 'header ${v.name}');
    await expectNoWhite(tester, v);
  });

  group('Night: what a panel opens has no white', () {
    Future<void> pumpNight(WidgetTester tester, Variant v) async {
      api.panels[(ringsId, _panel)] = n(
        'root',
        UiKindDto.column,
        children: [
          n('dt', UiKindDto.dateTime, label: 'When', utcMs: 1766000000000),
          n(
            'cho',
            UiKindDto.choice,
            label: 'Pick',
            options: const ['One', 'Two', 'Three', 'Four', 'Five', 'Six'],
            selected: 0,
          ),
        ],
      );
      await pumpPage(tester, v, Scaffold(body: view()));
    }

    for (final linux in [false, true]) {
      for (final density in UiDensity.values) {
        final v = Variant(density, linux, ColourModeDto.night);
        testWidgets('date and time pickers [${v.name}]', (tester) async {
          if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
          await pumpNight(tester, v);
          await tester.tap(find.byKey(const Key('panelDate_dt')));
          await tester.pumpAndSettle();
          expect(find.byType(DatePickerDialog), findsOneWidget);
          await expectNoWhite(tester, v);
          await tester.tap(find.text('OK'));
          await tester.pumpAndSettle();
          expect(find.byType(TimePickerDialog), findsOneWidget);
          await expectNoWhite(tester, v);
        });
      }
    }
  });

  group('its own settings', () {
    const schema =
        '{"type":"object","properties":{"step":{"type":"integer",'
        '"title":"Ring step","default":1}}}';
    const theSwitch = Key('pluginPanelShown');
    const layers = Key('pluginLayers');
    const settings = Key('pluginPanelSettings');
    const layerSwitch = Key('pluginLayer_${ringsId}_ring');
    const opacity = Key('pluginLayerOpacity_${ringsId}_ring');
    const row = PluginPanelInfoDto(
      menu: true,
      plugin: ringsId,
      panel: _panel,
      title: 'Rings panel',
    );

    setUp(() {
      api.pluginPanelList = [row];
      api.panels[(ringsId, _panel)] = n(
        'root',
        UiKindDto.column,
        children: [n('t', UiKindDto.text, text: 'Panel body')],
      );
    });

    void withLayer() => api.pluginLayerList = const [
      PluginLayerInfoDto(
        plugin: ringsId,
        layer: 'ring',
        name: 'Ring',
        on_: true,
        opacity: 1,
        stopped: false,
        timed: false,
        timeState: 0,
      ),
    ];

    Future<void> tapKey(WidgetTester tester, Key key) async {
      await tester.ensureVisible(find.byKey(key));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(key));
      await tester.pumpAndSettle();
    }

    Future<void> pumpApp(WidgetTester tester, Size size, UiSize ui) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        DhruvaApp(key: UniqueKey(), api: api, initialSize: ui),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 100));
    }

    testWidgets('the switch is first, and brings it back after a restart', (
      tester,
    ) async {
      withLayer();
      await pumpApp(tester, const Size(500, 900), UiSize.comfortable);
      await tapInMenu(tester, panelRowKey);
      await tester.pumpAndSettle();
      expect(
        tester.getTopLeft(find.byKey(theSwitch)).dy,
        lessThan(tester.getTopLeft(find.text('Panel body')).dy),
      );
      await tapKey(tester, theSwitch);
      expect(api.pluginShown(ringsId), isFalse);
      expect(find.byKey(theSwitch), findsOneWidget);

      await pumpApp(tester, const Size(500, 900), UiSize.comfortable);
      await tapInMenu(tester, panelRowKey);
      await tester.pumpAndSettle();
      expect(
        tester.widget<SwitchListTile>(find.byKey(theSwitch)).value,
        isFalse,
      );
      await tapKey(tester, theSwitch);
      expect(api.pluginShown(ringsId), isTrue);
    });

    testWidgets('a stopped plugin keeps the switch, to hide what it drew', (
      tester,
    ) async {
      withLayer();
      api.pluginPanelList = [
        const PluginPanelInfoDto(
          menu: true,
          plugin: ringsId,
          panel: _panel,
          title: 'Rings panel',
          stopped: PluginStoppedDto(
            state: PluginStateDto.stopped,
            reason: 'crashed: boom',
            lowStorage: false,
          ),
        ),
      ];
      await pumpPage(tester, variants.first, Scaffold(body: view()));
      await tester.pumpAndSettle();
      expect(find.text('Range rings has stopped'), findsOneWidget);
      await tapKey(tester, theSwitch);
      expect(api.pluginShown(ringsId), isFalse);
    });

    testWidgets('Layers only with layers, each with on, off and opacity', (
      tester,
    ) async {
      await pumpPage(tester, variants.first, Scaffold(body: view()));
      await tester.pumpAndSettle();
      expect(find.byKey(layers), findsNothing);
      expect(find.byKey(theSwitch), findsNothing, reason: 'nothing drawn');

      withLayer();
      api.emitChartButtonsChanged();
      await tester.pumpAndSettle();
      expect(find.byKey(layerSwitch), findsNothing, reason: 'folded');
      await tapKey(tester, layers);
      // The slider runs 10% to 100%; letting go saves.
      final slider = tester.widget<Slider>(
        find.descendant(of: find.byKey(opacity), matching: find.byType(Slider)),
      );
      expect((slider.min, slider.max), (0.1, 1.0));
      slider.onChangeEnd!(0.5);
      await tester.pumpAndSettle();
      expect(api.pluginLayerList.single.opacity, 0.5);
      await tapKey(tester, layerSwitch);
      expect(api.pluginLayerList.single.on_, isFalse);
      expect(find.byKey(opacity), findsNothing);
    });

    testWidgets('a layer of a stopped plugin says (stopped)', (tester) async {
      api.pluginLayerList = const [
        PluginLayerInfoDto(
          plugin: ringsId,
          layer: 'ring',
          name: 'Ring',
          on_: true,
          opacity: 1,
          stopped: true,
          timed: false,
          timeState: 0,
        ),
      ];
      await pumpPage(tester, variants.first, Scaffold(body: view()));
      await tester.pumpAndSettle();
      await tapKey(tester, layers);
      expect(find.text('Ring (stopped)'), findsOneWidget);
    });

    testWidgets('Settings only with a form, and it opens the form', (
      tester,
    ) async {
      await pumpPage(tester, variants.first, Scaffold(body: view()));
      expect(find.byKey(settings), findsNothing);

      api.settingsSchemas[ringsId] = schema;
      api.setPluginState(ringsId, PluginStateDto.running);
      await tester.pumpAndSettle();
      await tapKey(tester, settings);
      // Inside the same panel, with a way back.
      expect(find.byType(PluginSettingsForm), findsOneWidget);
      expect(
        tester.widget<Text>(find.byKey(const Key('pluginPanelName'))).data,
        'Settings',
      );
      await tester.enterText(find.byKey(const Key('field_step')), '3');
      await tapKey(tester, const Key('pluginPanelBack'));
      expect(await api.pluginSettings(ringsId), '{"step":3}');
      expect(find.byType(PluginSettingsForm), findsNothing);
      expect(find.text('Panel body'), findsOneWidget);
    });

    testWidgets('its page under Plugins has none of the three', (tester) async {
      withLayer();
      api.settingsSchemas[ringsId] = schema;
      await pumpPage(
        tester,
        variants.first,
        PluginSettingsPage(api: api, id: ringsId),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(theSwitch), findsNothing);
      expect(find.byKey(layers), findsNothing);
      expect(find.byKey(const Key('field_step')), findsNothing);
      expect(find.text('Settings'), findsNothing);
    });

    testWidgets('a plugin with no Menu panel has them on its page', (
      tester,
    ) async {
      withLayer();
      api.settingsSchemas[ringsId] = schema;
      api.pluginPanelList = [];
      await pumpPage(
        tester,
        variants.first,
        PluginSettingsPage(api: api, id: ringsId),
      );
      await tester.pumpAndSettle();
      for (final key in [theSwitch, layers, const Key('field_step')]) {
        await tester.scrollUntilVisible(
          find.byKey(key),
          200,
          scrollable: find.byType(Scrollable).first,
        );
        expect(find.byKey(key), findsOneWidget);
      }
    });

    eachVariant('the screen with Settings and Layers open', (tester, v) async {
      withLayer();
      api.settingsSchemas[ringsId] = schema;
      await pumpPage(tester, v, Scaffold(body: view(onClose: () {})));
      await tester.pumpAndSettle();
      await tapKey(tester, layers);
      expect(tester.takeException(), isNull);
      expectFloor(tester, v.floor, 'own settings ${v.name}');
      await expectNoWhite(tester, v);
    });

    for (final ui in [UiSize.compact, UiSize.comfortable]) {
      testWidgets('200 % text on 360 x 640, ${ui.name}', (tester) async {
        tester.platformDispatcher.textScaleFactorTestValue = 2;
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        withLayer();
        api.settingsSchemas[ringsId] = schema;
        await pumpApp(tester, const Size(360, 640), ui);
        // The chart's instrument strip does not fit at this size before
        // anything is opened; only what comes after counts here.
        tester.takeException();
        await tapInMenu(tester, panelRowKey);
        await tester.pumpAndSettle();
        await tapKey(tester, layers);
        expect(find.byKey(layerSwitch), findsOneWidget);
        expect(find.byKey(settings).hitTestable(), findsOneWidget);
        expect(find.byKey(const Key('mobButton')).hitTestable(), findsWidgets);
        expect(tester.takeException(), isNull);
        await tapKey(tester, settings);
        expect(find.byType(PluginSettingsForm), findsOneWidget);
        expect(tester.takeException(), isNull);
      });
    }
  });

  group('on the chart', () {
    PluginPanelInfoDto info() => const PluginPanelInfoDto(
      menu: true,
      plugin: ringsId,
      panel: _panel,
      title: 'Rings panel',
    );

    Future<void> pumpChart(WidgetTester tester, Size size, UiSize ui) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      api.pluginPanelList = [info()];
      api.panels[(ringsId, _panel)] = n(
        'root',
        UiKindDto.column,
        children: [n('t', UiKindDto.text, text: 'Panel body')],
      );
      await tester.pumpWidget(DhruvaApp(api: api, initialSize: ui));
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 100));
    }

    PluginPanelInfoDto stoppedInfo(
      PluginStateDto state, {
      String? reason,
      bool lowStorage = false,
    }) => PluginPanelInfoDto(
      menu: true,
      plugin: ringsId,
      panel: _panel,
      title: 'Rings panel',
      stopped: PluginStoppedDto(
        state: state,
        reason: reason,
        lowStorage: lowStorage,
      ),
    );

    /// As the engine does when it stops a plugin.
    Future<void> stop(WidgetTester tester, {bool lowStorage = true}) async {
      final reason = lowStorage ? 'The disk is nearly full' : 'crashed: boom';
      api.pluginPanelList = [
        stoppedInfo(
          PluginStateDto.stopped,
          reason: reason,
          lowStorage: lowStorage,
        ),
      ];
      api.setPluginState(ringsId, PluginStateDto.stopped, reason: reason);
      await tester.pumpAndSettle();
    }

    const lowWords =
        'Storage nearly full. Plugins are stopped to protect the alarms. Free '
        'up space to restart them.';

    Future<void> openOn(WidgetTester tester, Variant v) async {
      await pumpChart(
        tester,
        const Size(500, 900),
        v.density == UiDensity.compact ? UiSize.compact : UiSize.comfortable,
      );
      api.panels[(ringsId, _panel)] = n(
        'root',
        UiKindDto.column,
        children: [n('b', UiKindDto.button, label: 'Go on')],
      );
      await tapInMenu(tester, panelRowKey);
      await tester.pumpAndSettle();
    }

    eachVariant('an open panel turns into the reason when its plugin stops', (
      tester,
      v,
    ) async {
      await openOn(tester, v);
      await stop(tester);
      expect(find.text('Range rings has stopped'), findsOneWidget);
      expect(find.text(lowWords), findsOneWidget);
      expect(find.text('Go on'), findsNothing);
      expect(find.byKey(const Key('pluginPanelPlugins')), findsNothing);
    });

    testWidgets('a press that crossed the stop shows the reason', (
      tester,
    ) async {
      await openOn(tester, variants.first);
      // Stopped, and the event not here yet.
      api.pluginPanelList = [
        stoppedInfo(PluginStateDto.stopped, lowStorage: true),
      ];
      api.setPluginState(ringsId, PluginStateDto.stopped, quietly: true);
      await tester.tap(find.text('Go on'));
      await tester.pumpAndSettle();
      expect(find.text(lowWords), findsOneWidget);
      expect(find.byKey(const Key('pluginPanelError')), findsNothing);
      expect(find.textContaining('not running'), findsNothing);
    });

    eachVariant('the menu row opens the reason, with the way to Plugins', (
      tester,
      v,
    ) async {
      await pumpChart(
        tester,
        const Size(500, 900),
        v.density == UiDensity.compact ? UiSize.compact : UiSize.comfortable,
      );
      await stop(tester, lowStorage: false);
      await tapInMenu(tester, panelRowKey);
      await tester.pumpAndSettle();
      expect(find.text('Range rings has stopped'), findsOneWidget);
      expect(find.text('Stopped: crashed: boom'), findsOneWidget);
      final button = find.byKey(const Key('pluginPanelPlugins'));
      expect(tester.getSize(button).height, greaterThanOrEqualTo(v.floor));
      await tester.tap(button);
      await tester.pumpAndSettle();
      expect(find.byType(PluginsScreen), findsOneWidget);
    });

    testWidgets('the panel comes back when the plugin does', (tester) async {
      await openOn(tester, variants.first);
      await stop(tester);
      api.pluginPanelList = [info()];
      api.setPluginState(ringsId, PluginStateDto.running);
      await tester.pumpAndSettle();
      expect(find.text('Go on'), findsOneWidget);
      expect(find.text('Range rings has stopped'), findsNothing);
    });

    testWidgets('menu lists plugin panels above Settings, by plugin name', (
      tester,
    ) async {
      await pumpChart(tester, const Size(800, 1400), UiSize.compact);
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
      final settings = tester.getTopLeft(find.text('Settings')).dy;
      final plugin = tester.getTopLeft(find.text('Range rings')).dy;
      final anchor = tester.getTopLeft(find.text('Anchor')).dy;
      expect(plugin, greaterThan(anchor));
      expect(plugin, lessThan(settings));
      expect(find.text('Rings panel'), findsNothing);
    });

    testWidgets('a wide screen opens the panel beside the chart', (
      tester,
    ) async {
      // A wide window: the sidebar beside the chart page, and still
      // 2 x 360 = 720 of the page left for the panel.
      await pumpChart(tester, const Size(1400, 800), UiSize.compact);
      await tapInMenu(tester, panelRowKey);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('pluginSidePanel')), findsOneWidget);
      expect(find.text('Panel body'), findsOneWidget);
      // The menu folds for it, and MOB stays.
      expect(find.byKey(const Key('sidebarOpen')), findsOneWidget);
      expect(find.byKey(panelRowKey).hitTestable(), findsNothing);
      expect(find.byKey(const Key('mobButton')).hitTestable(), findsOneWidget);
      await tester.tap(find.byKey(const Key('pluginPanelClose')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('pluginSidePanel')), findsNothing);
      // Closing the plugin brings the menu back.
      expect(find.byKey(panelRowKey).hitTestable(), findsOneWidget);
    });

    testWidgets('a small wide window: the panel beside the folded menu, and '
        'the menu opens beside the panel', (tester) async {
      await pumpChart(tester, const Size(900, 600), UiSize.compact);
      await tester.ensureVisible(find.byKey(panelRowKey));
      await tapInMenu(tester, panelRowKey);
      await tester.pumpAndSettle();
      expect(_pluginPanel, findsNothing);
      final panel = find.byKey(const Key('pluginSidePanel'));
      expect(panel, findsOneWidget);

      await tester.tap(find.byKey(const Key('sidebarOpen')));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(panel, findsOneWidget);
      expect(find.byKey(const Key('sidebarFold')), findsOneWidget);
      // Folding it again is for this panel only.
      await tester.tap(find.byKey(const Key('sidebarFold')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('sidebarOpen')), findsOneWidget);
      expect(panel, findsOneWidget);
      await tester.tap(find.byKey(const Key('pluginPanelClose')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('sidebarFold')), findsOneWidget);
    });

    for (final ui in [UiSize.compact, UiSize.comfortable]) {
      testWidgets(
        'a panel never squeezes the chart: strips beside it, ${ui.name}',
        (tester) async {
          // Short and wide: the strips go in a column beside the chart.
          // The screen alone is wide enough for two panels (915 >= 840),
          // the chart page is not.
          final gps = ValueNotifier<GpsOff?>(GpsOff.locationOff);
          addTearDown(gps.dispose);
          api.simulating.value = true;
          api.s52RestoreErrorText = 'Saved depths could not be read.';
          tester.view.physicalSize = const Size(915, 412);
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          api.pluginPanelList = [info()];
          api.panels[(ringsId, _panel)] = n(
            'root',
            UiKindDto.column,
            children: [n('t', UiKindDto.text, text: 'Panel body')],
          );
          await tester.pumpWidget(
            DhruvaApp(api: api, gpsOff: gps, initialSize: ui),
          );
          await tester.pump(const Duration(milliseconds: 100));
          await tester.pump(const Duration(milliseconds: 100));
          await tester.tap(find.byKey(const Key('menuButton')));
          await tester.pumpAndSettle();
          await tester.scrollUntilVisible(
            find.text('Range rings'),
            80,
            scrollable: find
                .descendant(
                  of: find.byType(BottomSheet),
                  matching: find.byType(Scrollable),
                )
                .first,
          );
          await tester.ensureVisible(find.text('Range rings'));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Range rings'));
          await tester.pumpAndSettle();
          expect(tester.takeException(), isNull);
          expect(find.byKey(const Key('pluginSidePanel')), findsNothing);
          expect(_pluginPanel, findsOneWidget);
          await tester.tap(find.byKey(const Key('pluginPanelClose')));
          await tester.pumpAndSettle();
          // The chart and its buttons keep their size and can be hit.
          final mob = find.byKey(const Key('mobButton'));
          expect(mob.hitTestable(), findsOneWidget);
          final floor = ui == UiSize.compact ? 40.0 : 48.0;
          expect(tester.getSize(mob).shortestSide, greaterThanOrEqualTo(floor));
          expect(
            find.byKey(const Key('menuButton')).hitTestable(),
            findsOneWidget,
          );
        },
      );
    }

    testWidgets('a narrow screen opens the panel as a bottom sheet', (
      tester,
    ) async {
      await pumpChart(tester, const Size(500, 900), UiSize.compact);
      await tapInMenu(tester, panelRowKey);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('pluginSidePanel')), findsNothing);
      expect(_pluginPanel, findsOneWidget);
      expect(find.text('Panel body'), findsOneWidget);
      expect(find.text('Rings panel'), findsWidgets);
    });

    // The chart is really drawn on: beside the chart the panel stays; in a
    // sheet it closes while the box is drawn and the answer still reaches
    // the plugin.
    for (final wide in [true, false]) {
      testWidgets(
        'drawing an area on the chart sends the box, ${wide ? 'beside the chart' : 'from a sheet'}',
        (tester) async {
          await pumpChart(
            tester,
            wide ? const Size(1400, 800) : const Size(500, 900),
            UiSize.compact,
          );
          api.panels[(ringsId, _panel)] = n(
            'root',
            UiKindDto.column,
            children: [n('a', UiKindDto.area, label: 'Routing area')],
          );
          await tapInMenu(tester, panelRowKey);
          await tester.pumpAndSettle();
          expect(
            wide ? find.byKey(const Key('pluginSidePanel')) : _pluginPanel,
            findsOneWidget,
          );
          await tester.tap(find.byKey(const Key('areaDraw_a')));
          await tester.pumpAndSettle();
          // The chart shows the box with its two corners, and the bar.
          expect(find.byKey(const Key('areaCorner0')), findsOneWidget);
          expect(find.byKey(const Key('areaCorner1')), findsOneWidget);
          expect(find.byKey(const Key('areaEditCorners')), findsOneWidget);
          if (!wide) {
            expect(_pluginPanel, findsNothing);
          }
          await tester.tap(find.byKey(const Key('areaDoneButton')));
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('areaCorner0')), findsNothing);
          final sent = api.uiActions.last;
          expect(sent.node, 'a');
          expect(sent.action.kind, UiActionKind.setArea);
          final box = sent.action.area!;
          expect(box.south, lessThan(box.north));
          expect(box.west.abs(), lessThanOrEqualTo(180));
          expect(box.east.abs(), lessThanOrEqualTo(180));
          // The sheet is back, and the panel with it.
          if (!wide) {
            expect(_pluginPanel, findsOneWidget);
          }
        },
      );
    }

    /// The area panel on a phone, with `box` as the area already set.
    Future<void> openAreaPanel(
      WidgetTester tester,
      GeoBoxDto? box, [
      UiSize ui = UiSize.comfortable,
    ]) async {
      // A real phone has its own, shorter touch slop, which the chart uses.
      tester.view.gestureSettings = const GestureSettings(physicalTouchSlop: 8);
      await pumpChart(tester, const Size(450, 1000), ui);
      api.panels[(ringsId, _panel)] = n(
        'root',
        UiKindDto.column,
        children: [n('a', UiKindDto.area, label: 'Area', area: box)],
      );
      await tapInMenu(tester, panelRowKey);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('areaDraw_a')));
      await tester.pumpAndSettle();
    }

    String areaWords(WidgetTester tester) =>
        tester.widget<Text>(find.byKey(const Key('areaEditCorners'))).data!;

    // A finger moves a little at a time; the chart under the handle must not
    // take the drag.
    Future<void> slowDrag(WidgetTester tester, Finder f, Offset by) async {
      final g = await tester.startGesture(tester.getCenter(f));
      for (var i = 0; i < 40; i++) {
        await g.moveBy(by / 40);
        await tester.pump(const Duration(milliseconds: 16));
      }
      await g.up();
      await tester.pumpAndSettle();
    }

    for (final ui in [UiSize.compact, UiSize.comfortable]) {
      testWidgets('each corner of a new area can be dragged, ${ui.name}', (
        tester,
      ) async {
        await openAreaPanel(tester, null, ui);
        for (var i = 0; i < 2; i++) {
          final corner = find.byKey(Key('areaCorner$i'));
          final other = find.byKey(Key('areaCorner${1 - i}'));
          final before = areaWords(tester);
          final at = tester.getCenter(corner);
          final still = tester.getCenter(other);
          await slowDrag(tester, corner, const Offset(-40, 60));
          expect(areaWords(tester), isNot(before), reason: 'corner $i');
          expect((tester.getCenter(corner) - at).dy, greaterThan(30));
          expect(tester.getCenter(other), still, reason: 'the chart stays');
        }
      });

      testWidgets('a small area drawn before can be dragged, ${ui.name}', (
        tester,
      ) async {
        // A harbour: on the first chart view both corners are one dot.
        const box = GeoBoxDto(
          south: 18.90,
          west: 72.80,
          north: 18.98,
          east: 72.86,
        );
        await openAreaPanel(tester, box, ui);
        final a = find.byKey(const Key('areaCorner0'));
        final b = find.byKey(const Key('areaCorner1'));
        expect(a.hitTestable(), findsOneWidget);
        expect(b.hitTestable(), findsOneWidget);
        expect(tester.getRect(a).overlaps(tester.getRect(b)), isFalse);
        for (final corner in [a, b]) {
          final before = areaWords(tester);
          await slowDrag(tester, corner, const Offset(-30, 40));
          expect(areaWords(tester), isNot(before));
        }
      });
    }

    testWidgets('an area far from the chart starts again where the chart is', (
      tester,
    ) async {
      const box = GeoBoxDto(south: -34, west: 151, north: -33, east: 152);
      await openAreaPanel(tester, box);
      expect(
        find.byKey(const Key('areaCorner0')).hitTestable(),
        findsOneWidget,
      );
      expect(
        find.byKey(const Key('areaCorner1')).hitTestable(),
        findsOneWidget,
      );
      expect(areaWords(tester), contains('N'));
      // Cancel keeps the area as it was.
      await tester.tap(find.byKey(const Key('areaCancelButton')));
      await tester.pumpAndSettle();
      expect(api.uiActions, isEmpty);
    });

    testWidgets('drawing an area keeps the time bar and stops play', (
      tester,
    ) async {
      api.pluginNowMs = w.nowMs;
      api.fieldLayerList = [w.windLayer()];
      await pumpChart(tester, const Size(500, 900), UiSize.compact);
      api.panels[(ringsId, _panel)] = n(
        'root',
        UiKindDto.column,
        children: [n('a', UiKindDto.area, label: 'Routing area')],
      );
      // Not now, and playing.
      await tester.tap(find.byKey(const Key('timeBarNext')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('timeBarPlay')));
      await tester.pump(const Duration(milliseconds: 500));
      expect(find.byIcon(Icons.pause), findsOneWidget);
      await tapInMenu(tester, panelRowKey);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('areaDraw_a')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('areaEditCorners')), findsOneWidget);
      final at = api.chartTimeMs;
      await tester.pump(const Duration(seconds: 2));
      expect(api.chartTimeMs, at, reason: 'play stopped');
      expect(find.byIcon(Icons.pause), findsNothing);
      expect(find.textContaining('not now'), findsOneWidget);
      expect(find.byKey(const Key('timeBarNow')), findsOneWidget);
      final done = tester.getRect(find.byKey(const Key('areaDoneButton')));
      expect(
        (Offset.zero & const Size(500, 900)).contains(done.bottomRight),
        isTrue,
      );
    });

    // Route editing and area drawing both take the chart's taps, so only one
    // can be live: starting one while the other runs does nothing.
    testWidgets('a route being edited refuses the area picker', (tester) async {
      await pumpChart(tester, const Size(1400, 800), UiSize.compact);
      api.panels[(ringsId, _panel)] = n(
        'root',
        UiKindDto.column,
        children: [n('a', UiKindDto.area, label: 'Routing area')],
      );
      // The panel is open beside the chart; then a route edit starts.
      await tapInMenu(tester, panelRowKey);
      await tester.pumpAndSettle();
      await newRouteFromMenu(tester);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('doneButton')), findsOneWidget);
      await tester.tap(find.byKey(const Key('areaDraw_a')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('areaCorner0')), findsNothing);
      expect(find.byKey(const Key('areaEditCorners')), findsNothing);
      expect(find.byKey(const Key('doneButton')), findsOneWidget);
      expect(api.uiActions, isEmpty);
    });

    testWidgets('drawing an area refuses a new route', (tester) async {
      await pumpChart(tester, const Size(1400, 800), UiSize.compact);
      api.panels[(ringsId, _panel)] = n(
        'root',
        UiKindDto.column,
        children: [n('a', UiKindDto.area, label: 'Routing area')],
      );
      await tapInMenu(tester, panelRowKey);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('areaDraw_a')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('areaCorner0')), findsOneWidget);
      await newRouteFromMenu(tester);
      await tester.pumpAndSettle();
      // Still drawing the area, and no route edit began.
      expect(find.byKey(const Key('areaCorner0')), findsOneWidget);
      expect(find.byKey(const Key('doneButton')), findsNothing);
    });

    testWidgets('an area started while a mark number is read drops no mark', (
      tester,
    ) async {
      await pumpChart(tester, const Size(1400, 800), UiSize.compact);
      api.panels[(ringsId, _panel)] = n(
        'root',
        UiKindDto.column,
        children: [n('a', UiKindDto.area, label: 'Routing area')],
      );
      await tapInMenu(tester, panelRowKey);
      await tester.pumpAndSettle();
      api.listMarksPageGate = Completer<void>();
      await tester.longPressAt(const Offset(300, 400));
      await tester.pump(const Duration(milliseconds: 500));
      // While the mark number is being read, the area picker starts.
      await tester.tap(find.byKey(const Key('areaDraw_a')));
      await tester.pump();
      expect(find.byKey(const Key('areaCorner0')), findsOneWidget);
      api.listMarksPageGate!.complete();
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.savedWaypoints, isEmpty);
    });

    testWidgets('Cancel while drawing an area sends nothing', (tester) async {
      await pumpChart(tester, const Size(1400, 800), UiSize.compact);
      api.panels[(ringsId, _panel)] = n(
        'root',
        UiKindDto.column,
        children: [n('a', UiKindDto.area, label: 'Routing area')],
      );
      await tapInMenu(tester, panelRowKey);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('areaDraw_a')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('areaCancelButton')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('areaCorner0')), findsNothing);
      expect(api.uiActions, isEmpty);
    });
  });
}
